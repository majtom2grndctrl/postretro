// What a script's reads answer while the registry hides entities from them.
// See: context/lib/boot_sequence.md §3 (Swap in parts)

use std::collections::{HashMap, HashSet};

use postretro_entities::components::light::LightComponent;
use postretro_entities::registry::{MapGroup, MapGroups};
use postretro_foundation::{FalloffKind, ProjectileLight};

use super::*;
use crate::scripting::entity_world_primitives::{entity_exists, get_entity_property};

/// Three lights in one map group, each with an authored key.
fn lights(ctx: &ScriptCtx) -> [EntityId; 3] {
    let mut registry = ctx.registry.borrow_mut();
    let light = ProjectileLight {
        color: [1.0; 3],
        intensity: 1.0,
        falloff_range: 4.0,
        falloff_model: FalloffKind::Linear,
        follow_glow: false,
    };
    let ids: [EntityId; 3] = std::array::from_fn(|_| {
        let id = registry.spawn(Transform::default());
        registry
            .set_component(id, LightComponent::for_projectile([0.0; 3], &light))
            .unwrap();
        registry
            .set_map_kvps(id, HashMap::from([("mark".to_string(), "lit".to_string())]))
            .unwrap();
        id
    });
    let mut groups = MapGroups::new(vec![MapGroup {
        name: "row".to_string(),
        parent: None,
    }]);
    for id in ids {
        groups.assign(id, 0);
    }
    registry.set_map_groups(groups);
    ids
}

fn answered(ctx: &ScriptCtx, component: &str, map_group: Option<u32>) -> Vec<u64> {
    let filter = WorldQueryFilterInput {
        component: component.to_string(),
        tag: None,
        map_group,
    };
    let answer = world_query(ctx, &filter).unwrap();
    let members = answer.as_array().unwrap();
    members
        .iter()
        .map(|it| it["id"].as_u64().unwrap())
        .collect()
}

#[test]
fn a_hidden_entity_answers_no_script_read_and_every_other() {
    let ctx = ScriptCtx::new();
    let [first, hidden, last] = lights(&ctx);
    let raw =
        |ids: &[EntityId]| -> Vec<u64> { ids.iter().map(|id| u64::from(id.to_raw())).collect() };
    let reads = |expected: &[EntityId]| {
        for component in ["light", "transform"] {
            for group in [None, Some(0)] {
                assert_eq!(
                    answered(&ctx, component, group),
                    raw(expected),
                    "{component} in {group:?}"
                );
            }
        }
    };
    reads(&[first, hidden, last]);

    ctx.registry
        .borrow_mut()
        .hide_from_scripts(HashSet::from([hidden]));
    reads(&[first, last]);
    assert!(!entity_exists(&ctx, hidden).unwrap());
    assert!(get_entity_property(&ctx, hidden, "mark").is_err());
    assert!(entity_exists(&ctx, first).unwrap());
    assert_eq!(
        get_entity_property(&ctx, first, "mark").unwrap().as_deref(),
        Some("lit")
    );
    {
        let registry = ctx.registry.borrow();
        assert!(registry.exists(hidden), "the game still has it");
        let lit = registry.iter_with_kind(ComponentKind::Light).count();
        assert_eq!(lit, 3);
    }

    ctx.registry.borrow_mut().hide_from_scripts(HashSet::new());
    reads(&[first, hidden, last]);
}

// The slot's next tenant is another entity, in another level.
#[test]
fn an_unload_hides_nothing_any_more() {
    let ctx = ScriptCtx::new();
    let ids = lights(&ctx);
    let mut registry = ctx.registry.borrow_mut();
    registry.hide_from_scripts(HashSet::from(ids));
    registry.clear_for_level_unload();
    assert!(ids.iter().all(|id| !registry.is_hidden_from_scripts(*id)));
}
