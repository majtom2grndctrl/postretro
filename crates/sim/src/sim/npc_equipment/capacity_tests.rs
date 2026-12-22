// Runtime equip over a worn layer override that a reload kept on a base now
// authored as an expression.
// See: context/lib/scripting.md §12 (Equipment steps)

use super::*;
use crate::scripting::builtins::data_archetype_test_fixtures::{
    behavior_enemy_descriptor, materialize_equipment_fixture, placement,
};
use crate::sim::defense_parameter_tests::{expr, health, hit, input, layer, lit, session, shield};
use postretro_entities::NpcEquipmentRequest;
use serde_json::json;

/// `guard` with one `shield` layer of base `capacity`. Set `worn` overrides
/// the layer to 40 when `worn_override`; set `plain` never does.
fn guard(capacity: NumberOrIr, worn_override: bool) -> EntityTypeDescriptor {
    let mut guard = behavior_enemy_descriptor("guard");
    guard.mesh = None;
    guard.health = Some(health(vec![layer(capacity)]));
    let worn = if worn_override {
        json!([{"layer":"shield","capacity":40}])
    } else {
        json!([])
    };
    guard.equipment = Some(
        serde_json::from_value(json!([
            {"set":{"name":"worn","weapons":[],"layers":worn}},
            {"set":{"name":"plain","weapons":[]}}
        ]))
        .unwrap(),
    );
    guard
}

// Regression: the equip kept the dropped override's capacity through the
// apply tick, and the next tick's evaluation changed it without a fill.
#[test]
fn npc_equipment_equip_dropping_worn_override_over_expression_base_fills_before_apply_tick_hit() {
    // The bound parameters are the reloaded ones: `shield` reads `tune.cap`.
    let ctx = session(vec![(
        "guard",
        false,
        health(vec![layer(expr(input("tune.cap")))]),
    )]);
    let id = {
        let mut registry = ctx.registry.borrow_mut();
        let entity = placement(
            "guard",
            &[("equipment", "worn"), ("enabled_on_spawn", "true")],
        );
        materialize_equipment_fixture(
            &mut registry,
            &guard(lit(10.0), true),
            &entity,
            &BTreeSet::new(),
        )
    };
    assert_eq!(shield(&ctx, id), (40.0, 40.0), "the worn override wins");
    hit(&ctx, id, 15.0, None);
    assert_eq!(shield(&ctx, id), (25.0, 40.0));
    // The reload dropped the set's override; the live instance still wears it.
    let reloaded = [guard(expr(input("tune.cap")), false)];
    {
        let mut registry = ctx.registry.borrow_mut();
        registry.queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![id],
            kind: NpcEquipmentRequestKind::Equip {
                set: "plain".into(),
            },
        });
        apply_requests(&mut registry, &reloaded);
        let items = registry.npc_equipment(id).unwrap().items();
        assert!(items.layer_capacities.is_empty());
    }
    assert_eq!(
        shield(&ctx, id),
        (100.0, 100.0),
        "the expression capacity arrives full at apply"
    );
    hit(&ctx, id, 10.0, None);
    assert_eq!(
        shield(&ctx, id),
        (90.0, 100.0),
        "a hit on the apply tick drains the post-equip stack"
    );
}
