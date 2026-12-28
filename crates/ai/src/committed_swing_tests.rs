// A swing is committed once it starts: a closed aggro gate waits for its last
// window, whichever way its clip or its strike times it.
// See: context/lib/entity_model.md §7c

use super::*;

/// Behind the enemy, nearer than its player and out of its arc.
const NEARER: Vec3 = Vec3::new(-0.5, 0.0, -0.3);
/// The last window of `at_two` ends on tick 39.
const LAST: usize = 39;

fn set_gate(scene: &mut Scene, enemy: EntityId, open: bool) {
    let mut brain = scene.brain(enemy);
    brain.set_aggro_armed(open);
    scene.reg.set_component(enemy, brain).unwrap();
}

/// A clip with `hit` at 0.5 s, a point, and `hit_2` from 0.6 to 0.65 s: swings
/// on ticks 30 and 36.
fn two_moments() -> ClipSpec {
    ClipSpec {
        events: vec![("hit", 0.5)],
        ..spanning("attack_jab", &[("hit_2", 0.6, 0.65)])
    }
}

fn at_two() -> ActionVerb {
    ActionVerb::Attack {
        name: JAB.to_string(),
        at: Some(["hit", "hit_2"].into()),
        at_default: false,
    }
}

/// An enemy seated in `seat` of a graph that rests in `rest`, chasing, and
/// strikes in `jab` as `action`.
fn fighter(
    action: ActionVerb,
    attack: AttackParams,
    seat: &str,
    extra: Vec<(&str, BehaviorActivityDescriptor)>,
    rows: Vec<(&str, Vec<GuardedRow>)>,
) -> (Scene, EntityId) {
    let mut activities = vec![
        ("jab", act("attack_jab", Some(action))),
        (
            "rest",
            authored_state("walk", MotionVerb::ChaseTarget, None),
        ),
    ];
    activities.extend(extra);
    let attacks = vec![(JAB, attack), ("again", swinging(9000.0, claw(json!({}))))];
    let graph = clip_graph("rest", activities, rows, attacks);
    let mut scene = Scene::new(vec![
        two_moments(),
        one_shot("attack_low", 1.0, &[("hit", 0.2)]),
    ]);
    let enemy = scene.spawn(0, &graph, seat);
    let pawn = scene.pawn;
    stand(&mut scene, enemy);
    stand(&mut scene, pawn);
    (scene, enemy)
}

fn jabbing() -> (Scene, EntityId) {
    let attack = swinging(9000.0, claw(json!({})));
    fighter(at_two(), attack, "jab", vec![], vec![])
}

/// The hits of 60 ticks, with the gate closed on `closes` and opened on
/// `reopens`, and the ticks the enemy spent in `jab`.
fn hits_through_a_close(
    scene: &mut Scene,
    enemy: EntityId,
    closes: usize,
    reopens: Option<usize>,
) -> (Vec<usize>, Vec<usize>) {
    let mut jabbed = Vec::new();
    let mut hits = Vec::new();
    for tick in 0..60 {
        if tick == closes {
            set_gate(scene, enemy, false);
        }
        if Some(tick) == reopens {
            set_gate(scene, enemy, true);
        }
        let pawn = scene.pawn;
        let before = health(scene, pawn);
        scene.tick();
        if health(scene, pawn) < before {
            hits.push(tick);
        }
        if scene.state(enemy) == "jab" {
            jabbed.push(tick);
            let drawn = enemy_animation(&scene.reg, enemy);
            assert_eq!(drawn, "attack_jab", "tick {tick}: the body swings on");
        }
    }
    (hits, jabbed)
}

#[test]
fn a_closed_gate_waits_for_every_moment_of_a_playing_swing() {
    // Before the first moment, between the two and inside the last window; for
    // good, reopened before the next run, and reopened mid-swing.
    for closes in [1, 10, 30, 31, 35, 36, 38, LAST] {
        for reopens in [None, Some(closes), Some(closes + 2)] {
            let (mut scene, enemy) = jabbing();
            let (hits, jabbed) = hits_through_a_close(&mut scene, enemy, closes, reopens);
            let label = format!("closes on {closes}, reopens {reopens:?}");
            assert_eq!(hits, [30, 36], "{label}");
            assert_eq!(
                jabbed.last(),
                Some(&LAST),
                "{label}: stands down as its last window has closed"
            );
            assert_eq!(scene.state(enemy), "rest", "{label}");
            let brain = scene.brain(enemy);
            assert!(!brain.stand_down_due, "{label}");
            assert_eq!(
                brain.acquired_target.is_some(),
                reopens.is_some(),
                "{label}"
            );
        }
    }
}

// A swing no clip times is committed from its start through its window.
#[test]
fn a_closed_gate_waits_for_a_swing_no_clip_times() {
    let strike = claw(json!({ "window": { "startMs": 100, "endMs": 400 } }));
    for reopens in [None, Some(9)] {
        let (mut scene, enemy) = fighter(
            untimed(JAB),
            swinging(9000.0, strike.clone()),
            "jab",
            vec![],
            vec![],
        );
        let late = second_player(&mut scene, AWAY);
        for tick in 0..=25 {
            match tick {
                3 => set_gate(&mut scene, enemy, false),
                20 => place(&mut scene, late, Vec3::new(1.4, 0.0, -0.9)),
                _ => {}
            }
            if Some(tick) == reopens {
                set_gate(&mut scene, enemy, true);
            }
            scene.tick();
            let expected = if tick <= 24 { "jab" } else { "rest" };
            assert_eq!(scene.state(enemy), expected, "tick {tick}, {reopens:?}");
        }
        assert_eq!(health(&scene, late), 100.0 - DAMAGE);
    }
}

// Neither a tell, nor a gun, nor a clip that never reaches a moment is a swing.
#[test]
fn what_is_no_swing_stands_down_at_once() {
    let tell = || vec![("tell", act("idle", None))];
    let into_jab = || vec![("tell", vec![edge("jab", after_ms(250.0))])];
    let strike = || swinging(9000.0, claw(json!({})));
    let past = timed(JAB, "never");
    for (label, action, attack, seat) in [
        ("a tell", at_two(), strike(), "tell"),
        ("a gun", at_two(), crate::weapon_attack("enemy.gun"), "jab"),
        ("no moment in its clip", past, strike(), "jab"),
    ] {
        let (mut scene, enemy) = fighter(action, attack, seat, tell(), into_jab());
        scene.descriptors = vec![projectile_weapon_descriptor("enemy.gun", 9.0, DAMAGE, 0.0)];
        let pawn = scene.pawn;
        place(&mut scene, pawn, AWAY);
        for _ in 0..10 {
            scene.tick();
        }
        assert_eq!(scene.state(enemy), seat, "{label}: fixture");
        set_gate(&mut scene, enemy, false);
        scene.tick();
        assert_eq!(scene.state(enemy), "rest", "{label}");
    }
}

// The gun's activity was entered before the close, inside a strike's window that
// outlasts it: the enemy waits for the window, and its gun for nothing.
#[test]
fn a_gun_due_while_a_swing_finishes_neither_fires_nor_keeps_its_turn() {
    const GUN: &str = "enemy.gun";
    // Two turns of one enemy share no token, so one of the two draws nothing.
    for (closes, undrawn) in [
        (None, "swipe"),
        (Some(10), "swipe"),
        (None, JAB),
        (Some(10), JAB),
    ] {
        let long = claw(json!({ "window": { "startMs": 0, "endMs": 900 } }));
        let mut swipe = act("idle", Some(untimed("swipe")));
        swipe.attack_turn = Some("swipe".to_string());
        let graph = clip_graph(
            "rest",
            vec![
                (
                    "rest",
                    authored_state("walk", MotionVerb::ChaseTarget, None),
                ),
                ("swipe", swipe),
                ("jab", act("attack_jab", Some(hit_jab()))),
            ],
            vec![("swipe", vec![edge("jab", after_ms(50.0))])],
            vec![
                ("swipe", swinging(9000.0, long)),
                (JAB, crate::weapon_attack(GUN)),
            ],
        );
        let mut scene = Scene::new(vec![one_shot("attack_jab", 1.0, &[("hit", 0.5)])]);
        scene.descriptors = vec![burst_weapon(GUN, 1, 0.0)];
        let enemy = scene.spawn(0, &graph, "swipe");
        let pawn = scene.pawn;
        stand(&mut scene, enemy);
        stand(&mut scene, pawn);
        draw_nothing(&mut scene, enemy, undrawn);
        let gun = attack_index(&graph, JAB).unwrap();
        let mut shots = 0;
        for tick in 0..50 {
            if Some(tick) == closes {
                assert!(scene.brain(enemy).attack_turns.holds_attack(gun), "fixture");
                set_gate(&mut scene, enemy, false);
            }
            shots += scene.tick().projectile_spawns.len();
            assert_eq!(scene.state(enemy), if tick < 3 { "swipe" } else { "jab" });
            if closes.is_some_and(|closes| tick >= closes) {
                let brain = scene.brain(enemy);
                assert!(!brain.attack_turns.holds_attack(gun), "tick {tick}");
            }
        }
        let expected = usize::from(closes.is_none());
        assert_eq!(shots, expected, "closes {closes:?}, `{undrawn}` undrawn");
    }
}

// The activity it stands down in may be a strike of its own that draws nothing.
#[test]
fn an_enemy_stood_down_never_swings_from_its_initial_activity() {
    // Closed on tick 5, then again: at once, after an opening no run saw, and
    // after one that some did.
    for (opens, closes_again) in [
        (None, None),
        (None, Some(20)),
        (Some(20), Some(20)),
        (Some(10), Some(20)),
        (Some(20), None),
    ] {
        let graph = clip_graph(
            "jab",
            vec![
                ("jab", act("attack_jab", Some(hit_jab()))),
                ("rest", act("idle", None)),
            ],
            vec![],
            vec![(JAB, swinging(0.0, claw(json!({}))))],
        );
        let mut scene = Scene::new(vec![one_shot("attack_jab", 1.0, &[("hit", 0.5)])]);
        let enemy = scene.spawn(0, &graph, "rest");
        let pawn = scene.pawn;
        stand(&mut scene, enemy);
        stand(&mut scene, pawn);
        draw_nothing(&mut scene, enemy, JAB);
        let started = swings(&mut scene, 120, |scene, tick| {
            if Some(tick) == opens {
                set_gate(scene, enemy, true);
            }
            if tick == 5 || Some(tick) == closes_again {
                set_gate(scene, enemy, false);
            }
        });
        assert_eq!(scene.state(enemy), "jab", "fixture: it stands down there");
        let label = format!("opens {opens:?}, closes again {closes_again:?}");
        // Left open, it swings where its clip has come to.
        let expected = if opens.is_some() && closes_again.is_none() {
            vec![35]
        } else {
            vec![]
        };
        assert_eq!(started, expected, "{label}");
    }
}

// Stood down in a strike it opened again under, it is committed from the first
// hit it lands, and not before.
#[test]
fn an_enemy_stood_down_finishes_a_swing_it_began_once_the_gate_reopened() {
    // Entered on tick 5, its moments fall on ticks 35 and 41.
    for (closes_again, expected) in [
        (None, vec![35, 41]),
        (Some(33), vec![]),
        (Some(38), vec![35, 41]),
    ] {
        let graph = clip_graph(
            "jab",
            vec![
                ("jab", act("attack_jab", Some(at_two()))),
                ("rest", act("idle", None)),
            ],
            vec![],
            vec![(JAB, swinging(0.0, claw(json!({}))))],
        );
        let mut scene = Scene::new(vec![two_moments()]);
        let enemy = scene.spawn(0, &graph, "rest");
        let pawn = scene.pawn;
        stand(&mut scene, enemy);
        stand(&mut scene, pawn);
        draw_nothing(&mut scene, enemy, JAB);
        let started = swings(&mut scene, 60, |scene, tick| {
            if tick == 20 {
                set_gate(scene, enemy, true);
            }
            if tick == 5 || Some(tick) == closes_again {
                set_gate(scene, enemy, false);
            }
        });
        assert_eq!(started, expected, "closes again {closes_again:?}");
    }
}

// An author's own row still leaves a swing. What it enters while the gate waits
// begins no other attack, and leaves no cooldown behind.
#[test]
fn an_enemy_finishing_its_swing_begins_no_other() {
    for again in [timed("again", "hit"), untimed("again")] {
        let mut next = act("attack_low", Some(again));
        next.attack_turn = Some("again".to_string());
        let (mut scene, enemy) = fighter(
            at_two(),
            swinging(9000.0, claw(json!({}))),
            "jab",
            vec![("next", next)],
            vec![("jab", vec![edge("next", after_ms(620.0))])],
        );
        let mut nexts = Vec::new();
        let started = swings(&mut scene, 80, |scene, tick| {
            if tick == 20 {
                set_gate(scene, enemy, false);
            }
            if scene.state(enemy) == "next" {
                nexts.push(tick - 1);
            }
        });
        assert_eq!(started, [30, 36]);
        // Its row is taken inside the last window, which it stands down after.
        assert_eq!(nexts, [38, LAST]);
        assert_eq!(scene.state(enemy), "rest");
        assert_eq!(cooldown(&scene, enemy, "again"), 0.0);
        assert!(!holds_turn(&scene, enemy));
    }
}

// A flinch ends a committed swing, and the wait with it.
#[test]
fn a_flinch_ends_a_committed_swing() {
    let (mut scene, enemy) = jabbing();
    let hits = scene.hits_with(60, |scene, tick| match tick {
        20 => set_gate(scene, enemy, false),
        32 => scene.switch(enemy, "hit_reaction"),
        34 => assert_eq!(scene.state(enemy), "rest"),
        _ => {}
    });
    assert_eq!(hits, [30]);
}

// It takes nobody else meanwhile, and once stood down ranks whoever is there.
#[test]
fn a_gate_reopened_mid_swing_takes_a_new_target_only_once_the_swing_ends() {
    for reopens in [31, 33] {
        let (mut scene, enemy) = jabbing();
        let (pawn, nearer) = (scene.pawn, second_player(&mut scene, AWAY));
        for tick in 0..=LAST + 1 {
            if tick == 31 {
                place(&mut scene, nearer, NEARER);
                set_gate(&mut scene, enemy, false);
            }
            if tick == reopens {
                set_gate(&mut scene, enemy, true);
            }
            scene.tick();
            let expected = if tick <= LAST { pawn } else { nearer };
            assert_eq!(
                enemy_acquired_target(&scene.reg, enemy),
                Some(expected),
                "tick {tick}, reopens on {reopens}"
            );
        }
    }
}

// Without a turn it swings at nobody, but its clip plays on, and it turns to
// nobody else for that either.
#[test]
fn an_enemy_with_no_turn_keeps_its_target_until_it_stands_down() {
    let attack = swinging(9000.0, claw(json!({})));
    let (mut scene, enemy) = fighter(at_two(), attack, "rest", vec![], vec![]);
    let (pawn, nearer) = (scene.pawn, second_player(&mut scene, AWAY));
    let holder = scene.spawn(1, &blocker_graph(), "guard");
    stand(&mut scene, holder);
    draw_token_zero(&mut scene, holder, "slam");
    draw_token_zero(&mut scene, enemy, JAB);
    one_token(&mut scene, 1);
    for _ in 0..5 {
        scene.tick();
    }
    assert!(holds_turn(&scene, holder), "fixture: the one turn is taken");
    scene.enter(enemy, "jab");
    for tick in 0..=36 {
        if tick == 10 {
            place(&mut scene, nearer, NEARER);
            set_gate(&mut scene, enemy, false);
            set_gate(&mut scene, enemy, true);
        }
        scene.tick();
        let target = enemy_acquired_target(&scene.reg, enemy);
        assert_eq!(target, Some(pawn), "tick {tick}");
    }
    assert_eq!(health(&scene, pawn), 100.0, "fixture: no turn, no swing");
    scene.tick();
    assert_eq!(scene.state(enemy), "rest");
    assert_eq!(enemy_acquired_target(&scene.reg, enemy), Some(nearer));
}

// A dormant enemy sees the close late: on its next run its swing plays out, and
// the run after stands it down.
#[test]
fn a_dormant_enemy_finishes_its_swing_too() {
    let (mut scene, enemy) = jabbing();
    let pawn = scene.pawn;
    for tick in 0..=60 {
        if tick == 5 {
            set_gate(&mut scene, enemy, false);
        }
        let run = if tick % 30 == 0 {
            AiRun::RunDormant { decide: true }
        } else {
            AiRun::Skip
        };
        tick_as(&mut scene, run);
    }
    assert_eq!(health(&scene, pawn), 100.0 - 2.0 * DAMAGE);
    for _ in 0..2 {
        tick_as(&mut scene, AiRun::RunDormant { decide: true });
    }
    assert_eq!(scene.state(enemy), "rest");
}
