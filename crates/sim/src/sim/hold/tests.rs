//! Held ticks: every step of the tick has an answer, and gives it.

use glam::Vec3;
use postretro_entities::components::brain::BrainComponent;
use postretro_entities::components::projectile_trap::ProjectileTrapComponent;
use postretro_entities::{EntityId, Transform, TriggerCommand};

use super::TickStep;
use super::step_scan::assert_answers;
use crate::scripting::builtins::data_archetype_test_fixtures::behavior_enemy_descriptor;
use crate::sim::member_tick_test_fixtures::*;
use crate::traps::install::resolve_traps_for_level;
use crate::traps::trap_test_fixtures::{bolt, entity};

/// Production change this catches: a step added to the tick with no answer for
/// a held level, or a skipped one called where nothing asks.
#[test]
fn every_step_of_the_tick_says_what_it_does_while_the_level_is_held() {
    let start = include_str!("../tick_start.rs");
    // What follows hands its arguments on to the tick body.
    let (start, _) = start
        .split_once("pub fn simulate_tick_with_presentation_aim")
        .expect("the tick start comes first");
    let source = [
        start,
        include_str!("../tick.rs"),
        include_str!("../tick/movement_stage.rs"),
        include_str!("../tick/triggers_and_touch.rs"),
        include_str!("../tick/steering_stage.rs"),
    ]
    .join("\n");
    assert_answers(
        "TickStep",
        &TickStep::rows(),
        &source,
        &["registry", "registry.", "ctx", "script_ctx"],
        &[
            "HeldTick::of",
            "registry.get_component",
            "registry.local_player_movement_pawn",
            // Only asks whose selection goes first.
            "may_give_up_weapon",
            // Their bodies are part of `source`.
            "run_player_movement_stage",
            "run_triggers_and_touch_stage",
            "run_steering_stage",
        ],
    );
}

fn hold(rig: &Rig) {
    rig.ctx.registry.borrow_mut().hold_level();
}

fn release(rig: &Rig) {
    rig.ctx.registry.borrow_mut().release_level_hold();
}

/// A trap whose schedule begins as it spawns.
fn eager_trap(rig: &Rig) -> EntityId {
    let mut registry = rig.ctx.registry.borrow_mut();
    let id = registry.spawn(Transform::default());
    registry
        .set_component(
            id,
            ProjectileTrapComponent::new("bolt".into(), 1000.0, 0.0, true),
        )
        .unwrap();
    resolve_traps_for_level(&mut registry, &[entity("bolt", bolt(RECOVERY_MS))], true);
    id
}

/// Production change this catches: the trap stage run through a hold, or its
/// spawn-time start lost with the ticks it skipped.
#[test]
fn a_trap_that_starts_on_spawn_starts_when_the_level_is_let_go() {
    let mut rig = Rig::new();
    let trap = eager_trap(&rig);
    hold(&rig);
    rig.frames(3);
    assert!(rig.shots.is_empty() && !rig.running(trap));

    release(&rig);
    rig.frame();
    assert_eq!(rig.shot_ticks(trap), [3]);
}

/// Production change this catches: the trigger stage run through a hold, or a
/// player who walked in meanwhile taken for one who stood there all along.
#[test]
fn a_trigger_entered_in_a_hold_goes_off_on_the_first_whole_tick() {
    let mut rig = Rig::new();
    let trap = rig.trap("a");
    rig.trigger("a", TriggerCommand::Fire, "plate");
    rig.bind(vec![reaction("plate", vec![step(trap, "fireTrap")])]);
    let pawn = rig.local(AWAY);
    hold(&rig);
    rig.frame();
    rig.place(pawn, Vec3::ZERO);
    rig.frames(2);
    assert!(rig.shots.is_empty());

    release(&rig);
    rig.frames(4);
    assert_eq!(rig.shot_ticks(trap), [3]);
}

/// Production change this catches: a teleporter of the held level that takes
/// the player standing in it.
#[test]
fn a_teleporter_takes_nobody_until_the_level_is_let_go() {
    let mut rig = Rig::new();
    let gate = Vec3::new(20.0, 0.0, 0.0);
    rig.teleporter(gate, "jump");
    rig.bind(Vec::new());
    rig.local(gate);
    hold(&rig);
    assert!(rig.tick().teleports.is_empty());
    assert!(rig.tick().teleports.is_empty());

    release(&rig);
    assert_eq!(rig.tick().teleports.len(), 1);
}

/// Production change this catches: the AI pass run through a hold.
#[test]
fn no_brain_is_run_while_the_level_is_held() {
    let mut rig = Rig::new();
    let placed = rig.ctx.registry.borrow_mut().spawn(Transform::default());
    let brain = BrainComponent::from_graph(
        behavior_enemy_descriptor("cultist")
            .behavior
            .as_ref()
            .expect("an enemy has a behavior"),
    );
    rig.ctx
        .registry
        .borrow_mut()
        .set_component(placed, brain)
        .unwrap();
    hold(&rig);
    rig.frames(2);
    assert!(rig.ai_seen.iter().all(|(_, seen)| seen.is_empty()));

    release(&rig);
    rig.frame();
    let (tick, seen) = rig.ai_seen.last().unwrap();
    assert_eq!((*tick, seen.len()), (2, 1));
}
