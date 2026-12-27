// An attack that swings at several moments of one clip, over one pass or more:
// where each lands, what they share, and a run that spans more than one.
// See: context/lib/entity_model.md §7c (Clip-timed attacks)

use super::*;

/// Three back-to-back spans of 50 ms from 0.5 s, on ticks 30, 33 and 36. The
/// last window's final tick is 39.
const THREE: [(&str, f32, f32); 3] = [
    ("hit", 0.5, 0.55),
    ("hit_2", 0.55, 0.6),
    ("hit_3", 0.6, 0.65),
];
const STARTS: [usize; 3] = [30, 33, 36];
const LAST: usize = 39;

/// Fire the jab at each of `events`.
fn at<const N: usize>(events: [&str; N]) -> ActionVerb {
    ActionVerb::Attack {
        name: JAB.to_string(),
        at: Some(events.into()),
        at_default: false,
    }
}

fn at_all_three() -> ActionVerb {
    at(["hit", "hit_2", "hit_3"])
}

fn three_spans(cooldown_ms: f32) -> (Scene, EntityId) {
    swing_scene(
        spanning("attack_jab", &THREE),
        at_all_three(),
        swinging(cooldown_ms, claw(json!({}))),
        vec![],
    )
}

// ---------------------------------------------------------------------------
// Where each lands
// ---------------------------------------------------------------------------

#[test]
fn each_span_swings_on_its_tick_and_hits_a_body_once() {
    let (mut scene, enemy) = three_spans(1000.0);
    assert_eq!(scene.hits(60), STARTS);
    let pawn = scene.pawn;
    assert_eq!(health(&scene, pawn), 100.0 - 3.0 * DAMAGE);
    assert_eq!(scene.brain(enemy).activity_attack_count(0), Some(3));
    // From tick 30, whatever swung after it.
    let left = cooldown(&scene, enemy, JAB);
    let elapsed = 29.0 * 1000.0 * DT;
    assert!((left - (1000.0 - elapsed)).abs() < 1.0, "{left} ms left");
}

#[test]
fn a_body_that_steps_in_later_takes_only_the_moments_left() {
    for (enters, expected) in [
        (31, vec![31, 33, 36]),
        (34, vec![34, 36]),
        (37, vec![37]),
        (LAST, vec![LAST]),
        (LAST + 1, vec![]),
    ] {
        let (mut scene, _) = three_spans(1000.0);
        let pawn = scene.pawn;
        let hits = scene.hits_with(60, |scene, tick| {
            let spot = if tick < enters { AWAY } else { player_spot() };
            place(scene, pawn, spot);
        });
        assert_eq!(hits, expected, "steps in on {enters}");
    }
}

#[test]
fn moments_fire_in_clip_order_and_two_on_one_tick_both_count() {
    // The list runs backwards, and its last two events share a time.
    let clip = one_shot(
        "attack_jab",
        1.0,
        &[("late", 0.7), ("early", 0.3), ("twin", 0.3)],
    );
    let (mut scene, _) = swing_scene(
        clip,
        at(["late", "early", "twin"]),
        swinging(1000.0, claw(json!({}))),
        vec![],
    );
    let pawn = scene.pawn;
    assert_eq!(scene.hits(30), [18]);
    assert_eq!(health(&scene, pawn), 100.0 - 2.0 * DAMAGE);
    assert_eq!(scene.hits(30), [12], "and the late one on tick 42");
    assert_eq!(health(&scene, pawn), 100.0 - 3.0 * DAMAGE);
}

// ---------------------------------------------------------------------------
// What they share
// ---------------------------------------------------------------------------

/// Enemies seated in the three-moment strike, one for each of `rows`, on one
/// token between them.
fn sharing_a_token<const N: usize>(rows: [Vec<GuardedRow>; N]) -> (Scene, [EntityId; N]) {
    let mut scene = Scene::new(vec![spanning("attack_jab", &THREE)]);
    let mut index = 0;
    let enemies = rows.map(|rows| {
        let mut graph = jab_graph(at_all_three(), rows);
        let attack = swinging(9000.0, claw(json!({})));
        graph.attacks.insert(JAB.to_string(), attack);
        let enemy = scene.spawn(index, &graph, "jab");
        index += 1;
        stand(&mut scene, enemy);
        enemy
    });
    for enemy in enemies {
        draw_token_zero(&mut scene, enemy, JAB);
    }
    one_token(&mut scene, 1);
    let pawn = scene.pawn;
    stand(&mut scene, pawn);
    (scene, enemies)
}

/// Leaves the strike on tick 38, inside its last window.
fn leaves_inside_the_last_window() -> Vec<GuardedRow> {
    vec![edge("stalk", after_ms(620.0))]
}

// The second's own moments pass while it waits for the turn.
#[test]
fn one_turn_covers_every_moment_and_a_waiter_gets_it_after_the_last_window() {
    let rows = [leaves_inside_the_last_window(), vec![]];
    let (mut scene, [first, second]) = sharing_a_token(rows);
    let pawn = scene.pawn;
    let (mut grants, mut held, mut waited) = (BTreeSet::new(), Vec::new(), None);
    let started = swings(&mut scene, 60, |scene, tick| {
        for turn in scene.brain(first).attack_turns.held() {
            grants.insert(turn.granted_tick);
            held.push(tick - 1);
        }
        if waited.is_none() && holds_turn(scene, second) {
            waited = Some(tick - 1);
        }
    });
    assert_eq!(started, STARTS, "the first alone swings");
    assert_eq!(health(&scene, pawn), 100.0 - 3.0 * DAMAGE);
    assert_eq!(grants.len(), 1, "one grant");
    assert_eq!(held.last(), Some(&LAST));
    assert_eq!(waited, Some(LAST + 1));
}

// Its target leaves the game between the first moment and the second: the turn
// and the swing stay, for whoever stands there.
#[test]
fn a_target_gone_between_moments_leaves_the_rest_swinging_on_one_turn() {
    let (mut scene, [enemy]) = sharing_a_token([leaves_inside_the_last_window()]);
    let other = second_player(&mut scene, AWAY);
    let (mut grants, mut held) = (BTreeSet::new(), Vec::new());
    let started = swings(&mut scene, 60, |scene, tick| {
        if tick == 31 {
            scene.reg.despawn(scene.pawn).unwrap();
            place(scene, other, player_spot());
        }
        for turn in scene.brain(enemy).attack_turns.held() {
            grants.insert(turn.granted_tick);
            held.push(tick - 1);
        }
    });
    assert_eq!(started, STARTS);
    // It stepped into the first window, still open.
    assert_eq!(health(&scene, other), 100.0 - 3.0 * DAMAGE);
    assert_eq!(grants.len(), 1, "one grant");
    assert_eq!(held.last(), Some(&LAST));
}

#[test]
fn every_pass_plays_every_moment() {
    let clip = ClipSpec {
        looping: true,
        ..one_shot("attack_jab", 0.5, &[("hit", 0.1), ("hit_2", 0.3)])
    };
    let attack = swinging(5000.0, claw(json!({})));
    let (mut scene, enemy) = release_of(2, clip, at(["hit", "hit_2"]), attack);
    let pawn = scene.pawn;
    assert_eq!(scene.hits(90), [6, 18, 36, 48]);
    assert_eq!(health(&scene, pawn), 100.0 - 4.0 * DAMAGE);
    // From the last pass's first hit.
    let left = cooldown(&scene, enemy, JAB);
    let elapsed = (89 - 36) as f32 * 1000.0 * DT;
    assert!((left - (5000.0 - elapsed)).abs() < 1.0, "{left} ms left");
}

// The weapon in hand recovers as the attack does: from the first moment.
#[test]
fn a_carried_weapon_swings_at_every_moment_on_one_recovery() {
    const BLADE: &str = "enemy.blade";
    let mut blade = projectile_weapon_descriptor(BLADE, 2.0, DAMAGE, 0.0);
    blade.weapon = swinging(2000.0, claw(json!({}))).built_in_weapon();
    let (mut scene, enemy) = swing_scene(
        spanning("attack_jab", &THREE),
        at_all_three(),
        crate::weapon_attack(BLADE),
        vec![],
    );
    scene.descriptors = vec![blade];
    assert_eq!(scene.hits(60), STARTS);
    let weapon = scene.runtime.weapons.weapon(enemy, BLADE).unwrap();
    let left = weapon.cooldown_remaining_ms;
    assert!(
        (left - cooldown(&scene, enemy, JAB)).abs() < 1.0,
        "{left} ms left on the weapon"
    );
}

// A gun starts firing at each, as on each pass of a repeating release.
#[test]
fn a_gun_starts_its_burst_at_every_moment() {
    let clip = one_shot(
        "attack_jab",
        1.0,
        &[("hit", 0.1), ("hit_2", 0.5), ("hit_3", 0.9)],
    );
    for (burst, expected) in [
        (1, vec![6, 30, 54]),
        (3, vec![6, 9, 12, 30, 33, 36, 54, 57, 60]),
    ] {
        let mut scene = Scene::new(vec![clone(&clip)]);
        scene.descriptors = vec![burst_weapon("enemy.rifle", burst, 50.0)];
        let mut graph = jab_graph(at_all_three(), vec![]);
        let gun = crate::weapon_attack("enemy.rifle");
        graph.attacks.insert(JAB.to_string(), gun);
        scene.spawn(0, &graph, "jab");
        let shots: Vec<usize> = (0..80)
            .filter(|_| !scene.tick().projectile_spawns.is_empty())
            .collect();
        assert_eq!(shots, expected, "a burst of {burst}");
    }
}

// ---------------------------------------------------------------------------
// What ends them
// ---------------------------------------------------------------------------

#[test]
fn an_event_the_clip_lacks_warns_and_the_rest_fire() {
    let capture = LogCapture::start();
    let run = |events: &[(&'static str, f32)]| {
        let (mut scene, _) = swing_scene(
            one_shot("attack_jab", 1.0, events),
            at_all_three(),
            swinging(9000.0, claw(json!({}))),
            vec![],
        );
        scene.hits(60)
    };
    assert_eq!(run(&[("hit", 0.5), ("hit_3", 0.7)]), [30, 42]);
    capture.assert_logged_once(Level::Warn, "attack event `hit_2` never fires");
    capture.assert_not_logged(Level::Warn, "attack event `hit_3`");
    capture.clear();
    // None of them: as without `at`, on entry.
    assert_eq!(run(&[]), [0]);
    for event in ["hit", "hit_2", "hit_3"] {
        capture.assert_logged_once(
            Level::Warn,
            &format!("attack event `{event}` cannot time it; the attack fires as without `at`"),
        );
    }
}

#[test]
fn a_flinch_a_launch_or_a_stagger_between_moments_ends_the_rest() {
    for ends_it in ["a flinch", "a launch", "a stagger"] {
        let (mut scene, enemy) = three_spans(9000.0);
        if ends_it == "a stagger" {
            // On tick 34.
            let mut down = act("idle", None);
            down.staggered = true;
            let mut graph = jab_graph(at_all_three(), vec![edge("down", after_ms(560.0))]);
            graph.envelope.activities.insert("down".to_string(), down);
            let attack = swinging(9000.0, claw(json!({})));
            graph.attacks.insert(JAB.to_string(), attack);
            scene.reg.despawn(enemy).unwrap();
            let enemy = scene.spawn(1, &graph, "jab");
            stand(&mut scene, enemy);
        }
        let hits = scene.hits_with(90, |scene, tick| match (ends_it, tick) {
            ("a flinch", 34) => scene.switch(enemy, "hit_reaction"),
            ("a launch", 34) => scene.set_agent(enemy, |agent| {
                agent.knockback_velocity = Vec3::new(2.0, 0.0, 0.0);
            }),
            ("a launch", 35) => {
                scene.set_agent(enemy, |agent| agent.knockback_velocity = Vec3::ZERO);
            }
            _ => {}
        });
        assert_eq!(hits, [30, 33], "{ends_it}");
    }
}

// ---------------------------------------------------------------------------
// Repeats and dormant runs
// ---------------------------------------------------------------------------

#[test]
fn every_pass_of_a_release_swings_and_the_cooldown_runs_from_the_last() {
    // Passes 150 ms apart, each closing the 200 ms window before it, by a point
    // or by a span.
    let short = json!({ "window": { "startMs": 0, "endMs": 200 } });
    let point = ClipSpec {
        looping: true,
        ..one_shot("attack_jab", 0.15, &[("hit", 0.05)])
    };
    let span = ClipSpec {
        looping: true,
        duration: 0.15,
        ..spanning("attack_jab", &[("hit", 0.05, 0.1)])
    };
    for (label, clip, strike) in [("point", point, short), ("span", span, json!({}))] {
        let (mut scene, enemy) = release_of(3, clip, hit_jab(), swinging(1000.0, claw(strike)));
        let hits = scene.hits(40);
        assert_eq!(hits.len(), 3, "{label}: one hit a pass: {hits:?}");
        for pair in hits.windows(2) {
            assert_eq!(pair[1] - pair[0], 9, "{label}: {hits:?}");
        }
        let elapsed = (39 - hits[2]) as f32 * 1000.0 * DT;
        let left = cooldown(&scene, enemy, JAB);
        assert!(
            (left - (1000.0 - elapsed)).abs() < 20.0,
            "{label}: {left} ms left {elapsed} ms after the last"
        );
    }
}

#[test]
fn a_window_inside_a_dormant_run_resolves_once() {
    // Five ticks from the start.
    let strike = claw(json!({ "window": { "startMs": 17, "endMs": 83 } }));
    let (mut scene, _) = swing_scene(
        one_shot("attack_jab", 1.0, &[]),
        untimed(JAB),
        swinging(9000.0, strike),
        vec![],
    );
    let pawn = scene.pawn;
    tick_as(&mut scene, AiRun::Run);
    assert_eq!(health(&scene, pawn), 100.0, "its window is not open yet");
    for _ in 0..7 {
        tick_as(&mut scene, AiRun::Skip);
    }
    assert_eq!(health(&scene, pawn), 100.0);
    tick_as(&mut scene, AiRun::RunDormant { decide: false });
    assert_eq!(health(&scene, pawn), 100.0 - DAMAGE, "one hit, on its run");
    for _ in 0..8 {
        tick_as(&mut scene, AiRun::RunDormant { decide: false });
    }
    assert_eq!(health(&scene, pawn), 100.0 - DAMAGE, "and no other");
}

// Every moment a long run passes hits once, whether the run holds them all, some
// or none.
#[test]
fn a_dormant_run_neither_loses_nor_doubles_a_moment() {
    // A point, a span and a window that opens after its moment.
    let point = || {
        one_shot(
            "attack_jab",
            1.0,
            &[("hit", 0.2), ("hit_2", 0.4), ("hit_3", 0.6)],
        )
    };
    let span = || spanning("attack_jab", &THREE);
    let late = json!({ "window": { "startMs": 50, "endMs": 100 } });
    for (label, clip, strike) in [
        ("points", point(), json!({})),
        ("spans", span(), json!({})),
        ("late windows", point(), late),
    ] {
        for every in [1, 7, 20, 30, 59] {
            let (mut scene, _) = swing_scene(
                clone(&clip),
                at_all_three(),
                swinging(9000.0, claw(strike.clone())),
                vec![],
            );
            let pawn = scene.pawn;
            for tick in 0..120 {
                let run = if tick == 0 || tick % every == 0 {
                    AiRun::RunDormant { decide: true }
                } else {
                    AiRun::Skip
                };
                tick_as(&mut scene, run);
            }
            assert_eq!(
                health(&scene, pawn),
                100.0 - 3.0 * DAMAGE,
                "{label}, a run every {every} ticks"
            );
        }
    }
}

// A clip played fast enough to pass every moment, or a whole pass, in a tick.
#[test]
fn a_fast_clip_passes_no_moment_by() {
    let (mut scene, enemy) = three_spans(9000.0);
    let pawn = scene.pawn;
    let hits = scene.hits_with(30, |scene, _| scene.set_rate(enemy, 12.0));
    assert_eq!(hits.len(), 1, "{hits:?}");
    assert_eq!(health(&scene, pawn), 100.0 - 3.0 * DAMAGE);

    let blink = ClipSpec {
        looping: true,
        ..one_shot("attack_jab", 0.01, &[("hit", 0.002), ("hit_2", 0.005)])
    };
    let attack = swinging(9000.0, claw(json!({})));
    let (mut scene, _) = release_of(3, blink, at(["hit", "hit_2"]), attack);
    let pawn = scene.pawn;
    scene.hits(10);
    assert_eq!(health(&scene, pawn), 100.0 - 6.0 * DAMAGE);
}
