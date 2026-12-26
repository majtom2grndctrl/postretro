// What a revived enemy shows and does: its fade out of the death pose, the
// strike and the entry its death cut into, and the despawn that keeps it dead.
// A flinch it was in is `flinch_recovery_tests.rs`'s; a burst is
// `flinch_attack_tests.rs`'s.
// See: context/lib/entity_model.md §7c (Pose ownership and stagger)

use super::*;
use postretro_entities::AiCue;
use postretro_entities::components::mesh::{
    FadeSourceKind, InterruptedOutgoing, ZeroPhaseStates, resolve_pending_animation_stamps,
};

const DEATH: &str = "death";
const CROSSFADE_MS: f32 = 150.0;
/// The crossfade in ticks, a frame a tick.
const FADE_TICKS: usize = 9;
/// The tick the enemy is killed ahead of, and the one it is revived on.
const KILLED: usize = 20;
const BACK: usize = 60;

/// A death clip and `guard`, a loop that is not the rest state, all
/// crossfading.
fn fading_scene() -> Scene {
    let mut scene = Scene::new(vec![one_shot(DEATH, 0.5, &[]), looping("guard", 1.5, &[])]);
    let animation = scene.mesh.animation.as_mut().unwrap();
    for state in animation.states.values_mut() {
        state.crossfade_ms = CROSSFADE_MS;
    }
    scene
}

fn animation(scene: &Scene, enemy: EntityId) -> MeshAnimation {
    let mesh = scene.reg.get_component::<MeshComponent>(enemy).unwrap();
    mesh.animation.clone().unwrap()
}

fn kill(scene: &mut Scene, enemy: EntityId, death_clip: bool) {
    set_hp(&mut scene.reg, enemy, 0.0);
    if death_clip {
        scene.switch(enemy, DEATH);
    }
}

fn heal(scene: &mut Scene, enemy: EntityId) {
    crate::impact_effects::set_health(&mut scene.reg, enemy, 25.0, None);
}

/// How the revival falls against the frame that draws it.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Heal {
    /// Ahead of the AI, which runs before any frame.
    SameTick,
    /// After the AI, as deferred effects apply: a frame begins the fade first.
    AheadOfAFrame,
}

// Regression: the first AI run after a revival restarted the clip the revival
// had just faded into, and the body popped out of its death pose. A revival
// into another state than the rest lost the fade when both switches fell in
// one tick.
#[test]
fn a_revived_enemy_fades_out_of_its_death_pose() {
    for own in ["idle", "guard"] {
        for heal_at in [Heal::SameTick, Heal::AheadOfAFrame] {
            let label = format!("{own}, {heal_at:?}");
            let graph = clip_graph(
                "rest",
                vec![("rest", act("idle", None)), ("only", act(own, None))],
                vec![],
                vec![],
            );
            let mut scene = fading_scene();
            let enemy = scene.spawn(0, &graph, "only");
            let mut faded = Vec::new();
            for tick in 0..BACK + 40 {
                if tick == KILLED {
                    kill(&mut scene, enemy, true);
                }
                if tick == BACK && heal_at == Heal::SameTick {
                    heal(&mut scene, enemy);
                }
                scene.tick();
                if tick + 1 == BACK && heal_at == Heal::AheadOfAFrame {
                    heal(&mut scene, enemy);
                }
                let now = tick as f64 * f64::from(DT);
                resolve_pending_animation_stamps(&mut scene.reg, now);
                if tick < BACK {
                    continue;
                }
                let animation = animation(&scene, enemy);
                assert_eq!(animation.current_state, own, "{label}: tick {tick}");
                faded.push(animation.previous_state.is_some());
                if tick == BACK {
                    let death_leg = match animation.interrupted_outgoing.as_ref() {
                        Some(InterruptedOutgoing::Clip { state, .. }) => Some(state.as_str()),
                        _ => animation.previous_state.as_deref(),
                    };
                    assert_eq!(death_leg, Some(DEATH), "{label}: {animation:?}");
                    let interrupts = own != "idle" && heal_at == Heal::AheadOfAFrame;
                    let source = if interrupts {
                        FadeSourceKind::Snapshot
                    } else {
                        FadeSourceKind::Clip
                    };
                    assert_eq!(animation.fade_source, source, "{label}");
                }
                // The brain times the clip the renderer draws.
                let clock = scene.brain(enemy).clip_clock;
                assert_eq!(clock.state.as_deref(), Some(own), "{label}");
                let phase = f64::from(instance_phase(
                    enemy.to_raw(),
                    if own == "idle" { 2.0 } else { 1.5 },
                ));
                let drawn = phase + animation.scaled_elapsed(now);
                assert!(
                    (clock.time - drawn).abs() < 1.0e-3,
                    "{label}: tick {tick}: the clock at {}, the clip at {drawn}",
                    clock.time
                );
            }
            let lasts = faded.iter().position(|&fading| !fading).unwrap();
            assert_eq!(lasts, FADE_TICKS, "{label}: it plays out: {faded:?}");
        }
    }
}

/// The swing's strike, 0.9 s into a one-second clip, and the state it leaves
/// for.
const SWING_HIT: f32 = 0.9;
const AFTER: &str = "after";
/// Outlasts every run, so one a whiff started would still show.
const COOLDOWN_MS: f32 = 60_000.0;

/// A stance release on `swing`, making `strike` once a pass.
fn release_graph(passes: Option<u32>, strike: ActionVerb) -> BehaviorGraphDescriptor {
    let mut swing = act("swing", Some(strike));
    swing.passes = passes;
    clip_graph(
        "swing",
        vec![("swing", swing), (AFTER, act("idle", None))],
        vec![(
            "swing",
            vec![GuardedRow {
                after_moment: true,
                ..edge(
                    AFTER,
                    IrNode::Const {
                        value: IrValue::Bool(true),
                    },
                )
            }],
        )],
        vec![(JAB, contact_attack(COOLDOWN_MS))],
    )
}

fn release_scene(passes: Option<u32>) -> (Scene, EntityId) {
    let death = one_shot(DEATH, 0.5, &[]);
    let swing = match passes {
        Some(_) => looping("swing", 1.0, &[("hit", SWING_HIT)]),
        None => one_shot("swing", 1.0, &[("hit", SWING_HIT)]),
    };
    let graph = release_graph(passes, hit_jab());
    let mut scene = Scene::new(vec![swing, death]);
    let animation = scene.mesh.animation.take().expect("the rig animates");
    scene.mesh.animation = Some(animation.with_zero_phase_states(ZeroPhaseStates::of(
        postretro_foundation::repeating_release_states(&graph),
    )));
    let enemy = scene.spawn(0, &graph, "swing");
    (scene, enemy)
}

// Regression: a revived enemy played its interrupted swing again from the
// start, and struck with it or whiffed just short of the hit.
#[test]
fn a_strike_its_death_cut_short_ends_on_revival() {
    let first_hit = 54;
    for (passes, killed, hits) in [
        (None, KILLED, vec![]),
        (Some(3), KILLED, vec![]),
        (Some(3), first_hit + 10, vec![first_hit]),
    ] {
        for (down, death_clip) in [(0, false), (0, true), (10, false), (10, true)] {
            let label =
                format!("passes {passes:?}, killed {killed} for {down}, death clip {death_clip}");
            let (mut scene, enemy) = release_scene(passes);
            let back = killed + down;
            let mut left = None;
            let struck = scene.hits_with(back + 240, |scene, tick| {
                if tick == killed {
                    kill(scene, enemy, death_clip);
                }
                if tick == back {
                    assert_eq!(scene.state(enemy), "swing", "{label}: fixture");
                    heal(scene, enemy);
                }
                if left.is_none() && scene.state(enemy) == AFTER {
                    left = Some(tick);
                }
            });
            assert_eq!(struck, hits, "{label}");
            // Its rows open for the first decide that can read them.
            assert_eq!(left, Some(back + 1), "{label}");
            let cooldowns = scene.brain(enemy).attack_cooldown_remaining_ms;
            let cooling = cooldowns.get(JAB).is_some_and(|left| *left > 0.0);
            assert_eq!(cooling, !hits.is_empty(), "{label}: cut short is no whiff");
        }
    }
}

// Regression: a release whose clip times no moment has no latch to close, so
// between its revival and the decide that leaves it, it struck afresh.
#[test]
fn an_untimed_release_its_death_cut_short_does_not_strike_before_it_leaves() {
    for phase in 0..crate::decide::DECIDE_INTERVAL_TICKS as usize {
        let defaulted = ActionVerb::Attack {
            name: JAB.to_string(),
            at: Some("hit".to_string()),
            at_default: true,
        };
        let graph = release_graph(None, defaulted);
        let swing = one_shot("swing", 1.0, &[]);
        let mut scene = Scene::new(vec![swing, one_shot(DEATH, 0.5, &[])]);
        scene.runtime = AiRuntime::noticing_on_sight();
        let enemy = scene.spawn(0, &graph, "swing");
        let back = KILLED + phase;
        // Out of reach until the revival, so the strike is still owed.
        let far = Vec3::new(10.0, 0.0, 0.0);
        set_enemy_position(&mut scene.reg, scene.pawn, far);
        let mut left = None;
        let struck = scene.hits_with(back + 30, |scene, tick| {
            if tick == back {
                assert_eq!(scene.state(enemy), "swing", "{phase}: fixture");
                set_enemy_position(&mut scene.reg, scene.pawn, player_spot());
                kill(scene, enemy, false);
                heal(scene, enemy);
            }
            if left.is_none() && scene.state(enemy) == AFTER {
                left = Some(tick);
            }
        });
        assert!(struck.is_empty(), "{phase}: {struck:?}");
        assert!(left.is_some(), "{phase}: it leaves");
    }
}

// The same swing with no release around it: its moment is spent for the entry.
#[test]
fn a_timed_swing_its_death_cut_short_does_not_strike_on_revival() {
    let (mut scene, enemy) = {
        let mut scene = Scene::new(vec![
            one_shot("attack_jab", 1.0, &[("hit", 0.5)]),
            one_shot(DEATH, 0.5, &[]),
        ]);
        let enemy = scene.spawn(
            0,
            &jab_graph(hit_jab(), vec![edge("stalk", guard_done())]),
            "jab",
        );
        (scene, enemy)
    };
    let hits = scene.hits_with(200, |scene, tick| match tick {
        KILLED => kill(scene, enemy, true),
        BACK => heal(scene, enemy),
        _ => {}
    });
    assert!(hits.is_empty(), "{hits:?}");
    assert_eq!(scene.state(enemy), "stalk", "its swing plays out");
}

// Regression: a held enemy's release kept the clip time it had played before
// the pickup, so the swing its drop drew again whiffed before its hit.
#[test]
fn a_dropped_enemy_plays_every_pass_its_release_had_left() {
    let (first, pass) = (54, 60);
    // The hits, and how long the release lasts, counted from the redraw. A
    // single swing leaves at its moment, a repeating one once its last pass has
    // played. One that had struck lost its turn to the pickup and asks for no
    // other, so its passes left hit nothing.
    for (passes, pickup, hits, lasts) in [
        (None, KILLED, vec![first], first),
        (
            Some(3),
            KILLED,
            vec![first, first + pass, first + 2 * pass],
            3 * pass,
        ),
        (Some(3), first + 3, vec![], 2 * pass),
    ] {
        for restored in [false, true] {
            let label = format!("passes {passes:?}, picked up {pickup}, restored {restored}");
            let (mut scene, enemy) = release_scene(passes);
            let drop = pickup + 10;
            let redraw = drop + 1;
            let mut holder = None;
            let mut left = None;
            let struck = scene.hits_with(redraw + 240, |scene, tick| {
                if tick == pickup {
                    holder = Some(pick_up(scene, enemy));
                } else if tick == drop {
                    drop_from(scene, enemy, holder.take().expect("held"));
                } else if tick == redraw {
                    resolve_dropped(scene, enemy);
                    if restored {
                        save_and_restore(scene, enemy);
                        // The phases are set as a mesh is materialized.
                        let zero = scene.mesh.animation.as_ref().unwrap();
                        let animation = animation(scene, enemy)
                            .with_zero_phase_states(zero.zero_phase_states.clone());
                        let mut mesh = scene.mesh.clone();
                        mesh.animation = Some(animation);
                        scene.reg.set_component(enemy, mesh).unwrap();
                    }
                }
                if left.is_none() && scene.state(enemy) == AFTER {
                    left = Some(tick);
                }
            });
            let since: Vec<_> = struck.into_iter().filter(|&hit| hit > drop).collect();
            let expected: Vec<_> = hits.iter().map(|hit| redraw + hit).collect();
            assert_eq!(since, expected, "{label}");
            assert_eq!(left, Some(redraw + lasts + 2), "{label}");
        }
    }
}

// Regression: a despawn still queued was out of sight while a heal ahead of it
// applied, and the heal handed the doomed corpse back to its brain.
#[test]
fn a_heal_applied_ahead_of_a_queued_despawn_leaves_the_death_clip() {
    use crate::impact_effects::{despawn, set_health, tick_deferred_effects};
    for despawn_first in [false, true] {
        for after_ms in [1.0, 500.0] {
            let label = format!("despawn first {despawn_first}, after {after_ms}");
            let mut scene = fading_scene();
            let graph = clip_graph("only", vec![("only", act("idle", None))], vec![], vec![]);
            let enemy = scene.spawn(0, &graph, "only");
            for tick in 0..30 {
                if tick == 5 {
                    kill(&mut scene, enemy, true);
                    if despawn_first {
                        despawn(&mut scene.reg, enemy, Some(after_ms));
                    }
                    set_health(&mut scene.reg, enemy, 25.0, Some(1.0));
                    if !despawn_first {
                        despawn(&mut scene.reg, enemy, Some(after_ms));
                    }
                }
                scene.tick();
                tick_deferred_effects(&mut scene.reg, DT);
                if tick >= 5 {
                    assert_eq!(mesh_state(&scene, enemy), DEATH, "{label}: tick {tick}");
                }
            }
            let health = scene.reg.get_component::<HealthComponent>(enemy).unwrap();
            let healed = !(despawn_first && after_ms <= 1.0);
            assert_eq!(health.current > 0.0, healed, "{label}: fixture");
        }
    }
}

// Regression: an enemy killed and healed by an earlier strike in the pass that
// entered its activity never announced the entry, and nothing raised it again.
#[test]
fn an_entry_is_announced_once_through_a_kill_and_heal_in_its_own_pass() {
    /// The first tick past the wait: 95 ms is under six.
    const ENTERS: usize = 6;
    for (killed, revived) in [(false, true), (true, true), (true, false)] {
        for death_clip in [false, true] {
            let label = format!("killed {killed}, revived {revived}, death clip {death_clip}");
            let mut scene = fading_scene();
            let strike = clip_graph(
                "wait",
                vec![
                    ("wait", act("idle", None)),
                    ("strike", act("idle", Some(untimed("slam")))),
                ],
                vec![("wait", vec![edge("strike", after_ms(95.0))])],
                vec![("slam", contact_attack(10_000.0))],
            );
            scene.spawn(0, &strike, "wait");
            let mut next = act("guard", None);
            next.on_enter = Some("guard/entered".to_string());
            let graph = clip_graph(
                "wait",
                vec![("wait", act("idle", None)), ("next", next)],
                vec![("wait", vec![edge("next", after_ms(95.0))])],
                vec![],
            );
            let enemy = scene.spawn(1, &graph, "wait");
            let mut announced = Vec::new();
            let mut struck = Vec::new();
            for tick in 0..30 {
                let result = scene.tick_with_impact(|reg| {
                    struck.push(tick);
                    if killed {
                        set_hp(reg, enemy, 0.0);
                    }
                    if death_clip {
                        let _ = switch_animation_state(reg, enemy, DEATH);
                    }
                    if revived {
                        crate::impact_effects::set_health(reg, enemy, 25.0, None);
                    }
                });
                announced.extend(
                    result
                        .events
                        .iter()
                        .filter(|event| event.address.as_deref() == Some("guard/entered"))
                        .map(|event| {
                            assert!(matches!(event.cue, AiCue::Entered { .. }), "{label}");
                            tick
                        }),
                );
            }
            assert_eq!(struck, [ENTERS], "{label}: fixture");
            assert_eq!(scene.state(enemy), "next", "{label}: the path stands");
            let expected: &[usize] = if revived { &[ENTERS] } else { &[] };
            assert_eq!(announced, expected, "{label}");
        }
    }
}
