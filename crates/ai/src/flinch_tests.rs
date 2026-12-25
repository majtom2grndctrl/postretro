// A flinch through the AI tick: a switch the brain did not make plays out over
// whatever the enemy was doing, always ends, and hands the mesh back to the
// brain. What it does to attacks is in `flinch_attack_tests.rs`.
// See: context/lib/entity_model.md §7c

use std::sync::Arc;

use super::*;
use crate::ai_host::{AiRun, AiSchedule};
use postretro_entities::components::mesh::SwitchResult;
use postretro_scripting_core::reaction_registry::ReactionPrimitiveRegistry;

#[path = "flinch_recovery_tests.rs"]
mod recovery;

const REACTION: &str = "hit_reaction";
/// The rig's reaction lasts 0.4 s.
const REACTION_TICKS: usize = 24;
/// A flinch's limit, 600 ms of game time.
const CAP_TICKS: usize = 36;
/// The tick the first reaction lands ahead of.
const AT: usize = 5;

/// What one tick left on the enemy.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    drawn: String,
    state: String,
    flinching: bool,
    /// Where the enemy is steering.
    steering: bool,
}

fn seen(scene: &Scene, enemy: EntityId) -> Seen {
    Seen {
        drawn: mesh_state(scene, enemy),
        state: scene.state(enemy),
        flinching: scene.brain(enemy).clip_clock.flinch.is_some(),
        steering: scene.agent(enemy).destination.is_some(),
    }
}

fn run(
    scene: &mut Scene,
    enemy: EntityId,
    ticks: usize,
    mut before: impl FnMut(&mut Scene, usize),
) -> Vec<Seen> {
    (0..ticks)
        .map(|tick| {
            before(scene, tick);
            scene.tick();
            seen(scene, enemy)
        })
        .collect()
}

fn drawn(log: &[Seen]) -> Vec<&str> {
    log.iter().map(|seen| seen.drawn.as_str()).collect()
}

/// `log` draws `state` on every tick of `ticks`.
fn assert_draws(log: &[Seen], ticks: std::ops::Range<usize>, state: &str, label: &str) {
    assert!(
        log[ticks.clone()].iter().all(|seen| seen.drawn == state),
        "{label}: `{state}` through {ticks:?}: {:?}",
        drawn(log)
    );
}

/// One activity, `only`, and nothing to leave it by.
fn standing(activity: BehaviorActivityDescriptor) -> BehaviorGraphDescriptor {
    clip_graph("only", vec![("only", activity)], vec![], vec![])
}

/// `chase` pursues on `walk`; the graph rests on `idle`.
fn chasing() -> BehaviorGraphDescriptor {
    let mut chase = act("walk", None);
    chase.motion = Some(MotionVerb::ChaseTarget);
    clip_graph(
        "rest",
        vec![("rest", act("idle", None)), ("chase", chase)],
        vec![],
        vec![],
    )
}

fn idle_scene(specs: Vec<ClipSpec>) -> (Scene, EntityId) {
    let mut scene = Scene::new(specs);
    let enemy = scene.spawn(0, &standing(act("idle", None)), "only");
    (scene, enemy)
}

/// Clips past the limit: a long one-shot and a loop.
fn long_specs() -> Vec<ClipSpec> {
    vec![
        one_shot("reel", 0.9, &[]),
        looping("writhe", 0.3, &[]),
        one_shot("twitch", 0.01, &[]),
        unresolved("ghost"),
        looping("jump_loop", 1.0, &[]),
        one_shot("death", 0.5, &[]),
    ]
}

/// Tick with the AI tick schedule answering `run` for every enemy.
fn tick_scheduled(scene: &mut Scene, run: AiRun) {
    let lookup = |_| run;
    run_ai_tick_with_navigation_and_impact(
        &mut scene.reg,
        &mut scene.runtime,
        DT,
        AiTickInputs {
            mover_nav: crate::nav::MoverNav::none(),
            nav_graph: None,
            collision_world: Some(&CollisionWorld::new()),
            descriptors: &scene.descriptors,
            descriptor_generation: 0,
            factions: &FactionRegistry::default(),
            faction_sentiment: &RefCell::new(FactionSentimentState::default()),
            clips: Some(&scene.clips),
            schedule: AiSchedule::scheduled(&lookup),
            cpu: None,
        },
        |_| {},
    );
}

// ---------------------------------------------------------------------------
// The end
// ---------------------------------------------------------------------------

#[test]
fn an_idle_enemy_redraws_its_own_state_when_the_reaction_ends() {
    let (mut scene, enemy) = idle_scene(vec![]);
    let log = run(&mut scene, enemy, 60, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
    });
    assert_draws(&log, 0..AT, "idle", "before");
    assert_draws(&log, AT..AT + REACTION_TICKS, REACTION, "the reaction");
    assert_draws(&log, AT + REACTION_TICKS..60, "idle", "after");
    assert!(log.iter().all(|seen| !seen.steering), "it stands still");
}

// Its clip time runs at the rate the reaction is drawn at, and its limit does
// not.
#[test]
fn a_flinch_ends_with_its_clip_at_its_drawn_rate() {
    for (rate, ends) in [(2.0, REACTION_TICKS / 2), (0.5, CAP_TICKS)] {
        let (mut scene, enemy) = idle_scene(vec![]);
        let log = run(&mut scene, enemy, 60, |scene, tick| {
            if tick == AT {
                scene.switch(enemy, REACTION);
                scene.set_rate(enemy, rate);
            }
        });
        assert_draws(&log, AT..AT + ends, REACTION, &format!("rate {rate}"));
        assert_draws(&log, AT + ends..60, "idle", &format!("rate {rate}"));
    }
}

#[test]
fn a_death_clip_on_a_killed_enemy_stays_drawn() {
    let (mut scene, enemy) = idle_scene(long_specs());
    let log = run(&mut scene, enemy, 120, |scene, tick| {
        if tick == AT {
            set_hp(&mut scene.reg, enemy, 0.0);
            scene.switch(enemy, "death");
        }
    });
    assert_draws(&log, AT..120, "death", "killed");
}

#[test]
fn a_moving_enemy_stops_and_redraws_for_its_stride() {
    // Slowed to a stop, or still sliding, when the reaction ends.
    for (slides, expected) in [(false, "idle"), (true, "walk")] {
        let mut scene = Scene::new(vec![]);
        let pawn = scene.pawn;
        set_enemy_position(&mut scene.reg, pawn, Vec3::new(9.0, 0.0, 0.0));
        let enemy = scene.spawn(0, &chasing(), "chase");
        scene.set_agent(enemy, |agent| agent.velocity = Vec3::new(2.0, 0.0, 0.0));
        let log = run(&mut scene, enemy, 60, |scene, tick| match tick {
            AT => scene.switch(enemy, REACTION),
            15 if !slides => scene.set_agent(enemy, |agent| agent.velocity = Vec3::ZERO),
            _ => {}
        });
        let ends = AT + REACTION_TICKS;
        assert_draws(&log, 1..AT, "walk", "chasing");
        assert!(log[AT - 1].steering, "fixture: it chases: {log:?}");
        assert_draws(&log, AT..ends, REACTION, "while it slows");
        assert!(
            log[AT..=ends].iter().all(|seen| !seen.steering),
            "it goes nowhere until the redraw: {log:?}"
        );
        assert_eq!(log[ends].drawn, expected, "slides {slides}");
        assert!(log[ends + 1].steering, "and sets off again: {log:?}");
    }

    // A strafe that turns from right to left under the reaction.
    let mut strafe = act("walk", None);
    strafe.facing = Some(FacingPolicy::Target);
    let mut scene = Scene::new(vec![
        looping("walk_left", 1.0, &[]),
        looping("walk_right", 1.0, &[]),
    ]);
    let enemy = scene.spawn(0, &standing(strafe), "only");
    travel_right(&mut scene, enemy);
    let log = run(&mut scene, enemy, 60, |scene, tick| match tick {
        AT => scene.switch(enemy, REACTION),
        15 => scene.set_agent(enemy, |agent| agent.velocity = Vec3::new(0.0, 0.0, -2.0)),
        _ => {}
    });
    let ends = AT + REACTION_TICKS;
    assert_draws(&log, 1..AT, "walk_right", "strafing right");
    assert_draws(&log, AT..ends, REACTION, "a turn draws nothing over it");
    assert_draws(&log, ends..60, "walk_left", "the stride it has then");
}

#[test]
fn a_flinch_ends_at_600_ms_from_its_first_switch() {
    for clip in ["reel", "writhe"] {
        let (mut scene, enemy) = idle_scene(long_specs());
        let log = run(&mut scene, enemy, 60, |scene, tick| {
            if tick == AT {
                scene.switch(enemy, clip);
            }
        });
        assert_draws(&log, AT..AT + CAP_TICKS, clip, clip);
        assert_draws(&log, AT + CAP_TICKS..60, "idle", clip);
    }

    // A second reaction moves the end to its own, and never past the limit.
    for (second, at, ends) in [
        (REACTION, AT + 6, AT + 6 + REACTION_TICKS),
        (REACTION, AT + 20, AT + CAP_TICKS),
        ("twitch", AT + 10, AT + 11),
    ] {
        let (mut scene, enemy) = idle_scene(long_specs());
        let log = run(&mut scene, enemy, 60, |scene, tick| {
            if tick == AT {
                scene.switch(enemy, "reel");
            }
            if tick == at {
                scene.switch(enemy, second);
            }
        });
        let label = format!("{second} at {at}");
        assert_draws(&log, AT..at, "reel", &label);
        assert_draws(&log, at..ends, second, &label);
        assert_draws(&log, ends..60, "idle", &label);
    }
}

// The clip's end is not the limit: a reaction landing on the tick it is due
// plays to its own.
#[test]
fn a_reaction_on_the_tick_the_first_ends_moves_the_end_to_its_own() {
    let (mut scene, enemy) = idle_scene(vec![one_shot("again", 0.1, &[])]);
    let ends = AT + REACTION_TICKS;
    let log = run(&mut scene, enemy, 60, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
        if tick == ends {
            scene.switch(enemy, "again");
        }
    });
    assert_draws(&log, ends..ends + 6, "again", "the second");
    assert_draws(&log, ends + 6..60, "idle", "its own end");
}

#[test]
fn reactions_on_every_tick_still_redraw_each_600_ms() {
    let (mut scene, enemy) = idle_scene(long_specs());
    let log = run(&mut scene, enemy, 130, |scene, tick| {
        scene.switch(enemy, if tick % 2 == 0 { "reel" } else { "writhe" });
    });
    let redraws: Vec<_> = (0..130).filter(|&tick| log[tick].drawn == "idle").collect();
    // Its first tick is an entry, which draws over the reaction. The switch
    // after each redraw starts a flinch with a limit of its own.
    assert_eq!(
        redraws,
        vec![0, CAP_TICKS + 1, 2 * CAP_TICKS + 2, 3 * CAP_TICKS + 3],
        "{:?}",
        drawn(&log)
    );
}

// The same limit when the last reaction comes from an earlier enemy's strike,
// after this one's compute on the tick the flinch ends.
#[test]
fn a_strikes_reaction_on_the_limit_is_drawn_over_and_starts_nothing() {
    let mut scene = Scene::new(long_specs());
    let striker = clip_graph(
        "wait",
        vec![
            ("wait", act("idle", None)),
            ("strike", act("idle", Some(untimed("slam")))),
        ],
        vec![],
        vec![("slam", contact_attack(10.0))],
    );
    let striker = scene.spawn(0, &striker, "wait");
    let enemy = scene.spawn(1, &standing(act("idle", None)), "only");
    let ends = AT + CAP_TICKS;
    for tick in 0..60 {
        if tick == AT {
            scene.switch(enemy, "reel");
        }
        if tick == ends {
            scene.enter(striker, "strike");
        }
        let mut struck = false;
        scene.tick_with_impact(|reg| {
            struck = switch_animation_state(reg, enemy, "writhe") == SwitchResult::Switched;
        });
        assert_eq!(struck, tick == ends, "fixture: tick {tick}");
        let seen = seen(&scene, enemy);
        if tick >= ends {
            assert_eq!((seen.drawn.as_str(), seen.flinching), ("idle", false));
        }
    }
}

// ---------------------------------------------------------------------------
// Who flinches, and at what
// ---------------------------------------------------------------------------

/// The script's `setAnimationState` on `target`.
fn set_animation_state(scene: &mut Scene, target: EntityId, state: &str) {
    let mut primitives = ReactionPrimitiveRegistry::new();
    postretro_sim::scripting::reactions::registry::register_emitter_reaction_primitives(
        &mut primitives,
    );
    primitives
        .dispatch(
            "setAnimationState",
            &mut scene.reg,
            &[target],
            &serde_json::json!({ "state": state }),
        )
        .expect("the primitive runs");
}

#[test]
fn set_animation_state_flinches_a_brain_and_holds_on_a_plain_mesh() {
    let (mut scene, enemy) = idle_scene(long_specs());
    let prop = scene.reg.spawn(Transform::default());
    scene.reg.set_component(prop, scene.mesh.clone()).unwrap();
    let log = run(&mut scene, enemy, 90, |scene, tick| {
        if tick == AT {
            set_animation_state(scene, enemy, "writhe");
            set_animation_state(scene, prop, "writhe");
        }
    });
    assert_draws(&log, AT..AT + CAP_TICKS, "writhe", "the enemy");
    assert_draws(&log, AT + CAP_TICKS..90, "idle", "the enemy");
    assert_eq!(enemy_animation(&scene.reg, prop), "writhe", "the prop");
}

#[test]
fn naming_the_drawn_state_changes_nothing() {
    // With nothing playing: no flinch, and it goes on chasing.
    let mut scene = Scene::new(long_specs());
    let pawn = scene.pawn;
    set_enemy_position(&mut scene.reg, pawn, Vec3::new(9.0, 0.0, 0.0));
    let enemy = scene.spawn(0, &chasing(), "chase");
    scene.set_agent(enemy, |agent| agent.velocity = Vec3::new(2.0, 0.0, 0.0));
    let log = run(&mut scene, enemy, 20, |scene, tick| {
        if tick >= AT {
            set_animation_state(scene, enemy, "walk");
        }
    });
    assert!(
        log[1..].iter().all(|seen| seen.steering && !seen.flinching),
        "{log:?}"
    );

    // Under a reaction: it ends no later.
    let (mut scene, enemy) = idle_scene(long_specs());
    let log = run(&mut scene, enemy, 60, |scene, tick| match tick {
        AT => scene.switch(enemy, REACTION),
        20 => set_animation_state(scene, enemy, REACTION),
        _ => {}
    });
    assert_draws(&log, AT..AT + REACTION_TICKS, REACTION, "named again");
    assert_draws(&log, AT + REACTION_TICKS..60, "idle", "named again");
}

// ---------------------------------------------------------------------------
// The clock under and after it
// ---------------------------------------------------------------------------

/// `play` on a one-second one-shot, leaving for `done` on `animationDone`.
fn played_scene() -> (Scene, EntityId) {
    let mut scene = Scene::new(vec![one_shot("swing", 1.0, &[])]);
    let graph = clip_graph(
        "play",
        vec![("play", act("swing", None)), ("done", act("idle", None))],
        vec![("play", vec![edge("done", guard_done())])],
        vec![],
    );
    let enemy = scene.spawn(0, &graph, "play");
    (scene, enemy)
}

#[test]
fn animation_done_counts_from_the_redraw() {
    let left = |at: Option<usize>| {
        let (mut scene, enemy) = played_scene();
        let log = run(&mut scene, enemy, 160, |scene, tick| {
            if Some(tick) == at {
                scene.switch(enemy, REACTION);
            }
        });
        log.iter().position(|seen| seen.state == "done").unwrap()
    };
    let clip = left(None);
    assert_eq!(clip, 61, "fixture: the tick after its one second");
    // Mid-clip, and on the tick it would have left.
    for at in [10, clip - 1] {
        assert_eq!(
            left(Some(at)),
            at + REACTION_TICKS + clip,
            "a whole clip after the redraw, reacting at {at}"
        );
    }
}

// The mesh draws the brain's own state again, from its start, while the clock
// kept its time: it is a reaction like any other until the redraw brings the
// two together.
#[test]
fn a_flinch_switched_back_to_the_brains_own_state_ends_the_same_way() {
    for back in [AT, 12] {
        let (mut scene, enemy) = played_scene();
        let log = run(&mut scene, enemy, 140, |scene, tick| {
            if tick == AT {
                scene.switch(enemy, REACTION);
            }
            if tick == back {
                scene.switch(enemy, "swing");
            }
        });
        // Back on a one-second clip: the limit ends it.
        let ends = AT + CAP_TICKS;
        assert!(
            log[AT..ends].iter().all(|seen| seen.flinching),
            "back at {back}: {log:?}"
        );
        assert!(!log[ends].flinching, "back at {back}");
        assert_eq!(
            log.iter().position(|seen| seen.state == "done"),
            Some(ends + 61),
            "back at {back}: clip time restarts with the drawn clip"
        );
    }
}

// ---------------------------------------------------------------------------
// Runs that decide nothing
// ---------------------------------------------------------------------------

// A dormant enemy times the flinch from the run that first sees it, and
// redraws on the first run at or past its end.
#[test]
fn a_dormant_enemys_flinch_ends_on_its_first_run_past_the_end() {
    const INTERVAL: usize = 30;
    // Dormant throughout, and moved up to every tick after the run that saw it.
    for moves_up in [false, true] {
        let (mut scene, enemy) = idle_scene(vec![]);
        scene.runtime = AiRuntime::noticing_on_sight();
        let mut log = Vec::new();
        for tick in 0..4 * INTERVAL {
            if tick == INTERVAL + 7 {
                scene.switch(enemy, REACTION);
            }
            let run = if moves_up && tick > 2 * INTERVAL {
                AiRun::Run
            } else if tick % INTERVAL == 0 {
                AiRun::RunDormant { decide: false }
            } else {
                AiRun::Skip
            };
            tick_scheduled(&mut scene, run);
            log.push(seen(&scene, enemy));
        }
        let sees = 2 * INTERVAL;
        let ends = if moves_up {
            sees + REACTION_TICKS
        } else {
            sees + INTERVAL
        };
        assert_draws(&log, INTERVAL + 7..ends, REACTION, "dormant");
        assert!(!log[sees - 1].flinching && log[sees].flinching, "{log:?}");
        assert_draws(&log, ends..4 * INTERVAL, "idle", "dormant");
    }
}

// Between decides, behind a closed aggro gate, and across the gate closing or
// opening, the end keeps its own time.
#[test]
fn a_closed_gate_or_a_tick_between_decides_never_delays_the_end() {
    let gate = |scene: &mut Scene, enemy, armed| {
        let mut brain = scene.brain(enemy);
        brain.aggro_armed = armed;
        scene.reg.set_component(enemy, brain).unwrap();
    };
    for (label, before, flips) in [
        ("open", true, None),
        ("closed", false, None),
        ("closing", true, Some(false)),
        ("opening", false, Some(true)),
    ] {
        for at in AT..AT + 4 {
            let (mut scene, enemy) = idle_scene(vec![]);
            // Decides every fourth tick.
            scene.runtime = AiRuntime::noticing_on_sight();
            gate(&mut scene, enemy, before);
            let log = run(&mut scene, enemy, 60, |scene, tick| {
                if tick == at {
                    scene.switch(enemy, REACTION);
                }
                if tick == at + 9
                    && let Some(armed) = flips
                {
                    gate(scene, enemy, armed);
                }
            });
            assert_draws(&log, at..at + REACTION_TICKS, REACTION, label);
            assert_draws(&log, at + REACTION_TICKS..60, "idle", label);
        }
    }
}

// A gate closing on an enemy away from its initial activity seats it there,
// which is an entry: it ends the flinch.
#[test]
fn a_gate_closing_onto_the_initial_activity_draws_over_the_flinch() {
    let graph = clip_graph(
        "rest",
        vec![("rest", act("idle", None)), ("pace", act("walk", None))],
        vec![],
        vec![],
    );
    let mut scene = Scene::new(vec![]);
    let enemy = scene.spawn(0, &graph, "pace");
    let log = run(&mut scene, enemy, 20, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
        if tick == AT + 4 {
            let mut brain = scene.brain(enemy);
            brain.aggro_armed = false;
            scene.reg.set_component(enemy, brain).unwrap();
        }
    });
    assert_draws(&log, AT..AT + 4, REACTION, "until it closes");
    assert_eq!(log[AT + 4].state, "rest");
    assert_draws(&log, AT + 4..20, "idle", "the entry");
    assert!(!log[AT + 4].flinching);
}

#[test]
fn a_restored_flinch_ends_on_the_tick_an_unsaved_one_does() {
    let ends = |saved_at: Option<usize>| {
        let (mut scene, enemy) = played_scene();
        run(&mut scene, enemy, 140, |scene, tick| {
            if tick == AT {
                scene.switch(enemy, REACTION);
            }
            if Some(tick) == saved_at {
                save_and_restore(scene, enemy);
            }
        })
    };
    let unsaved = ends(None);
    // Saved with the switch not yet seen, mid-reaction, and as the end falls.
    for saved_at in [AT, AT + 10, AT + REACTION_TICKS] {
        assert_eq!(ends(Some(saved_at)), unsaved, "saved at {saved_at}");
    }
}

// ---------------------------------------------------------------------------
// Launches
// ---------------------------------------------------------------------------

/// One hit at `AT` flinches the enemy and throws it, airborne for `flight`.
fn thrown(flight: usize) -> Vec<Seen> {
    let (mut scene, enemy) = idle_scene(long_specs());
    run(&mut scene, enemy, 110, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
            scene.set_agent(enemy, |agent| {
                agent.knockback_velocity = Vec3::new(2.0, 0.0, 0.0);
                agent.ground = postretro_foundation::GroundRef::Airborne;
            });
        }
        if tick == AT + flight {
            scene.set_agent(enemy, |agent| {
                agent.knockback_velocity = Vec3::ZERO;
                agent.ground = postretro_foundation::GroundRef::World;
            });
        }
    })
}

#[test]
fn a_flinch_and_launch_show_reaction_then_airborne_then_own_state() {
    let ends = AT + REACTION_TICKS;
    // Still in the air when the flinch ends.
    let log = thrown(50);
    assert_draws(&log, AT..ends, REACTION, "the airborne clip waits");
    assert_draws(&log, ends..AT + 50, "jump_loop", "in the air");
    assert_draws(&log, AT + 50..110, "idle", "landed");
    // Landed under the reaction, after the airborne clip came due.
    let log = thrown(20);
    assert_draws(&log, AT..ends, REACTION, "landing does not end it");
    assert_draws(&log, ends..110, "idle", "landed under it");
}

// ---------------------------------------------------------------------------
// Activities that draw nothing
// ---------------------------------------------------------------------------

// Loading refuses an activity with no animation, so the graph is built by
// hand. Entered under a flinch it draws nothing over it; once the flinch has
// ended the mesh draws its default state.
#[test]
fn a_flinch_outlasts_an_entry_that_draws_nothing_and_ends_on_the_mesh_default() {
    let mut blank = act("idle", None);
    blank.animation = None;
    let graph = clip_graph(
        "pace",
        vec![("pace", act("walk", None)), ("blank", blank)],
        vec![("pace", vec![edge("blank", after_ms(160.0))])],
        vec![],
    );
    let mut scene = Scene::new(vec![]);
    let enemy = scene.spawn(0, &graph, "pace");
    let log = run(&mut scene, enemy, 60, |scene, tick| {
        if tick == AT {
            scene.switch(enemy, REACTION);
        }
    });
    let entered = log.iter().position(|seen| seen.state == "blank").unwrap();
    assert!(
        (AT + 1..AT + REACTION_TICKS).contains(&entered),
        "fixture: entered under the flinch: {log:?}"
    );
    assert_draws(&log, AT..AT + REACTION_TICKS, REACTION, "through the entry");
    assert_draws(&log, AT + REACTION_TICKS..60, "idle", "the mesh default");
    assert!(!log[59].flinching);
}
