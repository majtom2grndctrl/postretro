// Entering a staggered activity in the middle of a strike: whatever phase it
// cuts, nothing more of the strike happens and its turn goes to the next enemy.
// A burst is in `stagger_entry_tests.rs`, a weapon switch in
// `clip_clock/npc_switch_stagger_tests.rs`, and the turns' refresh in
// `attack_turns/tests/tick/stagger_turns.rs`.
// See: context/lib/entity_model.md §7c

use super::*;
use crate::ai_tests::attack_turn_ticks::set_limits;
use postretro_foundation::MotionVerb;

const SLAM: &str = "slam";
const REST: &str = "rest";
const HOLD: &str = "hold";
const RELEASE: &str = "release";
const RECOVER: &str = "recover";
/// The pose of the rest and the hold.
const STANCE: &str = "overhead";
/// Long enough that one a strike or a whiff starts still runs when a test ends.
const COOLDOWN_MS: f32 = 60_000.0;
/// Past everything the strike had left to do.
const AFTER: usize = 150;

fn always() -> IrNode {
    IrNode::Const {
        value: IrValue::Bool(true),
    }
}

/// One strike from a stance, as lowering writes it, and a knockdown the marker
/// `held` enters from anywhere. The release strikes at its clip's `hit`, half a
/// second in, on `motion`.
fn strike_graph(motion: MotionVerb, staggered: bool) -> BehaviorGraphDescriptor {
    let posed = |attack: Option<&str>| {
        let mut activity = act("aim", None);
        activity.pose = Some(STANCE.to_string());
        activity.attack_turn = attack.map(str::to_string);
        activity
    };
    let mut release = act("smash", Some(timed(SLAM, "hit")));
    release.attack_turn = Some(SLAM.to_string());
    release.motion = Some(motion);
    let mut recover = act("aim", None);
    recover.attack_turn = Some(SLAM.to_string());
    let mut down = knockdown("held");
    down.staggered = staggered;
    let mut slam = crate::body_strike_attack(JAB_DAMAGE, 50.0, COOLDOWN_MS);
    // Where a leap lands.
    slam.standoff_distance = Some(1.5);
    clip_graph(
        IDLE,
        vec![
            (IDLE, act("idle", None)),
            (REST, posed(None)),
            (HOLD, posed(Some(SLAM))),
            (RELEASE, release),
            (RECOVER, recover),
            ("knockdown", down),
        ],
        vec![
            ("*", vec![edge("knockdown", has_status("held"))]),
            (IDLE, vec![edge(REST, brain_input(BRAIN_HAS_TARGET_INPUT))]),
            (
                REST,
                vec![GuardedRow {
                    queue: Some(SLAM.to_string()),
                    ..edge(HOLD, always())
                }],
            ),
            (
                HOLD,
                vec![GuardedRow {
                    release_after: Some([200.0, 200.0]),
                    ..edge(RELEASE, always())
                }],
            ),
            (
                RELEASE,
                vec![GuardedRow {
                    after_moment: true,
                    ..edge(RECOVER, always())
                }],
            ),
            (RECOVER, vec![edge(REST, after_ms(400.0))]),
            (
                "knockdown",
                vec![edge(REST, and(not(has_status("held")), guard_done()))],
            ),
        ],
        vec![(SLAM, slam)],
    )
}

/// What the strike is in the middle of when the enemy is broken.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Cut {
    /// In the stance, waiting in line for a turn.
    Rest,
    /// In the hold, on a turn.
    Hold,
    BeforeMoment,
    /// Its moment came with the target behind glass, which holds a swing, and
    /// no decide has left the release since.
    Whiffed,
    Leap,
    /// Thrown out of the release by a hit it has not yet answered.
    Launched,
    /// The same throw later: the release is left, at the cost of its cooldown,
    /// and the airborne clip is drawn.
    Flight,
}

/// Two enemies share one turn. The one returned is in the middle of `cut`.
fn in_the_middle_of(cut: Cut, staggered: bool) -> (Fight, EntityId, EntityId) {
    let motion = if cut == Cut::Leap {
        MotionVerb::Leap
    } else {
        MotionVerb::Hold
    };
    let graph = strike_graph(motion, staggered);
    let mut fight = Fight::new(vec![]);
    let pair = [ENEMY_CELL, ENEMY_CELL - 1].map(|cell| fight.spawn(cell, &graph));
    set_limits(&mut fight.ai, &[1]);
    for enemy in pair {
        fight.set_draws(enemy, SLAM);
    }
    let mut ticks = 0;
    let mut wait = |fight: &mut Fight, ready: &dyn Fn(&Fight) -> bool| {
        while !ready(fight) {
            assert!(ticks < 400, "{cut:?}: never in the middle of it");
            fight.tick();
            ticks += 1;
        }
    };
    let holder = |fight: &Fight| {
        pair.into_iter()
            .find(|&enemy| fight.brain(enemy).attack_turns.holds_any())
    };
    wait(&mut fight, &|fight| {
        holder(fight).is_some()
            && pair
                .iter()
                .any(|&enemy| fight.brain(enemy).attack_turns.request.is_some())
    });
    let striker = holder(&fight).unwrap();
    let other = if striker == pair[0] { pair[1] } else { pair[0] };
    let releasing = |fight: &Fight| fight.path(striker) == RELEASE;
    match cut {
        Cut::Rest => return (fight, other, striker),
        Cut::Hold => wait(&mut fight, &|fight| fight.path(striker) == HOLD),
        Cut::BeforeMoment => {
            wait(&mut fight, &releasing);
            fight.run(striker, 10);
            assert!(fight.brain(striker).clip_clock.moment_open, "fixture");
        }
        Cut::Whiffed => {
            wait(&mut fight, &releasing);
            fight.glaze();
            wait(&mut fight, &|fight| {
                crate::clip_clock::whiffed_release(&fight.brain(striker)).is_some()
            });
            assert_eq!(fight.path(striker), RELEASE, "fixture: exit unread");
        }
        Cut::Leap => {
            wait(&mut fight, &releasing);
            let start = fight.position_of(striker);
            fight.run(striker, 12);
            let moved = fight.position_of(striker).distance(start);
            assert!(moved > 0.2, "fixture: it is leaping: {moved}");
        }
        Cut::Launched | Cut::Flight => {
            wait(&mut fight, &releasing);
            let knockback = KnockbackDescriptor {
                speed: 14.0,
                upward_bias: 1.0,
                direction: None,
            };
            fight.shoot(
                striker,
                Gun {
                    knockback: Some(knockback),
                    ..Gun::of(1.0)
                },
            );
            if cut == Cut::Flight {
                wait(&mut fight, &|fight| {
                    enemy_animation(&fight.reg(), striker) == "jump_loop"
                });
            } else {
                fight.tick();
                assert_eq!(fight.path(striker), RELEASE, "fixture");
            }
        }
    }
    (fight, striker, other)
}

fn cooldown(fight: &Fight, enemy: EntityId) -> f32 {
    fight
        .brain(enemy)
        .attack_cooldown_remaining_ms
        .get(SLAM)
        .copied()
        .unwrap_or(0.0)
}

#[test]
fn entering_ends_each_attack_in_progress() {
    for cut in [
        Cut::Rest,
        Cut::Hold,
        Cut::BeforeMoment,
        Cut::Whiffed,
        Cut::Leap,
        Cut::Launched,
        Cut::Flight,
    ] {
        let (mut fight, enemy, other) = in_the_middle_of(cut, true);
        let running = cooldown(&fight, enemy);
        assert_eq!(running > 0.0, cut == Cut::Flight, "{cut:?}: fixture");
        fight.mark_one(enemy, HELD);
        let health = fight.health_of(fight.pawn);
        while !fight.brain(enemy).is_staggered() {
            assert_eq!(fight.health_of(fight.pawn), health, "{cut:?}");
            fight.tick();
        }
        // On the entry's own tick its turn is the other's, which waited.
        assert!(!fight.brain(enemy).attack_turns.holds_any(), "{cut:?}");
        assert!(
            fight.brain(other).attack_turns.holds_any(),
            "{cut:?}: the other has the one turn"
        );
        // From here on nothing but this enemy could strike.
        fight.reg().despawn(other).unwrap();
        let stopped = fight.position_of(enemy);
        let log = fight.run(enemy, AFTER);
        assert!(log.iter().all(Seen::down), "{cut:?}: {:?}", paths(&log));
        assert_down_is_harmless(&log, &format!("{cut:?}"));
        let left = cooldown(&fight, enemy);
        assert!(
            left == 0.0 || left < running,
            "{cut:?}: a cooldown started: {left} after {running}"
        );
        if cut == Cut::Leap {
            let slid = fight.position_of(enemy).distance(stopped);
            assert!(slid < 0.05, "it leaps no further: {slid}");
        }
        let drawn: Vec<&str> = draws(&log).into_iter().map(|(state, _)| state).collect();
        if cut == Cut::Launched {
            assert_eq!(drawn[..2], [FALL_CLIP, "jump_loop"], "{drawn:?}");
            assert_eq!(*drawn.last().unwrap(), SIT_CLIP, "{drawn:?}");
        } else if cut == Cut::Flight {
            // It lands first, and then draws the stage it has reached.
            assert_eq!(drawn[0], "jump_loop", "{drawn:?}");
            assert!(!drawn[1..].contains(&"jump_loop"), "{drawn:?}");
            assert_eq!(*drawn.last().unwrap(), SIT_CLIP, "{drawn:?}");
        } else {
            assert_eq!(drawn, [FALL_CLIP, SIT_CLIP], "{cut:?}");
        }
    }
}

// The same whiff leaving for an activity that is not staggered costs the
// attack its cooldown, so the case above is one that would.
#[test]
fn a_whiffed_release_left_for_an_ordinary_activity_starts_its_cooldown() {
    let (mut fight, enemy, _) = in_the_middle_of(Cut::Whiffed, false);
    fight.mark_one(enemy, HELD);
    fight.run_to(enemy, FALL, 8);
    assert!(cooldown(&fight, enemy) > 0.0);
}

// A cooldown already running is none of the stagger's business.
#[test]
fn a_running_cooldown_goes_on_through_a_stagger() {
    let (mut fight, enemy, _) = in_the_middle_of(Cut::Hold, true);
    fight.run_to(enemy, RECOVER, 200);
    let before = cooldown(&fight, enemy);
    assert!(before > 0.0, "fixture: it struck");
    fight.mark_one(enemy, HELD);
    fight.run(enemy, 60);
    assert!(fight.brain(enemy).is_staggered(), "fixture");
    let ran = before - cooldown(&fight, enemy);
    assert!((ran - 1000.0).abs() < 1.0, "a second of it: {ran}");
}
