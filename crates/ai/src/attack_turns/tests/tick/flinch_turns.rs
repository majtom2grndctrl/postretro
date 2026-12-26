// Turns under a flinch: a flinching enemy leaves the line, keeps its place in
// it, and gives back a turn it was granted and never used.
// See: context/lib/entity_model.md §7c (Attack budget)

use super::*;
use postretro_entities::components::mesh::{SwitchResult, switch_animation_state};

/// The fixture mesh's clips do not resolve, so a reaction lasts 600 ms: the tick
/// that sees it, then 38 of 16 ms.
const FLINCH_TICKS: usize = 39;

fn react(reg: &mut EntityRegistry, enemy: EntityId) {
    assert_eq!(
        switch_animation_state(reg, enemy, "death"),
        SwitchResult::Switched,
        "fixture"
    );
}

fn flinching(reg: &EntityRegistry, enemy: EntityId) -> bool {
    brain(reg, enemy).clip_clock.flinch.is_some()
}

/// Two enemies resting in a stance for the one `melee` turn a third holds,
/// `waiter` first in line. Decides every `interval`th tick at most.
fn line(mut runtime: AiRuntime) -> (EntityRegistry, AiRuntime, [EntityId; 3]) {
    let mut reg = EntityRegistry::new();
    budgets(&mut reg, (1, 0.0), (1, 0.0));
    spawn_player(&mut reg, player_spot());
    let hog = spawn_at(
        &mut reg,
        0,
        &hog_graph("hog", vec![token("melee")]),
        "hog_act",
    );
    for _ in 0..8 {
        tick(&mut reg, &mut runtime);
    }
    assert_eq!(held(&reg, hog), vec!["hog"], "fixture: the turn is taken");
    let graph = queue_graph(
        vec![queued(SLAM, always())],
        vec![(SLAM, strike(2.0, 1.0, vec![token("melee")]))],
        NEVER,
    );
    let waiter = spawn_resting(&mut reg, 1, &graph);
    for _ in 0..8 {
        tick(&mut reg, &mut runtime);
    }
    let next = spawn_resting(&mut reg, 2, &graph);
    for _ in 0..8 {
        tick(&mut reg, &mut runtime);
    }
    assert_eq!(requested(&reg, waiter).as_deref(), Some(SLAM), "fixture");
    assert_eq!(requested(&reg, next).as_deref(), Some(SLAM), "fixture");
    (reg, runtime, [hog, waiter, next])
}

#[test]
fn a_flinching_enemy_in_line_is_granted_no_turn() {
    // Every tick decides, or one in four: the four offsets put the reaction on
    // a decide and between two.
    for (every_tick, offset) in [(true, 0), (false, 0), (false, 1), (false, 2), (false, 3)] {
        let label = format!("every tick {every_tick}, offset {offset}");
        let runtime = if every_tick {
            AiRuntime::deciding_every_tick()
        } else {
            AiRuntime::noticing_on_sight()
        };
        let (mut reg, mut runtime, [hog, waiter, next]) = line(runtime);
        for _ in 0..offset {
            tick(&mut reg, &mut runtime);
        }
        let place = wait_since(&reg, waiter);
        assert!(place.is_some(), "{label}: fixture: in line");

        // The turn frees on the tick the reaction is seen.
        react(&mut reg, waiter);
        reg.despawn(hog).unwrap();
        let mut granted_next = None;
        for tick_index in 0..FLINCH_TICKS {
            tick(&mut reg, &mut runtime);
            if !flinching(&reg, waiter) {
                break;
            }
            assert_eq!(requested(&reg, waiter), None, "{label}: withdrawn");
            assert!(held(&reg, waiter).is_empty(), "{label}: granted nothing");
            assert_eq!(state(&reg, waiter), REST, "{label}");
            assert_eq!(wait_since(&reg, waiter), place, "{label}: its place");
            if granted_next.is_none() && held(&reg, next) == vec![SLAM] {
                granted_next = Some(tick_index);
            }
        }
        assert_eq!(granted_next, Some(0), "{label}: the next in line gets it");
        assert!(!flinching(&reg, waiter), "{label}: fixture: it ended");

        // It asks again after the redraw, from the place it kept.
        for _ in 0..5 {
            tick(&mut reg, &mut runtime);
        }
        assert_eq!(requested(&reg, waiter).as_deref(), Some(SLAM), "{label}");
        assert_eq!(wait_since(&reg, waiter), place, "{label}");
        reg.despawn(next).unwrap();
        tick(&mut reg, &mut runtime);
        assert_eq!(held(&reg, waiter), vec![SLAM], "{label}");
    }
}

// Granted on one tick and flinched before the decide that would use it: the
// turn ends on that decide, owing its refresh.
#[test]
fn a_turn_granted_before_a_flinch_ends_unused_and_owes_its_refresh() {
    let graph = queue_graph(
        vec![queued(SLAM, always())],
        vec![(SLAM, strike(2.0, 1.0, vec![token("melee")]))],
        NEVER,
    );
    let mut reg = EntityRegistry::new();
    budgets(&mut reg, (1, 100_000.0), (1, 0.0));
    let mut runtime = AiRuntime::deciding_every_tick();
    let pawn = spawn_player(&mut reg, player_spot());
    let enemy = spawn_resting(&mut reg, 0, &graph);
    tick(&mut reg, &mut runtime);
    assert_eq!(held(&reg, enemy), vec![SLAM], "fixture: granted");
    react(&mut reg, enemy);
    tick(&mut reg, &mut runtime);
    assert!(flinching(&reg, enemy), "fixture");
    assert_eq!(state(&reg, enemy), REST, "the row into the hold waits");
    assert!(held(&reg, enemy).is_empty(), "unused, it ends");
    assert_eq!(melee_refreshing(&runtime, pawn), 1);
}

// The hold keeps its turn and its time runs on, so it releases on the first
// decide after the redraw.
#[test]
fn a_flinched_hold_keeps_its_turn_and_releases_after_the_redraw() {
    let graph = queue_graph(
        vec![queued(SLAM, always())],
        vec![(SLAM, strike(2.0, 1.0, vec![token("melee")]))],
        [160.0, 160.0],
    );
    let mut reg = EntityRegistry::new();
    budgets(&mut reg, (1, 0.0), (1, 0.0));
    let mut runtime = AiRuntime::deciding_every_tick();
    spawn_player(&mut reg, player_spot());
    let enemy = spawn_resting(&mut reg, 0, &graph);
    for _ in 0..3 {
        tick(&mut reg, &mut runtime);
    }
    assert_eq!(state(&reg, enemy), hold(SLAM), "fixture");
    react(&mut reg, enemy);
    let mut ticks = 0;
    loop {
        tick(&mut reg, &mut runtime);
        ticks += 1;
        assert!(ticks <= FLINCH_TICKS, "it ends");
        assert_eq!(state(&reg, enemy), hold(SLAM), "tick {ticks}");
        assert_eq!(held(&reg, enemy), vec![SLAM], "tick {ticks}");
        if !flinching(&reg, enemy) {
            break;
        }
    }
    assert!(
        ticks as f32 * DT > 0.16,
        "fixture: its time passed under it"
    );
    tick(&mut reg, &mut runtime);
    assert_eq!(state(&reg, enemy), release(SLAM));
}
