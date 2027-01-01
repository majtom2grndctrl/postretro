// Target-addressed health grants and the `@impact.damageScale` fact: a mend
// hit heals what it hits through the grant chokepoint, and target ammo and
// layer grants still refuse at bind.
// See: context/lib/scripting.md §2 (Impact-policy evaluation, Allegiance in policies), §10.8

use super::tests::{evaluate_pending, event, input, number, source, target};
use super::*;
use crate::grant::{GrantHealthArgs, dispatch_health};
use crate::life_state_commands::{set_life_state, tests::install_states};
use crate::player_events::tests::World;
use log::Level;
use postretro_entities::components::ammo_reserve::AmmoReserve;
use postretro_entities::components::health::{
    DamageContext, HealthComponent, apply_damage_with_context,
};
use postretro_foundation::{DamagePayload, PlayerMovementComponent, Seat};
use postretro_test_log_capture::LogCapture;
use serde_json::json;

fn target_grant_health(amount: Value) -> Value {
    json!({
        "primitive": "grantHealth",
        "target": IMPACT_TARGET_TOKEN,
        "args": { "amount": amount },
    })
}

fn set_state(name: &str, value: Value) -> Value {
    json!({
        "primitive": "setState",
        "target": IMPACT_TARGET_TOKEN,
        "args": { "name": name, "value": value },
    })
}

/// The brief's mend policy: a hit the row registers but scales to nothing
/// heals the target by the hit's amount.
fn mending(tag: &str) -> ImpactEventDescriptor {
    event(
        "mending",
        tag,
        vec![json!({
            "when": { "op": "eq", "a": input("@impact.damageScale"), "b": number(0.0) },
            "do": [target_grant_health(input("@impact.raw"))],
        })],
    )
}

/// A hit of `raw` points the friendly-fire row scales by `scale`.
fn strike(ctx: &ScriptCtx, target: EntityId, attacker: Option<EntityId>, raw: f32, scale: f32) {
    let mut context = DamageContext::new("target-grant-test", DamageProducer::InTick);
    context.attacker = attacker;
    context.damage_scale = scale;
    apply_damage_with_context(
        &mut ctx.registry.borrow_mut(),
        target,
        &DamagePayload {
            amount: raw,
            ..Default::default()
        },
        context,
    );
}

fn health(ctx: &ScriptCtx, entity: EntityId) -> HealthComponent {
    ctx.registry
        .borrow()
        .get_component::<HealthComponent>(entity)
        .expect("entity has health")
        .clone()
}

fn set_health(ctx: &ScriptCtx, entity: EntityId, current: f32, death_handled: bool) {
    let mut component = health(ctx, entity);
    component.current = current;
    component.death_handled = death_handled;
    ctx.registry
        .borrow_mut()
        .set_component(entity, component)
        .unwrap();
}

fn state(ctx: &ScriptCtx, entity: EntityId, name: &str) -> f32 {
    ctx.registry
        .borrow()
        .get_component::<EntityStateComponent>(entity)
        .expect("entity has state")
        .get(name)
}

fn movement(ctx: &ScriptCtx, pawn: EntityId) -> PlayerMovementComponent {
    ctx.registry
        .borrow()
        .get_component::<PlayerMovementComponent>(pawn)
        .expect("player pawn")
        .clone()
}

#[test]
fn damage_scale_fact_reads_the_row_scale_and_raw_stays_before_it() {
    let ctx = ScriptCtx::new();
    let drone = target(&ctx, &["drone"]);
    let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
    runtime.replace_global_events(vec![event(
        "facts",
        "drone",
        vec![
            set_state("scale", input("@impact.damageScale")),
            set_state("raw", input("@impact.raw")),
            set_state("amount", input("@impact.amount")),
        ],
    )]);

    for (scale, amount) in [(1.0, 20.0), (0.5, 10.0), (0.0, 0.0)] {
        strike(&ctx, drone, None, 20.0, scale);
        evaluate_pending(&ctx, &mut runtime);
        assert_eq!(state(&ctx, drone, "scale"), scale);
        assert_eq!(
            state(&ctx, drone, "raw"),
            20.0,
            "raw is the amount before the row"
        );
        assert_eq!(state(&ctx, drone, "amount"), amount);
    }
}

#[test]
fn target_grant_health_heals_the_hit_entity_by_raw_and_clamps() {
    let ctx = ScriptCtx::new();
    let drone = target(&ctx, &["drone"]);
    let medic = source(&ctx, true, false);
    set_health(&ctx, drone, 50.0, false);
    set_health(&ctx, medic, 50.0, false);
    let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
    runtime.replace_global_events(vec![mending("drone")]);

    strike(&ctx, drone, Some(medic), 30.0, 0.0);
    evaluate_pending(&ctx, &mut runtime);
    assert_eq!(health(&ctx, drone).current, 80.0);
    assert_eq!(
        health(&ctx, medic).current,
        50.0,
        "a target grant never reaches the damager"
    );

    strike(&ctx, drone, Some(medic), 30.0, 0.0);
    evaluate_pending(&ctx, &mut runtime);
    assert_eq!(
        health(&ctx, drone).current,
        100.0,
        "the grant clamps at max"
    );

    // A hostile hit at full scale damages and grants nothing.
    strike(&ctx, drone, Some(medic), 30.0, 1.0);
    evaluate_pending(&ctx, &mut runtime);
    assert_eq!(health(&ctx, drone).current, 70.0);
}

#[test]
fn mend_hit_on_a_dead_teammate_follows_grant_health() {
    let world = World::new();
    let ctx = &world.script_ctx;
    let healer = world.spawn_player(Some(Seat(0)), 100.0);
    let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
    runtime.replace_global_events(vec![mending("player")]);

    // `twin` takes `players().grantHealth` of the same amount, so each case
    // compares the mend hit with the reaction grant on an identical pawn.
    let rig = |seat: u16| {
        let fallen = world.spawn_player(Some(Seat(seat)), 0.0);
        let twin = world.spawn_player(Some(Seat(seat + 1)), 0.0);
        ctx.registry
            .borrow_mut()
            .set_tags(fallen, vec!["player".to_string()])
            .unwrap();
        (fallen, twin)
    };
    let mend_and_grant = |runtime: &mut ImpactPolicyRuntime, fallen: EntityId, twin: EntityId| {
        set_health(ctx, fallen, 0.0, true);
        set_health(ctx, twin, 0.0, true);
        strike(ctx, fallen, Some(healer), 30.0, 0.0);
        evaluate_pending(ctx, runtime);
        dispatch_health(
            &mut ctx.registry.borrow_mut(),
            &[twin],
            &GrantHealthArgs { amount: 30.0 },
        )
        .unwrap();
        assert_eq!(health(ctx, fallen), health(ctx, twin));
    };

    // No life states: the teammate comes back through health.
    let (fallen, twin) = rig(1);
    mend_and_grant(&mut runtime, fallen, twin);
    let revived = health(ctx, fallen);
    assert_eq!(revived.current, 30.0);
    assert!(!revived.death_handled, "the grant re-arms the death latch");

    // Declared life states: health follows the grant, and no state changes.
    let (fallen, twin) = rig(3);
    install_states(&world, &[fallen, twin]);
    let alive = movement(ctx, fallen).life_state;
    set_life_state(ctx, &mut ctx.registry.borrow_mut(), &[fallen, twin], "down");
    for pawn in [fallen, twin] {
        let mut component = movement(ctx, pawn);
        component.life_state_elapsed_ticks = 7;
        ctx.registry
            .borrow_mut()
            .set_component(pawn, component)
            .unwrap();
    }
    let down = movement(ctx, fallen).life_state;
    assert_ne!(down, alive);
    mend_and_grant(&mut runtime, fallen, twin);
    let after = movement(ctx, fallen);
    assert_eq!(after.life_state, down, "a mend hit changes no life state");
    assert_eq!(after.life_state_elapsed_ticks, 7);
    assert_eq!(after.life_state, movement(ctx, twin).life_state);
}

#[test]
fn target_ammo_and_layer_grants_still_refuse_at_bind() {
    let scope = EntityScope::impact(ScriptCtx::new());
    let target_grant = |primitive: &str, args: Value| {
        bind_effect(
            &json!({ "primitive": primitive, "target": IMPACT_TARGET_TOKEN, "args": args }),
            &scope,
        )
    };
    assert!(target_grant("grantHealth", json!({ "amount": number(1.0) })).is_ok());
    assert_eq!(
        target_grant(
            "grantResource",
            json!({ "resource": { "kind": "resource", "name": "cells" }, "amount": number(1.0) })
        )
        .err()
        .expect("a target resource grant refuses"),
        "grantResource must target @impact.source"
    );
    assert_eq!(
        target_grant(
            "grantLayer",
            json!({ "layer": { "kind": "defenseLayer", "name": "shield" } })
        )
        .err()
        .expect("a target layer grant refuses"),
        "grantLayer must target @impact.source"
    );

    // Installed, the refusing policy drops with a warning; a sibling still runs.
    let ctx = ScriptCtx::new();
    let drone = source(&ctx, true, true);
    ctx.registry
        .borrow_mut()
        .set_tags(drone, vec!["drone".to_string()])
        .unwrap();
    let capture = LogCapture::start();
    let mut runtime = ImpactPolicyRuntime::new(ctx.clone());
    runtime.replace_global_events(vec![
        event(
            "resupply",
            "drone",
            vec![json!({
                "primitive": "grantResource",
                "target": IMPACT_TARGET_TOKEN,
                "args": { "resource": { "kind": "resource", "name": "cells" }, "amount": number(5.0) },
            })],
        ),
        event("marker", "drone", vec![set_state("ran", number(1.0))]),
    ]);
    capture.assert_logged_once(
        Level::Warn,
        "policy `resupply` was skipped during bind: grantResource must target @impact.source",
    );

    strike(&ctx, drone, None, 1.0, 1.0);
    evaluate_pending(&ctx, &mut runtime);
    assert_eq!(state(&ctx, drone, "ran"), 1.0);
    assert_eq!(
        ctx.registry
            .borrow()
            .get_component::<AmmoReserve>(drone)
            .unwrap()
            .available("cells"),
        0
    );
}
