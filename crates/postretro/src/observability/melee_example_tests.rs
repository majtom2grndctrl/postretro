//! The melee scripting example, loaded from its TypeScript source and played
//! through whole host ticks: the blade's combo and stance, the quick swing, and
//! the brute's own strikes.
//! See: context/lib/testing_guide.md · context/lib/entity_model.md §7b

use std::collections::{HashMap, HashSet};

use glam::Vec3;
use postretro_entities::components::health::HealthComponent;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::{ComponentKind, ComponentValue, EntityId, ScriptCtx, Transform};
use postretro_foundation::HitboxDescriptor;
use postretro_sim::scripting::builtins::data_archetype::{
    apply_data_archetype_dispatch, spawn_from_player_starts,
};
use postretro_sim::scripting::map_entity::MapEntity;
use serde_json::json;

use super::player_test_fixtures::{GRAVITY, commands, run_ticks, script_ctx, wide_floor};
use super::tick_loop::TICK_DT;
use crate::App;

/// The example as `postretro-scripting-core`'s loading test reads it.
const EXAMPLE: &str = include_str!("../../../scripting-core/src/runtime/fixtures/melee-example.ts");

fn placement(classname: &str, origin: Vec3) -> MapEntity {
    MapEntity {
        map_ordinal: None,
        classname: classname.into(),
        origin,
        angles: Vec3::ZERO,
        key_values: HashMap::new(),
        tags: Vec::new(),
    }
}

/// The example's mod on a host, its player at the origin facing -z.
fn hosted() -> (App, EntityId) {
    let movement = json!({
        "capsule": { "radius": 0.4, "halfHeight": 0.8, "eyeHeight": 0.5 },
        "ground": {
            "speed": { "walk": 7, "run": 11, "crouch": 3 }, "accel": 10, "stepHeight": 0.3,
        },
        "air": {
            "forwardSteer": 0, "accel": 0.7, "maxControlSpeed": 0.5, "bunnyHop": false,
            "jumps": 0, "jumpVelocity": 5.5, "jumpCeiling": 0,
        },
        "fall": { "terminalVelocity": 40 },
    });
    let health = json!({
        "max": 100, "hitbox": { "halfExtents": [0.3, 1.0, 0.3], "offset": [0, 0, 0] },
    });
    let authored = tempfile::tempdir().expect("temporary directory");
    let entry = authored.path().join("start-script.ts");
    let source = EXAMPLE
        .replace("MOVEMENT", &movement.to_string())
        .replace("HEALTH", &health.to_string());
    std::fs::write(&entry, source).unwrap();
    let bundle = postretro_script_compiler::bundle_entry(&entry).expect("the example bundles");
    let mod_root = tempfile::tempdir().expect("temporary directory");
    std::fs::write(mod_root.path().join("start-script.js"), bundle).unwrap();
    let ledger = json!({ "version": 1, "slots": { "skills.fury": "k0eaf659bb2c89195" } });
    std::fs::write(mod_root.path().join("identity.json"), ledger.to_string()).unwrap();

    let mut app = crate::startup::lifecycle::tests::test_app();
    app.collision_world = wide_floor();
    let scripting = &mut app.session.as_mut().unwrap().scripting;
    scripting
        .script_runtime
        .run_mod_init(mod_root.path())
        .expect("the example loads");
    scripting.drain_manifest_registrations();
    let ctx = script_ctx(&app);
    ctx.gravity.set(GRAVITY);
    let descriptors = ctx.data_registry.borrow().entities.clone();
    let player = spawn_from_player_starts(
        &[placement("player_spawn", Vec3::ZERO)],
        &descriptors,
        &mut ctx.registry.borrow_mut(),
        None,
    )
    .expect("the example's player spawns")
    .pawn;
    (app, player)
}

/// Someone standing 1.5 m ahead of the player who can take every blow.
fn stand_ahead(app: &App) -> EntityId {
    let ctx = script_ctx(app);
    let mut registry = ctx.registry.borrow_mut();
    let target = registry.spawn(Transform {
        position: Vec3::new(0.0, 1.0, -1.5),
        ..Transform::default()
    });
    let health = HealthComponent::from_descriptor(&HealthDescriptor {
        max: 1000.0,
        hitbox: Some(HitboxDescriptor {
            half_extents: [0.2, 0.9, 0.2],
            offset: None,
        }),
        ..Default::default()
    });
    registry.set_component(target, health).unwrap();
    target
}

fn place_brute(app: &App, metres_ahead: f32) {
    let ctx = script_ctx(app);
    let descriptors = ctx.data_registry.borrow().entities.clone();
    let mut brute = placement("brute", Vec3::new(0.0, 0.0, -metres_ahead));
    brute.angles.y = std::f32::consts::PI;
    let handled = apply_data_archetype_dispatch(
        &[brute],
        &descriptors,
        &HashSet::new(),
        &mut ctx.registry.borrow_mut(),
        None,
    );
    assert!(handled.contains("brute"));
}

/// Each tick on which `body` lost health, and how much.
fn blows(app: &mut App, body: EntityId, entries: serde_json::Value, ticks: u32) -> Vec<(u32, f32)> {
    let health = |ctx: &ScriptCtx| {
        let registry = ctx.registry.borrow();
        registry
            .get_component::<HealthComponent>(body)
            .unwrap()
            .current
    };
    let mut before = health(&script_ctx(app));
    let mut blows = Vec::new();
    run_ticks(app, &commands(entries), ticks, |tick, _, ctx| {
        let after = health(ctx);
        if after < before {
            blows.push((tick, before - after));
        }
        before = after;
    });
    blows
}

fn ms_between(start: u32, end: u32) -> f32 {
    (end - start) as f32 * TICK_DT * 1000.0
}

/// A blow for `damage` on a tick that `window_ms` touches, in a swing begun on
/// `start`: a strike sweeps every such tick, and lands on the first in reach.
fn assert_lands(blow: (u32, f32), start: u32, window_ms: [f32; 2], damage: f32) {
    let (tick, dealt) = blow;
    assert!((dealt - damage).abs() < 1e-3, "tick {tick} dealt {dealt}");
    let [from, to] = [ms_between(start, tick), ms_between(start, tick + 1)];
    assert!(
        to > window_ms[0] && from < window_ms[1],
        "the swing begun on tick {start} landed {from} to {to} ms in"
    );
}

#[test]
fn three_timed_presses_slash_twice_and_finish_overhead() {
    let (mut app, _) = hosted();
    let target = stand_ahead(&app);
    // Each press comes in the last swing's chain span, 260 to 650 ms.
    let entries = json!([
        { "tick": 10, "fire": true }, { "tick": 11 },
        { "tick": 40, "fire": true }, { "tick": 41 },
        { "tick": 70, "fire": true }, { "tick": 71 },
    ]);
    let blows = blows(&mut app, target, entries, 140);
    let [first, second, third] = blows[..] else {
        panic!("three blows: {blows:?}")
    };
    assert_lands(first, 10, [120.0, 200.0], 30.0);
    assert_lands(second, 40, [120.0, 200.0], 30.0);
    assert_lands(third, 70, [250.0, 330.0], 55.0);
}

#[test]
fn alt_fire_takes_the_low_stance_whose_press_cuts_upward() {
    let (mut app, _) = hosted();
    let target = stand_ahead(&app);
    let entries = json!([
        { "tick": 10, "alt_fire": true }, { "tick": 11 },
        { "tick": 40, "fire": true }, { "tick": 41 },
    ]);
    let blows = blows(&mut app, target, entries, 100);
    let [rising] = blows[..] else {
        panic!("one blow: {blows:?}")
    };
    // The first tick its window touches, and before the high stance's slash
    // could land, at 120 ms.
    assert_lands(rising, 40, [90.0, 100.0], 30.0);
}

#[test]
fn quick_melee_punches_with_the_fists_while_the_blade_is_in_hand() {
    let (mut app, _) = hosted();
    let target = stand_ahead(&app);
    let entries = json!([{ "tick": 10, "quick_melee": true }]);
    let blows = blows(&mut app, target, entries, 60);
    let [punch] = blows[..] else {
        panic!("one blow: {blows:?}")
    };
    assert_lands(punch, 10, [80.0, 160.0], 15.0);
}

#[test]
fn the_brute_jabs_a_player_in_reach_for_its_strikes_damage() {
    let (mut app, player) = hosted();
    place_brute(&app, 1.8);
    let blows = blows(&mut app, player, json!([]), 240);
    assert!(blows.len() > 1, "it jabs again: {blows:?}");
    assert!(
        blows.iter().all(|&(_, dealt)| (dealt - 8.0).abs() < 1e-3),
        "{blows:?}"
    );
}

/// Outside the jab's 2 m and inside the 3 m of the leap's strike.
#[test]
fn the_brutes_leap_strikes_for_its_own_strikes_damage() {
    let (mut app, player) = hosted();
    place_brute(&app, 2.6);
    let blows = blows(&mut app, player, json!([]), 200);
    let [(tick, dealt)] = blows[..] else {
        panic!("one blow: {blows:?}")
    };
    assert!((dealt - 14.0).abs() < 1e-3, "tick {tick} dealt {dealt}");
}

// `queueRange: 50`: the leap takes its turn far outside its strike's 3 m. This
// host loads no model, so nothing times a flight; the shipped brute's leap
// flies in `postretro-ai`'s `clip_timed_shipped_tests`.
#[test]
fn the_brute_takes_its_leaps_turn_from_far_outside_its_strikes_reach() {
    let (mut app, player) = hosted();
    place_brute(&app, 12.0);
    let blows = blows(&mut app, player, json!([]), 200);
    assert_eq!(blows, [], "nothing in reach");
    let ctx = script_ctx(&app);
    let registry = ctx.registry.borrow();
    let brains: Vec<_> = registry
        .iter_with_kind(ComponentKind::Brain)
        .filter_map(|(_, value)| match value {
            ComponentValue::Brain(brain) => Some(brain),
            _ => None,
        })
        .collect();
    let [brain] = brains[..] else {
        panic!("one brute")
    };
    let resting = &brain.attack_cooldown_remaining_ms;
    assert!(resting["leap"] > 0.0, "it leapt: {resting:?}");
}
