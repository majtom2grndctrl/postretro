// Switches of an NPC whose speed is a literal, its own state or a global slot,
// through whole ticks with the real AI: script and graph starts, a re-target, a
// re-select, and a speed an impact policy rewrites.
// See: context/lib/scripting.md §11 (Adopters) · context/lib/entity_model.md §7c

use postretro_entities::components::health::{
    DamageContext, DamageProducer, apply_damage_with_context,
};
use postretro_entities::{NpcEquipmentRequest, NpcEquipmentRequestKind, NpcEquipmentSwitchPhase};
use postretro_foundation::DamagePayload;

use super::action_timing_tests::{Host, passes, weapon};
use super::*;
use crate::impact_policy::ImpactPolicyRuntime;

/// A guard at rest, carrying the player's `rifle` in hand and its `shotgun`.
pub(super) fn guard(weapon_speed: Option<WeaponSpeedDescriptor>) -> EntityTypeDescriptor {
    guard_with(
        weapon_speed,
        json!({
            "initial": "idle", "moveSpeed": 1,
            "activities": {"idle": {"animation": "idle", "motion": "hold"}},
            "transitions": {},
        }),
    )
}

fn guard_with(
    weapon_speed: Option<WeaponSpeedDescriptor>,
    behavior: serde_json::Value,
) -> EntityTypeDescriptor {
    let mut descriptor = npc("guard", weapon_speed);
    descriptor.behavior = Some(serde_json::from_value(behavior).unwrap());
    descriptor.health = Some(serde_json::from_value(json!({"max": 100})).unwrap());
    descriptor.equipment = Some(
        serde_json::from_value(json!([
            {"set": {"name": "kit", "weapons": ["rifle", "shotgun"], "wield": "rifle"}},
        ]))
        .unwrap(),
    );
    descriptor
}

/// A host whose player stands by while `guard` acts, and the guard.
fn post(guard: EntityTypeDescriptor) -> (Host, EntityId) {
    let host = Host::with(
        None,
        &[
            weapon("rifle", [300, 400, 1000], "magazine"),
            weapon("shotgun", [200, 260, 1000], "magazine"),
        ],
        vec![guard],
    );
    let id = spawn_npc(&host.ctx, "guard");
    (host, id)
}

fn wield(host: &Host, id: EntityId, weapon: &str) {
    host.ctx
        .registry
        .borrow_mut()
        .queue_npc_equipment_request(NpcEquipmentRequest {
            subjects: vec![id],
            kind: NpcEquipmentRequestKind::Wield {
                weapon: weapon.to_string(),
            },
        });
}

fn hand(host: &Host, id: EntityId) -> String {
    let registry = host.ctx.registry.borrow();
    let equipment = registry.npc_equipment(id).unwrap();
    equipment.items().wielded_weapon.clone().unwrap()
}

fn phase(host: &Host, id: EntityId) -> Option<NpcEquipmentSwitchPhase> {
    let registry = host.ctx.registry.borrow();
    let equipment = registry.npc_equipment(id).unwrap();
    equipment.switch().map(|switch| switch.phase)
}

/// Run the switch to `weapon` that starts on the next tick: the ticks its
/// lower and raise took.
pub(super) fn npc_switch(host: &mut Host, id: EntityId, weapon: &str) -> [u32; 2] {
    let mut ticks = [0; 2];
    while hand(host, id) != weapon {
        host.idle(1);
        ticks[0] += 1;
        assert!(ticks[0] < 2000, "the hand never changes");
    }
    while phase(host, id).is_some() {
        host.idle(1);
        ticks[1] += 1;
        assert!(ticks[1] < 2000, "the raise never ends");
    }
    ticks
}

#[test]
fn npc_switch_follows_seeded_then_written_state() {
    let tolerance = || expr(input(&format!("@state.{ARCHETYPE_TOLERANCE_STATE_FIELD}")));
    let mut descriptor = guard(speeds(Some(tolerance()), None));
    descriptor.tolerance = Some(0.5);
    let (mut host, id) = post(descriptor);
    let mut policy = ImpactPolicyRuntime::new(host.ctx.clone());
    policy.replace_global_events(vec![postretro_entities::ImpactEventDescriptor {
        id: "rattled".to_string(),
        is_override: false,
        levels: Vec::new(),
        filter_tag: Some("guard".to_string()),
        policy: vec![json!({
            "primitive": "setState",
            "target": "@impact.target",
            "args": {
                "name": ARCHETYPE_TOLERANCE_STATE_FIELD,
                "value": {"op": "const", "value": 2.0},
            },
        })],
    }]);
    host.ctx
        .registry
        .borrow_mut()
        .set_tags(id, vec!["guard".to_string()])
        .unwrap();

    wield(&host, id, "shotgun");
    assert_eq!(
        npc_switch(&mut host, id, "shotgun"),
        [passes(600), passes(520)],
        "seeded at spawn"
    );

    // The hit lands mid-lower: that switch keeps both its durations.
    wield(&host, id, "rifle");
    host.idle(2);
    apply_damage_with_context(
        &mut host.ctx.registry.borrow_mut(),
        id,
        &DamagePayload {
            amount: 1.0,
            ..Default::default()
        },
        DamageContext::new("weapon-speed-test", DamageProducer::InTick),
    );
    host.tick_with(
        Default::default(),
        |_| {},
        |registry| policy.evaluate_pending_in_registry(registry),
    );
    assert_eq!(read(&host.ctx, id).0, 2.0, "the policy wrote the state");
    let [lower, raise] = npc_switch(&mut host, id, "rifle");
    assert_eq!([lower + 3, raise], [passes(400), passes(800)]);

    wield(&host, id, "shotgun");
    assert_eq!(
        npc_switch(&mut host, id, "shotgun"),
        [passes(150), passes(130)],
        "its next switch"
    );
}

#[test]
fn a_graph_wield_and_a_scripted_one_take_the_same_speed() {
    let draws = json!({
        "initial": "idle", "moveSpeed": 1,
        "activities": {
            "idle": {"animation": "idle", "motion": "hold"},
            "draw": {
                "animation": "draw", "motion": "hold", "action": {"wield": "shotgun"},
            },
        },
        "transitions": {"idle": [{"to": "draw", "when": {"op": "const", "value": true}}]},
    });
    let speed = || speeds(Some(lit(4.0)), None);
    let (mut host, id) = post(guard_with(speed(), draws));
    let graph = npc_switch(&mut host, id, "shotgun");
    let (mut host, id) = post(guard(speed()));
    wield(&host, id, "shotgun");
    assert_eq!(npc_switch(&mut host, id, "shotgun"), graph);
    assert_eq!(graph, [passes(75), passes(65)]);
}

#[test]
fn an_npc_retarget_keeps_the_lower_and_raises_at_the_new_speed() {
    let mut descriptor = guard(speeds(Some(expr(input("tune.speed"))), None));
    descriptor.equipment = Some(
        serde_json::from_value(json!([
            {"set": {"name": "kit", "weapons": ["rifle", "shotgun", "pistol"], "wield": "rifle"}},
        ]))
        .unwrap(),
    );
    let mut host = Host::with(
        None,
        &[
            weapon("rifle", [300, 400, 1000], "magazine"),
            weapon("shotgun", [200, 260, 1000], "magazine"),
            weapon("pistol", [900, 800, 1000], "magazine"),
        ],
        vec![descriptor],
    );
    let id = spawn_npc(&host.ctx, "guard");
    wield(&host, id, "shotgun");
    host.idle(3);
    set_global(&host.ctx, "tune.speed", 4.0);
    wield(&host, id, "pistol");
    let [lower, raise] = npc_switch(&mut host, id, "pistol");
    assert_eq!([lower + 3, raise], [passes(300), passes(200)]);
}

// Regression guard: asking for the running target or, once it is up, the weapon
// in hand again is no new press, so it reads no speed.
#[test]
fn an_npc_reselecting_its_weapon_changes_no_latch() {
    let (mut host, id) = post(guard(speeds(Some(expr(input("tune.speed"))), None)));
    wield(&host, id, "shotgun");
    host.idle(3);
    set_global(&host.ctx, "tune.speed", 4.0);
    wield(&host, id, "shotgun");
    let [lower, raise] = npc_switch(&mut host, id, "shotgun");
    assert_eq!([lower + 3, raise], [passes(300), passes(260)]);

    // Its next switch does: 200 and 400 ms at speed 4. The raise it owes is
    // latched, so the weapon it is raising changes nothing either.
    wield(&host, id, "rifle");
    while hand(&host, id) != "rifle" {
        host.idle(1);
    }
    host.idle(1);
    set_global(&host.ctx, "tune.speed", 0.5);
    wield(&host, id, "rifle");
    let [lower, raise] = npc_switch(&mut host, id, "rifle");
    assert_eq!([lower, raise + 1], [0, passes(100)]);
}
