// The turn and the target of a swing in flight: both stand until its window
// closes, whatever becomes of the target or the aggro gate.
// See: context/lib/entity_model.md §7c (Attack budget)

use super::*;

/// In the test strike's reach and arc, beside the player's spot.
const IN_ARC: Vec3 = Vec3::new(1.4, 0.0, -0.9);

#[test]
fn a_swing_holds_its_turn_until_its_window_closes() {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
    let mut release = act("attack_jab", Some(hit_jab()));
    release.attack_turn = Some(JAB.to_string());
    // Left on the tick after the blow.
    let graph = clip_graph(
        "jab",
        vec![("jab", release), ("rest", act("idle", None))],
        vec![("jab", vec![edge("rest", after_ms(510.0))])],
        vec![(JAB, swinging(0.0, strike))],
    );
    let mut scene = Scene::new(vec![one_shot("attack_jab", 1.0, &[("hit", 0.5)])]);
    let first = scene.spawn(0, &graph, "jab");
    let second = scene.spawn(1, &graph, "jab");
    let pawn = scene.pawn;
    for body in [first, second, pawn] {
        stand(&mut scene, body);
    }
    draw_token_zero(&mut scene, first, JAB);
    draw_token_zero(&mut scene, second, JAB);
    one_token(&mut scene, 1);
    let mut held = Vec::new();
    for tick in 0..60 {
        // Its target leaves with the window open.
        if tick == 34 {
            place(&mut scene, pawn, AWAY);
        }
        scene.tick();
        if holds_turn(&scene, first) {
            held.push(tick);
        }
        assert!(
            !(holds_turn(&scene, first) && holds_turn(&scene, second)),
            "tick {tick}: one turn"
        );
    }
    // The start on 30 opens a window whose last tick is 42.
    assert_eq!(held.last(), Some(&42), "{held:?}");
}

#[test]
fn a_window_outlives_the_target_that_opened_it() {
    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Fate {
        Killed,
        Disconnected,
        Respawned,
    }
    for fate in [Fate::Killed, Fate::Disconnected, Fate::Respawned] {
        // Five ticks, from the start on tick 30.
        let strike = claw(json!({ "damage": 500, "window": { "startMs": 0, "endMs": 67 } }));
        let (mut scene, enemy) = jab_at_half(swinging(1000.0, strike));
        let pawn = scene.pawn;
        let other = second_player(&mut scene, Vec3::new(9.0, 0.0, 0.0));
        for tick in 0..40 {
            match tick {
                30 if fate == Fate::Disconnected => scene.reg.despawn(pawn).unwrap(),
                31 if fate == Fate::Respawned => heal(&mut scene, pawn),
                32 => {
                    assert_eq!(health(&scene, other), 100.0, "{fate:?}");
                    place(&mut scene, other, Vec3::new(1.4, 0.0, -0.9));
                }
                33 => {
                    assert_eq!(health(&scene, other), 0.0, "{fate:?}: hit on its third");
                    heal(&mut scene, other);
                }
                _ => {}
            }
            scene.tick();
        }
        assert_eq!(health(&scene, other), 100.0, "{fate:?}: and only once");
        match fate {
            Fate::Killed => assert_eq!(health(&scene, pawn), 0.0),
            Fate::Respawned => assert_eq!(health(&scene, pawn), 100.0, "not struck again"),
            Fate::Disconnected => {}
        }
        let left = cooldown(&scene, enemy, JAB);
        assert!(
            (left - 850.0).abs() < 20.0,
            "{fate:?}: {left} ms from its start"
        );
    }
}

// ---------------------------------------------------------------------------
// A budget of one
// ---------------------------------------------------------------------------

/// The last tick of a 200 ms window opened on tick 30.
const LAST: usize = 42;
/// 100 ms, six ticks.
const REFRESH_MS: f32 = 100.0;

/// An enemy whose swing starts on tick 30 of a release it leaves on tick 31 for
/// `rest`, its graph's initial activity, and one waiting for the turn it holds
/// to swing at the same player.
fn one_turn_between_two() -> (Scene, EntityId, EntityId) {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 200 } }));
    let swinger = clip_graph(
        "rest",
        vec![
            ("jab", act("attack_jab", Some(hit_jab()))),
            // Engaged, so that it takes a target when it may.
            (
                "rest",
                authored_state("walk", MotionVerb::ChaseTarget, None),
            ),
        ],
        vec![("jab", vec![edge("rest", after_ms(510.0))])],
        vec![(JAB, swinging(9000.0, strike))],
    );
    let mut wants = act("idle", Some(untimed(JAB)));
    wants.attack_turn = Some(JAB.to_string());
    let waiting = clip_graph(
        "wants",
        vec![("wants", wants)],
        vec![],
        vec![(JAB, swinging(9000.0, claw(json!({}))))],
    );
    let mut scene = Scene::new(vec![one_shot("attack_jab", 1.0, &[("hit", 0.5)])]);
    let first = scene.spawn(0, &swinger, "jab");
    let second = scene.spawn(1, &waiting, "wants");
    for body in [first, second, scene.pawn] {
        stand(&mut scene, body);
    }
    draw_token_zero(&mut scene, first, JAB);
    draw_token_zero(&mut scene, second, JAB);
    scene.runtime.turns.budgets = AttackBudgets::new(BudgetTable::new(vec![TokenBudget {
        limit: 1,
        refresh_ms: REFRESH_MS,
    }]));
    (scene, first, second)
}

fn counts_a_turn(scene: &Scene, enemy: EntityId) -> bool {
    scene.brain(enemy).attack_turns.held().next().is_some()
}

/// Run [`one_turn_between_two`] with `before` ahead of each tick: the last tick
/// the first enemy's turn counts, the first the second's does, and what a body
/// that steps into the window on its last ticks loses.
fn turns_with(
    mut before: impl FnMut(&mut Scene, EntityId, usize),
) -> (Option<usize>, Option<usize>, f32) {
    let (mut scene, first, second) = one_turn_between_two();
    let late = second_player(&mut scene, AWAY);
    let (mut held, mut granted) = (None, None);
    for tick in 0..60 {
        // For two ticks, so that nothing else reaches it.
        let at = if (40..=41).contains(&tick) {
            IN_ARC
        } else {
            AWAY
        };
        place(&mut scene, late, at);
        before(&mut scene, first, tick);
        scene.tick();
        if counts_a_turn(&scene, first) {
            held = Some(tick);
        }
        if granted.is_none() && counts_a_turn(&scene, second) {
            granted = Some(tick);
        }
    }
    (held, granted, 100.0 - health(&scene, late))
}

/// The turn ends with the window and refreshes from there, and the swing hits to
/// its end.
const TO_THE_WINDOWS_END: (Option<usize>, Option<usize>, f32) =
    (Some(LAST), Some(LAST + 7), DAMAGE);

#[test]
fn a_respawned_target_ends_no_turn_before_the_window_closes() {
    // Never, before the clip moment, and with the window open.
    for respawns_on in [None, Some(20), Some(34)] {
        let turns = turns_with(|scene, _, tick| {
            if Some(tick) == respawns_on {
                let pawn = scene.pawn;
                respawn_in_place(&mut scene.reg, pawn);
            }
        });
        assert_eq!(turns, TO_THE_WINDOWS_END, "respawns on {respawns_on:?}");
    }
}

fn set_gate(scene: &mut Scene, enemy: EntityId, open: bool) {
    let mut brain = scene.brain(enemy);
    brain.set_aggro_armed(open);
    scene.reg.set_component(enemy, brain).unwrap();
}

#[test]
fn a_closed_aggro_gate_ends_no_turn_before_the_window_closes() {
    // Closed for good, for a few runs, and between two runs.
    for reopens_on in [None, Some(37), Some(34)] {
        let turns = turns_with(|scene, enemy, tick| {
            if tick == 34 {
                set_gate(scene, enemy, false);
            }
            if Some(tick) == reopens_on {
                set_gate(scene, enemy, true);
            }
        });
        assert_eq!(turns, TO_THE_WINDOWS_END, "reopens on {reopens_on:?}");
    }
}

// The turn left to the swing holds the enemy to nobody: a gate that closed drops
// its target, and one that opens again has it rank whoever stands there.
#[test]
fn a_reopened_gate_takes_a_new_target_with_the_window_open() {
    for reopens_on in [34, 37] {
        let (mut scene, enemy, _) = one_turn_between_two();
        let (pawn, nearer) = (scene.pawn, second_player(&mut scene, AWAY));
        for tick in 0..=reopens_on {
            if tick == 34 {
                assert_eq!(enemy_acquired_target(&scene.reg, enemy), Some(pawn));
                place(&mut scene, nearer, Vec3::new(-0.5, 0.0, -0.3));
                set_gate(&mut scene, enemy, false);
            }
            if tick == reopens_on {
                set_gate(&mut scene, enemy, true);
            }
            scene.tick();
            if (34..reopens_on).contains(&tick) {
                assert_eq!(enemy_acquired_target(&scene.reg, enemy), None);
            }
        }
        assert_eq!(
            enemy_acquired_target(&scene.reg, enemy),
            Some(nearer),
            "reopens on {reopens_on}"
        );
    }
}

// Nor does it start another swing: the enemy, seated in its strike afresh, asks
// for a turn once the old one ends.
#[test]
fn a_turn_left_by_a_closed_gate_starts_no_other_swing() {
    let strike = claw(json!({ "window": { "startMs": 0, "endMs": 400 } }));
    let mut jab = act("idle", Some(untimed(JAB)));
    jab.attack_turn = Some(JAB.to_string());
    let graph = clip_graph(
        "jab",
        vec![("jab", jab), ("rest", act("idle", None))],
        vec![("jab", vec![edge("rest", after_ms(50.0))])],
        vec![(JAB, swinging(0.0, strike))],
    );
    let mut scene = Scene::new(vec![]);
    let enemy = scene.spawn(0, &graph, "jab");
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    draw_token_zero(&mut scene, enemy, JAB);
    one_token(&mut scene, 1);
    // The gate closes and opens again between two runs. The window's last tick
    // is 24, and the strike's activity outlasts it.
    let started = swings(&mut scene, 40, |scene, tick| {
        if tick == 23 {
            set_gate(scene, enemy, false);
            set_gate(scene, enemy, true);
        }
    });
    assert_eq!(started, [0, 25]);
}
