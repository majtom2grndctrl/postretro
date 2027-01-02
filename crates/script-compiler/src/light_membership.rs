//! Sandboxed data-script evaluation for animated baked-light membership.
//!
//! The script compiler is the only build-side crate allowed to embed the
//! scripting VMs. `prl-build` passes a resolved light table in and consumes a
//! resolved sidecar out; it never links a VM or reinterprets script data.
//!
//! See: context/lib/scripting.md §2 (compile-time light membership)

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::LazyLock;

use anyhow::{Context as _, Result, anyhow, bail};
use mlua::chunk::Compiler as LuaCompiler;
use mlua::{Function as LuaFunction, Lua, Table as LuaTable, Value as LuaValue};
use postretro_foundation::SCRIPT_STACK_LIMIT_BYTES;
use postretro_foundation::data_descriptors::validate::consequential::{
    INVALID_RESPAWN_HEALTH, validate_consequential_args,
};
use postretro_foundation::owner_tokens::{
    by_player_owner_tokens_js_array, by_player_owner_tokens_luau_set,
};
use postretro_foundation::script_sandbox::{JS_DETERMINISM_PINS, LUAU_DETERMINISM_PINS};
use postretro_level_format::environment_volumes::DEFAULT_WORLD_GRAVITY_MPS2;
use postretro_level_format::light_membership::{
    LightMembershipManifest, LightMembershipRecord, LightTable, LightTableLight, MapMemberKind,
};
use rquickjs::{
    CatchResultExt, Context as JsContext, Ctx as JsCtx, Function as JsFunction, IntoJs,
    Object as JsObject, Runtime as JsRuntime, Value as JsValue,
};
use serde_json::{Map as JsonMap, Value as JsonValue, json};

use crate::bundle_prelude;

mod build_world;

use build_world::BuildWorld;

// Luau modules are intentionally embedded here rather than borrowed from
// scripting-core. The dependency direction is scripting-core -> script-compiler,
// so reusing that runtime module would form a cycle.
/// Member-handle wrappers, evaluated in this order and installed as temporary
/// globals for `map_entities.luau` to capture, mirroring scripting-core's
/// `MEMBER_WRAPPER_SOURCES`. `(wrapper global, source, path)`.
const MEMBER_WRAPPER_LUAU: &[(&str, &str, &str)] = &[
    (
        "wrapTeleporterEntity",
        include_str!("../../../sdk/lib/entities/teleporters.luau"),
        "sdk/lib/entities/teleporters.luau",
    ),
    (
        "wrapGhostLinkEntity",
        include_str!("../../../sdk/lib/entities/ghost_links.luau"),
        "sdk/lib/entities/ghost_links.luau",
    ),
    (
        "wrapLightEntity",
        include_str!("../../../sdk/lib/entities/lights.luau"),
        "sdk/lib/entities/lights.luau",
    ),
    (
        "wrapFogVolumeEntity",
        include_str!("../../../sdk/lib/entities/fog_volumes.luau"),
        "sdk/lib/entities/fog_volumes.luau",
    ),
    (
        "wrapEmissiveVolumeEntity",
        include_str!("../../../sdk/lib/entities/emissive_volumes.luau"),
        "sdk/lib/entities/emissive_volumes.luau",
    ),
    (
        "wrapMoverEntity",
        include_str!("../../../sdk/lib/entities/movers.luau"),
        "sdk/lib/entities/movers.luau",
    ),
    (
        "wrapTriggerVolumeEntity",
        include_str!("../../../sdk/lib/entities/triggers.luau"),
        "sdk/lib/entities/triggers.luau",
    ),
    (
        "wrapSpawnerEntity",
        include_str!("../../../sdk/lib/entities/spawners.luau"),
        "sdk/lib/entities/spawners.luau",
    ),
    (
        "wrapTrapEntity",
        include_str!("../../../sdk/lib/entities/traps.luau"),
        "sdk/lib/entities/traps.luau",
    ),
    (
        "wrapAttackPoolEntity",
        include_str!("../../../sdk/lib/entities/attack_pools.luau"),
        "sdk/lib/entities/attack_pools.luau",
    ),
    (
        "wrapSeamEntity",
        include_str!("../../../sdk/lib/entities/seams.luau"),
        "sdk/lib/entities/seams.luau",
    ),
    (
        "wrapItemSpawnEntity",
        include_str!("../../../sdk/lib/entities/item_spawns.luau"),
        "sdk/lib/entities/item_spawns.luau",
    ),
];
const MAP_ENTITIES_LUAU: &str = include_str!("../../../sdk/lib/map_entities.luau");
const GRAVITY_LUAU: &str = include_str!("../../../sdk/lib/gravity.luau");
const KEYFRAMES_LUAU: &str = include_str!("../../../sdk/lib/util/keyframes.luau");
const EXPRESSION_REFS_LUAU: &str = include_str!("../../../sdk/lib/util/expression_refs.luau");
const ACTIVATION_LUAU: &str = include_str!("../../../sdk/lib/activation.luau");
const GLOW_SHAPES_LUAU: &str = include_str!("../../../sdk/lib/util/glow_shapes.luau");
const GLOW_LUAU: &str = include_str!("../../../sdk/lib/glow.luau");
const DATA_SCRIPT_LUAU: &str = include_str!("../../../sdk/lib/data_script.luau");
/// `data_script.luau` part chunks, evaluated in this order before it and
/// published through the temporary `__postretroDataScriptParts` bridge,
/// mirroring scripting-core's `evaluate_data_script_sdk`.
/// `equipment` comes first: `entityReferences` and `commands` read its
/// builders at load. `transactions` comes after `entityReferences` and
/// `impactEvents`, `playerRequests` after `impactEvents`, and both before
/// `playerEvents` and `reactions`, which read them. Both event chunks come
/// before `commands`, which reads their builders at load. Order must match scripting-core's
/// `DATA_SCRIPT_PART_SOURCES`; a test enforces it.
const DATA_SCRIPT_PART_LUAU: &[(&str, &str, &str)] = &[
    (
        "equipment",
        include_str!("../../../sdk/lib/data_script/equipment.luau"),
        "sdk/lib/data_script/equipment.luau",
    ),
    (
        "entityReferences",
        include_str!("../../../sdk/lib/data_script/entity_references.luau"),
        "sdk/lib/data_script/entity_references.luau",
    ),
    (
        "impactEvents",
        include_str!("../../../sdk/lib/data_script/impact_events.luau"),
        "sdk/lib/data_script/impact_events.luau",
    ),
    (
        "attackBudget",
        include_str!("../../../sdk/lib/data_script/attack_budget.luau"),
        "sdk/lib/data_script/attack_budget.luau",
    ),
    (
        "fists",
        include_str!("../../../sdk/lib/data_script/fists.luau"),
        "sdk/lib/data_script/fists.luau",
    ),
    (
        "attacks",
        include_str!("../../../sdk/lib/data_script/attacks.luau"),
        "sdk/lib/data_script/attacks.luau",
    ),
    (
        "particles",
        include_str!("../../../sdk/lib/data_script/particles.luau"),
        "sdk/lib/data_script/particles.luau",
    ),
    (
        "transactions",
        include_str!("../../../sdk/lib/data_script/transactions.luau"),
        "sdk/lib/data_script/transactions.luau",
    ),
    (
        "playerRequests",
        include_str!("../../../sdk/lib/data_script/player_requests.luau"),
        "sdk/lib/data_script/player_requests.luau",
    ),
    (
        "playerEvents",
        include_str!("../../../sdk/lib/data_script/player_events.luau"),
        "sdk/lib/data_script/player_events.luau",
    ),
    (
        "npcEvents",
        include_str!("../../../sdk/lib/data_script/npc_events.luau"),
        "sdk/lib/data_script/npc_events.luau",
    ),
    (
        "commands",
        include_str!("../../../sdk/lib/data_script/commands.luau"),
        "sdk/lib/data_script/commands.luau",
    ),
    (
        "reactions",
        include_str!("../../../sdk/lib/data_script/reactions.luau"),
        "sdk/lib/data_script/reactions.luau",
    ),
    (
        "triggerEvents",
        include_str!("../../../sdk/lib/data_script/trigger_events.luau"),
        "sdk/lib/data_script/trigger_events.luau",
    ),
];
const RUNTIME_LUAU: &str = include_str!("../../../sdk/lib/runtime.luau");
const GAME_STATE_LUAU: &str = include_str!("../../../sdk/lib/game_state.luau");
const BRAIN_LUAU: &str = include_str!("../../../sdk/lib/brain.luau");
const UI_REACTIONS_LUAU: &str = include_str!("../../../sdk/lib/ui/reactions.luau");
const UI_WIDGETS_LUAU: &str = include_str!("../../../sdk/lib/ui/widgets.luau");
const UI_LAYOUT_LUAU: &str = include_str!("../../../sdk/lib/ui/layout.luau");
const UI_TREE_LUAU: &str = include_str!("../../../sdk/lib/ui/tree.luau");
const UI_PRESENTATION_LUAU: &str = include_str!("../../../sdk/lib/ui/presentation.luau");
const UI_STATE_LUAU: &str = include_str!("../../../sdk/lib/ui/state.luau");
const UI_THEME_LUAU: &str = include_str!("../../../sdk/lib/ui/theme.luau");
const AUDIO_LUAU: &str = include_str!("../../../sdk/lib/audio.luau");
const COMBAT_LUAU: &str = include_str!("../../../sdk/lib/combat.luau");

const MAX_VIRTUAL_MODULE_COPY_DEPTH: usize = 32;

/// First build-side id of a non-light map member (mover, trigger volume,
/// teleporter, spawner, ghost link). Map-light ids are their raw `MapData::lights` indexes, so the two
/// ranges never meet: a member id cannot resolve to a light, or change which
/// light a step names. Members answer identity snapshots (`id`, `position`,
/// `tags`, plus `spawnedTags` on a spawner) so a script that indexes one
/// evaluates at build time as it does at runtime.
pub const MAP_MEMBER_ID_BASE: u32 = 0x8000_0000;

/// Evaluate a compiled data script against `light_table` and derive the
/// map-light membership sidecar. The script path selects QuickJS for `.ts` /
/// `.js` input and Luau for `.luau` input; callers pass the already compiled
/// bytes represented as UTF-8 source. Queries for the other
/// kinds the table carries answer from `light_table.map_members`, and map groups
/// from `light_table.map_groups`; light records do not depend on either.
/// `sdk_root` is the SDK library directory holding `prelude.ts`, which a
/// TypeScript or JavaScript script is evaluated after; a Luau script needs
/// none. The caller resolves it at run time: a path baked at compile time
/// names the build machine.
pub fn emit_light_membership_manifest(
    compiled_source: &str,
    script_path: &Path,
    mod_root: &Path,
    sdk_root: Option<&Path>,
    light_table: &LightTable,
) -> Result<LightMembershipManifest> {
    light_table.validate_version().map_err(|e| anyhow!(e))?;
    validate_light_table(light_table)?;
    let world = Rc::new(BuildWorld::new(light_table)?);

    let stubs = Rc::new(RefCell::new(BTreeSet::new()));
    let returned = match script_path.extension().and_then(|ext| ext.to_str()) {
        Some(ext) if ext.eq_ignore_ascii_case("luau") => {
            evaluate_luau(compiled_source, script_path, mod_root, world, stubs.clone())?
        }
        _ => {
            let sdk_root = sdk_root.ok_or_else(|| {
                anyhow!(
                    "data script `{}` needs the SDK library directory holding `prelude.ts`",
                    script_path.display()
                )
            })?;
            evaluate_quickjs(compiled_source, script_path, sdk_root, world, stubs.clone())?
        }
    };

    let records = collect_membership(&returned, light_table)?;
    let stubbed_primitives = stubs.borrow().iter().cloned().collect();
    Ok(LightMembershipManifest::new(records, stubbed_primitives))
}

fn validate_light_table(light_table: &LightTable) -> Result<()> {
    let mut indexes = BTreeSet::new();
    for light in &light_table.lights {
        if light.index >= MAP_MEMBER_ID_BASE {
            bail!(
                "light table map-light index {} reaches the non-light member id range (from {MAP_MEMBER_ID_BASE}); script handle ids would collide",
                light.index
            );
        }
        if !indexes.insert(light.index) {
            bail!(
                "light table contains duplicate map-light index {}; stable script handle ids would be ambiguous",
                light.index
            );
        }
    }
    for (index, group) in light_table.map_groups.iter().enumerate() {
        if group.parent.is_some_and(|parent| parent as usize >= index) {
            bail!("light table `mapGroups[{index}]` does not follow the group around it");
        }
    }
    let grouped = light_table.lights.iter().map(|light| light.map_group);
    let grouped = grouped.chain(
        light_table
            .map_members
            .iter()
            .map(|member| member.map_group),
    );
    if let Some(group) = grouped
        .flatten()
        .find(|&group| group as usize >= light_table.map_groups.len())
    {
        bail!("light table names map group {group}, which `mapGroups` does not have");
    }
    for (index, member) in light_table.map_members.iter().enumerate() {
        if member.kind != MapMemberKind::Spawner && !member.spawned_tags.is_empty() {
            bail!(
                "light table `mapMembers[{index}]` is a `{}` carrying `spawnedTags`, which only a spawner has",
                member.kind.component()
            );
        }
        if member.position.iter().any(|axis| !axis.is_finite()) {
            bail!("light table `mapMembers[{index}]` has a non-finite position");
        }
    }
    Ok(())
}

fn evaluate_quickjs(
    source: &str,
    script_path: &Path,
    sdk_root: &Path,
    world: Rc<BuildWorld>,
    stubs: StubInventory,
) -> Result<JsonValue> {
    let runtime =
        JsRuntime::new().context("failed to create QuickJS manifest-evaluation runtime")?;
    runtime.set_max_stack_size(SCRIPT_STACK_LIMIT_BYTES);
    let context = JsContext::full(&runtime)
        .context("failed to create QuickJS manifest-evaluation context")?;
    let source_name = script_path.display().to_string();
    let mut result = Err(anyhow!(
        "data script `{source_name}` did not return a manifest"
    ));

    context.with(|ctx| {
        let evaluation = (|| -> Result<JsonValue> {
            install_js_determinism(&ctx)?;
            install_js_game_state(&ctx)?;
            install_js_primitives(&ctx, world.clone(), stubs.clone())?;

            let prelude = bundle_prelude(sdk_root)
                .context("failed to assemble TypeScript SDK prelude for manifest evaluation")?;
            ctx.eval::<(), _>(prelude)
                .catch(&ctx)
                .map_err(|caught| anyhow!("SDK prelude threw: {caught}"))?;

            ctx.eval::<(), _>(source)
                .catch(&ctx)
                .map_err(|caught| anyhow!("data script `{source_name}` threw: {caught}"))?;

            let setup: JsFunction = ctx.globals().get("setupLevel").with_context(|| {
                format!("data script `{source_name}` did not export `setupLevel`")
            })?;
            let arg =
                JsObject::new(ctx.clone()).context("failed to allocate setupLevel context")?;
            let returned: JsValue = setup.call((arg,)).catch(&ctx).map_err(|caught| {
                anyhow!("data script `{source_name}` setupLevel threw: {caught}")
            })?;
            js_to_json(returned).context("setupLevel returned a non-manifest value")
        })();
        result = evaluation;
    });
    result
}

fn evaluate_luau(
    source: &str,
    script_path: &Path,
    mod_root: &Path,
    world: Rc<BuildWorld>,
    stubs: StubInventory,
) -> Result<JsonValue> {
    let lua = Lua::new();
    let source_name = script_path.display().to_string();
    install_lua_denylist(&lua)
        .map_err(|error| anyhow!("failed to restrict Luau manifest-evaluation globals: {error}"))?;
    install_lua_determinism(&lua)
        .map_err(|error| anyhow!("failed to install deterministic Luau clock and RNG: {error}"))?;
    install_lua_game_state(&lua)
        .map_err(|error| anyhow!("failed to install Luau getGameState bridge: {error}"))?;
    install_lua_primitives(&lua, world, stubs).map_err(|error| {
        anyhow!("failed to install Luau manifest-evaluation primitives: {error}")
    })?;
    install_lua_prelude(&lua, mod_root)
        .map_err(|error| anyhow!("failed to assemble Luau SDK prelude: {error}"))?;
    lua.sandbox(true)
        .map_err(|error| anyhow!("failed to freeze Luau manifest-evaluation globals: {error}"))?;

    let bytecode = LuaCompiler::new()
        .compile(source)
        .map_err(|e| anyhow!("data script `{source_name}` threw: {e}"))?;
    lua.load(&bytecode)
        .set_name(&source_name)
        .set_mode(mlua::chunk::ChunkMode::Binary)
        .exec()
        .map_err(|e| anyhow!("data script `{source_name}` threw: {e}"))?;

    let setup: LuaFunction = lua.globals().get("setupLevel").map_err(|error| {
        anyhow!("data script `{source_name}` did not export `setupLevel`: {error}")
    })?;
    let arg = lua
        .create_table()
        .map_err(|error| anyhow!("failed to allocate setupLevel context: {error}"))?;
    let returned: LuaValue = setup
        .call(arg)
        .map_err(|e| anyhow!("data script `{source_name}` setupLevel threw: {e}"))?;
    lua_to_json(returned)
        .map_err(|error| anyhow!("setupLevel returned a non-manifest value: {error}"))
}

type StubInventory = Rc<RefCell<BTreeSet<String>>>;

#[derive(Clone, Copy)]
enum StubReturn {
    Null,
    False,
    Gravity,
}

impl<'js> IntoJs<'js> for StubReturn {
    fn into_js(self, ctx: &JsCtx<'js>) -> rquickjs::Result<JsValue<'js>> {
        match self {
            Self::Null => Ok(JsValue::new_null(ctx.clone())),
            Self::False => false.into_js(ctx),
            Self::Gravity => f64::from(DEFAULT_WORLD_GRAVITY_MPS2).into_js(ctx),
        }
    }
}

/// An owned JSON-compatible value returned through the QuickJS function
/// adapter. Keeping it owned lets rquickjs perform the lifetime-sensitive
/// conversion after the callback has returned.
struct JsJsonValue(JsonValue);

impl<'js> IntoJs<'js> for JsJsonValue {
    fn into_js(self, ctx: &JsCtx<'js>) -> rquickjs::Result<JsValue<'js>> {
        json_to_js(ctx, &self.0)
    }
}

const STUBBED_PRIMITIVES: &[(&str, StubReturn)] = &[
    ("entityExists", StubReturn::False),
    ("getEntityProperty", StubReturn::Null),
    ("setLightAnimation", StubReturn::Null),
    ("storeRead", StubReturn::Null),
    ("storeWrite", StubReturn::Null),
    ("worldGetGravity", StubReturn::Gravity),
    ("worldSetGravity", StubReturn::Null),
    // Runtime-only primitives occasionally appear in author setup helpers.
    // Keep them non-throwing so membership extraction can degrade cleanly.
    ("fireTick", StubReturn::Null),
    ("getPlayerTransform", StubReturn::Null),
    ("setEmitterRate", StubReturn::Null),
    ("setFogDensity", StubReturn::Null),
    ("setFogGlow", StubReturn::Null),
    ("setFogEdgeSoftness", StubReturn::Null),
    ("setFogFalloff", StubReturn::Null),
    ("setFogParams", StubReturn::Null),
    ("setFogAnimation", StubReturn::Null),
    ("setEmissiveBrightness", StubReturn::Null),
    ("setEmissiveColor", StubReturn::Null),
    ("setEmissiveAnimation", StubReturn::Null),
    ("moverStart", StubReturn::Null),
    ("moverStop", StubReturn::Null),
    ("moverReverse", StubReturn::Null),
    ("moverGoToPathNode", StubReturn::Null),
    ("applyDamage", StubReturn::Null),
    ("spawnFromSpawner", StubReturn::Null),
    ("fireItemSpawn", StubReturn::Null),
    ("fireTrap", StubReturn::Null),
    ("startTrap", StubReturn::Null),
    ("stopTrap", StubReturn::Null),
    ("startAttackPool", StubReturn::Null),
    ("stopAttackPool", StubReturn::Null),
];

pub(crate) fn install_js_determinism(ctx: &JsCtx<'_>) -> Result<()> {
    ctx.eval::<(), _>(JS_DETERMINISM_PINS)
        .context("failed to install deterministic QuickJS clock and RNG")?;
    Ok(())
}

pub(crate) fn install_js_game_state(ctx: &JsCtx<'_>) -> Result<()> {
    let bridge = json_to_js(ctx, &game_state_refs_json())?;
    let install: JsFunction = ctx
        .eval(JS_INSTALL_BY_PLAYER.as_str())
        .context("failed to build QuickJS byPlayer installer")?;
    let root: JsObject = bridge
        .as_object()
        .cloned()
        .context("getGameState bridge is not an object")?;
    for slot in per_player_slots() {
        let mut leaf = root.clone();
        for segment in slot.split('.') {
            leaf = leaf
                .get(segment)
                .with_context(|| format!("getGameState bridge has no {slot}"))?;
        }
        install
            .call::<_, ()>((leaf,))
            .context("failed to install QuickJS byPlayer")?;
    }
    let install_family: JsFunction = ctx
        .eval(JS_INSTALL_FAMILY)
        .context("failed to build QuickJS family installer")?;
    let build_list: JsFunction = ctx
        .eval(JS_BUILD_LIST)
        .context("failed to build QuickJS list builder")?;
    let js_parent = |path: &[&str]| -> Result<JsObject> {
        let mut node = root.clone();
        for segment in path {
            let next: Option<JsObject> = node.get(*segment)?;
            node = match next {
                Some(next) => next,
                None => {
                    let created = JsObject::new(ctx.clone())?;
                    node.set(*segment, created.clone())?;
                    created
                }
            };
        }
        Ok(node)
    };
    for (path, accessor, fields, player_fields) in MIRRORED_GAME_STATE_FAMILIES {
        let (parents, name) = split_sdk_path(path);
        let node = JsObject::new(ctx.clone())?;
        install_family
            .call::<_, ()>((
                node.clone(),
                *accessor,
                *path,
                json_to_js(ctx, &mirrored_fields_json(fields))?,
                json_to_js(ctx, &mirrored_fields_json(player_fields))?,
                install.clone(),
            ))
            .context("failed to install QuickJS family accessor")?;
        js_parent(&parents)?.set(name, node)?;
    }
    for (path, capacity, fields) in MIRRORED_GAME_STATE_LISTS {
        let (parents, name) = split_sdk_path(path);
        let rows: rquickjs::Value = build_list
            .call((
                *path,
                *capacity,
                json_to_js(ctx, &mirrored_fields_json(fields))?,
            ))
            .context("failed to build QuickJS list rows")?;
        js_parent(&parents)?.set(name, rows)?;
    }
    ctx.globals()
        .set("__postretroGameStateRefs", bridge)
        .context("failed to install QuickJS getGameState bridge")?;
    Ok(())
}

fn install_js_primitives(
    ctx: &JsCtx<'_>,
    world: Rc<BuildWorld>,
    stubs: StubInventory,
) -> Result<()> {
    let globals = ctx.globals();
    for (name, returns) in STUBBED_PRIMITIVES {
        let primitive_name = (*name).to_string();
        let return_value = *returns;
        let stubs = stubs.clone();
        let f = JsFunction::new(
            ctx.clone(),
            move |_ctx: JsCtx<'_>| -> rquickjs::Result<StubReturn> {
                stubs.borrow_mut().insert(primitive_name.clone());
                Ok(return_value)
            },
        )?;
        globals.set(*name, f)?;
    }

    let stubs_for_query = stubs.clone();
    let world_for_query = world.clone();
    let f = JsFunction::new(
        ctx.clone(),
        move |ctx: JsCtx<'_>, filter: JsObject<'_>| -> rquickjs::Result<JsJsonValue> {
            let component: String = filter.get("component")?;
            let tag: Option<String> = filter.get("tag")?;
            let map_group: Option<u32> = filter.get("mapGroup")?;
            world_for_query
                .query(&component, tag.as_deref(), map_group, &stubs_for_query)
                .map(JsJsonValue)
                .map_err(|message| rquickjs::Exception::throw_message(&ctx, &message))
        },
    )?;
    globals.set("worldQuery", f)?;
    let f = JsFunction::new(ctx.clone(), move |name: String| {
        JsJsonValue(world.groups_named(&name))
    })?;
    globals.set("worldGroupQuery", f)?;
    Ok(())
}

pub(crate) fn install_lua_denylist(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    for name in ["io", "package", "require", "dofile", "loadfile", "load"] {
        globals.set(name, LuaValue::Nil)?;
    }
    if let Ok(os) = globals.get::<LuaTable>("os") {
        for name in ["execute", "exit", "getenv", "date"] {
            os.set(name, LuaValue::Nil)?;
        }
    }
    Ok(())
}

pub(crate) fn install_lua_determinism(lua: &Lua) -> mlua::Result<()> {
    lua.load(LUAU_DETERMINISM_PINS).exec()?;
    Ok(())
}

/// Behavior-graph guard-input helpers `brain.luau` exports.
const BRAIN_LUAU_FIELDS: &[&str] = &[
    "brain",
    "candidate",
    "defense",
    "hasStatus",
    "state",
    "attackTurnHeld",
    "attackTurnFree",
    "carries",
    "wields",
];

pub(crate) fn install_lua_game_state(lua: &Lua) -> mlua::Result<()> {
    let bridge = json_to_lua(lua, &game_state_refs_json())?;
    let install: LuaFunction = lua.load(LUAU_INSTALL_BY_PLAYER.as_str()).eval()?;
    if let LuaValue::Table(root) = &bridge {
        for slot in per_player_slots() {
            let mut leaf = root.clone();
            for segment in slot.split('.') {
                leaf = leaf.get::<LuaTable>(segment)?;
            }
            install.call::<()>(leaf)?;
        }
        let install_family: LuaFunction = lua.load(LUAU_INSTALL_FAMILY).eval()?;
        let build_list: LuaFunction = lua.load(LUAU_BUILD_LIST).eval()?;
        let lua_parent = |path: &[&str]| -> mlua::Result<LuaTable> {
            let mut node = root.clone();
            for segment in path {
                node = match node.get::<Option<LuaTable>>(*segment)? {
                    Some(next) => next,
                    None => {
                        let created = lua.create_table()?;
                        node.set(*segment, created.clone())?;
                        created
                    }
                };
            }
            Ok(node)
        };
        for (path, accessor, fields, player_fields) in MIRRORED_GAME_STATE_FAMILIES {
            let (parents, name) = split_sdk_path(path);
            let node = lua.create_table()?;
            install_family.call::<()>((
                node.clone(),
                *accessor,
                *path,
                json_to_lua(lua, &mirrored_fields_json(fields))?,
                json_to_lua(lua, &mirrored_fields_json(player_fields))?,
                install.clone(),
            ))?;
            lua_parent(&parents)?.set(name, node)?;
        }
        for (path, capacity, fields) in MIRRORED_GAME_STATE_LISTS {
            let (parents, name) = split_sdk_path(path);
            let rows: LuaTable = build_list.call((
                *path,
                *capacity,
                json_to_lua(lua, &mirrored_fields_json(fields))?,
            ))?;
            lua_parent(&parents)?.set(name, rows)?;
        }
    }
    lua.globals().set("__postretroGameStateRefs", bridge)?;
    Ok(())
}

fn install_lua_primitives(
    lua: &Lua,
    world: Rc<BuildWorld>,
    stubs: StubInventory,
) -> mlua::Result<()> {
    let globals = lua.globals();
    for (name, returns) in STUBBED_PRIMITIVES {
        let primitive_name = (*name).to_string();
        let stubs = stubs.clone();
        let f = lua.create_function(move |_lua, _: mlua::MultiValue| {
            stubs.borrow_mut().insert(primitive_name.clone());
            match returns {
                StubReturn::Null => Ok(LuaValue::Nil),
                StubReturn::False => Ok(LuaValue::Boolean(false)),
                StubReturn::Gravity => Ok(LuaValue::Number(f64::from(DEFAULT_WORLD_GRAVITY_MPS2))),
            }
        })?;
        globals.set(*name, f)?;
    }

    let stubs_for_query = stubs.clone();
    let world_for_query = world.clone();
    let f = lua.create_function(move |lua, filter: LuaTable| {
        let component: String = filter.get("component")?;
        let tag: Option<String> = filter.get("tag")?;
        let map_group: Option<u32> = filter.get("mapGroup")?;
        let value = world_for_query
            .query(&component, tag.as_deref(), map_group, &stubs_for_query)
            .map_err(mlua::Error::RuntimeError)?;
        json_to_lua(lua, &value)
    })?;
    globals.set("worldQuery", f)?;
    let f =
        lua.create_function(move |lua, name: String| json_to_lua(lua, &world.groups_named(&name)))?;
    globals.set("worldGroupQuery", f)?;
    Ok(())
}

const MAP_ENTITIES_FIELDS: &[&str] = &["getMapEntities", "getMapGroups"];
const GRAVITY_FIELDS: &[&str] = &["getGravity", "setGravity"];
/// `data_script.luau` fields lifted to bare globals and onto
/// `require("postretro")`. Mirrors scripting-core's `DATA_SCRIPT_FIELDS`
/// (the compiler cannot depend on scripting-core); the drift guard
/// `luau_build_prelude_exports_match_runtime_prelude` derives its expectation
/// from that runtime source.
const DATA_SCRIPT_FIELDS: &[&str] = &[
    "defineReaction",
    "defineImpactEvent",
    "defineTriggerEvent",
    "npcs",
    "players",
    "inLifeState",
    "becomes",
    "ceases",
    "assistReceived",
    "assistGiven",
    "pickedUp",
    "shotFired",
    "transacted",
    "refused",
    "requested",
    "entersLifeState",
    "wait",
    "fire",
    "scopeReactions",
    "defineEntity",
    "defineMod",
    "configureCommand",
    "defineFluid",
    "defineGhostStyle",
    "defineParticles",
    "defineSurface",
    "defaultParticles",
    "spawnParticles",
    "defineMapCatalog",
    "defineWeaponPlacement",
    "defineViewmodelMotion",
    "defineTriggerPool",
    "defineStore",
    "defineDefenseLayer",
    "defineResource",
    "defineGear",
    "defineEquipment",
    "defineDamageType",
    "defineStatus",
    "defineTransaction",
    "definePlayerRequest",
    "defineAttackToken",
    "defaultToken",
    "fists",
    "defineAttack",
    "defineStance",
    "defineAttackMode",
    "defineStrike",
    "attackMode",
    "read",
    "fromRuntime",
    "set",
    "update",
    "when",
    "updateState",
    "assist",
];
/// `ui/widgets.luau` constructors exported through `require("postretro/ui")`.
/// Mirrors scripting-core's `UI_WIDGETS_FIELDS`.
const UI_WIDGETS_FIELDS: &[&str] = &[
    "Text", "Panel", "Image", "Spacer", "Glyph", "Button", "Slider", "Bar", "Ring", "Announce",
];

/// Ordered Luau SDK construction. The wrapper bridges are visible only long
/// enough for `map_entities.luau` to capture them, exactly like the runtime
/// prelude.
pub(crate) fn install_lua_prelude(lua: &Lua, mod_root: &Path) -> mlua::Result<()> {
    let globals = lua.globals();

    let game_state = eval_lua_table(lua, GAME_STATE_LUAU, "sdk/lib/game_state.luau")?;
    copy_lua_fields(&globals, &game_state, &["getGameState"])?;

    let glow_shapes = eval_lua_table(lua, GLOW_SHAPES_LUAU, "sdk/lib/util/glow_shapes.luau")?;
    globals.set("__postretroGlowShapes", glow_shapes)?;
    let glow = eval_lua_table(lua, GLOW_LUAU, "sdk/lib/glow.luau")?;
    globals.set("glow", glow.clone())?;

    for (wrapper, source, name) in MEMBER_WRAPPER_LUAU {
        let module = eval_lua_table(lua, source, name)?;
        globals.set(*wrapper, module.get::<LuaValue>(*wrapper)?)?;
    }
    globals.set("__postretroGlowShapes", LuaValue::Nil)?;
    let map_entities = eval_lua_table(lua, MAP_ENTITIES_LUAU, "sdk/lib/map_entities.luau")?;
    copy_lua_fields(&globals, &map_entities, MAP_ENTITIES_FIELDS)?;
    for (wrapper, _, _) in MEMBER_WRAPPER_LUAU {
        globals.set(*wrapper, LuaValue::Nil)?;
    }
    let gravity = eval_lua_table(lua, GRAVITY_LUAU, "sdk/lib/gravity.luau")?;
    copy_lua_fields(&globals, &gravity, GRAVITY_FIELDS)?;

    let keyframes = eval_lua_table(lua, KEYFRAMES_LUAU, "sdk/lib/util/keyframes.luau")?;
    copy_lua_fields(&globals, &keyframes, &["timeline", "sequence"])?;

    let expression_refs = eval_lua_table(
        lua,
        EXPRESSION_REFS_LUAU,
        "sdk/lib/util/expression_refs.luau",
    )?;
    globals.set("__postretroExpressionRefs", expression_refs)?;
    let activation = eval_lua_table(lua, ACTIVATION_LUAU, "sdk/lib/activation.luau")?;
    globals.set("activation", activation.clone())?;
    let data_script_parts = lua.create_table()?;
    globals.set("__postretroDataScriptParts", data_script_parts.clone())?;
    for (key, source, name) in DATA_SCRIPT_PART_LUAU {
        data_script_parts.set(*key, eval_lua_table(lua, source, name)?)?;
    }
    let data = eval_lua_table(lua, DATA_SCRIPT_LUAU, "sdk/lib/data_script.luau")?;
    globals.set("__postretroDataScriptParts", LuaValue::Nil)?;
    copy_lua_fields(&globals, &data, DATA_SCRIPT_FIELDS)?;

    // Keep the SDK's virtual-module construction in its runtime order. In
    // particular, `onStateCrossing`, widgets, and layouts capture the
    // expression-ref bridge, and widgets and layouts the temporary theme-token
    // validator, before each is hidden from author code.
    let ui_reactions = eval_lua_table(lua, UI_REACTIONS_LUAU, "sdk/lib/ui/reactions.luau")?;
    let ui_theme = eval_lua_table(lua, UI_THEME_LUAU, "sdk/lib/ui/theme.luau")?;
    globals.set(
        "__postretroUnwrapThemeToken",
        ui_theme.get::<LuaValue>("__unwrapThemeToken")?,
    )?;
    globals.set(
        "__postretroReadTextShadowProp",
        ui_theme.get::<LuaValue>("__readTextShadowProp")?,
    )?;
    let ui_widgets = eval_lua_table(lua, UI_WIDGETS_LUAU, "sdk/lib/ui/widgets.luau")?;
    let ui_layout = eval_lua_table(lua, UI_LAYOUT_LUAU, "sdk/lib/ui/layout.luau")?;
    globals.set("__postretroExpressionRefs", LuaValue::Nil)?;
    globals.set("__postretroUnwrapThemeToken", LuaValue::Nil)?;
    globals.set("__postretroReadTextShadowProp", LuaValue::Nil)?;
    let ui_tree = eval_lua_table(lua, UI_TREE_LUAU, "sdk/lib/ui/tree.luau")?;
    let ui_presentation =
        eval_lua_table(lua, UI_PRESENTATION_LUAU, "sdk/lib/ui/presentation.luau")?;
    let ui_state = eval_lua_table(lua, UI_STATE_LUAU, "sdk/lib/ui/state.luau")?;
    let audio = eval_lua_table(lua, AUDIO_LUAU, "sdk/lib/audio.luau")?;
    let combat = eval_lua_table(lua, COMBAT_LUAU, "sdk/lib/combat.luau")?;

    let runtime: LuaValue = lua
        .load(RUNTIME_LUAU)
        .set_name("sdk/lib/runtime.luau")
        .eval()?;
    globals.set("runtime", runtime.clone())?;

    let brain = eval_lua_table(lua, BRAIN_LUAU, "sdk/lib/brain.luau")?;
    copy_lua_fields(&globals, &brain, BRAIN_LUAU_FIELDS)?;

    let root = lua.create_table()?;
    copy_lua_fields(&root, &map_entities, MAP_ENTITIES_FIELDS)?;
    copy_lua_fields(&root, &gravity, GRAVITY_FIELDS)?;
    root.set("runtime", runtime)?;
    root.set("glow", glow)?;
    copy_lua_fields(&root, &game_state, &["getGameState"])?;
    copy_lua_fields(&root, &brain, BRAIN_LUAU_FIELDS)?;
    copy_lua_fields(&root, &keyframes, &["timeline", "sequence"])?;
    copy_lua_fields(&root, &data, DATA_SCRIPT_FIELDS)?;
    let root = copy_readonly_lua_table(lua, root, 0)?;
    // NumberRef lowering uses table identity. Keep the original frozen action
    // namespace after copying the ordinary module values, before publishing it.
    root.set_readonly(false);
    root.set("activation", activation)?;
    root.set_readonly(true);
    let ui = lua.create_table()?;
    copy_lua_fields(&ui, &ui_widgets, UI_WIDGETS_FIELDS)?;
    copy_lua_fields(&ui, &ui_layout, &["VStack", "HStack", "Grid"])?;
    copy_lua_fields(&ui, &ui_tree, &["Tree", "defineUiTree"])?;
    copy_lua_fields(
        &ui,
        &ui_presentation,
        &[
            "definePresentationTemplate",
            "fact",
            "damagedEnemies",
            "assistableTeammates",
            "defineOverlay",
        ],
    )?;
    copy_lua_fields(&ui, &data, &["present"])?;
    copy_lua_fields(
        &ui,
        &ui_state,
        &[
            "bindState",
            "stateEquals",
            "stateCompare",
            "createLocalState",
            "ui",
            "Switch",
            "forEach",
        ],
    )?;
    copy_lua_fields(
        &ui,
        &ui_reactions,
        &[
            "onStateCrossing",
            "playSound",
            "rumble",
            "flashScreen",
            "vignette",
            "screenShake",
            "showDialog",
            "openMenu",
            "closeDialog",
            "openTextEntry",
            "KEYBOARD_TREE",
            "CLOSE_DIALOG_ACTION",
            "EXIT_TO_DESKTOP_ACTION",
            "QUIT_TO_MENU_ACTION",
            "OPEN_ACCESSIBILITY_ACTION",
            "OPEN_CONTROLS_ACTION",
            "accessibilityAction",
            "displayModeAction",
            "loadLevel",
            "restartLevel",
            "returnToFrontend",
            "leaveSession",
            "endSession",
            "hostSession",
            "joinSession",
            "continueRun",
            "newRun",
            "deleteRun",
            "selectCharacter",
            "createCharacter",
            "deleteCharacter",
            "checkpoint",
            "saveRun",
            "appendText",
            "backspaceText",
            "clearText",
        ],
    )?;
    copy_lua_fields(&ui, &game_state, &["getGameState"])?;
    copy_lua_fields(&ui, &ui_theme, &["defineTheme", "getDesignTokens"])?;
    let ui = copy_readonly_lua_table(lua, ui, 0)?;
    let audio_module = lua.create_table()?;
    copy_lua_fields(&audio_module, &audio, &["setGhostAudio"])?;
    let audio_module = copy_readonly_lua_table(lua, audio_module, 0)?;
    let combat_module = lua.create_table()?;
    copy_lua_fields(
        &combat_module,
        &combat,
        &[
            "playerFaction",
            "defaultEnemyFaction",
            "defineFaction",
            "sentiment",
            "friendlyFire",
            "setSentiment",
            "adjustSentiment",
            "setFriendlyFire",
        ],
    )?;
    let combat_module = copy_readonly_lua_table(lua, combat_module, 0)?;
    let sky_module = copy_readonly_lua_table(lua, crate::sky_document::lua_module(lua)?, 0)?;
    // Match scripting-core's runtime resolver: relative paths are rooted at
    // the mod, checked lexically for traversal, and evaluated in this state.
    // The ordinary data-script runtime does not enable dependency tracking,
    // so it likewise does not canonicalize each required file.
    let mod_root = mod_root.to_path_buf();
    let require = lua.create_function(move |lua, name: String| match name.as_str() {
        "postretro" => Ok(LuaValue::Table(root.clone())),
        "postretro/ui" => Ok(LuaValue::Table(ui.clone())),
        "postretro/audio" => Ok(LuaValue::Table(audio_module.clone())),
        "postretro/combat" => Ok(LuaValue::Table(combat_module.clone())),
        "postretro/sky" => Ok(LuaValue::Table(sky_module.clone())),
        _ => evaluate_luau_required_module(lua, &mod_root, &name),
    })?;
    globals.set("require", require)?;
    Ok(())
}

fn evaluate_luau_required_module(
    lua: &Lua,
    mod_root: &Path,
    request: &str,
) -> mlua::Result<LuaValue> {
    let resolved =
        resolve_luau_require_path(mod_root, request).map_err(mlua::Error::RuntimeError)?;
    let source = std::fs::read_to_string(&resolved).map_err(|error| {
        mlua::Error::RuntimeError(format!(
            "require(`{request}`): failed to read `{}`: {error}",
            resolved.display()
        ))
    })?;
    let bytecode = LuaCompiler::new().compile(&source).map_err(|error| {
        mlua::Error::RuntimeError(format!("require(`{request}`): compile failed: {error}"))
    })?;
    lua.load(&bytecode)
        .set_name(resolved.to_string_lossy().as_ref())
        .set_mode(mlua::chunk::ChunkMode::Binary)
        .eval()
}

fn resolve_luau_require_path(
    mod_root: &Path,
    request: &str,
) -> std::result::Result<PathBuf, String> {
    let trimmed = request.trim();
    if trimmed.is_empty() {
        return Err("require: empty path".to_owned());
    }
    if trimmed.contains('\\') {
        return Err(format!(
            "require(`{request}`): backslashes are not permitted in require paths"
        ));
    }
    if trimmed.split('/').any(|segment| segment == "..") {
        return Err(format!(
            "require(`{request}`): `..` segments are not permitted (mod root escape)"
        ));
    }
    let stripped = trimmed.strip_prefix("./").unwrap_or(trimmed);
    let candidate = Path::new(stripped);
    if candidate.is_absolute() {
        return Err(format!(
            "require(`{request}`): absolute paths are not permitted"
        ));
    }
    if candidate
        .components()
        .any(|component| matches!(component, std::path::Component::ParentDir))
    {
        return Err(format!(
            "require(`{request}`): `..` segments are not permitted (mod root escape)"
        ));
    }
    let mut resolved = mod_root.join(candidate);
    if resolved.extension().is_none() {
        resolved.set_extension("luau");
    }
    Ok(resolved)
}

fn eval_lua_table(lua: &Lua, source: &str, name: &str) -> mlua::Result<LuaTable> {
    lua.load(source)
        .set_name(name)
        .eval::<LuaTable>()
        .map_err(|error| {
            mlua::Error::RuntimeError(format!(
                "failed to evaluate Luau SDK prelude `{name}`: {error}"
            ))
        })
}

fn copy_lua_fields(target: &LuaTable, source: &LuaTable, fields: &[&str]) -> mlua::Result<()> {
    for field in fields {
        target.set(*field, source.get::<LuaValue>(*field)?)?;
    }
    Ok(())
}

/// Copy an SDK virtual module into compiler-owned tables and recursively mark
/// every nested table read-only. This mirrors scripting-core's runtime module
/// registry without introducing the reverse dependency that the compiler/VM
/// boundary forbids.
fn copy_readonly_lua_value(lua: &Lua, value: LuaValue, depth: usize) -> mlua::Result<LuaValue> {
    match value {
        LuaValue::Table(table) => {
            copy_readonly_lua_table(lua, table, depth + 1).map(LuaValue::Table)
        }
        other => Ok(other),
    }
}

fn copy_readonly_lua_table(lua: &Lua, source: LuaTable, depth: usize) -> mlua::Result<LuaTable> {
    if depth > MAX_VIRTUAL_MODULE_COPY_DEPTH {
        return Err(mlua::Error::RuntimeError(format!(
            "virtual Luau module table nesting exceeds {MAX_VIRTUAL_MODULE_COPY_DEPTH} levels"
        )));
    }

    let table = lua.create_table()?;
    for pair in source.pairs::<LuaValue, LuaValue>() {
        let (key, value) = pair?;
        let key = copy_readonly_lua_value(lua, key, depth)?;
        let value = copy_readonly_lua_value(lua, value, depth)?;
        table.set(key, value)?;
    }
    table.set_readonly(true);
    Ok(table)
}

/// Every `getGameState()` leaf the build-time bridge serves, as `(slot, kind,
/// per_player)`: the wire slot (its dot-split segments are the SDK path), the
/// SDK-side ref kind, and whether the leaf carries a non-enumerable
/// `byPlayer`. Mirrors the whole engine-state catalog (`postretro-entities`'
/// `engine_state_catalog`), which scripting-core's `game_state_refs.rs` turns
/// into the runtime tree, so a data script reads the same refs at build time
/// as at runtime. This crate cannot see the catalog; the drift guard in
/// `postretro-sim` (`build_time_game_state_mirror.rs`) compares the two.
#[doc(hidden)]
pub const MIRRORED_GAME_STATE_LEAVES: &[(&str, &str, bool)] = &[
    ("accessibility.reduceMotion", "boolean", false),
    ("accessibility.reduceMotionFollowsSystem", "boolean", false),
    ("accessibility.screenShakeScale", "number", false),
    ("accessibility.holdTimingScale", "number", false),
    ("accessibility.viewFeelScale", "number", false),
    ("accessibility.flashLimiter", "boolean", false),
    ("accessibility.masterVolume", "number", false),
    ("accessibility.sfxVolume", "number", false),
    ("accessibility.musicVolume", "number", false),
    ("accessibility.uiVolume", "number", false),
    ("accessibility.monoAudio", "boolean", false),
    ("player.health", "number", true),
    ("player.maxHealth", "number", true),
    ("player.ammo", "number", true),
    ("player.ammoReserve", "number", true),
    ("player.ammoReserveMax", "number", true),
    ("player.weaponFeed", "enum", false),
    ("player.action.kind", "enum", false),
    ("player.action.item", "string", false),
    ("player.action.label", "string", false),
    ("player.action.trades", "boolean", false),
    ("player.action.price", "number", false),
    ("player.action.priceResource", "string", false),
    ("player.trade.available", "boolean", false),
    ("player.trade.label", "string", false),
    ("player.trade.price", "number", false),
    ("player.trade.priceResource", "string", false),
    ("player.assistAvailable", "boolean", false),
    ("player.weaponSlots.current", "number", true),
    ("player.weaponSlots.max", "number", true),
    ("player.heat", "number", true),
    ("player.overheatAt", "number", true),
    ("player.overheated", "boolean", true),
    ("player.reloadActive", "boolean", true),
    ("player.reloadProgress", "number", true),
    ("player.spread", "number", false),
    ("player.weaponCharging", "boolean", false),
    ("player.weaponChargeProgress", "number", false),
    ("player.weaponCooldownMs", "number", true),
    ("player.swimming", "boolean", true),
    ("player.lifeStateMs", "number", true),
    ("player.assistProgress", "number", true),
    ("player.assistReceivedProgress", "number", true),
    ("player.attackMode", "number", true),
    ("player.lifeState", "string", false),
    ("player.immersion", "number", true),
    ("player.weapon.current", "string", false),
    ("player.weapon.mode", "string", false),
    ("player.weapon.modeIndex", "number", false),
    ("player.weapon.modeLabel", "string", false),
    ("player.weapon.pending", "string", false),
    ("player.weapon.switching", "boolean", false),
    ("saves.character", "number", false),
    ("saves.run", "number", false),
    ("session.openSeats", "number", false),
    ("session.hostAddress", "string", false),
    ("session.hosting", "boolean", false),
    ("session.passwordProtected", "boolean", false),
    ("session.joinAddress", "string", false),
    ("session.hostPassword", "string", false),
    ("session.joinPassword", "string", false),
    ("session.connection", "enum", false),
    ("session.waitReason", "enum", false),
    ("session.endCause", "enum", false),
    ("session.playerCounts.connected", "number", false),
    ("session.playerCounts.loading", "number", false),
    ("session.playerCounts.inPlay", "number", false),
    ("session.playerCounts.down", "number", false),
    ("session.playerCounts.reconnecting", "number", false),
    ("screen.flash", "array", false),
    ("screen.vignette", "array", false),
    ("screen.shake", "array", false),
    ("input.mode", "enum", false),
    ("options.mouseSensitivity", "number", false),
    ("options.invertY", "boolean", false),
    ("options.viewFeelScale", "number", false),
    ("options.crouchMode", "enum", false),
    ("options.sprintMode", "enum", false),
    ("options.gamepadLookSensitivity", "number", false),
    ("options.gamepadLookDeadZone", "number", false),
    ("options.gamepadInvertY", "boolean", false),
    ("options.swapConfirmCancel", "boolean", false),
    ("options.shadowQuality", "enum", false),
    ("options.fogQuality", "enum", false),
    ("options.surfaceDepthQuality", "enum", false),
    ("options.reflectionQuality", "enum", false),
    ("options.particleQuality", "enum", false),
    ("options.windowMode", "enum", false),
    ("window.displayModeCanApply", "boolean", false),
    ("window.displayModeWidth", "number", false),
    ("window.displayModeHeight", "number", false),
    ("window.displayModeRefreshHz", "number", false),
    ("window.displayModeBitDepth", "number", false),
    ("window.displayModeMonitor", "string", false),
    ("window.displayModeRevertSeconds", "number", false),
    ("options.renderResolution", "enum", false),
    ("options.reduceMotion", "boolean", false),
    ("options.screenShakeScale", "number", false),
    ("options.holdTimingScale", "number", false),
    ("options.masterVolume", "number", false),
    ("options.sfxVolume", "number", false),
    ("options.musicVolume", "number", false),
    ("options.uiVolume", "number", false),
    ("options.monoAudio", "boolean", false),
    ("loading.progress", "number", false),
    ("loading.levelName", "string", false),
    ("ui.textEntry", "string", false),
];

fn per_player_slots() -> impl Iterator<Item = &'static str> {
    MIRRORED_GAME_STATE_LEAVES
        .iter()
        .filter(|(_, _, per_player)| *per_player)
        .map(|(slot, _, _)| *slot)
}

/// Mirrors scripting-core's `QUICKJS_INSTALL_BY_PLAYER`: `byPlayer` lowers
/// every owner handle to its token by wire spelling, from the shared
/// `BY_PLAYER_OWNER_TOKENS`. Public only for the drift guard.
#[doc(hidden)]
pub static JS_INSTALL_BY_PLAYER: LazyLock<String> = LazyLock::new(|| {
    JS_INSTALL_BY_PLAYER_TEMPLATE.replace("__OWNERS__", &by_player_owner_tokens_js_array())
});

const JS_INSTALL_BY_PLAYER_TEMPLATE: &str = r#"(leaf) => {
  const slot = leaf.slot;
  const kind = leaf.kind;
  const owners = __OWNERS__;
  Object.defineProperty(leaf, "byPlayer", {
    value: function byPlayer(owner) {
      const wire = owner !== null && typeof owner === "object" ? owner.__wire : undefined;
      return Object.freeze({
        slot,
        kind,
        owner: typeof wire === "string" && owners.includes(wire) ? wire : "@invalid",
      });
    },
    enumerable: false,
  });
  if (slot === "player.health") {
    Object.defineProperty(leaf, "amount", {
      value: function amount(value) {
        return { kind: "health", amount: value };
      },
      enumerable: false,
    });
  }
}"#;

/// Mirrors scripting-core's `LUAU_INSTALL_BY_PLAYER`. Public only for the
/// drift guard.
#[doc(hidden)]
pub static LUAU_INSTALL_BY_PLAYER: LazyLock<String> = LazyLock::new(|| {
    LUAU_INSTALL_BY_PLAYER_TEMPLATE.replace("__OWNERS__", &by_player_owner_tokens_luau_set())
});

const LUAU_INSTALL_BY_PLAYER_TEMPLATE: &str = r#"return function(leaf)
  local slot = leaf.slot
  local kind = leaf.kind
  local owners = __OWNERS__
  local function byPlayer(_self, owner)
    local wire = nil
    if type(owner) == "table" then
      local ok, value = pcall(function()
        return owner.__wire
      end)
      wire = if ok then value else nil
    end
    if type(wire) ~= "string" or not owners[wire] then
      wire = "@invalid"
    end
    return table.freeze({ slot = slot, kind = kind, owner = wire })
  end
  local methods = { byPlayer = byPlayer }
  if slot == "player.health" then
    methods.amount = function(_self, value)
      return { kind = "health", amount = value }
    end
  end
  setmetatable(leaf, table.freeze({ __index = table.freeze(methods) }))
end"#;

/// `(field, kind)` for each field a family member or list row carries.
type MirroredFields = &'static [(&'static str, &'static str)];

/// The engine catalog's families, mirrored: SDK path of the accessor node,
/// accessor name, each member's `(field, kind)`, and those of the fields each
/// player has their own value of. The drift guard in
/// `postretro-sim` compares them with the catalog.
#[doc(hidden)]
pub const MIRRORED_GAME_STATE_FAMILIES: &[(&str, &str, MirroredFields, MirroredFields)] = &[(
    "occupancy",
    "tag",
    &[("occupiedCount", "number"), ("occupants", "number")],
    &[("inside", "boolean")],
)];

/// The engine catalog's lists, mirrored: SDK path, row capacity, and each
/// row's `(field, kind)`.
#[doc(hidden)]
pub const MIRRORED_GAME_STATE_LISTS: &[(&str, usize, MirroredFields)] = &[
    (
        "session.players",
        postretro_foundation::seat::SESSION_PLAYER_CAPACITY,
        &[
            ("present", "boolean"),
            ("name", "string"),
            ("status", "enum"),
            ("isLocal", "boolean"),
        ],
    ),
    (
        "saves.characters",
        // The engine's save slot cap; the drift guard holds it to the catalog.
        16,
        &[
            ("present", "boolean"),
            ("occupied", "boolean"),
            ("readable", "boolean"),
            ("name", "string"),
        ],
    ),
    (
        "saves.runs",
        16,
        &[
            ("present", "boolean"),
            ("occupied", "boolean"),
            ("readable", "boolean"),
            ("levelName", "string"),
            ("characterName", "string"),
            ("savedAt", "string"),
        ],
    ),
];

/// Mirrors scripting-core's `QUICKJS_INSTALL_FAMILY`.
#[doc(hidden)]
pub const JS_INSTALL_FAMILY: &str = r#"(node, accessor, prefix, fields, playerFields, installByPlayer) => {
  Object.defineProperty(node, accessor, {
    value: function (key) {
      if (typeof key !== "string") {
        throw new TypeError(prefix + "." + accessor + "(key) takes a string key");
      }
      const member = {};
      for (const [name, kind] of fields) {
        member[name] = Object.freeze({ slot: prefix + "." + key + "." + name, kind });
      }
      for (const [name, kind] of playerFields) {
        const leaf = { slot: prefix + "." + key + "." + name, kind };
        installByPlayer(leaf);
        member[name] = Object.freeze(leaf);
      }
      return Object.freeze(member);
    },
    enumerable: false,
  });
}"#;

/// Mirrors scripting-core's `QUICKJS_BUILD_LIST`.
#[doc(hidden)]
pub const JS_BUILD_LIST: &str = r#"(prefix, capacity, fields) => {
  const rows = [];
  for (let row = 0; row < capacity; row++) {
    const refs = {};
    for (const [name, kind] of fields) {
      refs[name] = Object.freeze({ slot: prefix + "." + row + "." + name, kind });
    }
    rows.push(Object.freeze(refs));
  }
  Object.defineProperty(rows, "__list", { value: prefix, enumerable: false });
  return Object.freeze(rows);
}"#;

/// Mirrors scripting-core's `LUAU_INSTALL_FAMILY`.
#[doc(hidden)]
pub const LUAU_INSTALL_FAMILY: &str = r#"return function(node, accessor, prefix, fields, playerFields, installByPlayer)
  local function access(_self, key)
    if type(key) ~= "string" then
      error(prefix .. ":" .. accessor .. "(key) takes a string key", 2)
    end
    local member = {}
    for _, field in fields do
      member[field[1]] = table.freeze({ slot = prefix .. "." .. key .. "." .. field[1], kind = field[2] })
    end
    for _, field in playerFields do
      local leaf = { slot = prefix .. "." .. key .. "." .. field[1], kind = field[2] }
      installByPlayer(leaf)
      member[field[1]] = table.freeze(leaf)
    end
    return table.freeze(member)
  end
  setmetatable(node, table.freeze({ __index = table.freeze({ [accessor] = access }) }))
end"#;

/// Mirrors scripting-core's `LUAU_BUILD_LIST`.
#[doc(hidden)]
pub const LUAU_BUILD_LIST: &str = r#"return function(prefix, capacity, fields)
  local rows = {}
  for row = 0, capacity - 1 do
    local refs = {}
    for _, field in fields do
      refs[field[1]] = table.freeze({ slot = prefix .. "." .. row .. "." .. field[1], kind = field[2] })
    end
    rows[row + 1] = table.freeze(refs)
  end
  setmetatable(rows, table.freeze({ __index = table.freeze({ __list = prefix }) }))
  return table.freeze(rows)
end"#;

/// `[[field, kind], ...]`, the installers' field list.
fn mirrored_fields_json(fields: &[(&str, &str)]) -> JsonValue {
    JsonValue::Array(
        fields
            .iter()
            .map(|(name, kind)| json!([name, kind]))
            .collect(),
    )
}

/// Split a dotted SDK path into its parent segments and final name.
fn split_sdk_path(path: &str) -> (Vec<&str>, &str) {
    let mut segments: Vec<&str> = path.split('.').collect();
    let name = segments.pop().expect("mirrored SDK paths are non-empty");
    (segments, name)
}

fn game_state_refs_json() -> JsonValue {
    let mut root = JsonMap::new();
    for (slot, kind, _) in MIRRORED_GAME_STATE_LEAVES {
        let (parents, name) = slot
            .rsplit_once('.')
            .expect("mirrored game-state slots are dotted");
        let mut node = &mut root;
        for segment in parents.split('.') {
            node = node
                .entry(segment)
                .or_insert_with(|| JsonValue::Object(JsonMap::new()))
                .as_object_mut()
                .expect("mirrored game-state path is both a leaf and an object");
        }
        node.insert(name.to_string(), json!({ "slot": slot, "kind": kind }));
    }
    JsonValue::Object(root)
}

fn collect_membership(
    returned: &JsonValue,
    light_table: &LightTable,
) -> Result<Vec<LightMembershipRecord>> {
    let manifest = returned
        .as_object()
        .ok_or_else(|| anyhow!("setupLevel must return an object"))?;
    let reactions = match manifest.get("reactions") {
        Some(JsonValue::Array(reactions)) => reactions.as_slice(),
        // Luau has one empty-table literal for both arrays and objects. At
        // this typed manifest boundary an empty `reactions = {}` is the empty
        // dense array, matching the runtime descriptor parser.
        Some(JsonValue::Object(reactions)) if reactions.is_empty() => &[],
        Some(_) => bail!("setupLevel.reactions must be an array"),
        None => &[],
    };

    let lights_by_id: BTreeMap<u32, &LightTableLight> = light_table
        .lights
        .iter()
        .map(|light| (light.index, light))
        .collect();
    let mut records: BTreeMap<u32, LightMembershipRecord> = BTreeMap::new();

    for reaction in reactions {
        // Runtime manifest drains warn and skip malformed reaction siblings.
        // Membership extraction must inspect exactly that degraded subset or
        // it can reserve bake data for a reaction runtime discards.
        let Some(reaction) = reaction.as_object() else {
            continue;
        };
        if reaction.get("name").and_then(JsonValue::as_str).is_none() {
            continue;
        }
        // Runtime discriminator priority is progress, sequence, primitive.
        if reaction.contains_key("progress") {
            continue;
        }
        let level_load = reaction.get("name").and_then(JsonValue::as_str) == Some("levelLoad");
        let Some(sequence) = reaction.get("sequence") else {
            continue;
        };
        let sequence = match sequence {
            JsonValue::Array(sequence) => sequence.as_slice(),
            JsonValue::Object(sequence) if sequence.is_empty() => &[],
            _ => continue,
        };
        if !sequence.iter().all(runtime_sequence_step_shape_is_valid) {
            continue;
        }
        for step in sequence {
            let step = step
                .as_object()
                .expect("sequence shape was validated before membership collection");
            if step.get("primitive").and_then(JsonValue::as_str) != Some("setLightAnimation") {
                continue;
            }
            let Some(id) = step
                .get("id")
                .and_then(JsonValue::as_u64)
                .and_then(|id| u32::try_from(id).ok())
            else {
                // Runtime accepts dispatch sentinels as sequence targets, but
                // they do not identify a map light and reserve no bake slot.
                continue;
            };
            let light = lights_by_id.get(&id).ok_or_else(|| {
                if id >= MAP_MEMBER_ID_BASE {
                    anyhow!(
                        "setLightAnimation targets id {id}, which names a map member (mover, trigger volume, teleporter or spawner), not a light; animate a member from getMapEntities(\"light\")"
                    )
                } else {
                    anyhow!(
                        "setLightAnimation targets unknown light handle id {id}; the supplied light table has no matching map-light index"
                    )
                }
            })?;
            if runtime_refuses_step_for_light(step, light) {
                // The runtime refuses this step for this light with
                // InvalidArgument, so it never animates the light and never
                // sets its start state; reserving or starting from it here
                // would make the bake disagree with the run (research.md O15).
                continue;
            }
            let record = records
                .entry(light.index)
                .or_insert_with(|| LightMembershipRecord {
                    index: light.index,
                    is_dynamic: light.is_dynamic,
                    start_active: None,
                    start_active_conflict: false,
                });

            if level_load {
                // Runtime `None` means the descriptor defaults to active. The
                // sidecar reserves null exclusively for "no levelLoad write".
                let next = step
                    .get("args")
                    .and_then(JsonValue::as_object)
                    .and_then(|args| args.get("startActive"))
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(true);
                if let Some(previous) = record.start_active
                    && previous != next
                {
                    record.start_active_conflict = true;
                }
                record.start_active = Some(next);
            }
        }
    }
    Ok(records.into_values().collect())
}

/// Whether the runtime `setLightAnimation` validator refuses `step` for
/// `light` by its kind alone: a direction channel (`sweep`) on an area light.
/// Mirrors `postretro-lighting` `script_primitives::validate_and_normalize`,
/// which reads a non-null `direction` as a present channel.
fn runtime_refuses_step_for_light(
    step: &JsonMap<String, JsonValue>,
    light: &LightTableLight,
) -> bool {
    light.component.light_type == "Area"
        && step
            .get("args")
            .and_then(JsonValue::as_object)
            .and_then(|args| args.get("direction"))
            .is_some_and(|direction| !direction.is_null())
}

fn runtime_sequence_step_shape_is_valid(step: &JsonValue) -> bool {
    let Some(step) = step.as_object() else {
        return false;
    };
    let absent = |field: &str| matches!(step.get(field), None | Some(JsonValue::Null));
    let Some(primitive) = step.get("primitive").and_then(JsonValue::as_str) else {
        return false;
    };
    if primitive.is_empty() {
        return false;
    }
    // A grant or `addSlot` payload the runtime rejects drops the reaction, so
    // it must reserve nothing. Same check as the runtime converters; the
    // diagnostic is discarded here.
    let absent_args = JsonValue::Null;
    let args = step.get("args").unwrap_or(&absent_args);
    if validate_consequential_args("", "", primitive, args).is_err() {
        return false;
    }
    // `wait` and `fire` pair only with their own sentinels, in both directions
    // (runtime `validate_control_step_pair`): a token-, group- or
    // entity-targeted control primitive, or a sentinel carrying another
    // primitive, makes runtime drop the reaction.
    let control = matches!(primitive, "wait" | "fire");

    // A subject-token entry `{ primitive, target, args }` (`on.activators`,
    // `on.trigger` verbs) addresses the fire's subjects: a legal step that
    // reserves no light slot, so it must not make the caller skip the sequence.
    // Mirror the runtime parser's rejections — an unknown sentinel, a
    // `target` beside `id`, `kind` or `tag`, a verb the token lacks, a control
    // primitive.
    match step.get("target") {
        None | Some(JsonValue::Null) => {}
        Some(JsonValue::String(target)) => {
            return absent("id")
                && absent("kind")
                && absent("tag")
                && !control
                && subject_token_carries(target, primitive);
        }
        Some(_) => return false,
    }

    // A group entry `{ primitive, kind, tag?, args }` addresses NPCs or
    // players resolved at runtime: it is a legal step that reserves no light
    // slot, so it must not make the caller skip the sequence. Mirror the
    // runtime parser's rejections — an unknown kind, an `id` beside `kind`, a
    // non-string tag, a control primitive, `spawnFromSpawner`, `fireItemSpawn`,
    // the trap verbs, a ghost-link step and an attack-pool verb (spawners, item
    // points, traps, links and pools are map members, never a group).
    match step.get("kind") {
        None | Some(JsonValue::Null) => {}
        Some(JsonValue::String(kind)) => {
            return matches!(kind.as_str(), "npc" | "player")
                && matches!(step.get("id"), None | Some(JsonValue::Null))
                && matches!(
                    step.get("tag"),
                    None | Some(JsonValue::Null) | Some(JsonValue::String(_))
                )
                && !control
                && !matches!(primitive, "spawnFromSpawner" | "fireItemSpawn")
                && !matches!(primitive, "fireTrap" | "startTrap" | "stopTrap")
                && !postretro_foundation::is_ghost_link_primitive(primitive)
                && !postretro_foundation::is_attack_pool_primitive(primitive);
        }
        Some(_) => return false,
    }

    match step.get("id") {
        // `@wait`/`@fire` are control sentinels: accepted with their own
        // primitive so a body that mixes a wait with `setLightAnimation` steps
        // still reserves its light-bake slots (the caller skips the whole
        // sequence on any invalid step). Their args carry no light membership.
        Some(JsonValue::String(target)) => match target.as_str() {
            "@wait" => primitive == "wait",
            "@fire" => primitive == "fire",
            token => !control && subject_token_carries(token, primitive),
        },
        Some(value) if !value.is_null() => {
            !control
                && value
                    .as_u64()
                    .and_then(|id| u32::try_from(id).ok())
                    .is_some()
        }
        // A system step `{ primitive, args }` (`playSound`, `setState`) is a
        // legal step that reserves no light slot. Mirror the runtime parser:
        // only a system reaction, with no `tag` or `onComplete`.
        _ => {
            absent("tag")
                && absent("onComplete")
                && postretro_foundation::SYSTEM_REACTION_PRIMITIVES.contains(&primitive)
        }
    }
}

/// Whether `target` is a subject token that carries `primitive`: the fired
/// volume (`@trigger`), teleporter (`@teleporter`) and seam (`@seam`) each
/// carry only their own arm and disarm, the item point (`@itemSpawn`) only its
/// fire, and the activators and the event player (`@player`) none of those.
/// Mirrors the runtime parser's `validate_subject_token_primitive`.
fn subject_token_carries(target: &str, primitive: &str) -> bool {
    if matches!(primitive, "fireTrap" | "startTrap" | "stopTrap") {
        return false;
    }
    let arms_a_trigger = matches!(primitive, "armTrigger" | "disarmTrigger");
    let arms_a_teleporter = matches!(primitive, "armTeleporter" | "disarmTeleporter");
    let arms_a_seam = matches!(primitive, "armSeam" | "disarmSeam");
    let fires_an_item_point = primitive == "fireItemSpawn";
    // A ghost-link or attack-pool step addresses one member; no token
    // carries it.
    if postretro_foundation::is_ghost_link_primitive(primitive)
        || postretro_foundation::is_attack_pool_primitive(primitive)
    {
        return false;
    }
    match target {
        "@activators" | "@player" => {
            !arms_a_trigger && !arms_a_teleporter && !arms_a_seam && !fires_an_item_point
        }
        "@trigger" => arms_a_trigger,
        "@teleporter" => arms_a_teleporter,
        "@seam" => arms_a_seam,
        "@itemSpawn" => fires_an_item_point,
        _ => false,
    }
}

fn json_to_js<'js>(ctx: &JsCtx<'js>, value: &JsonValue) -> rquickjs::Result<JsValue<'js>> {
    match value {
        JsonValue::Null => Ok(JsValue::new_null(ctx.clone())),
        JsonValue::Bool(value) => value.into_js(ctx),
        JsonValue::Number(value) => value.as_f64().unwrap_or(0.0).into_js(ctx),
        JsonValue::String(value) => value.as_str().into_js(ctx),
        JsonValue::Array(values) => {
            let array = rquickjs::Array::new(ctx.clone())?;
            for (index, value) in values.iter().enumerate() {
                array.set(index, json_to_js(ctx, value)?)?;
            }
            Ok(array.into_value())
        }
        JsonValue::Object(values) => {
            let object = JsObject::new(ctx.clone())?;
            for (key, value) in values {
                object.set(key.as_str(), json_to_js(ctx, value)?)?;
            }
            Ok(object.into_value())
        }
    }
}

fn js_to_json(value: JsValue<'_>) -> rquickjs::Result<JsonValue> {
    js_to_json_inner(value, 0)
}

fn js_to_json_inner(value: JsValue<'_>, depth: usize) -> rquickjs::Result<JsonValue> {
    if depth >= 64 {
        return Err(rquickjs::Error::new_from_js_message(
            "value",
            "JSON-compatible manifest",
            "maximum nesting depth exceeded",
        ));
    }
    if value.is_null() || value.is_undefined() {
        return Ok(JsonValue::Null);
    }
    if let Some(value) = value.as_bool() {
        return Ok(JsonValue::Bool(value));
    }
    if let Some(value) = value.as_int() {
        return Ok(JsonValue::from(value));
    }
    if let Some(value) = value.as_float() {
        if value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
            return Ok(if value >= 0.0 {
                JsonValue::from(value as u64)
            } else {
                JsonValue::from(value as i64)
            });
        }
        return Ok(serde_json::Number::from_f64(value)
            .map(JsonValue::Number)
            .unwrap_or(JsonValue::Null));
    }
    if let Some(value) = value.as_string() {
        return Ok(JsonValue::String(value.to_string()?));
    }
    if let Some(array) = value.as_array() {
        let mut values = Vec::with_capacity(array.len());
        for index in 0..array.len() {
            values.push(js_to_json_inner(array.get(index)?, depth + 1)?);
        }
        return Ok(JsonValue::Array(values));
    }
    if let Some(object) = value.as_object() {
        let mut values = JsonMap::new();
        for entry in object.props::<String, JsValue>() {
            let (key, value) = entry?;
            if !value.is_undefined() {
                values.insert(key, js_to_json_inner(value, depth + 1)?);
            }
        }
        if is_respawn_step(&values) {
            let args: JsValue = object.get("args")?;
            let health = match args.as_object() {
                Some(args) => args.get::<_, JsValue>("health")?.as_number(),
                None => None,
            };
            lower_non_finite_respawn_health(&mut values, health);
        }
        return Ok(JsonValue::Object(values));
    }
    Ok(JsonValue::Null)
}

fn is_respawn_step(values: &JsonMap<String, JsonValue>) -> bool {
    values.get("primitive").and_then(JsonValue::as_str) == Some("respawn")
}

/// Mirror the runtime reaction-args converter: a respawn step's non-finite
/// `health` becomes `INVALID_RESPAWN_HEALTH`, not the `null` generic
/// conversion produces. Validation rejects `null`, so without this the pass
/// would skip a sequence the runtime accepts and its lights would lose
/// membership. Only the raw VM value tells NaN from an authored `null`.
fn lower_non_finite_respawn_health(values: &mut JsonMap<String, JsonValue>, health: Option<f64>) {
    if !health.is_some_and(|health| !health.is_finite()) {
        return;
    }
    if let Some(JsonValue::Object(args)) = values.get_mut("args") {
        args.insert(
            "health".to_string(),
            JsonValue::from(INVALID_RESPAWN_HEALTH),
        );
    }
}

fn json_to_lua(lua: &Lua, value: &JsonValue) -> mlua::Result<LuaValue> {
    match value {
        JsonValue::Null => Ok(LuaValue::Nil),
        JsonValue::Bool(value) => Ok(LuaValue::Boolean(*value)),
        JsonValue::Number(value) => {
            if let Some(value) = value.as_i64() {
                Ok(LuaValue::Integer(value))
            } else {
                Ok(LuaValue::Number(value.as_f64().unwrap_or(0.0)))
            }
        }
        JsonValue::String(value) => Ok(LuaValue::String(lua.create_string(value)?)),
        JsonValue::Array(values) => {
            let table = lua.create_table()?;
            for (index, value) in values.iter().enumerate() {
                table.set(index + 1, json_to_lua(lua, value)?)?;
            }
            Ok(LuaValue::Table(table))
        }
        JsonValue::Object(values) => {
            let table = lua.create_table()?;
            for (key, value) in values {
                table.set(key.as_str(), json_to_lua(lua, value)?)?;
            }
            Ok(LuaValue::Table(table))
        }
    }
}

fn lua_to_json(value: LuaValue) -> mlua::Result<JsonValue> {
    lua_to_json_inner(value, 0)
}

fn lua_to_json_inner(value: LuaValue, depth: usize) -> mlua::Result<JsonValue> {
    if depth >= 64 {
        return Err(mlua::Error::RuntimeError(
            "maximum manifest nesting depth exceeded".to_string(),
        ));
    }
    match value {
        LuaValue::Nil => Ok(JsonValue::Null),
        LuaValue::Boolean(value) => Ok(JsonValue::Bool(value)),
        LuaValue::Integer(value) => Ok(JsonValue::from(value)),
        LuaValue::Number(value) => {
            if value.is_finite() && value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_991.0 {
                Ok(if value >= 0.0 {
                    JsonValue::from(value as u64)
                } else {
                    JsonValue::from(value as i64)
                })
            } else {
                Ok(serde_json::Number::from_f64(value)
                    .map(JsonValue::Number)
                    .unwrap_or(JsonValue::Null))
            }
        }
        LuaValue::String(value) => Ok(JsonValue::String(value.to_str()?.to_string())),
        LuaValue::Table(table) => {
            let array_len = table.raw_len();
            let is_array = array_len > 0
                && table.clone().pairs::<LuaValue, LuaValue>().all(|entry| {
                    matches!(entry, Ok((LuaValue::Integer(index), _)) if index >= 1 && index as usize <= array_len)
                });
            if is_array {
                let mut values = Vec::with_capacity(array_len);
                for index in 1..=array_len {
                    values.push(lua_to_json_inner(table.get(index)?, depth + 1)?);
                }
                Ok(JsonValue::Array(values))
            } else {
                let mut values = JsonMap::new();
                for entry in table.pairs::<String, LuaValue>() {
                    let (key, value) = entry?;
                    // A method field (an impact event's `override`) is not
                    // manifest data; the runtime manifest reader ignores it.
                    if matches!(value, LuaValue::Function(_)) {
                        continue;
                    }
                    values.insert(key, lua_to_json_inner(value, depth + 1)?);
                }
                if is_respawn_step(&values) {
                    let health = match table.raw_get::<LuaValue>("args")? {
                        LuaValue::Table(args) => match args.raw_get::<LuaValue>("health")? {
                            LuaValue::Number(health) => Some(health),
                            _ => None,
                        },
                        _ => None,
                    };
                    lower_non_finite_respawn_health(&mut values, health);
                }
                Ok(JsonValue::Object(values))
            }
        }
        other => Err(mlua::Error::FromLuaConversionError {
            from: other.type_name(),
            to: "JSON-compatible manifest".to_string(),
            message: Some("unsupported Luau value".to_string()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use postretro_level_format::light_membership::{LightComponentSnapshot, MapMember};

    use super::*;

    /// The checkout's own `sdk/lib`. Test-only: `cargo test` builds where the
    /// sources are, which is the one place a compile-time path is right.
    fn sdk_root() -> &'static Path {
        Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../sdk/lib"))
    }

    /// The crate's entry point with the checkout's SDK root, so each test
    /// names only what it varies.
    fn emit_light_membership_manifest(
        compiled_source: &str,
        script_path: &Path,
        mod_root: &Path,
        light_table: &LightTable,
    ) -> Result<LightMembershipManifest> {
        super::emit_light_membership_manifest(
            compiled_source,
            script_path,
            mod_root,
            Some(sdk_root()),
            light_table,
        )
    }

    fn light(index: u32, tag: &str, dynamic: bool) -> LightTableLight {
        LightTableLight {
            index,
            tags: vec![tag.to_string()],
            position: [index as f32, 2.0, 3.0],
            is_dynamic: dynamic,
            component: LightComponentSnapshot {
                origin: [index as f32, 2.0, 3.0],
                light_type: "Point".to_string(),
                intensity: 1.0,
                color: [1.0, 0.5, 0.25],
                falloff_model: "InverseSquared".to_string(),
                falloff_range: 12.0,
                cone_angle_inner: None,
                cone_angle_outer: None,
                cone_direction: None,
                is_dynamic: dynamic,
                animated_slot: None,
                animation: None,
            },
            map_group: None,
        }
    }

    fn table() -> LightTable {
        LightTable::new(vec![light(2, "wave", false), light(9, "dynamic", true)])
    }

    #[test]
    fn presentation_audience_builders_match_across_sdk_runtimes_and_preserve_positionals() {
        let js = r#"
            function setupLevel() {
              return { reactions: [defineReaction("capture", on => ({ primitive: "capture", args: {
                bodies: [on.activators, on.trigger, on.player, "everyone", 42, players(), npcs()].flatMap(audience => [
                  playSound("alarm", { bus: "ui", audience }),
                  rumble(0.75, 200, 0.25, { audience }),
                  flashScreen([1, 0, 0, 0.5], 300, { audience }),
                  vignette(0.5, 400, [0.25, 0.5, 0.75], { audience }),
                  screenShake(3, 500, 7, { audience }),
                  rumble(0.75, 200, undefined, { audience }),
                  vignette(0.5, 400, undefined, { audience }),
                  screenShake(3, 500, undefined, { audience }),
                  openMenu("shop", { audience }),
                  showDialog("offer", "offer.taken", { audience }),
                  showDialog("offer", undefined, { audience }),
                ])
              }}))] };
            }
        "#;
        let luau = r#"
            local ui = require("postretro/ui")
            local Postretro = require("postretro")
            function setupLevel()
              return { reactions = { defineReaction("capture", function(on)
                local bodies = {}
                local players = Postretro.players()
                local npcs = Postretro.npcs()
                -- Internal audience lowering must not relax ordinary opaque indexing.
                for _, group in ipairs({ players, npcs }) do
                  local ok, message = pcall(function() return group.__wire end)
                  assert(not ok and string.find(message, "has no verb or field", 1, true))
                end
                for _, audience in ipairs({ on.activators, on.trigger, on.player, "everyone", 42, players, npcs }) do
                  local batch = {
                    ui.playSound("alarm", { bus = "ui", audience = audience }),
                    ui.rumble(0.75, 200, 0.25, { audience = audience }),
                    ui.flashScreen({1, 0, 0, 0.5}, 300, { audience = audience }),
                    ui.vignette(0.5, 400, {0.25, 0.5, 0.75}, { audience = audience }),
                    ui.screenShake(3, 500, 7, { audience = audience }),
                    ui.rumble(0.75, 200, nil, { audience = audience }),
                    ui.vignette(0.5, 400, nil, { audience = audience }),
                    ui.screenShake(3, 500, nil, { audience = audience }),
                    ui.openMenu("shop", { audience = audience }),
                    ui.showDialog("offer", "offer.taken", { audience = audience }),
                    ui.showDialog("offer", nil, { audience = audience }),
                  }
                  for _, body in ipairs(batch) do table.insert(bodies, body) end
                end
                return { primitive = "capture", args = { bodies = bodies } }
              end) } }
            end
        "#;
        let world = || Rc::new(BuildWorld::new(&table()).unwrap());
        let stubs = || Rc::new(RefCell::new(BTreeSet::new()));
        let ts =
            evaluate_quickjs(js, Path::new("audience.ts"), sdk_root(), world(), stubs()).unwrap();
        let lua = evaluate_luau(
            luau,
            Path::new("audience.luau"),
            Path::new("."),
            world(),
            stubs(),
        )
        .unwrap();
        assert_eq!(ts, lua);
        let bodies = ts["reactions"][0]["args"]["bodies"].as_array().unwrap();
        assert_eq!(bodies.len(), 77);
        for (batch, audience) in bodies.as_chunks::<11>().0.iter().zip([
            "@activators",
            "@trigger",
            "@player",
            "everyone",
            "@invalid",
            "@invalid",
            "@invalid",
        ]) {
            for body in batch {
                assert_eq!(body["args"]["audience"], audience);
            }
            assert_eq!(batch[0]["args"]["bus"], "ui");
            assert_eq!(batch[1]["args"]["weak"], 0.25);
            assert_eq!(
                batch[3]["args"]["color"],
                serde_json::json!([0.25, 0.5, 0.75])
            );
            assert_eq!(batch[4]["args"]["frequency"], 7);
            assert!(batch[5]["args"].get("weak").is_none());
            assert!(batch[6]["args"].get("color").is_none());
            assert!(batch[7]["args"].get("frequency").is_none());
            assert_eq!(batch[8]["primitive"], "openMenu");
            assert_eq!(batch[9]["args"]["onCommit"], "offer.taken");
            assert!(batch[10]["args"].get("onCommit").is_none());
        }
    }

    // Regression: accepted negative shield expressions must reach presentation normalization in both runtimes.
    #[test]
    fn negative_shield_overlay_factories_match_across_sdk_runtimes() {
        let js = r#"
            function setupLevel() {
              const template = definePresentationTemplate("enemyStatus", {
                root: { kind: "text", content: "enemy", fontSize: 12, color: [1,1,1,1] },
                lifetimeMs: 500, motion: { rise: 0, easing: "linear" },
                fade: { startMs: 0 }, spawnScatter: { radius: 0 },
                worldAnchor: { socket: "head", offsetY: 0 },
              });
              return { presentationOverlays: defineOverlay({
                over: damagedEnemies({ lingerMs: 500, hideAtFull: true, shield: {
                  value: () => runtime.constant(-1), max: () => runtime.constant(100),
                }}), template, maxVisible: 2,
              }) };
            }
        "#;
        let luau = r#"
            local P = require("postretro")
            local Ui = require("postretro/ui")
            function setupLevel()
              local template = Ui.definePresentationTemplate("enemyStatus", {
                root = { kind = "text", content = "enemy", fontSize = 12, color = {1,1,1,1} },
                lifetimeMs = 500, motion = { rise = 0, easing = "linear" },
                fade = { startMs = 0 }, spawnScatter = { radius = 0 },
                worldAnchor = { socket = "head", offsetY = 0 },
              })
              return { presentationOverlays = Ui.defineOverlay({
                over = Ui.damagedEnemies({ lingerMs = 500, hideAtFull = true, shield = {
                  value = function() return P.runtime.constant(-1) end,
                  max = function() return P.runtime.constant(100) end,
                }}), template = template, maxVisible = 2,
              }) }
            end
        "#;
        let world = || Rc::new(BuildWorld::new(&table()).unwrap());
        let stubs = || Rc::new(RefCell::new(BTreeSet::new()));
        let ts = evaluate_quickjs(
            js,
            Path::new("negative-shield.ts"),
            sdk_root(),
            world(),
            stubs(),
        )
        .unwrap();
        let lua = evaluate_luau(
            luau,
            Path::new("negative-shield.luau"),
            Path::new("."),
            world(),
            stubs(),
        )
        .unwrap();
        assert_eq!(ts, lua);
        assert_eq!(
            ts["presentationOverlays"]["over"]["shield"],
            json!({
                "value": { "op": "const", "value": -1 },
                "max": { "op": "const", "value": 100 },
            })
        );
    }

    #[test]
    fn quickjs_collects_static_and_dynamic_membership_from_light_handles() {
        let source = r#"
            function setupLevel() {
              const staticLights = getMapEntities("light", { tag: "wave" });
              const dynamicLights = getMapEntities("light", { tag: "dynamic" });
              return { reactions: [
                defineReaction("levelLoad", { sequence: [
                  ...staticLights[0].pulse({ min: 0.2, max: 1.0, periodMs: 1000 }),
                  ...dynamicLights[0].fade({ from: 0.0, to: 1.0, periodMs: 1000 }),
                ] }),
              ] };
            }
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("script evaluates");
        assert_eq!(manifest.lights.len(), 2);
        assert_eq!(manifest.lights[0].index, 2);
        assert_eq!(manifest.lights[0].start_active, Some(true));
        assert!(!manifest.lights[0].is_dynamic);
        assert_eq!(manifest.lights[1].index, 9);
        assert!(manifest.lights[1].is_dynamic);
    }

    #[test]
    fn level_load_start_active_filters_non_load_reactions_and_marks_conflicts() {
        let source = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [
                defineReaction("trigger", { sequence: [{ id: light.id, primitive: "setLightAnimation", args: { startActive: false } }] }),
                defineReaction("levelLoad", { sequence: [{ id: light.id, primitive: "setLightAnimation", args: { startActive: false } }] }),
                defineReaction("levelLoad", { sequence: [{ id: light.id, primitive: "setLightAnimation", args: { startActive: true } }] }),
              ] };
            }
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("script evaluates");
        assert_eq!(manifest.lights.len(), 1);
        assert_eq!(manifest.lights[0].start_active, Some(true));
        assert!(manifest.lights[0].start_active_conflict);
    }

    /// An area light at index 4 tagged `panel`, beside the default table's
    /// point lights.
    fn table_with_area_light() -> LightTable {
        let mut area = light(4, "panel", false);
        area.component.light_type = "Area".to_string();
        LightTable::new(vec![
            light(2, "wave", false),
            area,
            light(9, "dynamic", true),
        ])
    }

    // Acceptance row 56 (research.md O15): a `levelLoad` step that carries a
    // direction channel is refused by the runtime on an area light, so it
    // contributes no start state there, in both hosts. The same sweep on a
    // point light still counts, and a brightness step on the area light still
    // starts it lit (row 55's script side).
    #[test]
    fn a_sweep_step_contributes_no_start_state_to_an_area_light_in_both_hosts() {
        let quickjs = |body: &str| {
            format!(
                r#"
                function setupLevel() {{
                  const panel = getMapEntities("light", {{ tag: "panel" }})[0];
                  const wave = getMapEntities("light", {{ tag: "wave" }})[0];
                  const up = [{{ x: 0, y: 1, z: 0 }}, {{ x: 1, y: 0, z: 0 }}];
                  return {{ reactions: [ {body} ] }};
                }}
                "#
            )
        };
        let luau = |body: &str| {
            format!(
                r#"
                function setupLevel(_)
                  local panel = getMapEntities("light", {{ tag = "panel" }})[1]
                  local wave = getMapEntities("light", {{ tag = "wave" }})[1]
                  local up = {{ {{ x = 0, y = 1, z = 0 }}, {{ x = 1, y = 0, z = 0 }} }}
                  return {{ reactions = {{ {body} }} }}
                end
                "#
            )
        };
        let membership = |ts_body: &str, luau_body: &str| {
            let quickjs = emit_light_membership_manifest(
                &quickjs(ts_body),
                Path::new("fixture.ts"),
                Path::new("."),
                &table_with_area_light(),
            )
            .expect("QuickJS fixture evaluates");
            let luau = emit_light_membership_manifest(
                &luau(luau_body),
                Path::new("fixture.luau"),
                Path::new("."),
                &table_with_area_light(),
            )
            .expect("Luau fixture evaluates");
            assert_eq!(quickjs.lights, luau.lights, "the hosts agree");
            quickjs.lights
        };

        // Sweep alone: no record for the area light, so its authored
        // `_start_inactive` start stands; the point light it also sweeps keeps
        // its start-active record.
        let swept = membership(
            r#"defineReaction("levelLoad", { sequence: [
                 ...panel.sweep({ values: up, periodMs: 1000 }),
                 ...wave.sweep({ values: up, periodMs: 1000 }),
               ] })"#,
            r#"defineReaction("levelLoad", { sequence = {
                 panel:sweep({ values = up, periodMs = 1000 })[1],
                 wave:sweep({ values = up, periodMs = 1000 })[1],
               } })"#,
        );
        assert_eq!(
            swept.iter().map(|record| record.index).collect::<Vec<_>>(),
            [2],
            "only the point light's sweep counts: {swept:?}"
        );
        assert_eq!(swept[0].start_active, Some(true));

        // A raw step carrying brightness and direction together is refused
        // whole, so it counts for nothing either.
        let mixed = membership(
            r#"defineReaction("levelLoad", { sequence: [{ id: panel.id, primitive: "setLightAnimation",
                 args: { periodMs: 1000, brightness: [0.2, 1.0], direction: up } }] })"#,
            r#"defineReaction("levelLoad", { sequence = { { id = panel.id, primitive = "setLightAnimation",
                 args = { periodMs = 1000, brightness = { 0.2, 1.0 }, direction = up } } } })"#,
        );
        assert!(mixed.is_empty(), "{mixed:?}");

        // A pulse beside the refused sweep still starts the area light lit,
        // with no conflict from the sweep.
        let pulsed = membership(
            r#"defineReaction("levelLoad", { sequence: [
                 ...panel.sweep({ values: up, periodMs: 1000 }),
                 ...panel.pulse({ min: 0.3, max: 1.0, periodMs: 900 }),
               ] })"#,
            r#"defineReaction("levelLoad", { sequence = {
                 panel:sweep({ values = up, periodMs = 1000 })[1],
                 panel:pulse({ min = 0.3, max = 1.0, periodMs = 900 })[1],
               } })"#,
        );
        assert_eq!(pulsed.len(), 1, "{pulsed:?}");
        assert_eq!(pulsed[0].index, 4);
        assert_eq!(pulsed[0].start_active, Some(true));
        assert!(!pulsed[0].start_active_conflict);
    }

    #[test]
    fn deterministic_time_and_rng_produce_identical_membership() {
        let source = r#"
            function setupLevel() {
              const pick = Math.random() < 1 && Date.now() === 0;
              const light = getMapEntities("light", { tag: pick ? "wave" : "dynamic" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: light.pulse({ min: 0, max: 1, periodMs: 1 }) })] };
            }
        "#;
        let first = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("first evaluation");
        let second = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("second evaluation");
        assert_eq!(first, second);
        assert_eq!(first.lights[0].index, 2);
    }

    #[test]
    fn deterministic_date_preserves_callable_and_construct_forms() {
        // Regression: replacing Date with a class pinned construction but made
        // the standard callable `Date()` form throw during setupLevel.
        let source = r#"
            function setupLevel() {
              const called = Date();
              const calledWithArgs = Date(1234);
              const constructed = new Date();
              const explicit = new Date(1234);
              const compatible = typeof called === "string"
                && called === calledWithArgs
                && called === new Date(0).toString()
                && constructed.getTime() === 0
                && explicit.getTime() === 1234
                && Date.now() === 0
                && Date.UTC(1970, 0, 1) === 0;
              const light = getMapEntities("light", { tag: compatible ? "wave" : "dynamic" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: light.pulse({ min: 0, max: 1, periodMs: 1 }) })] };
            }
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("callable and constructible deterministic Date evaluates");
        assert_eq!(manifest.lights[0].index, 2);
    }

    #[test]
    fn compiler_world_query_omits_internal_animated_slot_in_both_hosts() {
        // Regression: runtime queries exposed assigned compose slots while the
        // pre-bake compiler query could only expose null, allowing membership
        // branches to diverge between evaluation hosts.
        let mut light_table = table();
        light_table.lights[0].component.animated_slot = Some(4);

        let quickjs = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              if (Object.hasOwn(light.component, "animatedSlot")) throw new Error("leaked animatedSlot");
              return { reactions: [defineReaction("levelLoad", { sequence: light.pulse({ min: 0, max: 1, periodMs: 1 }) })] };
            }
        "#;
        let luau = r#"
            function setupLevel(_)
              local light = getMapEntities("light", { tag = "wave" })[1]
              if light.component.animatedSlot ~= nil then error("leaked animatedSlot") end
              return { reactions = {
                defineReaction("levelLoad", { sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }) }),
              } }
            end
        "#;

        let quickjs_manifest = emit_light_membership_manifest(
            quickjs,
            Path::new("fixture.ts"),
            Path::new("."),
            &light_table,
        )
        .expect("QuickJS query hides internal slot");
        let luau_manifest = emit_light_membership_manifest(
            luau,
            Path::new("fixture.luau"),
            Path::new("."),
            &light_table,
        )
        .expect("Luau query hides internal slot");
        assert_eq!(quickjs_manifest.lights, luau_manifest.lights);
        assert_eq!(quickjs_manifest.lights[0].index, 2);
    }

    #[test]
    fn throwing_script_reports_its_path() {
        let error = emit_light_membership_manifest(
            "function setupLevel() { throw new Error('bad setup'); }",
            Path::new("content/dev/bad-lights.ts"),
            Path::new("."),
            &table(),
        )
        .expect_err("throwing data script must fail the build");
        let message = error.to_string();
        assert!(message.contains("content/dev/bad-lights.ts"), "{message}");
        assert!(message.contains("bad setup"), "{message}");
    }

    #[test]
    fn runtime_primitive_stubs_are_recorded_without_failing_evaluation() {
        let source = r#"
            function setupLevel() {
              fireTick();
              const state = getGameState();
              if (!state.player.health.slot) throw new Error("missing state bridge");
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: light.flicker({ min: 0, max: 1, rate: 4 }) })] };
            }
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("stubs must not throw");
        assert_eq!(manifest.stubbed_primitives, vec!["fireTick"]);
    }

    // Kinds the build carries no table for (fog, emissive, emitter) degrade to `[]` and
    // land in the stub inventory. Mover, trigger, teleporter and spawner queries answer
    // from the member table, so an empty one is an authoritative `[]`, not a
    // stub.
    #[test]
    fn unavailable_member_kinds_degrade_and_inventory_branch_sensitive_use() {
        let source = r#"
            function setupLevel() {
              const fogs = getMapEntities("fog");
              getMapEntities("emissive");
              getMapEntities("emitter");
              getMapEntities("mover");
              getMapEntities("trigger");
              getMapEntities("spawner");
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: fogs.length === 0 ? [] : [
                defineReaction("levelLoad", { sequence: light.pulse({ min: 0, max: 1, periodMs: 1 }) }),
              ] };
            }
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("valid unavailable query kinds degrade");
        assert!(manifest.lights.is_empty());
        assert_eq!(
            manifest.stubbed_primitives,
            vec![
                "worldQuery:emissive_volume",
                "worldQuery:emitter",
                "worldQuery:fog_volume"
            ]
        );
    }

    #[test]
    fn unknown_map_kind_raises_naming_the_call_in_both_runtimes() {
        let quickjs = emit_light_membership_manifest(
            "function setupLevel() { getMapEntities('decal'); return {}; }",
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect_err("unknown QuickJS kind must throw")
        .to_string();
        assert!(
            quickjs.contains("getMapEntities") && quickjs.contains("decal"),
            "{quickjs}"
        );

        let luau = emit_light_membership_manifest(
            "function setupLevel(_) getMapEntities('decal'); return {} end",
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect_err("unknown Luau kind must throw")
        .to_string();
        assert!(
            luau.contains("getMapEntities") && luau.contains("decal"),
            "{luau}"
        );
    }

    #[test]
    fn empty_luau_reaction_array_is_valid() {
        let manifest = emit_light_membership_manifest(
            "function setupLevel(_) return { reactions = {} } end",
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("empty Luau reaction table is the empty dense array");
        assert!(manifest.lights.is_empty());
    }

    #[test]
    fn teleport_fixture_luau_level_returning_impact_event_handles_is_valid() {
        // Regression: an impact-event handle carries an `override` method; the
        // teleporters dev level returns one under `events`.
        let manifest = emit_light_membership_manifest(
            r#"
            local Postretro = require("postretro")
            local base = Postretro.defineImpactEvent("enemy-death", { tag = "enemy" }, function(_) return {} end)
            local special = base:override({ tag = "closet" }, function(impact)
              return { { ["do"] = { impact.target:despawn() } } }
            end)
            function setupLevel(_) return { reactions = {}, events = { special } } end
            "#,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("method fields are skipped, not manifest data");
        assert!(manifest.lights.is_empty());
    }

    #[test]
    fn malformed_reaction_siblings_degrade_identically_in_both_hosts() {
        // Regression: compile-time extraction aborted on shapes the runtime
        // manifest drain warns about and skips.
        let quickjs = r#"
            function setupLevel() {
              const good = getMapEntities("light", { tag: "wave" })[0];
              const discarded = getMapEntities("light", { tag: "dynamic" })[0];
              return { reactions: [
                null,
                { name: "bad-sequence", sequence: "not-an-array" },
                { name: "bad-step", sequence: [
                  { id: discarded.id, primitive: "setLightAnimation", args: {} },
                  null,
                ] },
                { name: "levelLoad", sequence: [
                  { id: good.id, primitive: "setLightAnimation", args: {} },
                ] },
              ] };
            }
        "#;
        let luau = r#"
            function setupLevel(_)
              local good = getMapEntities("light", { tag = "wave" })[1]
              local discarded = getMapEntities("light", { tag = "dynamic" })[1]
              return { reactions = {
                false,
                { name = "bad-sequence", sequence = "not-an-array" },
                { name = "bad-step", sequence = {
                  { id = discarded.id, primitive = "setLightAnimation", args = {} },
                  false,
                } },
                { name = "levelLoad", sequence = {
                  { id = good.id, primitive = "setLightAnimation", args = {} },
                } },
              } }
            end
        "#;

        let quickjs_manifest = emit_light_membership_manifest(
            quickjs,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("QuickJS malformed siblings degrade");
        let luau_manifest = emit_light_membership_manifest(
            luau,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("Luau malformed siblings degrade");

        assert_eq!(quickjs_manifest.lights, luau_manifest.lights);
        assert_eq!(quickjs_manifest.lights.len(), 1);
        assert_eq!(quickjs_manifest.lights[0].index, 2);
    }

    // A levelLoad sequence that mixes a `@wait`/`@fire` control step with a
    // `setLightAnimation` step still reserves the light's bake slot in both hosts.
    // `runtime_sequence_step_shape_is_valid` accepts `@wait`/`@fire`; if it were
    // ever narrowed back to `@activators|@trigger`, the whole sequence would be
    // skipped and this membership would silently vanish — this test fails loudly.
    #[test]
    fn wait_and_fire_mixed_sequence_still_reserves_light_membership_in_both_hosts() {
        let quickjs = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [
                { name: "levelLoad", sequence: [
                  { id: "@wait", primitive: "wait", args: { durationMs: 800, interruptible: true } },
                  { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
                  { id: "@fire", primitive: "fire", args: { event: "raiseAlarm" } },
                ] },
              ] };
            }
        "#;
        let luau = r#"
            function setupLevel(_)
              local light = getMapEntities("light", { tag = "wave" })[1]
              return { reactions = {
                { name = "levelLoad", sequence = {
                  { id = "@wait", primitive = "wait", args = { durationMs = 800, interruptible = true } },
                  { id = light.id, primitive = "setLightAnimation", args = { startActive = false } },
                  { id = "@fire", primitive = "fire", args = { event = "raiseAlarm" } },
                } },
              } }
            end
        "#;

        let quickjs_manifest = emit_light_membership_manifest(
            quickjs,
            Path::new("fixture.ts"),
            Path::new("."),
            &table(),
        )
        .expect("QuickJS mixed wait/fire sequence evaluates");
        let luau_manifest = emit_light_membership_manifest(
            luau,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("Luau mixed wait/fire sequence evaluates");

        assert_eq!(quickjs_manifest.lights, luau_manifest.lights);
        assert_eq!(
            quickjs_manifest.lights.len(),
            1,
            "the mixed sequence still reserves the setLightAnimation light's slot",
        );
        assert_eq!(quickjs_manifest.lights[0].index, 2);
        assert_eq!(
            quickjs_manifest.lights[0].start_active,
            Some(false),
            "the setLightAnimation step's levelLoad startActive was read through the mixed sequence",
        );
        assert!(!quickjs_manifest.lights[0].is_dynamic);
    }

    // A system step beside a light member step reserves exactly the
    // membership the light step reserves alone, in both hosts, before a wait
    // and after one. A targetless step naming no system reaction still makes
    // the pass skip the sequence, because runtime drops that whole reaction.
    #[test]
    fn system_step_beside_a_light_step_reserves_the_same_membership_in_both_hosts() {
        let manifests = |quickjs_steps: &str, luau_steps: &str| {
            let quickjs = format!(
                r#"
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  return {{ reactions: [ {{ name: "levelLoad", sequence: [{quickjs_steps}] }} ] }};
                }}
            "#
            );
            let luau = format!(
                r#"
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  return {{ reactions = {{ {{ name = "levelLoad", sequence = {{ {luau_steps} }} }} }} }}
                end
            "#
            );
            let quickjs = emit_light_membership_manifest(
                &quickjs,
                Path::new("fixture.ts"),
                Path::new("."),
                &table(),
            )
            .expect("QuickJS evaluates");
            let luau = emit_light_membership_manifest(
                &luau,
                Path::new("fixture.luau"),
                Path::new("."),
                &table(),
            )
            .expect("Luau evaluates");
            assert_eq!(quickjs.lights, luau.lights);
            quickjs.lights
        };
        let alone = manifests(
            r#"{ id: light.id, primitive: "setLightAnimation", args: { startActive: false } }"#,
            r#"{ id = light.id, primitive = "setLightAnimation", args = { startActive = false } }"#,
        );
        assert_eq!(alone.len(), 1);
        let with_system = manifests(
            r#"{ primitive: "playSound", args: { sound: "x" } },
               { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
               { id: "@wait", primitive: "wait", args: { durationMs: 500 } },
               { primitive: "setState", args: { slot: "s", value: 1 } }"#,
            r#"{ primitive = "playSound", args = { sound = "x" } },
               { id = light.id, primitive = "setLightAnimation", args = { startActive = false } },
               { id = "@wait", primitive = "wait", args = { durationMs = 500 } },
               { primitive = "setState", args = { slot = "s", value = 1 } }"#,
        );
        assert_eq!(with_system, alone, "system steps reserve no light slot");
        let malformed = manifests(
            r#"{ primitive: "applyDamage", args: { amount: 5 } },
               { id: light.id, primitive: "setLightAnimation", args: {} }"#,
            r#"{ primitive = "applyDamage", args = { amount = 5 } },
               { id = light.id, primitive = "setLightAnimation", args = {} }"#,
        );
        assert!(
            malformed.is_empty(),
            "runtime drops the reaction, so it reserves nothing"
        );
    }

    // A group step beside a light member step reserves exactly the
    // membership the light step reserves alone, in both hosts — before and
    // after a `wait`, whether authored through the SDK groups
    // (`npcs({ tag }).update(...)`, `closet:update(...)`) or as raw entries. A
    // malformed group step (both `id` and `kind`) still makes the pass skip
    // the sequence, because runtime drops that whole reaction.
    #[test]
    fn group_steps_leave_light_membership_unchanged_in_both_hosts() {
        let quickjs = |group_steps: &str| {
            format!(
                r#"
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  const closet = npcs({{ tag: "closet" }});
                  return {{ reactions: [
                    {{ name: "levelLoad", sequence: [
                      {{ id: light.id, primitive: "setLightAnimation", args: {{ startActive: false }} }},
                      {group_steps}
                    ] }},
                  ] }};
                }}
            "#
            )
        };
        let luau = |group_steps: &str| {
            format!(
                r#"
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  local closet = npcs({{ tag = "closet" }})
                  return {{ reactions = {{
                    {{ name = "levelLoad", sequence = {{
                      {{ id = light.id, primitive = "setLightAnimation", args = {{ startActive = false }} }},
                      {group_steps}
                    }} }},
                  }} }}
                end
            "#
            )
        };
        let evaluate = |source: String, path: &str| {
            emit_light_membership_manifest(&source, Path::new(path), Path::new("."), &table())
                .expect("fixture evaluates")
                .lights
        };

        let baseline_js = evaluate(quickjs(""), "fixture.ts");
        let baseline_luau = evaluate(luau(""), "fixture.luau");
        assert_eq!(
            baseline_js.len(),
            1,
            "the light step alone reserves its slot"
        );
        assert_eq!(baseline_js, baseline_luau);

        let with_groups_js = evaluate(
            quickjs(
                r#"{ kind: "npc", primitive: "updateNpcState", args: { aggro: true } },
                   { id: "@wait", primitive: "wait", args: { durationMs: 800 } },
                   { kind: "npc", tag: "closet", primitive: "applyDamage", args: { amount: 5 } },
                   { kind: "player", primitive: "grantHealth", args: { amount: 10 } },"#,
            ),
            "fixture.ts",
        );
        let with_groups_luau = evaluate(
            luau(
                r#"{ kind = "npc", primitive = "updateNpcState", args = { aggro = true } },
                   { id = "@wait", primitive = "wait", args = { durationMs = 800 } },
                   { kind = "npc", tag = "closet", primitive = "applyDamage", args = { amount = 5 } },
                   { kind = "player", primitive = "grantHealth", args = { amount = 10 } },"#,
            ),
            "fixture.luau",
        );
        assert_eq!(with_groups_js, baseline_js);
        assert_eq!(with_groups_luau, baseline_luau);

        let sdk_groups_js = evaluate(
            quickjs(
                r#"npcs({ tag: "closet" }).update({ aggro: true }),
                   ...wait(800),
                   closet.damage(5),
                   players().grantHealth(10),"#,
            ),
            "fixture.ts",
        );
        let sdk_groups_luau = evaluate(
            luau(
                r#"closet:update({ aggro = true }),
                   wait(800)[1],
                   npcs():damage(5),
                   players():grantHealth(10),"#,
            ),
            "fixture.luau",
        );
        assert_eq!(sdk_groups_js, baseline_js);
        assert_eq!(sdk_groups_luau, baseline_luau);

        let malformed_js = evaluate(
            quickjs(r#"{ id: 7, kind: "npc", primitive: "updateNpcState", args: {} },"#),
            "fixture.ts",
        );
        let malformed_luau = evaluate(
            luau(r#"{ id = 7, kind = "npc", primitive = "updateNpcState", args = {} },"#),
            "fixture.luau",
        );
        assert!(
            malformed_js.is_empty() && malformed_luau.is_empty(),
            "a step runtime rejects keeps the pass skipping its reaction"
        );
    }

    // A grant payload the runtime rejects drops its reaction at load, so the
    // light step beside it must reserve nothing; a valid payload in the same
    // position leaves the light step's reservation intact.
    #[test]
    fn rejected_grant_payload_reserves_no_light_in_both_hosts() {
        let quickjs = |resource_expr: &str| {
            format!(
                r#"
                const shells = defineResource("shells");
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  return {{ reactions: [
                    defineReaction("levelLoad", {{ sequence: [
                      ...light.pulse({{ min: 0.2, max: 1.0, periodMs: 1000 }}),
                      players().grantResource({resource_expr}, 1),
                    ] }}),
                  ] }};
                }}
            "#
            )
        };
        let luau = |resource_expr: &str| {
            format!(
                r#"
                local shells = defineResource("shells")
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  local steps = light:pulse({{ min = 0.2, max = 1.0, periodMs = 1000 }})
                  table.insert(steps, players():grantResource({resource_expr}, 1))
                  return {{ reactions = {{ defineReaction("levelLoad", {{ sequence = steps }}) }} }}
                end
            "#
            )
        };
        let evaluate = |source: String, path: &str| {
            emit_light_membership_manifest(&source, Path::new(path), Path::new("."), &table())
                .expect("fixture evaluates")
                .lights
        };

        let valid_js = evaluate(quickjs("shells"), "fixture.ts");
        assert_eq!(valid_js.len(), 1, "a valid grant keeps the light reserved");
        assert_eq!(valid_js, evaluate(luau("shells"), "fixture.luau"));

        let rejected_js = evaluate(quickjs("\"shells\""), "fixture.ts");
        let rejected_luau = evaluate(luau("\"shells\""), "fixture.luau");
        assert!(
            rejected_js.is_empty() && rejected_luau.is_empty(),
            "a grant payload runtime rejects keeps the pass skipping its reaction"
        );
    }

    // Regression: the pass mapped non-finite respawn health to `null`, which
    // validation rejects, so a sequence the runtime accepts reserved nothing.
    #[test]
    fn non_finite_respawn_health_keeps_the_light_reserved_in_both_hosts() {
        let quickjs = |health: &str| {
            format!(
                r#"
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  return {{ reactions: [
                    defineReaction("levelLoad", {{ sequence: [
                      ...light.pulse({{ min: 0.2, max: 1.0, periodMs: 1000 }}),
                      players().respawn({{ health: {health} }}),
                    ] }}),
                  ] }};
                }}
            "#
            )
        };
        let luau = |health: &str| {
            format!(
                r#"
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  local steps = light:pulse({{ min = 0.2, max = 1.0, periodMs = 1000 }})
                  table.insert(steps, players():respawn({{ health = {health} }}))
                  return {{ reactions = {{ defineReaction("levelLoad", {{ sequence = steps }}) }} }}
                end
            "#
            )
        };
        let evaluate = |source: String, path: &str| {
            emit_light_membership_manifest(&source, Path::new(path), Path::new("."), &table())
                .expect("fixture evaluates")
                .lights
        };

        let finite = evaluate(quickjs("50"), "fixture.ts");
        assert_eq!(finite.len(), 1, "a finite respawn health keeps the light");
        for health in ["Infinity", "-Infinity", "NaN"] {
            assert_eq!(
                evaluate(quickjs(health), "fixture.ts"),
                finite,
                "JS {health}"
            );
        }
        for health in ["math.huge", "-math.huge", "0/0"] {
            assert_eq!(
                evaluate(luau(health), "fixture.luau"),
                finite,
                "Luau {health}"
            );
        }
        // An authored non-number still drops the reaction, as at runtime.
        assert!(evaluate(quickjs(r#""full""#), "fixture.ts").is_empty());
        assert!(evaluate(luau(r#""full""#), "fixture.luau").is_empty());
    }

    // A raw `setLightAnimation` aimed at a member id still fails the build,
    // and says the id names a member rather than an unknown light.
    #[test]
    fn set_light_animation_on_a_member_id_names_the_member_range() {
        let source = r#"
            function setupLevel() {
              const lift = getMapEntities("mover", { tag: "lift" })[0];
              return { reactions: [
                { name: "levelLoad", sequence: [{ id: lift.id, primitive: "setLightAnimation", args: {} }] },
              ] };
            }
        "#;
        let error = emit_light_membership_manifest(
            source,
            Path::new("fixture.ts"),
            Path::new("."),
            &table().with_map_members(members()),
        )
        .expect_err("a member id never names a light");
        assert!(
            format!("{error:#}").contains("names a map member"),
            "unexpected diagnostic: {error:#}"
        );
    }

    // An `on.activators` / `on.trigger` entry beside a
    // light member step reserves exactly the light step's membership, in both
    // hosts, whether authored through the SDK verbs or as raw entries. An
    // entry runtime rejects (`target` beside `id`, or a verb its token lacks)
    // still makes the pass skip the sequence.
    #[test]
    fn subject_token_steps_leave_light_membership_unchanged_in_both_hosts() {
        let evaluate = |source: &str, path: &str| {
            emit_light_membership_manifest(source, Path::new(path), Path::new("."), &table())
                .expect("fixture evaluates")
                .lights
        };
        let quickjs = |steps: &str| {
            format!(
                r#"
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  return {{ reactions: [
                    defineReaction("levelLoad", (on) => ({{ sequence: [
                      {{ id: light.id, primitive: "setLightAnimation", args: {{ startActive: false }} }},
                      {steps}
                    ] }})),
                  ] }};
                }}
            "#
            )
        };
        let luau = |steps: &str| {
            format!(
                r#"
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  return {{ reactions = {{
                    defineReaction("levelLoad", function(on) return {{ sequence = {{
                      {{ id = light.id, primitive = "setLightAnimation", args = {{ startActive = false }} }},
                      {steps}
                    }} }} end),
                  }} }}
                end
            "#
            )
        };

        let baseline_js = evaluate(&quickjs(""), "fixture.ts");
        let baseline_luau = evaluate(&luau(""), "fixture.luau");
        assert_eq!(
            baseline_js.len(),
            1,
            "the light step alone reserves its slot"
        );
        assert_eq!(baseline_js, baseline_luau);

        let sdk_js = evaluate(
            &quickjs("on.activators.grantHealth(5), on.trigger.disarm(), on.teleporter.arm(),"),
            "fixture.ts",
        );
        let sdk_luau = evaluate(
            &luau("on.activators:grantHealth(5), on.trigger:disarm(), on.teleporter:arm(),"),
            "fixture.luau",
        );
        assert_eq!(sdk_js, baseline_js);
        assert_eq!(sdk_luau, baseline_luau);

        let raw_js = evaluate(
            &quickjs(
                r#"{ primitive: "grantHealth", target: "@activators", args: { amount: 5 } },
                   { primitive: "armTrigger", target: "@trigger", args: {} },"#,
            ),
            "fixture.ts",
        );
        let raw_luau = evaluate(
            &luau(
                r#"{ primitive = "grantHealth", target = "@activators", args = { amount = 5 } },
                   { primitive = "armTrigger", target = "@trigger", args = {} },"#,
            ),
            "fixture.luau",
        );
        assert_eq!(raw_js, baseline_js);
        assert_eq!(raw_luau, baseline_luau);

        for (js, lua) in [
            (
                r#"{ id: 7, target: "@activators", primitive: "grantHealth", args: { amount: 5 } },"#,
                r#"{ id = 7, target = "@activators", primitive = "grantHealth", args = { amount = 5 } },"#,
            ),
            (
                r#"{ target: "@trigger", primitive: "applyDamage", args: { amount: 5 } },"#,
                r#"{ target = "@trigger", primitive = "applyDamage", args = { amount = 5 } },"#,
            ),
            (
                r#"{ target: "@wait", primitive: "wait", args: { durationMs: 5 } },"#,
                r#"{ target = "@wait", primitive = "wait", args = { durationMs = 5 } },"#,
            ),
        ] {
            assert!(
                evaluate(&quickjs(js), "fixture.ts").is_empty()
                    && evaluate(&luau(lua), "fixture.luau").is_empty(),
                "a step runtime rejects keeps the pass skipping its reaction: {js}"
            );
        }
    }

    // The level seam's `on.seam` token reserves no light slot beside a light
    // member step, in both hosts. A seam verb on another token, or another
    // verb on `on.seam`, makes the pass skip the reaction as runtime drops it.
    #[test]
    fn seam_subject_token_steps_mirror_runtime_in_both_hosts() {
        let evaluate = |source: &str, path: &str| {
            emit_light_membership_manifest(source, Path::new(path), Path::new("."), &table())
                .expect("fixture evaluates")
                .lights
        };
        let quickjs = |steps: &str| {
            format!(
                r#"
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  return {{ reactions: [
                    defineReaction("levelLoad", (on) => ({{ sequence: [
                      {{ id: light.id, primitive: "setLightAnimation", args: {{ startActive: false }} }},
                      {steps}
                    ] }})),
                  ] }};
                }}
            "#
            )
        };
        let luau = |steps: &str| {
            format!(
                r#"
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  return {{ reactions = {{
                    defineReaction("levelLoad", function(on) return {{ sequence = {{
                      {{ id = light.id, primitive = "setLightAnimation", args = {{ startActive = false }} }},
                      {steps}
                    }} }} end),
                  }} }}
                end
            "#
            )
        };

        let baseline_js = evaluate(&quickjs(""), "fixture.ts");
        let baseline_luau = evaluate(&luau(""), "fixture.luau");
        assert_eq!(
            baseline_js.len(),
            1,
            "the light step alone reserves its slot"
        );
        assert_eq!(baseline_js, baseline_luau);
        assert_eq!(
            evaluate(&quickjs("on.seam.disarm(), on.seam.arm(),"), "fixture.ts"),
            baseline_js
        );
        assert_eq!(
            evaluate(&luau("on.seam:disarm(), on.seam:arm(),"), "fixture.luau"),
            baseline_luau
        );

        for (js, lua) in [
            (
                r#"{ target: "@seam", primitive: "applyDamage", args: { amount: 5 } },"#,
                r#"{ target = "@seam", primitive = "applyDamage", args = { amount = 5 } },"#,
            ),
            (
                r#"{ target: "@teleporter", primitive: "armSeam", args: {} },"#,
                r#"{ target = "@teleporter", primitive = "armSeam", args = {} },"#,
            ),
            (
                r#"{ target: "@activators", primitive: "disarmSeam", args: {} },"#,
                r#"{ target = "@activators", primitive = "disarmSeam", args = {} },"#,
            ),
        ] {
            assert!(
                evaluate(&quickjs(js), "fixture.ts").is_empty()
                    && evaluate(&luau(lua), "fixture.luau").is_empty(),
                "a step runtime rejects keeps the pass skipping its reaction: {js}"
            );
        }
    }

    // Control primitives pair only with their own sentinels (runtime
    // `validate_control_step_pair`), and a group never carries
    // `spawnFromSpawner`: runtime drops each such reaction, so the pass must
    // skip it too and reserve nothing for the light step beside it.
    #[test]
    fn control_step_pairing_and_group_spawner_mirror_runtime_in_both_hosts() {
        let evaluate = |source: &str, path: &str| {
            emit_light_membership_manifest(source, Path::new(path), Path::new("."), &table())
                .expect("fixture evaluates")
                .lights
        };
        let quickjs = |step: &str| {
            format!(
                r#"
                function setupLevel() {{
                  const light = getMapEntities("light", {{ tag: "wave" }})[0];
                  return {{ reactions: [
                    {{ name: "levelLoad", sequence: [
                      {{ id: light.id, primitive: "setLightAnimation", args: {{ startActive: false }} }},
                      {step}
                    ] }},
                  ] }};
                }}
            "#
            )
        };
        let luau = |step: &str| {
            format!(
                r#"
                function setupLevel(_)
                  local light = getMapEntities("light", {{ tag = "wave" }})[1]
                  return {{ reactions = {{
                    {{ name = "levelLoad", sequence = {{
                      {{ id = light.id, primitive = "setLightAnimation", args = {{ startActive = false }} }},
                      {step}
                    }} }},
                  }} }}
                end
            "#
            )
        };

        let accepted_js = evaluate(
            &quickjs(
                r#"{ id: "@wait", primitive: "wait", args: { durationMs: 5 } },
                   { id: "@fire", primitive: "fire", args: { event: "x" } },"#,
            ),
            "fixture.ts",
        );
        let accepted_luau = evaluate(
            &luau(
                r#"{ id = "@wait", primitive = "wait", args = { durationMs = 5 } },
                   { id = "@fire", primitive = "fire", args = { event = "x" } },"#,
            ),
            "fixture.luau",
        );
        assert_eq!(accepted_js.len(), 1, "paired sentinels keep the light step");
        assert_eq!(accepted_js, accepted_luau);

        for (js, lua) in [
            (
                r#"{ target: "@activators", primitive: "wait", args: { durationMs: 5 } },"#,
                r#"{ target = "@activators", primitive = "wait", args = { durationMs = 5 } },"#,
            ),
            (
                r#"{ target: "@trigger", primitive: "fire", args: { event: "x" } },"#,
                r#"{ target = "@trigger", primitive = "fire", args = { event = "x" } },"#,
            ),
            (
                r#"{ kind: "npc", primitive: "wait", args: { durationMs: 5 } },"#,
                r#"{ kind = "npc", primitive = "wait", args = { durationMs = 5 } },"#,
            ),
            (
                r#"{ kind: "player", primitive: "fire", args: { event: "x" } },"#,
                r#"{ kind = "player", primitive = "fire", args = { event = "x" } },"#,
            ),
            (
                r#"{ kind: "npc", tag: "closet", primitive: "spawnFromSpawner" },"#,
                r#"{ kind = "npc", tag = "closet", primitive = "spawnFromSpawner" },"#,
            ),
            (
                r#"{ id: 5, primitive: "wait", args: { durationMs: 5 } },"#,
                r#"{ id = 5, primitive = "wait", args = { durationMs = 5 } },"#,
            ),
            (
                r#"{ id: 5, primitive: "fire", args: { event: "x" } },"#,
                r#"{ id = 5, primitive = "fire", args = { event = "x" } },"#,
            ),
            (
                r#"{ id: "@activators", primitive: "wait", args: { durationMs: 5 } },"#,
                r#"{ id = "@activators", primitive = "wait", args = { durationMs = 5 } },"#,
            ),
            (
                r#"{ id: "@wait", primitive: "setLightAnimation", args: {} },"#,
                r#"{ id = "@wait", primitive = "setLightAnimation", args = {} },"#,
            ),
            (
                r#"{ id: "@fire", primitive: "wait", args: { durationMs: 5 } },"#,
                r#"{ id = "@fire", primitive = "wait", args = { durationMs = 5 } },"#,
            ),
        ] {
            assert!(
                evaluate(&quickjs(js), "fixture.ts").is_empty()
                    && evaluate(&luau(lua), "fixture.luau").is_empty(),
                "a step runtime rejects keeps the pass skipping its reaction: {js}"
            );
        }
    }

    fn members() -> Vec<MapMember> {
        vec![
            MapMember {
                kind: MapMemberKind::TriggerVolume,
                tags: vec!["plate".to_string()],
                position: [1.0, 2.0, 3.0],
                spawned_tags: Vec::new(),
                map_group: None,
            },
            MapMember {
                kind: MapMemberKind::Spawner,
                tags: vec!["closet".to_string()],
                position: [4.0, 5.0, 6.0],
                spawned_tags: vec!["wave_1".to_string()],
                map_group: None,
            },
            MapMember {
                kind: MapMemberKind::KinematicMover,
                tags: vec!["lift".to_string()],
                position: [7.0, 8.0, 9.0],
                spawned_tags: Vec::new(),
                map_group: None,
            },
        ]
    }

    // Regression: build-side member queries for triggers, spawners and movers
    // returned `[]`, so a script indexing a member threw at build and failed
    // the map though it ran fine. With the member table they answer identity
    // snapshots whose ids never name a light, and light records stay exactly
    // what the light step alone reserves.
    #[test]
    fn indexed_trigger_spawner_and_mover_members_evaluate_at_build_in_both_hosts() {
        let quickjs = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              const bind = getMapEntities("trigger", { tag: "plate" })[0].on("enter", ["levelLoad"]);
              const [closet] = getMapEntities("spawner", { tag: "closet" });
              const lift = getMapEntities("mover", { tag: "lift" })[0];
              const plate = getMapEntities("trigger")[0];
              if (closet.spawnedTags.join() !== "wave_1") throw new Error("spawnedTags");
              if (plate.position.y !== 2 || plate.tags[0] !== "plate") throw new Error("snapshot");
              if ("spawnedTags" in plate) throw new Error("spawnedTags on a trigger");
              for (const member of [plate, closet, lift]) {
                if (member.id < 2147483648) throw new Error("member id in the light range");
              }
              if (new Set([plate.id, closet.id, lift.id]).size !== 3) throw new Error("ids collide");
              if (getMapEntities("spawner", { tag: "plate" }).length !== 0) throw new Error("tag filter");
              return {
                reactions: [defineReaction("levelLoad", { sequence: [
                  { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
                  ...closet.fire(),
                  ...lift.start(),
                  ...plate.arm(),
                ] })],
                triggerEvents: [bind],
              };
            }
        "#;
        let luau = r#"
            function setupLevel(_)
              local light = getMapEntities("light", { tag = "wave" })[1]
              local bind = getMapEntities("trigger", { tag = "plate" })[1]:on("enter", { "levelLoad" })
              local closet = getMapEntities("spawner", { tag = "closet" })[1]
              local lift = getMapEntities("mover", { tag = "lift" })[1]
              local plate = getMapEntities("trigger")[1]
              if table.concat(closet.spawnedTags, ",") ~= "wave_1" then error("spawnedTags") end
              if plate.position.y ~= 2 or plate.tags[1] ~= "plate" then error("snapshot") end
              for _, member in { plate, closet, lift } do
                if member.id < 2147483648 then error("member id in the light range") end
              end
              if plate.id == closet.id or closet.id == lift.id or plate.id == lift.id then
                error("ids collide")
              end
              if #getMapEntities("spawner", { tag = "plate" }) ~= 0 then error("tag filter") end
              return {
                reactions = { defineReaction("levelLoad", { sequence = {
                  { id = light.id, primitive = "setLightAnimation", args = { startActive = false } },
                  closet:fire()[1],
                  lift:start()[1],
                  plate:arm()[1],
                } }) },
                triggerEvents = { bind },
              }
            end
        "#;
        let baseline = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: [
                { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
              ] })] };
            }
        "#;
        let with_members = table().with_map_members(members());
        let evaluate = |source: &str, path: &str| {
            emit_light_membership_manifest(source, Path::new(path), Path::new("."), &with_members)
                .unwrap_or_else(|error| panic!("{path} evaluates with members: {error:#}"))
        };

        let baseline = evaluate(baseline, "fixture.ts");
        let quickjs_manifest = evaluate(quickjs, "fixture.ts");
        let luau_manifest = evaluate(luau, "fixture.luau");
        assert_eq!(baseline.lights.len(), 1);
        assert_eq!(quickjs_manifest.lights, baseline.lights);
        assert_eq!(luau_manifest.lights, baseline.lights);
        assert!(
            quickjs_manifest.stubbed_primitives.is_empty()
                && luau_manifest.stubbed_primitives.is_empty(),
            "answered member kinds are not stubs: {:?} / {:?}",
            quickjs_manifest.stubbed_primitives,
            luau_manifest.stubbed_primitives,
        );

        // With an empty member table the same kinds answer `[]`, so indexing
        // a member throws: the table is what makes the script evaluate.
        assert!(
            emit_light_membership_manifest(
                quickjs,
                Path::new("fixture.ts"),
                Path::new("."),
                &table()
            )
            .is_err()
        );
    }

    // The independent wrapper inventory must route the teleporter kind: a
    // teleporter member answers with identity snapshots and its `arm`, `disarm`
    // and `on("teleport")` wrappers evaluate at build in both hosts, leaving the
    // light records as the light step alone reserves them.
    #[test]
    fn teleport_members_evaluate_at_build_in_both_hosts() {
        let quickjs = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              const gate = getMapEntities("teleporter", { tag: "gate" })[0];
              if (gate.position.z !== 3 || gate.tags[0] !== "gate") throw new Error("snapshot");
              if (gate.id < 2147483648) throw new Error("member id in the light range");
              const bind = gate.on("teleport", ["levelLoad"]);
              return {
                reactions: [defineReaction("levelLoad", { sequence: [
                  { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
                  ...gate.arm(),
                  ...gate.disarm(),
                ] })],
                teleportEvents: [bind],
              };
            }
        "#;
        let luau = r#"
            function setupLevel(_)
              local light = getMapEntities("light", { tag = "wave" })[1]
              local gate = getMapEntities("teleporter", { tag = "gate" })[1]
              if gate.position.z ~= 3 or gate.tags[1] ~= "gate" then error("snapshot") end
              if gate.id < 2147483648 then error("member id in the light range") end
              local bind = gate:on("teleport", { "levelLoad" })
              return {
                reactions = { defineReaction("levelLoad", { sequence = {
                  { id = light.id, primitive = "setLightAnimation", args = { startActive = false } },
                  gate:arm()[1],
                  gate:disarm()[1],
                } }) },
                teleportEvents = { bind },
              }
            end
        "#;
        let baseline = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: [
                { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
              ] })] };
            }
        "#;
        let with_members = table().with_map_members(vec![MapMember {
            kind: MapMemberKind::Teleporter,
            tags: vec!["gate".to_string()],
            position: [1.0, 2.0, 3.0],
            spawned_tags: Vec::new(),
            map_group: None,
        }]);
        let evaluate = |source: &str, path: &str| {
            emit_light_membership_manifest(source, Path::new(path), Path::new("."), &with_members)
                .unwrap_or_else(|error| panic!("{path} evaluates with a teleporter: {error:#}"))
        };
        let baseline = evaluate(baseline, "fixture.ts");
        let quickjs_manifest = evaluate(quickjs, "fixture.ts");
        let luau_manifest = evaluate(luau, "fixture.luau");
        assert_eq!(baseline.lights.len(), 1);
        assert_eq!(quickjs_manifest.lights, baseline.lights);
        assert_eq!(luau_manifest.lights, baseline.lights);
        assert!(
            quickjs_manifest.stubbed_primitives.is_empty()
                && luau_manifest.stubbed_primitives.is_empty(),
            "teleporter members are answered, not stubbed: {:?} / {:?}",
            quickjs_manifest.stubbed_primitives,
            luau_manifest.stubbed_primitives,
        );
        // Without the member table the kind answers `[]` and indexing throws.
        assert!(
            emit_light_membership_manifest(
                quickjs,
                Path::new("fixture.ts"),
                Path::new("."),
                &table()
            )
            .is_err()
        );
    }

    // An item point answers with its snapshot, and its `fire`, `on("taken")` and
    // `on.itemSpawn` evaluate at build in both hosts beside a light step. A step
    // the runtime parser refuses makes the pass skip its reaction as well.
    #[test]
    fn item_points_evaluate_at_build_in_both_hosts() {
        let quickjs = |step: &str| {
            format!(
                r#"
            function setupLevel() {{
              const light = getMapEntities("light", {{ tag: "wave" }})[0];
              const kit = getMapEntities("itemSpawn", {{ tag: "kit" }})[0];
              if (kit.position.z !== 3 || kit.tags[0] !== "kit") throw new Error("snapshot");
              return {{
                reactions: [defineReaction("refill", (on) => ({{ sequence: [
                  {{ id: light.id, primitive: "setLightAnimation", args: {{ startActive: false }} }},
                  {step}
                ] }}))],
                itemEvents: [kit.on("taken", ["refill"])],
              }};
            }}
        "#
            )
        };
        let luau = |step: &str| {
            format!(
                r#"
            function setupLevel(_)
              local light = getMapEntities("light", {{ tag = "wave" }})[1]
              local kit = getMapEntities("itemSpawn", {{ tag = "kit" }})[1]
              if kit.position.z ~= 3 or kit.tags[1] ~= "kit" then error("snapshot") end
              return {{
                reactions = {{ defineReaction("refill", function(on) return {{ sequence = {{
                  {{ id = light.id, primitive = "setLightAnimation", args = {{ startActive = false }} }},
                  {step}
                }} }} end) }},
                itemEvents = {{ kit:on("taken", {{ "refill" }}) }},
              }}
            end
        "#
            )
        };
        let with_members = table().with_map_members(vec![MapMember {
            kind: MapMemberKind::ItemSpawn,
            tags: vec!["kit".to_string()],
            position: [1.0, 2.0, 3.0],
            spawned_tags: Vec::new(),
            map_group: None,
        }]);
        let evaluate = |source: String, path: &str| {
            emit_light_membership_manifest(&source, Path::new(path), Path::new("."), &with_members)
                .unwrap_or_else(|error| panic!("{path} evaluates with an item point: {error:#}"))
        };
        for (js, lua, kept) in [
            ("", "", 1),
            ("...kit.fire(),", "kit:fire()[1],", 1),
            ("on.itemSpawn.fire(),", "on.itemSpawn:fire(),", 1),
            (
                r#"{ target: "@itemSpawn", primitive: "applyDamage", args: { amount: 5 } },"#,
                r#"{ target = "@itemSpawn", primitive = "applyDamage", args = { amount = 5 } },"#,
                0,
            ),
            (
                r#"{ target: "@activators", primitive: "fireItemSpawn" },"#,
                r#"{ target = "@activators", primitive = "fireItemSpawn" },"#,
                0,
            ),
            (
                r#"{ kind: "npc", primitive: "fireItemSpawn" },"#,
                r#"{ kind = "npc", primitive = "fireItemSpawn" },"#,
                0,
            ),
        ] {
            let from_js = evaluate(quickjs(js), "fixture.ts");
            let from_luau = evaluate(luau(lua), "fixture.luau");
            assert_eq!(from_js.lights.len(), kept, "{js}");
            assert_eq!(from_js.lights, from_luau.lights, "{js}");
            assert!(from_js.stubbed_primitives.is_empty(), "{js}");
            assert!(from_luau.stubbed_primitives.is_empty(), "{lua}");
        }
    }

    // `getMapEntities("ghostLink")` answers real members at build in both
    // hosts: identity snapshots in map order, `[]` for an absent tag, and every
    // member verb evaluates, leaving the light records the light step reserves.
    #[test]
    fn ghost_link_members_evaluate_at_build_in_both_hosts() {
        let quickjs = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              const echoes = getMapEntities("ghostLink", { tag: "vault_echo" });
              if (echoes.length !== 2) throw new Error("both tagged links");
              if (echoes[0].position.x !== 1 || echoes[1].position.x !== 4) throw new Error("map order");
              if (echoes[0].id < 2147483648) throw new Error("member id in the light range");
              if (getMapEntities("ghostLink", { tag: "absent" }).length !== 0) throw new Error("no match");
              return {
                reactions: [defineReaction("levelLoad", { sequence: [
                  { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
                  ...echoes.flatMap((l) => l.arm()),
                  ...echoes.flatMap((l) => l.setColorFilter({ tint: [1, 0.4, 0.3], opacity: 0.6, periodMs: 1500 })),
                  ...echoes[0].setMembers({ projectiles: false }),
                  ...echoes[1].disarm(),
                ] })],
              };
            }
        "#;
        let luau = r#"
            function setupLevel(_)
              local light = getMapEntities("light", { tag = "wave" })[1]
              local echoes = getMapEntities("ghostLink", { tag = "vault_echo" })
              if #echoes ~= 2 then error("both tagged links") end
              if echoes[1].position.x ~= 1 or echoes[2].position.x ~= 4 then error("map order") end
              if echoes[1].id < 2147483648 then error("member id in the light range") end
              if #getMapEntities("ghostLink", { tag = "absent" }) ~= 0 then error("no match") end
              return {
                reactions = { defineReaction("levelLoad", { sequence = {
                  { id = light.id, primitive = "setLightAnimation", args = { startActive = false } },
                  echoes[1]:arm()[1],
                  echoes[1]:setColorFilter({ tint = { 1, 0.4, 0.3 }, opacity = 0.6, periodMs = 1500 })[1],
                  echoes[1]:setMembers({ projectiles = false })[1],
                  echoes[2]:disarm()[1],
                } }) },
              }
            end
        "#;
        let baseline = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: [
                { id: light.id, primitive: "setLightAnimation", args: { startActive: false } },
              ] })] };
            }
        "#;
        let link = |x: f32, tags: &[&str]| MapMember {
            kind: MapMemberKind::GhostLink,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            position: [x, 2.0, 3.0],
            spawned_tags: Vec::new(),
            map_group: None,
        };
        let with_members = table().with_map_members(vec![
            link(1.0, &["vault_echo", "east"]),
            link(2.0, &["other"]),
            link(4.0, &["vault_echo"]),
        ]);
        let evaluate = |source: &str, path: &str| {
            emit_light_membership_manifest(source, Path::new(path), Path::new("."), &with_members)
                .unwrap_or_else(|error| panic!("{path} evaluates with ghost links: {error:#}"))
        };
        let baseline = evaluate(baseline, "fixture.ts");
        let quickjs_manifest = evaluate(quickjs, "fixture.ts");
        let luau_manifest = evaluate(luau, "fixture.luau");
        assert_eq!(baseline.lights.len(), 1);
        assert_eq!(quickjs_manifest.lights, baseline.lights);
        assert_eq!(luau_manifest.lights, baseline.lights);
        assert!(
            quickjs_manifest.stubbed_primitives.is_empty()
                && luau_manifest.stubbed_primitives.is_empty(),
            "ghost-link members are answered, not stubbed: {:?} / {:?}",
            quickjs_manifest.stubbed_primitives,
            luau_manifest.stubbed_primitives,
        );
    }

    // The shared wire type carries `spawnedTags` on any kind; the evaluator
    // rejects it off a spawner, as the runtime snapshot never carries it there.
    #[test]
    fn member_table_rejects_spawned_tags_off_a_spawner_and_non_finite_positions() {
        let source = "function setupLevel() { return { reactions: [] }; }";
        let evaluate = |member: MapMember| {
            emit_light_membership_manifest(
                source,
                Path::new("fixture.ts"),
                Path::new("."),
                &table().with_map_members(vec![member]),
            )
        };
        assert!(
            evaluate(MapMember {
                kind: MapMemberKind::TriggerVolume,
                tags: Vec::new(),
                position: [0.0; 3],
                spawned_tags: vec!["x".to_string()],
                map_group: None,
            })
            .is_err()
        );
        assert!(
            evaluate(MapMember {
                kind: MapMemberKind::Spawner,
                tags: Vec::new(),
                position: [f32::NAN, 0.0, 0.0],
                spawned_tags: Vec::new(),
                map_group: None,
            })
            .is_err()
        );
        assert!(
            evaluate(MapMember {
                kind: MapMemberKind::Spawner,
                tags: Vec::new(),
                position: [0.0; 3],
                spawned_tags: vec!["x".to_string()],
                map_group: None,
            })
            .is_ok()
        );
    }

    /// Extract a `&[&str]` constant's entries from the runtime prelude source.
    fn runtime_prelude_list(name: &str) -> BTreeSet<String> {
        const RUNTIME_PRELUDE: &str = include_str!("../../scripting-core/src/luau_prelude.rs");
        let marker = format!("const {name}: &[&str] = &[");
        let start = RUNTIME_PRELUDE
            .find(&marker)
            .unwrap_or_else(|| panic!("runtime luau_prelude.rs no longer defines `{name}`"))
            + marker.len();
        let body = &RUNTIME_PRELUDE[start..];
        let body = &body[..body.find("];").expect("runtime list is terminated")];
        body.split('"')
            .skip(1)
            .step_by(2)
            .map(str::to_owned)
            .collect()
    }

    /// Ordered bridge keys of the runtime `DATA_SCRIPT_PART_SOURCES`.
    fn runtime_prelude_part_keys() -> Vec<String> {
        const RUNTIME_PRELUDE: &str = include_str!("../../scripting-core/src/luau_prelude.rs");
        let marker = "const DATA_SCRIPT_PART_SOURCES: &[(&str, &str, &str)] = &[";
        let start = RUNTIME_PRELUDE
            .find(marker)
            .expect("runtime luau_prelude.rs no longer defines `DATA_SCRIPT_PART_SOURCES`")
            + marker.len();
        let body = &RUNTIME_PRELUDE[start..];
        let body = &body[..body.find("\n];").expect("runtime part list is terminated")];
        // Each entry opens with `(` on its own line, then the key on the next.
        let mut keys = Vec::new();
        let mut lines = body.lines();
        while let Some(line) = lines.next() {
            if line.trim() == "(" {
                let key_line = lines.next().expect("part entry has a key line").trim();
                keys.push(key_line.trim_end_matches(',').trim_matches('"').to_owned());
            }
        }
        keys
    }

    // Drift guard: the build-side Luau SDK must expose exactly what the
    // runtime prelude exposes — bare data-script globals and the
    // `postretro` / `postretro/ui` / `postretro/audio` / `postretro/combat`
    // module tables — or a level script using a
    // runtime global fails the light pass. Expectations derive from the
    // runtime source, never a second hand-written list.
    #[test]
    fn luau_build_prelude_exports_match_runtime_prelude() {
        let lua = Lua::new();
        install_lua_game_state(&lua).expect("game-state bridge");
        let world = Rc::new(BuildWorld::new(&table()).expect("build world"));
        install_lua_primitives(&lua, world, Rc::new(RefCell::new(BTreeSet::new())))
            .expect("primitives");
        install_lua_prelude(&lua, Path::new(".")).expect("prelude");

        // Part keys and their order derive from the runtime source.
        let runtime_part_keys = runtime_prelude_part_keys();
        let build_part_keys: Vec<String> = DATA_SCRIPT_PART_LUAU
            .iter()
            .map(|(key, _, _)| (*key).to_owned())
            .collect();
        assert_eq!(
            build_part_keys, runtime_part_keys,
            "build-side DATA_SCRIPT_PART_LUAU drifted from the runtime DATA_SCRIPT_PART_SOURCES"
        );

        let globals = lua.globals();
        for name in runtime_prelude_list("DATA_SCRIPT_FIELDS") {
            assert!(
                !matches!(
                    globals.get::<LuaValue>(name.as_str()).unwrap(),
                    LuaValue::Nil
                ),
                "runtime bare global `{name}` is missing from the build-side prelude"
            );
        }

        let require: LuaFunction = globals.get("require").expect("require installed");
        let keys = |module: &str| -> BTreeSet<String> {
            let table: LuaTable = require.call(module).expect("virtual module resolves");
            table
                .pairs::<String, LuaValue>()
                .map(|pair| pair.expect("string key").0)
                .collect()
        };
        assert_eq!(
            keys("postretro"),
            runtime_prelude_list("POSTRETRO_ROOT_MODULE_EXPORTS"),
            "build-side require(\"postretro\") drifted from the runtime"
        );
        assert_eq!(
            keys("postretro/ui"),
            runtime_prelude_list("POSTRETRO_UI_MODULE_EXPORTS"),
            "build-side require(\"postretro/ui\") drifted from the runtime"
        );
        assert_eq!(
            keys("postretro/audio"),
            runtime_prelude_list("POSTRETRO_AUDIO_MODULE_EXPORTS"),
            "build-side require(\"postretro/audio\") drifted from the runtime"
        );
        assert_eq!(
            keys("postretro/combat"),
            runtime_prelude_list("POSTRETRO_COMBAT_MODULE_EXPORTS"),
            "build-side require(\"postretro/combat\") drifted from the runtime"
        );
        assert_eq!(
            keys("postretro/sky"),
            runtime_prelude_list("POSTRETRO_SKY_MODULE_EXPORTS"),
            "build-side require(\"postretro/sky\") drifted from the runtime"
        );
    }

    #[test]
    fn luau_random_preserves_argument_forms_and_is_deterministic() {
        let source = r#"
            function setupLevel(_)
              local unit = math.random()
              local one = math.random(1)
              local exact = math.random(2, 2)
              local tag = unit >= 0 and unit < 1 and one == 1 and exact == 2 and "wave" or "dynamic"
              local light = getMapEntities("light", { tag = tag })[1]
              return { reactions = {
                defineReaction("levelLoad", { sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }) }),
              } }
            end
        "#;
        let first = emit_light_membership_manifest(
            source,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("first Luau evaluation");
        let second = emit_light_membership_manifest(
            source,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("second Luau evaluation");
        assert_eq!(first, second);
        assert_eq!(first.lights[0].index, 2);
    }

    #[test]
    fn luau_relative_require_uses_mod_root_and_sdk_virtual_modules() {
        let root = std::env::temp_dir().join(format!(
            "postretro-script-compiler-require-{}",
            std::process::id()
        ));
        let modules = root.join("modules");
        std::fs::create_dir_all(&modules).expect("create module fixture");
        std::fs::write(
            modules.join("membership.luau"),
            r#"
                local Postretro = require("postretro")
                return function()
                  local light = Postretro.getMapEntities("light", { tag = "wave" })[1]
                  return Postretro.defineReaction("levelLoad", {
                    sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }),
                  })
                end
            "#,
        )
        .expect("write module fixture");
        let source = r#"
            local membership = require("./modules/membership")
            function setupLevel(_)
              return { reactions = { membership() } }
            end
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            &root.join("maps/fixture.luau"),
            &root,
            &table(),
        )
        .expect("map-local relative module evaluates like runtime");
        assert_eq!(manifest.lights[0].index, 2);
        std::fs::remove_dir_all(root).expect("remove module fixture");
    }

    #[test]
    fn luau_activation_module_preserves_shared_expression_refs_and_private_bridge() {
        let source = r#"
            local sdk = require("postretro")
            assert(__postretroExpressionRefs == nil)
            assert(sdk.activation == activation)
            local direct = sdk.activation.shot({ scale = { damage = sdk.activation.charge } })
            assert(direct.scale.damage.op == "input" and direct.scale.damage.name == "charge")
            local fluent = activation.shot({ scale = { damage = activation.charge:times(5):plus(1) } })
            assert(fluent.scale.damage.op == "add" and fluent.scale.damage.a.op == "mul")
            function setupLevel(_)
              local light = getMapEntities("light", { tag = "wave" })[1]
              return { reactions = {
                defineReaction("levelLoad", { sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }) })
              } }
            end
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("build-side SDK must preserve action NumberRef identity");
        assert_eq!(manifest.lights.len(), 1);
    }

    #[test]
    fn luau_virtual_sdk_modules_are_recursively_readonly() {
        // Regression: compiler-time require froze only module roots, so nested
        // SDK tables were mutable even though the runtime deep-freezes them.
        let source = r#"
            local Postretro = require("postretro")
            local Ui = require("postretro/ui")
            local rootMutationOk = pcall(function()
              Postretro.runtime.add = function() return {} end
            end)
            local uiMutationOk = pcall(function()
              Ui.ui.createLocalState = function() return {} end
            end)
            function setupLevel(_)
              if rootMutationOk or uiMutationOk then
                error("nested SDK module table was writable")
              end
              local light = Postretro.getMapEntities("light", { tag = "wave" })[1]
              return { reactions = {
                Postretro.defineReaction("levelLoad", { sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }) }),
              } }
            end
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("nested SDK module mutations fail like runtime");
        assert_eq!(manifest.lights[0].index, 2);
    }

    // Regression: compiler-time postretro/ui omitted the presentation fact API.
    #[test]
    fn luau_virtual_ui_module_exports_presentation_fact_api() {
        let source = r#"
            local Postretro = require("postretro")
            local Ui = require("postretro/ui")
            local value = Ui.fact.number("damage", { format = "{}" })
            function setupLevel(_)
              local light = Postretro.getMapEntities("light", { tag = "wave" })[1]
              return { reactions = {
                Postretro.defineReaction("levelLoad", { sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }) }),
              } }
            end
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("compiler-time postretro/ui exposes fact");
        assert_eq!(manifest.lights[0].index, 2);
    }

    // Regression: compiler-time postretro/ui omitted the accessibility-panel
    // reaction exports (OPEN_ACCESSIBILITY_ACTION, accessibilityAction) that
    // the runtime module exposes, so a level data script using
    // `UI.accessibilityAction(...)` failed at prl-build with "attempt to call
    // a nil value" while the same script worked fine at runtime.
    #[test]
    fn luau_virtual_ui_module_exports_accessibility_and_display_actions() {
        let source = r#"
            local Postretro = require("postretro")
            local Ui = require("postretro/ui")
            local openAction = Ui.OPEN_ACCESSIBILITY_ACTION
            local fieldAction = Ui.accessibilityAction("reduceMotion", "cycle")
            for _, op in { "next", "previous", "apply", "keep", "revert" } do
              if Ui.displayModeAction(op) ~= `ui.displayMode.{op}` then
                error("postretro/ui display-mode actions missing")
              end
            end
            function setupLevel(_)
              if type(openAction) ~= "string" or type(fieldAction) ~= "string" then
                error("postretro/ui accessibility action exports missing")
              end
              local light = Postretro.getMapEntities("light", { tag = "wave" })[1]
              return { reactions = {
                Postretro.defineReaction("levelLoad", { sequence = light:pulse({ min = 0, max = 1, periodMs = 1 }) }),
              } }
            end
        "#;
        let manifest = emit_light_membership_manifest(
            source,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("compiler-time postretro/ui exposes accessibility actions");
        assert_eq!(manifest.lights[0].index, 2);
    }

    #[test]
    fn luau_and_typescript_derive_identical_membership() {
        let ts = r#"
            function setupLevel() {
              const light = getMapEntities("light", { tag: "wave" })[0];
              return { reactions: [defineReaction("levelLoad", { sequence: light.colorShift({ values: [{x: 1, y: 0, z: 0}], periodMs: 1000 }) })] };
            }
        "#;
        let luau = r#"
            local Postretro = require("postretro")
            function setupLevel(_ctx)
              local light = Postretro.getMapEntities("light", { tag = "wave" })[1]
              return { reactions = {
                Postretro.defineReaction("levelLoad", { sequence = light:colorShift({ values = {{x = 1, y = 0, z = 0}}, periodMs = 1000 }) }),
              } }
            end
        "#;
        let ts_manifest =
            emit_light_membership_manifest(ts, Path::new("fixture.ts"), Path::new("."), &table())
                .expect("TS evaluates");
        let luau_manifest = emit_light_membership_manifest(
            luau,
            Path::new("fixture.luau"),
            Path::new("."),
            &table(),
        )
        .expect("Luau evaluates");
        assert_eq!(ts_manifest.lights, luau_manifest.lights);
    }
}
