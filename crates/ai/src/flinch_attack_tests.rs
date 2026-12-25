// What a flinch does to attacks: bursts cancel, strikes and shots wait, rows
// into an attack wait while others leave, and the aiming rule holds fire until
// the brain draws its own state again.
// See: context/lib/entity_model.md §7c

use super::*;

const REACTION: &str = "hit_reaction";
/// The tick the reaction lands ahead of.
const AT: usize = 5;
/// The clip rig's 0.4 s reaction: its redraw lands this many ticks on.
const REACTION_TICKS: usize = 24;
const GO: &str = "go";

/// `@state.go` raised.
fn go() -> IrNode {
    at_least("@state.go", 1.0)
}

fn set_go(scene: &mut Scene, enemy: EntityId) {
    scene.reg.entity_state_mut(enemy).unwrap().set(GO, 1.0);
}

/// The tick a flinch that landed ahead of `at` redrew the gunner on: the first
/// from `at` it no longer flinches after.
fn redraw_after(flinches: &[bool], at: usize) -> usize {
    assert!(flinches[at], "fixture: it flinches from {at}: {flinches:?}");
    at + flinches[at..].iter().position(|flinch| !flinch).unwrap()
}

/// Run `ticks` ticks, returning the shots and whether each tick left the
/// enemy flinching.
fn run_flinching(
    scene: &mut Scene,
    enemy: EntityId,
    ticks: usize,
    mut before: impl FnMut(&mut Scene, usize),
) -> (Vec<Shot>, Vec<bool>) {
    let open = CollisionWorld::new();
    let mut shots = Vec::new();
    let mut flinches = Vec::new();
    for tick in 0..ticks {
        before(scene, tick);
        let result = tick_in(scene, &open);
        shots.extend(record(scene, enemy, tick, &result));
        flinches.push(flinching(scene, enemy));
    }
    (shots, flinches)
}

// ---------------------------------------------------------------------------
// Bursts and shots
// ---------------------------------------------------------------------------

#[test]
fn a_flinch_cancels_a_burst_unspent() {
    let due = burst_ticks()[1];
    for route in [false, true] {
        // Between two shots, and on the tick the second is due with the near
        // path blocked: nothing is tested, so nothing counts as held.
        for (at, blocked) in [(due - 1, false), (due, false), (due, true)] {
            let label = format!("route {route}, at {at}, blocked {blocked}");
            let mut fire = firing("shoot");
            fire.flinch_to = route.then(|| "rest".to_string());
            let graph = volley_graph(
                "fire",
                vec![("fire", fire), ("rest", resting())],
                // Each entry into `fire` starts one volley.
                vec![
                    ("fire", vec![edge("rest", after_ms(700.0))]),
                    ("rest", vec![edge("fire", after_ms(100.0))]),
                ],
            );
            let mut scene = gunner_scene(burst_rifle());
            let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
            let (low, open) = (cover(LOW_LIP), CollisionWorld::new());
            // What each tick left, read ahead of the next.
            let mut left = Vec::new();
            let shots = run(&mut scene, enemy, 100, |scene, tick| {
                if tick == at {
                    scene.switch(enemy, REACTION);
                }
                if tick > 0 {
                    left.push((magazine(scene, enemy), held(scene, enemy, 0)));
                }
                if blocked && tick == at { &low } else { &open }
            });
            let ticks = ticks_of(&shots);
            assert_eq!(ticks[0], 0, "{label}: {ticks:?}");
            assert!(ticks[1] > at + 25, "{label}: silent: {ticks:?}");
            assert!(
                left[at..ticks[1]].iter().all(|&left| left == (29, 0)),
                "{label}: nothing spent or held: {left:?}"
            );
            assert_eq!(ticks.len(), 4, "{label}: then a whole burst: {ticks:?}");
            assert_from_muzzle(&shots[1], &label);
        }
    }
}

// Regression: only a kill and heal inside an apply pass ended the burst. One
// between two AI runs left it firing, so who landed the hit decided.
#[test]
fn a_kill_and_heal_between_ai_runs_cancels_the_burst_unspent() {
    let due = burst_ticks()[1];
    for death_clip in [false, true] {
        for at in [due - 1, due] {
            let label = format!("death clip {death_clip}, at {at}");
            let graph = volley_graph("fire", vec![("fire", firing("shoot"))], vec![]);
            let mut scene = gunner_scene(burst_rifle());
            let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
            let (shots, flinches) = run_flinching(&mut scene, enemy, 60, |scene, tick| {
                if tick == at {
                    set_hp(&mut scene.reg, enemy, 0.0);
                    if death_clip {
                        scene.switch(enemy, REACTION);
                    }
                    crate::impact_effects::set_health(&mut scene.reg, enemy, 25.0, None);
                }
            });
            assert_eq!(ticks_of(&shots), vec![0], "{label}");
            assert_eq!(magazine(&scene, enemy), 29, "{label}: nothing spent");
            assert_eq!(held(&scene, enemy, 0), 0, "{label}: nor held");
            assert!(!flinches.contains(&true), "{label}: no flinch did it");
        }
    }
}

// Played so fast that it is over by the next tick.
#[test]
fn a_reaction_shorter_than_a_tick_still_cancels_the_burst() {
    let at = burst_ticks()[0] + 1;
    let graph = volley_graph("fire", vec![("fire", firing("shoot"))], vec![]);
    let mut scene = gunner_scene(burst_rifle());
    let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
    let (shots, flinches) = run_flinching(&mut scene, enemy, 30, |scene, tick| {
        if tick == at {
            scene.switch(enemy, REACTION);
            scene.set_rate(enemy, 100.0);
        }
    });
    assert_eq!(redraw_after(&flinches, at), at + 1);
    assert_eq!(ticks_of(&shots), vec![0]);
    assert_eq!(magazine(&scene, enemy), 29);
}

#[test]
fn naming_the_drawn_state_leaves_the_burst_running() {
    let graph = volley_graph("fire", vec![("fire", firing("shoot"))], vec![]);
    let mut scene = gunner_scene(burst_rifle());
    let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
    let (shots, flinches) = run_flinching(&mut scene, enemy, 30, |scene, tick| {
        if tick > 0 {
            let _ = crate::impact_effects::play_animation(&mut scene.reg, enemy, "shoot");
        }
    });
    assert_eq!(ticks_of(&shots), burst_ticks());
    assert!(!flinches.contains(&true));
}

// The volley comes off cooldown under the reaction. Its end redraws, or takes
// the route into another attack, whose entry tick fires.
#[test]
fn nothing_fires_on_a_redraw_tick_and_an_entry_tick_fires() {
    for route in [false, true] {
        let mut fire = firing("shoot");
        fire.flinch_to = route.then(|| "again".to_string());
        let graph = volley_graph(
            "fire",
            vec![("fire", fire), ("again", firing("strike"))],
            vec![],
        );
        let mut scene = gunner_scene(single_rifle());
        let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
        seed_cooldown(&mut scene, enemy, 200.0);
        let (shots, flinches) = run_flinching(&mut scene, enemy, 45, |scene, tick| {
            if tick == AT {
                scene.switch(enemy, REACTION);
            }
        });
        let ends = redraw_after(&flinches, AT);
        let fires = if route { ends } else { ends + 1 };
        assert_eq!(shots[0].tick, fires, "route {route}: {shots:?}");
        assert_from_muzzle(&shots[0], "the first shot after it");
        assert_eq!(held(&scene, enemy, 0), 0, "route {route}");
    }
}

#[test]
fn a_flinched_and_launched_gunner_fires_nothing_until_it_has_landed_and_redrawn() {
    const LANDS: usize = 60;
    let graph = volley_graph("fire", vec![("fire", firing("shoot"))], vec![]);
    let mut scene = gunner_scene(single_rifle());
    let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
    seed_cooldown(&mut scene, enemy, 200.0);
    let (shots, _) = run_flinching(&mut scene, enemy, LANDS + 10, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
            scene.set_agent(enemy, |agent| {
                agent.knockback_velocity = Vec3::new(0.01, 0.0, 0.0);
                agent.ground = postretro_foundation::GroundRef::Airborne;
            });
        }
        if tick == LANDS {
            assert_eq!(mesh_state(scene, enemy), "jump_loop", "fixture");
            scene.set_agent(enemy, |agent| {
                agent.knockback_velocity = Vec3::ZERO;
                agent.ground = postretro_foundation::GroundRef::World;
            });
        }
    });
    assert_eq!(shots[0].tick, LANDS + 1, "{shots:?}");
    assert_from_muzzle(&shots[0], "landed and redrawn");
}

// Regression: a reaction over before the airborne clip was due handed the
// launched gunner its own state to draw, and it fired in the air until the clip
// took over. A launch no flinch ends in keeps its delay, and fires meanwhile.
#[test]
fn a_flinch_ending_early_in_a_launch_draws_the_airborne_clip_at_once() {
    const LANDS: usize = 40;
    let delay = crate::launch::NPC_FALL_DELAY_TICKS as usize;
    let graph = volley_graph("fire", vec![("fire", firing("shoot"))], vec![]);
    // The reaction is over in this many ticks, short of the delay.
    let lasts = 5;
    let fly = |flinched: bool, airborne_clip: bool| {
        let mut scene = gunner_scene(single_rifle());
        if !airborne_clip {
            let animation = scene.mesh.animation.as_mut().unwrap();
            animation.states.remove("jump_loop").unwrap();
        }
        let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
        // Due on the tick the reaction ends.
        seed_cooldown(&mut scene, enemy, (AT + lasts) as f32 * DT * 1000.0);
        let mut drawn = Vec::new();
        let (shots, _) = run_flinching(&mut scene, enemy, LANDS + 10, |scene, tick| {
            if tick > 0 {
                drawn.push(mesh_state(scene, enemy));
            }
            if tick == AT {
                if flinched {
                    scene.switch(enemy, REACTION);
                    scene.set_rate(enemy, 6.0);
                }
                scene.set_agent(enemy, |agent| {
                    agent.knockback_velocity = Vec3::new(0.01, 0.0, 0.0);
                    agent.ground = postretro_foundation::GroundRef::Airborne;
                });
            }
            if tick == LANDS {
                scene.set_agent(enemy, |agent| {
                    agent.knockback_velocity = Vec3::ZERO;
                    agent.ground = postretro_foundation::GroundRef::World;
                });
            }
        });
        let airborne = drawn.iter().position(|state| state == "jump_loop");
        (shots, airborne, drawn)
    };

    let (shots, airborne, drawn) = fly(true, true);
    assert_eq!(airborne, Some(AT + lasts), "{drawn:?}");
    assert!(
        drawn[AT + lasts..LANDS]
            .iter()
            .all(|state| state == "jump_loop"),
        "until it lands: {drawn:?}"
    );
    assert_eq!(shots[0].tick, LANDS + 1, "{shots:?}");

    let (shots, airborne, drawn) = fly(false, true);
    assert_eq!(airborne, Some(AT + delay - 1), "{drawn:?}");
    assert!(shots[0].tick < AT + delay, "{shots:?}");

    // With no airborne clip its own state is what a flinch in the air ends in.
    let (shots, airborne, drawn) = fly(true, false);
    assert_eq!(airborne, None, "{drawn:?}");
    assert_eq!(shots[0].tick, AT + lasts + 1, "{shots:?}");
}

// ---------------------------------------------------------------------------
// The brain's own switches
// ---------------------------------------------------------------------------

// Regression: a flinch whose end could not draw the brain's own state froze
// its reaction on screen for good.
#[test]
fn a_flinch_ends_on_the_mesh_default_when_its_own_state_cannot_draw() {
    // The redraw at the reaction's end fails, or an entry over the reaction.
    for entry in [false, true] {
        for default_draws in [true, false] {
            let label = format!("entry {entry}, default draws {default_draws}");
            // A row into an attack waits the flinch out, so the entry is none.
            let (initial, broken) = if entry {
                ("calm", act("undeclared", None))
            } else {
                ("broken", firing("undeclared"))
            };
            let graph = volley_graph(
                initial,
                vec![("calm", resting()), ("broken", broken)],
                vec![("calm", vec![edge("broken", after_ms(150.0))])],
            );
            let mut scene = gunner_scene(single_rifle());
            if !default_draws {
                let animation = scene.mesh.animation.as_mut().unwrap();
                animation.default_state = "undeclared".to_string();
            }
            let capture = postretro_test_log_capture::LogCapture::start();
            let enemy = spawn_gunner(&mut scene, 0, &graph, initial);
            let mut drawn = Vec::new();
            let (shots, flinches) = run_flinching(&mut scene, enemy, 90, |scene, tick| {
                if tick > 0 {
                    drawn.push(mesh_state(scene, enemy));
                }
                if tick == AT {
                    scene.switch(enemy, REACTION);
                }
            });
            let ends = redraw_after(&flinches, AT);
            assert_eq!(ends < 15, entry, "{label}: fixture: {flinches:?}");
            let after = if default_draws { "idle" } else { REACTION };
            assert!(
                drawn[ends..].iter().all(|state| state == after),
                "{label}: {drawn:?}"
            );
            assert!(
                !flinches[ends..].contains(&true),
                "{label}: the default is no reaction: {flinches:?}"
            );
            assert!(shots.is_empty(), "{label}: it is not aiming: {shots:?}");
            assert!(switch_failed(&scene, enemy), "{label}");
            let warned = capture
                .records()
                .into_iter()
                .filter(|record| record.level <= log::Level::Warn)
                .filter(|record| record.message.contains("could not be switched"))
                .count();
            assert_eq!(warned, 1, "{label}: only apply's own warning");
        }
    }
}

// What clears the record: a switch onto the state the mesh kept, which starts
// that state's clip over; an entry that draws nothing, which has no pose.
#[test]
fn a_failed_own_switch_withholds_shots_until_one_succeeds() {
    let mut blank = firing("aim");
    blank.animation = None;
    for (label, next, from_eye) in [
        ("another state", firing("shoot"), false),
        ("the state the mesh kept", firing("aim"), false),
        ("no animation", blank, true),
    ] {
        for restored in [false, true] {
            let label = format!("{label}, restored {restored}");
            let graph = volley_graph(
                "rest",
                vec![
                    ("rest", resting()),
                    ("broken", firing("undeclared")),
                    ("next", next.clone()),
                ],
                vec![
                    ("rest", vec![edge("broken", after_ms(100.0))]),
                    ("broken", vec![edge("next", after_ms(300.0))]),
                ],
            );
            let mut scene = gunner_scene(single_rifle());
            let capture = postretro_test_log_capture::LogCapture::start();
            let enemy = spawn_gunner(&mut scene, 0, &graph, "rest");
            let open = CollisionWorld::new();
            let mut paths = Vec::new();
            let mut shots = Vec::new();
            for tick in 0..40 {
                if restored && tick == 15 {
                    assert!(switch_failed(&scene, enemy), "fixture: {label}");
                    save_and_restore(&mut scene, enemy);
                }
                let result = tick_in(&mut scene, &open);
                shots.extend(record(&scene, enemy, tick, &result));
                paths.push(scene.state(enemy));
                if paths.last().unwrap() == "next" {
                    break;
                }
            }
            let entered = first(&paths, "next");
            assert_eq!(
                ticks_of(&shots),
                vec![entered],
                "{label}: silent from the failure to the next own draw"
            );
            assert!(!switch_failed(&scene, enemy), "{label}");
            if from_eye {
                assert_from_eye(&shots[0], &label);
            } else {
                assert_from_muzzle(&shots[0], &label);
                let clock = scene.brain(enemy).clip_clock;
                let start = crate::clip_clock::start_time(&clock, enemy);
                assert!((clock.time - start).abs() < 1.0e-9, "{label}: {clock:?}");
            }
            let warned = capture
                .records()
                .into_iter()
                .filter(|record| record.level <= log::Level::Warn)
                .filter(|record| record.message.contains("could not be switched"))
                .count();
            // A restore starts a fresh runtime, but no switch is made again.
            assert_eq!(warned, 1, "{label}: only apply's own warning");
        }
    }
}

#[test]
fn a_mesh_with_no_animation_fires_from_the_eye() {
    let graph = volley_graph("fire", vec![("fire", firing("shoot"))], vec![]);
    let mut scene = gunner_scene(single_rifle());
    scene.mesh.animation = None;
    let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
    let open = CollisionWorld::new();
    let shots = run(&mut scene, enemy, 5, |scene, _| {
        let _ = crate::impact_effects::play_animation(&mut scene.reg, enemy, REACTION);
        &open
    });
    assert_eq!(shots[0].tick, 0, "{shots:?}");
    for shot in &shots {
        assert_from_eye(shot, "no animation block");
    }
}

// Loading refuses an activity that draws no animation, so the graph is built
// by hand.
#[test]
fn an_activity_with_no_animation_waits_out_the_flinch() {
    let mut blank = resting();
    blank.animation = None;
    let mut volley = firing("aim");
    volley.animation = None;
    let graph = volley_graph(
        "pace",
        vec![("pace", resting()), ("blank", blank), ("volley", volley)],
        vec![
            ("pace", vec![edge("blank", after_ms(150.0))]),
            ("blank", vec![edge("volley", after_ms(50.0))]),
        ],
    );
    let mut scene = gunner_scene(single_rifle());
    let enemy = spawn_gunner(&mut scene, 0, &graph, "pace");
    let mut paths = Vec::new();
    let (shots, flinches) = run_flinching(&mut scene, enemy, 50, |scene, tick| {
        paths.push(scene.state(enemy));
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
    });
    let ends = redraw_after(&flinches, AT);
    // `paths[t]` is the path before tick t.
    assert!(
        first(&paths, "blank") < ends,
        "fixture: entered under it: {paths:?}"
    );
    assert_eq!(first(&paths, "volley"), ends + 2, "{paths:?}");
    assert_eq!(mesh_state(&scene, enemy), "idle", "the mesh default");
    assert_eq!(shots[0].tick, ends + 1, "{shots:?}");
    assert_from_eye(&shots[0], "drawing nothing after the flinch");
}

// ---------------------------------------------------------------------------
// Contact strikes
// ---------------------------------------------------------------------------

/// A clip rig whose one-second `swing` lands at 0.5 s.
fn strike_scene() -> Scene {
    Scene::new(vec![one_shot("swing", 1.0, &[("hit", 0.5)])])
}

fn jabbing(action: ActionVerb) -> BehaviorGraphDescriptor {
    clip_graph(
        "jab",
        vec![("jab", act("swing", Some(action)))],
        vec![],
        vec![(JAB, contact_attack(10.0))],
    )
}

fn cooldown(scene: &Scene, enemy: EntityId) -> Option<f32> {
    scene
        .brain(enemy)
        .attack_cooldown_remaining_ms
        .get(JAB)
        .copied()
        .filter(|left| *left > 0.0)
}

#[test]
fn a_contact_strike_does_not_land_during_or_after_a_flinch() {
    // Due under the reaction with no moment of its own: it waits for the tick
    // after the redraw.
    let mut scene = strike_scene();
    let enemy = scene.spawn(0, &jabbing(untimed(JAB)), "jab");
    let mut brain = scene.brain(enemy);
    brain
        .attack_cooldown_remaining_ms
        .insert(JAB.to_string(), 150.0);
    scene.reg.set_component(enemy, brain).unwrap();
    let hits = scene.hits_with(60, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
    });
    assert_eq!(
        hits,
        vec![AT + REACTION_TICKS + 1],
        "never late, never lost"
    );

    // Its moment passes under the reaction, or falls on its first tick: the
    // swing is spent.
    for at in [15, 30] {
        let mut scene = strike_scene();
        let enemy = scene.spawn(0, &jabbing(timed(JAB, "hit")), "jab");
        let hits = scene.hits_with(150, |scene, tick| {
            if tick == at {
                scene.switch(enemy, REACTION);
            }
        });
        assert!(hits.is_empty(), "flinched at {at}: {hits:?}");
        assert_eq!(cooldown(&scene, enemy), None);
    }
}

/// Tick `ticks` times with an earlier enemy striking on `at` and playing a
/// reaction on `enemy` through that hit. Returns the ticks on which more than
/// that strike landed.
fn struck_ticks(
    scene: &mut Scene,
    striker: EntityId,
    enemy: EntityId,
    at: usize,
    ticks: usize,
) -> Vec<usize> {
    (0..ticks)
        .filter(|&tick| {
            if tick == at {
                scene.enter(striker, "strike");
            }
            let hp = player_hp(&scene.reg, scene.pawn);
            let mut reacted = false;
            scene.tick_with_impact(|reg| {
                if tick == at && !reacted {
                    reacted = true;
                    let _ = switch_animation_state(reg, enemy, REACTION);
                }
            });
            assert_eq!(reacted, tick == at, "fixture: tick {tick}");
            let first = if tick == at { JAB_DAMAGE } else { 0.0 };
            hp - player_hp(&scene.reg, scene.pawn) > first
        })
        .collect()
}

/// An enemy that strikes once each time it is entered into `strike`.
fn striker_graph() -> BehaviorGraphDescriptor {
    clip_graph(
        "wait",
        vec![
            ("wait", act("idle", None)),
            ("strike", act("idle", Some(untimed("slam")))),
        ],
        vec![],
        vec![("slam", contact_attack(10_000.0))],
    )
}

#[test]
fn an_earlier_enemys_strike_flinches_this_one_in_time() {
    let ends = |at: usize| at + REACTION_TICKS;
    // Its own strike was decided for that tick.
    for (label, action, at, lands) in [
        ("untimed", untimed(JAB), 12, vec![ends(12) + 1]),
        ("on its moment", timed(JAB, "hit"), 30, vec![]),
    ] {
        let run = |strikes: usize| {
            let mut scene = strike_scene();
            let striker = scene.spawn(0, &striker_graph(), "wait");
            let enemy = scene.spawn(1, &jabbing(action.clone()), "jab");
            let mut brain = scene.brain(enemy);
            if label == "untimed" {
                // Ready on tick 12.
                brain
                    .attack_cooldown_remaining_ms
                    .insert(JAB.to_string(), 210.0);
            }
            scene.reg.set_component(enemy, brain).unwrap();
            let landed = struck_ticks(&mut scene, striker, enemy, strikes, at + 1);
            (scene, striker, enemy, landed)
        };
        let (.., landed) = run(usize::MAX);
        assert_eq!(landed, vec![at], "fixture: {label} lands unreacted");

        let (mut scene, _, enemy, landed) = run(at);
        assert!(landed.is_empty(), "{label}: {landed:?}");
        assert_eq!(cooldown(&scene, enemy), None, "{label}: no cooldown");
        assert_eq!(fired(&scene, enemy, 0), 0, "{label}: nothing committed");
        assert!(flinching(&scene, enemy), "{label}: it flinches from there");
        assert_eq!(mesh_state(&scene, enemy), REACTION);
        let late: Vec<_> = scene.hits(90).iter().map(|tick| tick + at + 1).collect();
        // Timed from the apply that saw it, so its first advance is a tick on.
        assert_eq!(late, lands, "{label}");
    }
}

// The entry's own draw covers a reaction played after it was decided: the
// entered strike lands, a release's at its moment.
#[test]
fn an_entry_tick_draws_over_an_earlier_enemys_reaction() {
    const ENTRY: usize = 12;
    for (action, lands) in [(untimed(JAB), ENTRY), (timed(JAB, "hit"), ENTRY + 30)] {
        let mut hold = act("idle", None);
        hold.attack_turn = Some(JAB.to_string());
        let mut release = act("swing", Some(action));
        release.attack_turn = Some(JAB.to_string());
        release.flinch_to = Some("rest".to_string());
        let graph = clip_graph(
            "rest",
            vec![
                ("rest", act("idle", None)),
                ("hold", hold),
                ("release", release),
            ],
            vec![(
                "hold",
                vec![GuardedRow {
                    release_after: Some([195.0, 195.0]),
                    ..edge("release", at_least("@brain.timeInActivityMs", 0.0))
                }],
            )],
            vec![(JAB, contact_attack(10.0))],
        );
        let mut scene = strike_scene();
        let striker = scene.spawn(0, &striker_graph(), "wait");
        let enemy = scene.spawn(1, &graph, "hold");
        let landed = struck_ticks(&mut scene, striker, enemy, ENTRY, 60);
        assert_eq!(landed, vec![lands]);
        assert!(!flinching(&scene, enemy));
    }
}

// ---------------------------------------------------------------------------
// Rows
// ---------------------------------------------------------------------------

fn marked(state: &str) -> BehaviorActivityDescriptor {
    let mut activity = act(state, None);
    activity.attack_turn = Some(JAB.to_string());
    activity
}

/// The tick a row, true from two ticks into a flinch, is taken: the flinch
/// starts on [`AT`]. `rows` leave `stand`, or are the `"*"` rows with
/// `from` at `"*"`.
fn taken(
    start: &str,
    activities: Vec<(&str, BehaviorActivityDescriptor)>,
    rows: Vec<(&str, Vec<GuardedRow>)>,
) -> (usize, String) {
    let mut scene = strike_scene();
    let graph = clip_graph("stand", activities, rows, vec![(JAB, contact_attack(10.0))]);
    let enemy = scene.spawn(0, &graph, start);
    let from = {
        // The initial descent of a composite start.
        scene.tick();
        scene.state(enemy)
    };
    for tick in 1..60 {
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
        if tick == AT + 2 {
            set_go(&mut scene, enemy);
        }
        scene.tick();
        let state = scene.state(enemy);
        if state != from {
            return (tick, state);
        }
    }
    panic!("`{from}` never left");
}

#[test]
fn rows_into_attacks_wait_and_others_leave() {
    const AT_ONCE: usize = AT + 2;
    /// The first decide after the redraw.
    const AFTER: usize = AT + REACTION_TICKS + 1;
    let stand = || ("stand", act("idle", None));
    let jab = || act("swing", Some(untimed(JAB)));
    let retreat = || {
        let mut retreat = act("walk", None);
        retreat.motion = Some(MotionVerb::MoveToAnchor);
        retreat
    };
    let knockdown = || BehaviorActivityDescriptor {
        staggered: true,
        ..act("idle", None)
    };
    // A windup marked for the attack, and what a mark already held leads to.
    for (label, to, activity, expected) in [
        ("an attack", "jab", jab(), AFTER),
        ("a windup", "windup", marked("idle"), AFTER),
        ("a retreat", "retreat", retreat(), AT_ONCE),
        ("a knockdown", "knockdown", knockdown(), AT_ONCE),
        ("a rest", "calm", act("walk", None), AT_ONCE),
    ] {
        for from in ["stand", "*"] {
            let entered = taken(
                "stand",
                vec![stand(), (to, activity.clone())],
                vec![(from, vec![edge(to, go())])],
            );
            assert_eq!(entered, (expected, to.to_string()), "{label} from `{from}`");
        }
        // Behind a true row into an attack, only the others win.
        let entered = taken(
            "stand",
            vec![stand(), ("swat", jab()), (to, activity)],
            vec![("stand", vec![edge("swat", go()), edge(to, go())])],
        );
        let expected = if expected == AT_ONCE {
            (AT_ONCE, to.to_string())
        } else {
            (AFTER, "swat".to_string())
        };
        assert_eq!(entered, expected, "{label} behind an attack");
    }

    // On from a windup inside its own mark: its recover leaves at once, its
    // strike waits, and so does a windup from outside the mark.
    for (to, activity, expected) in [
        ("recover", marked("idle"), AT_ONCE),
        ("strike", jab(), AFTER),
    ] {
        let entered = taken(
            "windup",
            vec![stand(), ("windup", marked("walk")), (to, activity)],
            vec![("windup", vec![edge(to, go())])],
        );
        assert_eq!(entered, (expected, to.to_string()), "from the mark to {to}");
    }

    // A stance's hold leading to its release, though the release strikes only
    // at its moment.
    let entered = taken(
        "hold",
        vec![
            stand(),
            ("hold", marked("idle")),
            ("release", act("swing", Some(timed(JAB, "hit")))),
        ],
        vec![(
            "hold",
            vec![GuardedRow {
                release_after: Some([1.0, 1.0]),
                ..edge("release", go())
            }],
        )],
    );
    assert_eq!(entered, (AFTER, "release".to_string()), "a hold's release");

    // A stance's rest leading to its hold: the withdrawn request is made again
    // on the first decide after the redraw, and the row opens on its grant.
    let entered = taken(
        "stand",
        vec![
            stand(),
            ("hold", marked("walk")),
            ("release", act("swing", Some(untimed(JAB)))),
        ],
        vec![
            (
                "stand",
                vec![GuardedRow {
                    queue: Some(JAB.to_string()),
                    ..edge("hold", go())
                }],
            ),
            (
                "hold",
                vec![GuardedRow {
                    release_after: Some([1000.0, 1000.0]),
                    ..edge("release", go())
                }],
            ),
        ],
    );
    assert_eq!(entered, (AFTER + 1, "hold".to_string()), "a rest's hold");
}

/// `engage`, attacking through its `offense` selector while `@state.armed` is
/// set, around a graph of `near` and `far`.
fn selector_composite(far: BehaviorActivityDescriptor) -> BehaviorActivityDescriptor {
    let mut engage = act("idle", None);
    engage.layers = BTreeMap::from([
        (
            "offense".to_string(),
            BehaviorLayerDescriptor::Selector(vec![BehaviorSelectorEntry::Row(
                BehaviorSelectorRow {
                    when: Some(at_least("@state.armed", 1.0)),
                    motion: None,
                    action: Some(untimed(JAB)),
                },
            )]),
        ),
        (
            "stance".to_string(),
            BehaviorLayerDescriptor::Graph(BehaviorGraphEnvelope {
                rest_exits: Default::default(),
                initial: "near".to_string(),
                activities: BTreeMap::from([
                    ("near".to_string(), act("idle", None)),
                    ("far".to_string(), far),
                ]),
                transitions: BTreeMap::from([("near".to_string(), vec![edge("far", go())])]),
            }),
        ),
    ]);
    engage
}

// A sibling inside an activity that attacks through a selector: the row waits
// whatever the selector reads, unless what it leads to never attacks.
#[test]
fn a_row_to_a_sibling_under_a_selectors_attack_waits() {
    let mut retreat = act("walk", None);
    retreat.motion = Some(MotionVerb::MoveToAnchor);
    let knockdown = BehaviorActivityDescriptor {
        staggered: true,
        ..act("idle", None)
    };
    for (label, far, expected) in [
        ("a sibling", act("walk", None), AT + REACTION_TICKS + 1),
        ("a retreat", retreat, AT + 2),
        ("a knockdown", knockdown, AT + 2),
    ] {
        let (tick, state) = taken(
            "engage",
            vec![
                ("stand", act("idle", None)),
                ("engage", selector_composite(far)),
            ],
            vec![],
        );
        assert_eq!(tick, expected, "{label}: {state}");
        assert!(state.ends_with("far"), "{label}: {state}");
    }
}

// ---------------------------------------------------------------------------
// Models that bind late or never
// ---------------------------------------------------------------------------

/// Set each of `enemy`'s clip indices to `indices`' (absent is unbound),
/// returning what they were.
fn set_clip_indices(
    scene: &mut Scene,
    enemy: EntityId,
    indices: &HashMap<String, Option<usize>>,
) -> HashMap<String, Option<usize>> {
    let mut mesh = scene
        .reg
        .get_component::<MeshComponent>(enemy)
        .unwrap()
        .clone();
    let states = &mut mesh.animation.as_mut().unwrap().states;
    let before = states
        .iter_mut()
        .map(|(name, state)| {
            let index = indices.get(name).copied().flatten();
            let old = std::mem::replace(&mut state.clip_index, index);
            (name.clone(), old)
        })
        .collect();
    scene.reg.set_component(enemy, mesh).unwrap();
    before
}

// Regression: a draw on a mesh whose model never bound was owed as a redraw,
// which held the clip clock, so a clip-timed strike never came due and its
// release never opened.
#[test]
fn an_enemy_whose_model_never_binds_still_strikes() {
    for revived in [false, true] {
        let mut scene = strike_scene();
        let enemy = scene.spawn(0, &jabbing(timed(JAB, "hit")), "jab");
        set_clip_indices(&mut scene, enemy, &HashMap::new());
        let hits = scene.hits_with(60, |scene, tick| {
            if revived && tick == 0 {
                set_hp(&mut scene.reg, enemy, 0.0);
                crate::impact_effects::set_health(&mut scene.reg, enemy, 25.0, None);
            }
        });
        assert!(!hits.is_empty(), "revived {revived}");
    }
}

// A planted gunner makes no draw after its entry's, so the one that failed
// before its model bound is made again.
#[test]
fn a_gunner_whose_model_binds_late_fires_the_tick_after_its_redraw() {
    const BOUND: usize = 12;
    let graph = volley_graph("fire", vec![("fire", firing("aim"))], vec![]);
    let mut scene = gunner_scene(single_rifle());
    let enemy = spawn_gunner(&mut scene, 0, &graph, "fire");
    let bound = set_clip_indices(&mut scene, enemy, &HashMap::new());
    let (shots, _) = run_flinching(&mut scene, enemy, 30, |scene, tick| {
        if tick == BOUND {
            set_clip_indices(scene, enemy, &bound);
        }
    });
    assert_eq!(ticks_of(&shots).first(), Some(&(BOUND + 1)), "{shots:?}");
    assert_from_muzzle(&shots[0], "on the redrawn clip");
}
