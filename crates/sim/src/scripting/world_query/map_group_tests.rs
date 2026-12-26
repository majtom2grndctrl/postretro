// The member query within one map group, and map groups found by name.
// See: context/lib/scripting.md §12 (Entity addressing)

use postretro_entities::registry::{MapGroup, MapGroups};
use postretro_entities::{
    TriggerActivation, TriggerCommand, TriggerFireMode, TriggerVolumeComponent,
};
use postretro_scripting_core::level_data_context::LevelDataContext;
use postretro_scripting_core::runtime::{ScriptRuntime, ScriptRuntimeConfig};

use super::*;
use crate::scripting::entity_world_primitives::register_world_primitives;

/// Two dart traps in the open, a third in a room with a plate of its own, and
/// a plate in no group.
struct Traps {
    ctx: ScriptCtx,
    plates: [u32; 5],
}

fn traps() -> Traps {
    let ctx = ScriptCtx::new();
    let plates = {
        let mut reg = ctx.registry.borrow_mut();
        let plates: [EntityId; 5] = std::array::from_fn(|index| {
            let id = reg.spawn(Transform::default());
            reg.set_component(
                id,
                TriggerVolumeComponent::new(
                    TriggerActivation::Touch,
                    String::new(),
                    String::new(),
                    String::new(),
                    TriggerCommand::Start,
                    TriggerFireMode::Multiple,
                    0.0,
                    false,
                ),
            )
            .unwrap();
            let tag = if index == 1 { "spare" } else { "plate" };
            reg.set_tags(id, vec![tag.to_owned()]).unwrap();
            id
        });
        let group = |name: &str, parent| MapGroup {
            name: name.to_owned(),
            parent,
        };
        let mut groups = MapGroups::new(vec![
            group("dart_trap", None),
            group("dart_trap", None),
            group("room", None),
            group("dart_trap", Some(2)),
            group("", None),
        ]);
        for (plate, group) in plates.iter().zip([0, 1, 2, 3]) {
            groups.assign(*plate, group);
        }
        reg.set_map_groups(groups);
        plates.map(EntityId::to_raw)
    };
    Traps { ctx, plates }
}

fn primitives(ctx: &ScriptCtx) -> PrimitiveRegistry {
    let mut registry = PrimitiveRegistry::new();
    light::register_light_entity_primitives(&mut registry, ctx.clone());
    register_world_primitives(&mut registry, ctx.clone());
    registry
}

fn quickjs(ctx: &ScriptCtx, source: &str) -> String {
    let registry = primitives(ctx);
    let runtime = rquickjs::Runtime::new().unwrap();
    let context = rquickjs::Context::full(&runtime).unwrap();
    context.with(|qjs| {
        for primitive in registry.iter() {
            (primitive.quickjs_installer)(&qjs).unwrap();
        }
        postretro_scripting_core::quickjs::evaluate_prelude(&qjs).unwrap();
        qjs.eval(source).unwrap()
    })
}

fn luau(ctx: &ScriptCtx, source: &str) -> mlua::Result<String> {
    let registry = primitives(ctx);
    let lua = mlua::Lua::new();
    for primitive in registry.iter() {
        (primitive.luau_installer)(&lua).unwrap();
    }
    postretro_scripting_core::luau_prelude::evaluate_prelude(&lua, None).unwrap();
    lua.load(source).eval()
}

/// Each group named `name`, as the ids of its members, `,` between members and
/// `|` between groups: in both languages, which must agree.
fn plates_by_group(ctx: &ScriptCtx, name: &str, tag: Option<&str>) -> String {
    let _level = LevelDataContext::enter();
    let (ts_filter, luau_filter) = match tag {
        Some(tag) => (
            format!(r#", {{ tag: "{tag}" }}"#),
            format!(r#", {{ tag = "{tag}" }}"#),
        ),
        None => Default::default(),
    };
    let ts = quickjs(
        ctx,
        &format!(
            r#"getMapGroups("{name}")
                .map((g) => g.getMapEntities("trigger"{ts_filter}).map((t) => t.id).join(","))
                .join("|")"#
        ),
    );
    let luau = luau(
        ctx,
        &format!(
            r#"
            local groups = {{}}
            for i, group in ipairs(getMapGroups("{name}")) do
              local ids = {{}}
              for j, plate in ipairs(group:getMapEntities("trigger"{luau_filter})) do
                ids[j] = string.format("%d", plate.id)
              end
              groups[i] = table.concat(ids, ",")
            end
            return table.concat(groups, "|")
            "#
        ),
    )
    .unwrap();
    assert_eq!(ts, luau, "`{name}` {tag:?}");
    ts
}

#[test]
fn a_map_group_answers_for_what_stands_inside_it_and_nothing_else() {
    let Traps { ctx, plates } = traps();
    let [first, second, in_room, nested, _loose] = plates;
    assert_eq!(
        plates_by_group(&ctx, "dart_trap", None),
        format!("{first}|{second}|{nested}"),
        "map order, the nested one included"
    );
    assert_eq!(
        plates_by_group(&ctx, "dart_trap", Some("plate")),
        format!("{first}||{nested}"),
        "a tag narrows a group without dropping it"
    );
    assert_eq!(
        plates_by_group(&ctx, "room", None),
        format!("{in_room},{nested}"),
        "a room reaches the trap inside it"
    );
}

#[test]
fn a_name_no_map_group_has_finds_nothing() {
    let Traps { ctx, .. } = traps();
    for name in ["dart_traps", "Unnamed", ""] {
        assert_eq!(plates_by_group(&ctx, name, None), "", "`{name}`");
    }
}

#[test]
fn a_map_group_has_its_id_and_its_query_and_rejects_an_unknown_kind() {
    let Traps { ctx, .. } = traps();
    let _level = LevelDataContext::enter();
    assert_eq!(
        quickjs(
            &ctx,
            r#"Object.keys(getMapGroups("room")[0]).sort().join()"#
        ),
        "getMapEntities,id"
    );
    let ts = quickjs(
        &ctx,
        r#"(() => {
            try { getMapGroups("room")[0].getMapEntities("npc"); } catch (e) { return String(e); }
            return "no-throw";
        })()"#,
    );
    let luau = luau(
        &ctx,
        r#"return getMapGroups("room")[1]:getMapEntities("npc")"#,
    )
    .unwrap_err()
    .to_string();
    for error in [ts, luau] {
        assert!(
            error.contains("getMapEntities: unknown kind \"npc\""),
            "{error}"
        );
    }
}

/// A script that takes the first of an empty result stops there, rather than
/// asking the whole map.
#[test]
fn the_first_of_no_map_groups_cannot_be_asked_for_its_entities() {
    let Traps { ctx, .. } = traps();
    let _level = LevelDataContext::enter();
    let ts = quickjs(
        &ctx,
        r#"(() => {
            try { getMapGroups("renamed")[0].getMapEntities("trigger"); } catch (e) { return "threw"; }
            return "no-throw";
        })()"#,
    );
    assert_eq!(ts, "threw");
    luau(
        &ctx,
        r#"return getMapGroups("renamed")[1]:getMapEntities("trigger")"#,
    )
    .unwrap_err();
}

#[test]
fn a_name_that_is_no_string_is_refused_in_both_languages() {
    let Traps { ctx, .. } = traps();
    let _level = LevelDataContext::enter();
    let ts = quickjs(
        &ctx,
        r#"(() => {
            try { getMapGroups(5); } catch (e) { return "threw"; }
            return "no-throw";
        })()"#,
    );
    assert_eq!(ts, "threw");
    let error = luau(&ctx, "return getMapGroups(5)").unwrap_err();
    assert!(
        error.to_string().contains("must be a string, got number"),
        "{error}"
    );
}

#[test]
fn get_map_groups_raises_in_a_mod_start_script() {
    let Traps { ctx, .. } = traps();
    let primitives = primitives(&ctx);
    for (file, source) in [
        (
            "start-script.js",
            r#"getMapGroups("room");
               globalThis.__postretroModManifest = { name: "m", id: "m", version: "1" };"#,
        ),
        (
            "start-script.luau",
            r#"getMapGroups("room")
               return { name = "m", id = "m", version = "1" }"#,
        ),
    ] {
        let mod_root = tempfile::tempdir().unwrap();
        std::fs::write(mod_root.path().join(file), source).unwrap();
        let error = ScriptRuntime::new(&primitives, &ScriptRuntimeConfig::default(), &ctx)
            .unwrap()
            .run_mod_init(mod_root.path())
            .expect_err("a start script has no level to query");
        assert!(
            error.to_string().contains("getMapGroups"),
            "{file}: {error}"
        );
    }
}
