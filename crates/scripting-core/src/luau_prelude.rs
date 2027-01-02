// Luau SDK prelude source and export inventory.
// See: context/lib/scripting.md

use super::error::ScriptError;
use super::luau_virtual_modules::LuauVirtualModuleRegistry;

mod build;

pub(crate) use build::LuauPrelude;
#[cfg(test)]
pub(crate) use build::evaluate_data_script_sdk;
pub use build::evaluate_prelude;

/// Member-handle wrapper modules, evaluated in this order before
/// `map_entities.luau`. Each returns a table whose wrapper function is installed
/// as a temporary global of the same name for `map_entities.luau` to capture as
/// an upvalue, then nil'd out before author code runs. Their verbs live on the
/// handles; none is promoted to a bare global.
/// `(wrapper global, source, sdk/lib-relative path)`.
const MEMBER_WRAPPER_SOURCES: &[(&str, &str, &str)] = &[
    (
        "wrapTeleporterEntity",
        include_str!("../../../sdk/lib/entities/teleporters.luau"),
        "entities/teleporters.luau",
    ),
    (
        "wrapGhostLinkEntity",
        include_str!("../../../sdk/lib/entities/ghost_links.luau"),
        "entities/ghost_links.luau",
    ),
    (
        "wrapLightEntity",
        include_str!("../../../sdk/lib/entities/lights.luau"),
        "entities/lights.luau",
    ),
    (
        "wrapFogVolumeEntity",
        include_str!("../../../sdk/lib/entities/fog_volumes.luau"),
        "entities/fog_volumes.luau",
    ),
    (
        "wrapEmissiveVolumeEntity",
        include_str!("../../../sdk/lib/entities/emissive_volumes.luau"),
        "entities/emissive_volumes.luau",
    ),
    (
        "wrapMoverEntity",
        include_str!("../../../sdk/lib/entities/movers.luau"),
        "entities/movers.luau",
    ),
    (
        "wrapTriggerVolumeEntity",
        include_str!("../../../sdk/lib/entities/triggers.luau"),
        "entities/triggers.luau",
    ),
    (
        "wrapSpawnerEntity",
        include_str!("../../../sdk/lib/entities/spawners.luau"),
        "entities/spawners.luau",
    ),
    (
        "wrapTrapEntity",
        include_str!("../../../sdk/lib/entities/traps.luau"),
        "entities/traps.luau",
    ),
    (
        "wrapAttackPoolEntity",
        include_str!("../../../sdk/lib/entities/attack_pools.luau"),
        "entities/attack_pools.luau",
    ),
    (
        "wrapSeamEntity",
        include_str!("../../../sdk/lib/entities/seams.luau"),
        "entities/seams.luau",
    ),
    (
        "wrapItemSpawnEntity",
        include_str!("../../../sdk/lib/entities/item_spawns.luau"),
        "entities/item_spawns.luau",
    ),
];

/// SDK library prelude — `map_entities.luau` returns `getMapEntities`, which
/// captures the member wrappers above. Embedded at compile time; SDK changes
/// require an engine rebuild.
const MAP_ENTITIES_LUAU_SRC: &str = include_str!("../../../sdk/lib/map_entities.luau");

/// SDK library prelude — `gravity.luau` returns `getGravity` / `setGravity`.
const GRAVITY_LUAU_SRC: &str = include_str!("../../../sdk/lib/gravity.luau");

/// SDK library prelude — `util/keyframes.luau` returns a table whose fields
/// (`timeline`, `sequence`) are destructured into globals.
const KEYFRAMES_LUAU_SRC: &str = include_str!("../../../sdk/lib/util/keyframes.luau");

/// SDK library prelude — `data_script.luau` returns a table of public
/// descriptor builders that are destructured into globals so data-script authors
/// call them by bare name.
/// Pure descriptor builders; no FFI happens until the mod manifest or `setupLevel`
/// returns.
const DATA_SCRIPT_LUAU_SRC: &str = include_str!("../../../sdk/lib/data_script.luau");

/// Part chunks of `data_script.luau`, evaluated in this order before it. Each
/// returns a table whose `builders` the main module merges into its own; the
/// temporary [`DATA_SCRIPT_PARTS_GLOBAL`] bridge carries them (and the shared
/// subject tokens and dispatch params) across chunks and is cleared once the
/// main module returns. `(bridge key, source, sdk/lib-relative path)`.
/// `equipment` comes first: `entityReferences` and `commands` read its
/// builders at load. `transactions` comes after `entityReferences` and
/// `impactEvents`, `playerRequests` after `impactEvents`, and both before
/// `playerEvents` and `reactions`, which read them. Both event chunks come
/// before `commands`, which reads
/// their builders at load.
const DATA_SCRIPT_PART_SOURCES: &[(&str, &str, &str)] = &[
    (
        "equipment",
        include_str!("../../../sdk/lib/data_script/equipment.luau"),
        "data_script/equipment.luau",
    ),
    (
        "entityReferences",
        include_str!("../../../sdk/lib/data_script/entity_references.luau"),
        "data_script/entity_references.luau",
    ),
    (
        "impactEvents",
        include_str!("../../../sdk/lib/data_script/impact_events.luau"),
        "data_script/impact_events.luau",
    ),
    (
        "attackBudget",
        include_str!("../../../sdk/lib/data_script/attack_budget.luau"),
        "data_script/attack_budget.luau",
    ),
    (
        "fists",
        include_str!("../../../sdk/lib/data_script/fists.luau"),
        "data_script/fists.luau",
    ),
    (
        "attacks",
        include_str!("../../../sdk/lib/data_script/attacks.luau"),
        "data_script/attacks.luau",
    ),
    (
        "particles",
        include_str!("../../../sdk/lib/data_script/particles.luau"),
        "data_script/particles.luau",
    ),
    (
        "transactions",
        include_str!("../../../sdk/lib/data_script/transactions.luau"),
        "data_script/transactions.luau",
    ),
    (
        "playerRequests",
        include_str!("../../../sdk/lib/data_script/player_requests.luau"),
        "data_script/player_requests.luau",
    ),
    (
        "playerEvents",
        include_str!("../../../sdk/lib/data_script/player_events.luau"),
        "data_script/player_events.luau",
    ),
    (
        "npcEvents",
        include_str!("../../../sdk/lib/data_script/npc_events.luau"),
        "data_script/npc_events.luau",
    ),
    (
        "commands",
        include_str!("../../../sdk/lib/data_script/commands.luau"),
        "data_script/commands.luau",
    ),
    (
        "reactions",
        include_str!("../../../sdk/lib/data_script/reactions.luau"),
        "data_script/reactions.luau",
    ),
    (
        "triggerEvents",
        include_str!("../../../sdk/lib/data_script/trigger_events.luau"),
        "data_script/trigger_events.luau",
    ),
];
const DATA_SCRIPT_PARTS_GLOBAL: &str = "__postretroDataScriptParts";

/// Sampled strength shapes shared by emissive volumes and material glow.
const GLOW_SHAPES_LUAU_SRC: &str = include_str!("../../../sdk/lib/util/glow_shapes.luau");
const GLOW_SHAPES_GLOBAL: &str = "__postretroGlowShapes";
/// The `glow` builders, one bare global and one root export.
const GLOW_LUAU_SRC: &str = include_str!("../../../sdk/lib/glow.luau");

/// Private identity-map implementation shared by the pure descriptor builders.
const EXPRESSION_REFS_LUAU_SRC: &str = include_str!("../../../sdk/lib/util/expression_refs.luau");
const EXPRESSION_REFS_GLOBAL: &str = "__postretroExpressionRefs";

/// Frozen weapon-action namespace, shared by global and virtual-module exports.
const ACTIVATION_LUAU_SRC: &str = include_str!("../../../sdk/lib/activation.luau");

/// Temporary bridge captured by `data_script.luau` so descriptor arrays retain
/// their sequence shape even when empty. The SDK clears it before author code runs.
const ARRAY_METATABLE_GLOBAL: &str = "__postretroArrayMetatable";

/// SDK library prelude — `runtime.luau` returns the runtime-value builder table,
/// promoted whole to global `runtime`. Pure data assembly: a
/// builder assembles a `RuntimeValue` table and never calls back into Rust.
const RUNTIME_LUAU_SRC: &str = include_str!("../../../sdk/lib/runtime.luau");

/// SDK library prelude — `brain.luau` returns the behavior-graph guard-input
/// sugar (`brain`, `candidate`, `state`). Pure data assembly with no primitive dependency
/// and no ordering constraint: it builds its IR input leaves literally rather
/// than through the `runtime` global.
const BRAIN_LUAU_SRC: &str = include_str!("../../../sdk/lib/brain.luau");

/// SDK library prelude — `ui/reactions.luau` returns state-crossing, system
/// reaction, UI-stack, and text-entry descriptor builders. These are evaluated
/// for the `postretro/ui` virtual module only; Task 1 of the UI SDK split keeps
/// them out of author-visible bare globals and out of `require("postretro")`.
const UI_REACTIONS_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/reactions.luau");

/// SDK library prelude — `ui/widgets.luau` returns widget factories for the
/// `postretro/ui` virtual module. The capitalized `Text`/`Panel`/… constructors
/// are no longer promoted to bare Luau globals.
const UI_WIDGETS_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/widgets.luau");

/// SDK library prelude — `ui/layout.luau` returns container factories for
/// `postretro/ui`; these are no longer promoted to bare Luau globals.
const UI_LAYOUT_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/layout.luau");

/// SDK library prelude — `ui/tree.luau` returns pure UI tree helpers for
/// `postretro/ui`; these are no longer promoted to bare Luau globals.
const UI_TREE_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/tree.luau");

/// SDK library prelude — passive presentation-template authoring for the
/// `postretro/ui` virtual module. These descriptors never become modal trees.
const UI_PRESENTATION_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/presentation.luau");

/// SDK library prelude — `ui/state.luau` returns state-reference helpers plus
/// the presentation-local state namespace for `postretro/ui`. Authoritative
/// helpers are pure descriptor composers; local cell handles remain
/// presentation-only.
const UI_STATE_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/state.luau");

/// SDK library prelude — `ui/theme.luau` returns theme helpers for
/// `postretro/ui`; they are no longer promoted to bare Luau globals.
const UI_THEME_LUAU_SRC: &str = include_str!("../../../sdk/lib/ui/theme.luau");

/// SDK library prelude — `audio.luau` returns the audio subsystem builders for
/// the `postretro/audio` virtual module only: never bare globals, never on
/// `require("postretro")`.
const AUDIO_LUAU_SRC: &str = include_str!("../../../sdk/lib/audio.luau");

/// SDK library prelude — `sky.luau` returns the sky declarations for the
/// `postretro/sky` virtual module only.
const SKY_LUAU_SRC: &str = include_str!("../../../sdk/lib/sky.luau");

/// SDK library prelude — `combat.luau` returns the allegiance builders, verbs
/// and built-in faction names for the `postretro/combat` virtual module only:
/// never bare globals, never on `require("postretro")`.
const COMBAT_LUAU_SRC: &str = include_str!("../../../sdk/lib/combat.luau");

/// SDK library prelude — `game_state.luau` captures the temporary frozen
/// engine-state reference tree bridge and returns `getGameState`.
const GAME_STATE_LUAU_SRC: &str = include_str!("../../../sdk/lib/game_state.luau");

/// Map-member SDK fields lifted to globals after evaluating `map_entities.luau`.
const MAP_ENTITIES_FIELDS: &[&str] = &["getMapEntities", "getMapGroups"];

/// Gravity SDK fields lifted to globals after evaluating `gravity.luau`.
const GRAVITY_FIELDS: &[&str] = &["getGravity", "setGravity"];

/// Keyframe-utility SDK fields lifted to globals after evaluating
/// `util/keyframes.luau`.
const KEYFRAMES_LUAU_FIELDS: &[&str] = &["timeline", "sequence"];

/// Data-script SDK fields lifted to globals after evaluating
/// `data_script.luau`.
/// No lifted name may shadow a Luau builtin
/// (`lifted_globals_never_shadow_a_luau_builtin`).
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

/// UI-reactions SDK fields exported through `require("postretro/ui")`.
/// `onStateCrossing` builds a state-crossing watcher; the
/// rest are system-reaction body constructors that pair with `defineReaction` to
/// emit `playSound` / `rumble` / `flashScreen` / `vignette` / `screenShake`,
/// the UI-stack (`showDialog` /
/// `openMenu` / `closeDialog`) primitives,
/// the text-entry helpers (`openTextEntry` wraps `showDialog` for the engine
/// keyboard; `KEYBOARD_TREE` is its registry name constant), reserved button
/// actions (`CLOSE_DIALOG_ACTION`, `EXIT_TO_DESKTOP_ACTION`,
/// `QUIT_TO_MENU_ACTION`, `OPEN_ACCESSIBILITY_ACTION`, `OPEN_CONTROLS_ACTION`,
/// `accessibilityAction`),
/// and the text-edit
/// reactions (`appendText` / `backspaceText` / `clearText`, M13 Text Entry).
pub(super) const UI_REACTIONS_FIELDS: &[&str] = &[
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
];

/// UI widget-factory SDK fields exported through `require("postretro/ui")`.
/// The capitalized leaf-widget constructors only —
/// `validateBorder` / `resolveReactionName` are internal helpers that
/// `layout.luau` redeclares locally, so they stay off the module table.
const UI_WIDGETS_FIELDS: &[&str] = &[
    "Text", "Panel", "Image", "Spacer", "Glyph", "Button", "Slider", "Bar", "Ring", "Announce",
];

/// UI layout-factory SDK fields exported through `require("postretro/ui")`.
const UI_LAYOUT_FIELDS: &[&str] = &["VStack", "HStack", "Grid"];

/// UI tree SDK fields exported through `require("postretro/ui")`.
const UI_TREE_FIELDS: &[&str] = &["Tree", "defineUiTree"];

/// Passive presentation-template builder exported through `postretro/ui`.
const UI_PRESENTATION_FIELDS: &[&str] = &[
    "definePresentationTemplate",
    "damagedEnemies",
    "assistableTeammates",
    "defineOverlay",
    "fact",
];

/// Data-script impact builder exposed only through `postretro/ui`, not as a
/// root/bare global alongside the ordinary data declarations.
const UI_DATA_SCRIPT_FIELDS: &[&str] = &["present"];

/// UI state-helper SDK fields exported through `require("postretro/ui")`.
const UI_STATE_MODULE_FIELDS: &[&str] = &[
    "bindState",
    "stateEquals",
    "stateCompare",
    "createLocalState",
    "ui",
    "Switch",
    "forEach",
];

/// UI theme-helper SDK fields exported through `require("postretro/ui")`.
const UI_THEME_FIELDS: &[&str] = &["defineTheme", "getDesignTokens"];

/// Engine-state SDK fields lifted to globals after evaluating
/// `game_state.luau`.
const GAME_STATE_FIELDS: &[&str] = &["getGameState"];

/// Behavior-graph guard-input SDK fields lifted to globals after evaluating
/// `brain.luau`.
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

/// Audio SDK fields exported through `require("postretro/audio")`.
const AUDIO_FIELDS: &[&str] = &["setGhostAudio"];

/// Authoritative runtime export names for `require("postretro/audio")`.
pub const POSTRETRO_AUDIO_MODULE_EXPORTS: &[&str] = &["setGhostAudio"];

/// Authoritative runtime export names for `require("postretro/sky")`: the
/// whole of `sky.luau`'s table.
pub const POSTRETRO_SKY_MODULE_EXPORTS: &[&str] = &[
    "defineSky",
    "defineSkyLayer",
    "defineSkyControl",
    "overheadLayer",
    "horizonLayer",
    "drivenBy",
    "streak",
    "blink",
];

/// Authoritative runtime export names for `require("postretro/combat")`: the
/// whole of `combat.luau`'s table.
pub const POSTRETRO_COMBAT_MODULE_EXPORTS: &[&str] = &[
    "playerFaction",
    "defaultEnemyFaction",
    "defineFaction",
    "sentiment",
    "friendlyFire",
    "setSentiment",
    "adjustSentiment",
    "setFriendlyFire",
];

/// Authoritative runtime export names for `require("postretro/ui")`.
pub const POSTRETRO_UI_MODULE_EXPORTS: &[&str] = &[
    "Text",
    "Panel",
    "Image",
    "Spacer",
    "Glyph",
    "Button",
    "Slider",
    "Bar",
    "Ring",
    "Announce",
    "VStack",
    "HStack",
    "Grid",
    "Tree",
    "defineUiTree",
    "definePresentationTemplate",
    "damagedEnemies",
    "assistableTeammates",
    "defineOverlay",
    "fact",
    "present",
    "getGameState",
    "bindState",
    "stateEquals",
    "stateCompare",
    "createLocalState",
    "ui",
    "Switch",
    "forEach",
    "defineTheme",
    "getDesignTokens",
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
];

/// Authoritative runtime export names for `require("postretro")`.
pub const POSTRETRO_ROOT_MODULE_EXPORTS: &[&str] = &[
    "runtime",
    "activation",
    "glow",
    "getMapEntities",
    "getMapGroups",
    "getGravity",
    "setGravity",
    "getGameState",
    "timeline",
    "sequence",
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

#[cfg(test)]
mod tests {
    use mlua::{Lua, LuaSerdeExt as _, Table};

    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn data_script_export_inventory_matches_returned_sdk_fields() {
        let lua = Lua::new();
        let expression_refs: Table = lua.load(EXPRESSION_REFS_LUAU_SRC).eval().unwrap();
        lua.globals()
            .set(EXPRESSION_REFS_GLOBAL, expression_refs)
            .unwrap();
        let sdk = evaluate_data_script_sdk(&lua).expect("data-script SDK must evaluate");

        let actual = sdk
            .pairs::<String, mlua::Value>()
            .map(|entry| entry.map(|(field, _)| field))
            .collect::<Result<BTreeSet<_>, _>>()
            .expect("data-script SDK fields must be string-keyed");
        let expected = DATA_SCRIPT_FIELDS
            .iter()
            .chain(UI_DATA_SCRIPT_FIELDS.iter())
            .map(|field| (*field).to_string())
            .collect::<BTreeSet<_>>();

        assert_eq!(
            actual, expected,
            "every data-script builder must be inventoried; UI-only builders remain available only through `require(\"postretro/ui\")`"
        );
    }

    #[test]
    fn activation_global_and_module_share_refs_and_hide_private_bridge() {
        let lua = Lua::new();
        let modules = LuauVirtualModuleRegistry::new();
        evaluate_prelude(&lua, Some(&modules)).expect("SDK prelude must evaluate");
        lua.globals()
            .set("Postretro", modules.get("postretro").unwrap())
            .unwrap();
        let steps: Table = lua
            .load(
                r#"
                assert(__postretroExpressionRefs == nil)
                assert(activation == Postretro.activation)
                local direct = Postretro.activation.shot({ scale = { damage = Postretro.activation.charge } })
                local fluent = activation.shot({ scale = { damage = activation.charge:times(9):plus(1) } })
                local lifted = activation.shot({ scale = { resourceCost = fromRuntime.number({ op = "input", name = "charge" }):plus(1) } })
                return { direct, fluent, lifted, activation.wait(80) }
                "#,
            )
            .eval()
            .expect("activation builders must share the fluent lowering map");
        let value: serde_json::Value = lua.from_value(mlua::Value::Table(steps)).unwrap();
        assert_eq!(
            value[0]["scale"]["damage"],
            serde_json::json!({ "op": "input", "name": "charge" })
        );
        assert_eq!(value[1]["scale"]["damage"]["a"]["op"], "mul");
        assert_eq!(value[1]["scale"]["damage"]["b"]["value"], 1);
        assert_eq!(value[2]["scale"]["resourceCost"]["op"], "add");
        assert_eq!(
            value[3],
            serde_json::json!({ "kind": "wait", "durationMs": 80 })
        );
    }

    // A lifted bare global that shadowed a Luau builtin (`select`, `type`, ...)
    // would silently break author code and the SDK chunks that call it.
    #[test]
    fn lifted_globals_never_shadow_a_luau_builtin() {
        let lua = Lua::new();
        let builtins = lua.globals();
        let lifted = ["runtime", "activation", "glow"]
            .into_iter()
            .chain(MAP_ENTITIES_FIELDS.iter().copied())
            .chain(GRAVITY_FIELDS.iter().copied())
            .chain(GAME_STATE_FIELDS.iter().copied())
            .chain(BRAIN_LUAU_FIELDS.iter().copied())
            .chain(KEYFRAMES_LUAU_FIELDS.iter().copied())
            .chain(DATA_SCRIPT_FIELDS.iter().copied());
        for name in lifted {
            let existing: mlua::Value = builtins.get(name).expect("global lookup");
            assert!(
                existing.is_nil(),
                "lifted SDK global `{name}` shadows a Luau builtin"
            );
        }
    }

    #[test]
    fn audio_module_export_inventory_matches_the_evaluated_module() {
        let lua = Lua::new();
        let modules = LuauVirtualModuleRegistry::new();
        evaluate_prelude(&lua, Some(&modules)).expect("SDK prelude must evaluate");
        let audio = modules
            .get("postretro/audio")
            .expect("postretro/audio is registered");
        let actual = audio
            .pairs::<String, mlua::Value>()
            .map(|entry| entry.map(|(field, _)| field))
            .collect::<Result<BTreeSet<_>, _>>()
            .expect("string-keyed module");
        let expected = POSTRETRO_AUDIO_MODULE_EXPORTS
            .iter()
            .map(|field| (*field).to_string())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
        assert_eq!(
            AUDIO_FIELDS, POSTRETRO_AUDIO_MODULE_EXPORTS,
            "the composed fields are the declared inventory"
        );
        let bare: mlua::Value = lua.globals().get("setGhostAudio").unwrap();
        assert!(bare.is_nil(), "setGhostAudio is never a bare global");
    }

    // The allegiance names resolve from `postretro/combat` only; they
    // are not bare globals and not on the root or UI module.
    #[test]
    fn combat_module_export_inventory_matches_the_evaluated_module() {
        let lua = Lua::new();
        let modules = LuauVirtualModuleRegistry::new();
        evaluate_prelude(&lua, Some(&modules)).expect("SDK prelude must evaluate");
        let combat = modules
            .get("postretro/combat")
            .expect("postretro/combat is registered");
        let actual = combat
            .pairs::<String, mlua::Value>()
            .map(|entry| entry.map(|(field, _)| field))
            .collect::<Result<BTreeSet<_>, _>>()
            .expect("string-keyed module");
        let expected = POSTRETRO_COMBAT_MODULE_EXPORTS
            .iter()
            .map(|field| (*field).to_string())
            .collect::<BTreeSet<_>>();
        assert_eq!(actual, expected);
        let root = modules.get("postretro").unwrap();
        let ui = modules.get("postretro/ui").unwrap();
        for name in POSTRETRO_COMBAT_MODULE_EXPORTS {
            let bare: mlua::Value = lua.globals().get(*name).unwrap();
            assert!(bare.is_nil(), "`{name}` is never a bare global");
            for (module, table) in [("postretro", &root), ("postretro/ui", &ui)] {
                let field: mlua::Value = table.get(*name).unwrap();
                assert!(field.is_nil(), "`{module}` must not export `{name}`");
            }
        }
    }

    #[test]
    fn root_module_export_inventory_matches_composed_runtime_fields() {
        let expected = ["runtime", "activation", "glow"]
            .into_iter()
            .chain(MAP_ENTITIES_FIELDS.iter().copied())
            .chain(GRAVITY_FIELDS.iter().copied())
            .chain(GAME_STATE_FIELDS.iter().copied())
            .chain(BRAIN_LUAU_FIELDS.iter().copied())
            .chain(KEYFRAMES_LUAU_FIELDS.iter().copied())
            .chain(DATA_SCRIPT_FIELDS.iter().copied())
            .collect::<BTreeSet<_>>();
        let actual = POSTRETRO_ROOT_MODULE_EXPORTS
            .iter()
            .copied()
            .collect::<BTreeSet<_>>();

        assert_eq!(
            actual, expected,
            "the generated root-module type inventory must match the runtime module composition"
        );
    }
}
