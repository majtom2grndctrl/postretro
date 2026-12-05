//! Eye hand-offs between the drawn deck and the world offset: the eye moves
//! only by its own motion when a glide is picked up, dropped or lost, and cuts
//! only when the deck snaps.

use std::time::Duration;

use glam::{Quat, Vec3};
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::TICK_DURATION;

use super::{
    apply_authoritative_mover_corrections, drawn_deck_view_yaw, hand_off_eye_across_apply,
    next_view_yaw_handoff, push_eye_endpoint,
};
use crate::frame_timing::{EyeBody, EyeMover, FrameTiming, InterpolableState, present_eye};

const MOVER: u32 = 4;
const EYE_HEIGHT: f32 = 0.7;
const LOCAL: Vec3 = Vec3::new(2.0, 1.0, 0.0);
const ALPHAS: [f32; 5] = [0.0, 0.25, 0.5, 0.75, 1.0];

fn at(x: f32, yaw: f32) -> Transform {
    Transform {
        position: Vec3::new(x, 0.0, 0.0),
        rotation: Quat::from_rotation_y(yaw),
        scale: Vec3::ONE,
    }
}

fn on(pose: &Transform) -> Vec3 {
    pose.position + pose.rotation * LOCAL
}

/// A mover one tick into a move, gliding onto a correction of 0.2 m and
/// 0.1 rad, as a connected client draws it after the snapshot lands.
fn gliding_mover() -> (EntityRegistry, EntityId) {
    let mut registry = EntityRegistry::new();
    let mover = registry.spawn(at(0.0, 0.0));
    registry.snapshot_transforms();
    registry.set_component(mover, at(0.1, 0.05)).unwrap();
    registry
        .correct_transform(mover, at(0.3, 0.15), true)
        .unwrap();
    (registry, mover)
}

/// An eye endpoint for a pawn standing at `LOCAL` on the mover at `pose`, or
/// at that point with no mover underfoot.
fn endpoint(mover: Option<(EntityId, Transform)>, centre: Vec3, offset: Vec3) -> InterpolableState {
    InterpolableState::following(
        centre + offset + Vec3::Y * EYE_HEIGHT,
        EyeBody {
            centre,
            offset,
            mover: mover.map(|(entity, pose)| EyeMover {
                mover_id: MOVER,
                entity,
                pose,
            }),
        },
    )
}

fn timing(previous: InterpolableState, current: InterpolableState) -> FrameTiming {
    let mut timing = FrameTiming::new(InterpolableState::new(Vec3::ZERO));
    timing.push_state(previous);
    timing.push_state(current);
    timing
}

/// The eye the old interval ends on at a tick boundary, with the mover at its
/// previous slot: the pose that interval ends on.
fn boundary_end(timing: &FrameTiming, registry: &EntityRegistry) -> (Vec3, Option<Vec3>) {
    let eye = present_eye(
        &timing.previous_state,
        &timing.current_state,
        1.0,
        |mover| registry.interpolated_transform(mover, 0.0).ok(),
    );
    (eye.eye, eye.body)
}

fn eye_at(timing: &FrameTiming, registry: &EntityRegistry, alpha: f32) -> (Vec3, Option<Vec3>) {
    let eye = present_eye(
        &timing.previous_state,
        &timing.current_state,
        alpha,
        |mover| registry.interpolated_transform(mover, alpha).ok(),
    );
    (eye.eye, eye.body)
}

// Pin P3: a pawn standing on a gliding mover keeps its eye on its point of the
// drawn deck at every alpha, glide frame after glide frame, with no fixed tick.
#[test]
fn eye_stays_on_the_drawn_deck_through_a_glide() {
    let (mut registry, mover) = gliding_mover();
    // Endpoints pushed before the correction, on the uncorrected deck.
    let timing = timing(
        endpoint(Some((mover, at(0.0, 0.0))), on(&at(0.0, 0.0)), Vec3::ZERO),
        endpoint(Some((mover, at(0.1, 0.05))), on(&at(0.1, 0.05)), Vec3::ZERO),
    );
    for _ in 0..4 {
        for alpha in ALPHAS {
            let (eye, body) = eye_at(&timing, &registry, alpha);
            let deck = registry.interpolated_transform(mover, alpha).unwrap();
            assert!((eye - (on(&deck) + Vec3::Y * EYE_HEIGHT)).length() < 1.0e-4);
            assert!(
                (body.unwrap() - on(&deck)).length() < 1.0e-4,
                "mesh on the deck"
            );
        }
        crate::netcode::advance_mover_correction_glides(&mut registry, 1.0 / 60.0);
    }
}

/// The mover's next fixed tick on the corrected path: previous takes the
/// corrected pose, current moves 0.2 m and 0.1 rad on; the glide stays.
fn tick(registry: &mut EntityRegistry, mover: EntityId, next: Transform) {
    registry.snapshot_transforms();
    registry.set_component(mover, next).unwrap();
}

// Pins P15 and P4: stepping off a gliding deck, or onto one, moves the eye and
// the pawn mesh by no more than their own motion, and the eye keeps the drawn
// deck's place as the hand-off decays.
#[test]
fn leaving_or_landing_on_a_gliding_deck_hands_the_glide_to_the_world_offset() {
    let riding = |mover, pose: Transform| endpoint(Some((mover, pose)), on(&pose), Vec3::ZERO);
    let afoot = |centre: Vec3| endpoint(None, centre, Vec3::ZERO);

    // Leaving: the last interval on the deck was pushed on the corrected path.
    let (mut registry, mover) = gliding_mover();
    let mut leaving = timing(riding(mover, at(0.1, 0.05)), riding(mover, at(0.3, 0.15)));
    tick(&mut registry, mover, at(0.5, 0.25));
    let before = boundary_end(&leaving, &registry);
    let handed = push_eye_endpoint(&mut leaving, afoot(on(&at(0.5, 0.25))), &registry);
    assert!(handed.length() > 0.05, "the glide was in flight: {handed}");
    let after = eye_at(&leaving, &registry, 0.0);
    assert!(
        (after.0 - before.0).length() < 1.0e-4,
        "eye {:?} vs {:?}",
        after.0,
        before.0
    );
    assert!(
        (after.1.unwrap() - before.1.unwrap()).length() < 1.0e-4,
        "mesh"
    );
    // A tick on, the eye stands where the pawn does plus the glide at its point
    // decayed one step, and the offset carries it two steps on, as the world
    // offset decays: the residual never pauses on its way to the world position
    // (AC 18).
    let step = crate::netcode::PRESENTATION_OFFSET_DECAY_PER_TICK;
    let glide = before.0 - (on(&at(0.3, 0.15)) + Vec3::Y * EYE_HEIGHT);
    let end = eye_at(&leaving, &registry, 1.0).0;
    let afoot_eye = on(&at(0.5, 0.25)) + Vec3::Y * EYE_HEIGHT;
    assert!(
        (end - (afoot_eye + glide * step)).length() < 1.0e-4,
        "{end} vs {}",
        afoot_eye + glide * step
    );
    assert!((handed - glide * step * step).length() < 1.0e-4, "{handed}");

    // Landing: the first interval with the deck on both ends attaches.
    let (mut registry, mover) = gliding_mover();
    let mut landing = timing(afoot(on(&at(0.1, 0.05))), riding(mover, at(0.3, 0.15)));
    tick(&mut registry, mover, at(0.5, 0.25));
    let before = boundary_end(&landing, &registry);
    let handed = push_eye_endpoint(&mut landing, riding(mover, at(0.5, 0.25)), &registry);
    assert!(handed.length() > 0.05);
    let after = eye_at(&landing, &registry, 0.0);
    assert!((after.0 - before.0).length() < 1.0e-4);
    assert!((after.1.unwrap() - before.1.unwrap()).length() < 1.0e-4);
}

// With no glide in flight, attaching meets exactly: nothing is handed off.
#[test]
fn attaching_without_a_glide_hands_off_nothing() {
    let mut registry = EntityRegistry::new();
    let mover = registry.spawn(at(0.0, 0.0));
    tick(&mut registry, mover, at(0.1, 0.05));
    let riding = |pose: Transform| endpoint(Some((mover, pose)), on(&pose), Vec3::ZERO);
    let mut timing = timing(
        endpoint(None, on(&at(0.0, 0.0)), Vec3::ZERO),
        riding(at(0.1, 0.05)),
    );
    tick(&mut registry, mover, at(0.2, 0.1));
    let handed = push_eye_endpoint(&mut timing, riding(at(0.2, 0.1)), &registry);
    assert!(handed.length() < 1.0e-5, "{handed}");
}

// Pins P12 and P16: a mover that despawns under a standing pawn mid-glide, on
// a frame that runs no tick, hands the glide at the eye into the world offset
// before it leaves, so the eye does not step at any alpha.
#[test]
fn losing_a_gliding_mover_hands_its_glide_to_the_eye_at_every_alpha() {
    for alpha in ALPHAS {
        let (mut registry, mover) = gliding_mover();
        let mut timing = timing(
            endpoint(Some((mover, at(0.0, 0.0))), on(&at(0.0, 0.0)), Vec3::ZERO),
            endpoint(Some((mover, at(0.1, 0.05))), on(&at(0.1, 0.05)), Vec3::ZERO),
        );
        let presented = |timing: &FrameTiming, registry: &EntityRegistry| {
            present_eye(&timing.previous_state, &timing.current_state, alpha, |m| {
                registry.interpolated_transform(m, alpha).ok()
            })
        };
        let before = presented(&timing, &registry);
        registry.despawn(mover).unwrap();
        let after = presented(&timing, &registry);
        let mut prediction = crate::netcode::ClientPrediction::default();
        hand_off_eye_across_apply(&mut timing, &mut prediction, before, after, &[]);
        let now = presented(&timing, &registry);
        assert!((now.eye - before.eye).length() < 1.0e-5, "alpha {alpha}");
        assert!((prediction.presentation_offset() - (before.eye - after.eye)).length() < 1.0e-6);
    }
}

// Pin P7: a deck that snaps under the eye cuts the eye to the snapped deck on
// the same frame, with nothing left to blend from.
#[test]
fn snapping_deck_cuts_the_eye() {
    let (mut registry, mover) = gliding_mover();
    let mut timing = timing(
        endpoint(Some((mover, at(0.0, 0.0))), on(&at(0.0, 0.0)), Vec3::ZERO),
        endpoint(Some((mover, at(0.1, 0.05))), on(&at(0.1, 0.05)), Vec3::ZERO),
    );
    let presented = |timing: &FrameTiming, registry: &EntityRegistry| {
        present_eye(&timing.previous_state, &timing.current_state, 0.5, |m| {
            registry.interpolated_transform(m, 0.5).ok()
        })
    };
    let before = presented(&timing, &registry);
    registry.clear_presentation_correction(mover);
    let after = presented(&timing, &registry);
    let mut prediction = crate::netcode::ClientPrediction::default();
    hand_off_eye_across_apply(&mut timing, &mut prediction, before, after, &[MOVER]);
    assert!(timing.previous_state.body.is_none() && timing.current_state.body.is_none());
    assert_eq!(timing.current_state.position, after.eye);
    assert_eq!(prediction.presentation_offset(), Vec3::ZERO);
}

// Pin P20: with carry_yaw, leaving, landing on or losing a gliding deck moves
// the glide yaw the view drew into the render-only hand-off, so the drawn view
// does not turn; staying on one deck hands off nothing, and it decays.
#[test]
fn view_yaw_hands_off_a_gliding_carry_yaw_deck() {
    let dt = 1.0 / 60.0;
    // Leaving: drawn glide 0.2 rad on mover 4, none now.
    let left = next_view_yaw_handoff(0.0, (Some(4), 0.2), (None, 0.0, false), dt);
    assert!((left - 0.2).abs() < 1.0e-6);
    // Landing on a deck gliding 0.15 rad.
    let landed = next_view_yaw_handoff(0.0, (None, 0.0), (Some(4), 0.15, true), dt);
    assert!((landed + 0.15).abs() < 1.0e-6);
    // Same deck, its own glide shrinking: no hand-off.
    assert_eq!(
        next_view_yaw_handoff(0.0, (Some(4), 0.2), (Some(4), 0.1, true), dt),
        0.0
    );
    // Same deck, its glide gone (despawned, rebound): the drawn yaw hands off.
    let lost = next_view_yaw_handoff(0.0, (Some(4), 0.2), (Some(4), 0.0, false), dt);
    assert!((lost - 0.2).abs() < 1.0e-6);
    // In flight, it decays.
    let decayed = next_view_yaw_handoff(0.2, (None, 0.0), (None, 0.0, false), dt);
    assert!(decayed < 0.2 && decayed > 0.0);
}

// Pin P13: a carry_yaw correction that changes the spin rate lands on a frame
// that runs no fixed tick. The settled yaw takes the tick-start correction and
// the table the corrected tick turn, while the drawn deck glides on its
// predicted turn; the view keeps its yaw on the drawn deck at every alpha.
#[test]
fn carry_yaw_view_stays_on_the_drawn_deck_when_a_correction_changes_spin() {
    use crate::kinematic_mover::{MoverTickState, MoverTickStateTable};
    let state = |end_yaw: f32, turn: f32, entity| MoverTickState {
        entity,
        transform: at(0.0, end_yaw),
        linear_velocity: Vec3::ZERO,
        tick_delta: Vec3::ZERO,
        angular_velocity: Vec3::Y,
        tick_rotation_delta: Quat::from_rotation_y(turn),
        carry_yaw: true,
        tick_dt: 1.0 / 60.0,
    };
    let mut registry = EntityRegistry::new();
    let mover = registry.spawn(at(0.0, 0.0));
    registry.snapshot_transforms();
    // Predicted: +0.03 rad this tick. The host reversed it: -0.02 rad, ending
    // 0.05 rad back from the prediction.
    registry.set_component(mover, at(0.0, 0.03)).unwrap();
    let mut table = MoverTickStateTable::default();
    table.publish(MOVER, state(0.03, 0.03, mover));
    let mut camera = crate::camera::Camera::new(Vec3::ZERO, 1.0, 0.0);
    let deck_yaw = |registry: &EntityRegistry, alpha: f32| {
        super::world_up_yaw_delta(
            registry
                .interpolated_transform(mover, alpha)
                .unwrap()
                .rotation,
        )
    };
    let view_minus_deck = |camera: &crate::camera::Camera,
                           table: &MoverTickStateTable,
                           registry: &EntityRegistry,
                           alpha: f32| {
        let drawn = registry.interpolated_transform(mover, alpha).unwrap();
        drawn_deck_view_yaw(camera.yaw, table.get(MOVER).unwrap(), &drawn).unwrap()
            - deck_yaw(registry, alpha)
    };
    let before = view_minus_deck(&camera, &table, &registry, 0.3);
    registry
        .correct_transform(mover, at(0.0, -0.02), true)
        .unwrap();
    let correction = crate::netcode::MoverCorrection {
        pre_correction: at(0.0, 0.03),
        applied: None,
        network_id: postretro_net::wire::NetworkId(1),
        mover_id: MOVER,
        magnitude: 0.0,
        angle: 0.0,
        position_ticks: None,
        angle_ticks: None,
        authoritative_state: state(-0.02, -0.02, mover),
    };
    apply_authoritative_mover_corrections(
        &mut camera,
        postretro_foundation::GroundRef::Mover(MOVER),
        &mut table,
        &[correction],
    );
    for alpha in ALPHAS {
        let after = view_minus_deck(&camera, &table, &registry, alpha);
        assert!(
            (after - before).abs() < 1.0e-5,
            "alpha {alpha}: {after} vs {before}"
        );
    }
}

// Pin P6: an apply that cut the eye (a teleport adopted while riding held both
// endpoints at the arrival) carries nothing across: no shift, no offset.
#[test]
fn apply_time_cut_while_riding_stays_a_cut() {
    let (registry, mover) = gliding_mover();
    let mut timing = timing(
        endpoint(Some((mover, at(0.0, 0.0))), on(&at(0.0, 0.0)), Vec3::ZERO),
        endpoint(Some((mover, at(0.1, 0.05))), on(&at(0.1, 0.05)), Vec3::ZERO),
    );
    let presented = |timing: &FrameTiming| {
        present_eye(&timing.previous_state, &timing.current_state, 0.5, |m| {
            registry.interpolated_transform(m, 0.5).ok()
        })
    };
    let before = presented(&timing);
    let arrival = Vec3::new(40.0, 2.0, -7.0);
    timing.hold_state(InterpolableState::new(arrival));
    let after = presented(&timing);
    let mut prediction = crate::netcode::ClientPrediction::default();
    hand_off_eye_across_apply(&mut timing, &mut prediction, before, after, &[]);
    assert_eq!(timing.current_state.position, arrival);
    assert_eq!(timing.previous_state.position, arrival);
    assert_eq!(prediction.presentation_offset(), Vec3::ZERO);
}

/// One presented frame of a detach run.
struct RunFrame {
    /// Wall time at the frame's end.
    t: f64,
    alpha: f32,
    ticks: u32,
    /// The eye's residual from where it settles.
    residual: Vec3,
}

/// The detach push of a run.
struct Detach {
    frame: usize,
    /// The detach tick's index among its frame's ticks.
    tick_index: u32,
    /// The glide the deck drew at the push's boundary, by a clock of the
    /// run's own: the previous frame's glide, decayed over the wall time until
    /// the accumulator crossed the tick.
    boundary_glide: Vec3,
    /// The eye at alpha 0 after the push.
    after_push: Vec3,
}

struct DetachRun {
    frames: Vec<RunFrame>,
    detach: Detach,
    settled: Vec3,
}

/// One run of a pawn standing still on a deck at rest whose correction glides
/// along X, stepping off at `detach_tick`, with the client's tick rate at
/// `scale`, frames of `frame` wall time, and the accumulator starting `phase`
/// of a tick in. Runs in the frame loop's order: the frame's ticks, then its
/// glide advance, then the eye presented at its alpha.
fn detach_run(
    scale: f64,
    frame: Duration,
    phase: f64,
    detach_tick: u32,
    frames: usize,
) -> DetachRun {
    let rest = at(0.0, 0.0);
    let mut registry = EntityRegistry::new();
    // Drawn 0.5 m off, corrected onto its rest pose, then a tick at rest: both
    // interval ends at rest, the glide still whole.
    let mover = registry.spawn(at(0.5, 0.0));
    registry.snapshot_transforms();
    registry.correct_transform(mover, rest, true).unwrap();
    tick(&mut registry, mover, rest);
    let riding = |offset| endpoint(Some((mover, rest)), on(&rest), offset);
    let mut timing = timing(riding(Vec3::ZERO), riding(Vec3::ZERO));
    timing.set_time_scale(scale);
    let tick_secs = TICK_DURATION.as_secs_f64();
    timing.accumulator = Duration::from_secs_f64(phase * tick_secs);
    let tau = f64::from(crate::netcode::mover_glide_tau_secs());
    let mut prediction = crate::netcode::ClientPrediction::default();
    let settled = on(&rest) + Vec3::Y * EYE_HEIGHT;

    let mut ticks = 0u32;
    let mut presented = Vec::with_capacity(frames);
    let mut detach = None;
    for index in 0..frames {
        let leftover = timing.accumulator.as_secs_f64();
        let glide_before = registry
            .presentation_correction(mover)
            .map_or(Vec3::ZERO, |glide| glide.translation);
        let result = timing.accumulate(frame);
        for tick_index in 0..result.ticks {
            // client_tick order: the mover's tick, the endpoint built with the
            // offset this tick bakes in, the offset's decay, then the push.
            timing.enter_tick(tick_index);
            tick(&mut registry, mover, rest);
            ticks += 1;
            let offset = prediction.presentation_offset();
            let next = if ticks < detach_tick {
                riding(offset)
            } else {
                endpoint(None, on(&rest), offset)
            };
            crate::netcode::decay_local_presentation_offset(&mut prediction);
            let handed = push_eye_endpoint(&mut timing, next, &registry);
            if ticks == detach_tick {
                assert!(
                    handed.length() > 0.01,
                    "scale {scale}: the glide was in flight"
                );
                let crossed = ((f64::from(tick_index) + 1.0) * tick_secs - leftover) / scale;
                detach = Some(Detach {
                    frame: index,
                    tick_index,
                    boundary_glide: glide_before * (-crossed / tau).exp() as f32,
                    after_push: eye_at(&timing, &registry, 0.0).0,
                });
            }
            crate::netcode::shift_local_presentation_offset(&mut prediction, handed);
        }
        crate::netcode::advance_mover_correction_glides(&mut registry, result.frame_dt);
        let eye = eye_at(&timing, &registry, result.alpha).0;
        presented.push(RunFrame {
            t: frame.as_secs_f64() * (index + 1) as f64,
            alpha: result.alpha,
            ticks: result.ticks,
            residual: eye - settled,
        });
    }
    DetachRun {
        frames: presented,
        detach: detach.expect("the detach tick ran"),
        settled,
    }
}

/// The residual's mean decay rate, per second, over frames `from..=to`.
fn decay_rate(frames: &[RunFrame], from: usize, to: usize) -> f64 {
    let (from, to) = (&frames[from], &frames[to]);
    (f64::from(from.residual.length()) / f64::from(to.residual.length())).ln() / (to.t - from.t)
}

/// The eye steps at the detach push by this much: after it, against the deck
/// as drawn at its boundary.
fn detach_step(run: &DetachRun) -> f32 {
    (run.detach.after_push - (run.settled + run.detach.boundary_glide)).length()
}

// AC 18 (pin C13): a rider stepping off a deck mid-glide, at scale 1 and at
// each edge of the band. The glide decays in frame time at the pawn offset's
// τ; the world offset that takes it decays by its per-tick factor, and the
// band only scales the tick rate. So the eye does not step, and the residual's
// decay rate, with it the eye's speed, changes across the hand-off by the
// scale's share alone, never more than the band's.
#[test]
fn detaching_mid_glide_keeps_the_eye_still_and_its_speed_within_the_band() {
    const DETACH_TICK: u32 = 8;
    // About six ticks either side of the hand-off, clear of its own frame.
    const WINDOW: usize = 14;
    let frame = Duration::from_secs_f64(1.0 / 144.0);
    let tau = f64::from(crate::netcode::mover_glide_tau_secs());
    for scale in [1.0, 0.95, 1.05] {
        let run = detach_run(scale, frame, 0.0, DETACH_TICK, 72);
        let step = detach_step(&run);
        assert!(
            step < 1.0e-5,
            "scale {scale}: the eye steps {step} m at the hand-off"
        );
        let d = run.detach.frame;
        assert!(
            d > WINDOW,
            "scale {scale}: room before the detach frame {d}"
        );
        let glide_rate = decay_rate(&run.frames, d - WINDOW, d - 1);
        let offset_rate = decay_rate(&run.frames, d + 1, d + 1 + 2 * WINDOW);
        assert!(
            (glide_rate * tau - 1.0).abs() < 1.0e-3,
            "scale {scale}: the riding eye decays at the glide's τ"
        );
        let ratio = offset_rate / glide_rate;
        assert!(
            (ratio - scale).abs() < 0.005,
            "scale {scale}: the offset decays at the tick rate's share, ratio {ratio:.4}"
        );
    }
}

// AC 18 (pin C13), on the detach frame itself: at 60 Hz (about a tick a
// frame) and 30 Hz (two), the detach on each tick index of its frame, at
// several alphas, at scale 1 and each edge of the band. The push lands
// part-way through the frame, after last frame's glide advance; the eye must
// take the glide the deck draws at the push's boundary. Then it neither steps
// there nor pauses on the frame: it stands where that glide, decaying on the
// offset's per-tick law from the boundary, has reached at the frame's alpha.
#[test]
fn detach_frame_continues_the_glide_at_every_tick_index() {
    let step = crate::netcode::PRESENTATION_OFFSET_DECAY_PER_TICK;
    let tau = f64::from(crate::netcode::mover_glide_tau_secs());
    for (hz, frame) in [
        (60, Duration::from_nanos(16_666_667)),
        (30, Duration::from_nanos(33_333_333)),
    ] {
        for scale in [1.0, 0.95, 1.05] {
            let mut tick_indices = Vec::new();
            for phase in [0.05, 0.3, 0.55, 0.8] {
                for detach_tick in 4..=7 {
                    let row = format!("{hz} Hz, scale {scale}, phase {phase}, tick {detach_tick}");
                    let run = detach_run(scale, frame, phase, detach_tick, 12);
                    let detach = &run.detach;
                    assert!(detach.frame >= 1, "{row}: a riding frame first");
                    let jump = detach_step(&run);
                    assert!(jump < 1.0e-5, "{row}: the eye steps {jump} m");

                    // The handed glide's per-tick samples from the boundary,
                    // blended at the frame's alpha.
                    let on_frame = &run.frames[detach.frame];
                    let steps_on = (on_frame.ticks - 1 - detach.tick_index) as i32;
                    let expected = detach.boundary_glide
                        * step.powi(steps_on)
                        * (1.0 + (step - 1.0) * on_frame.alpha);
                    let off = (on_frame.residual - expected).length();
                    assert!(
                        off < 1.0e-5,
                        "{row}: residual {} vs {expected} on the detach frame",
                        on_frame.residual
                    );

                    // Law-free: over the detach frame the residual shrinks as
                    // the glide would have, short only of a per-tick blend's
                    // chord (under 1.6%) and, off scale 1, the band's share.
                    let before = run.frames[detach.frame - 1].residual.length();
                    let glide_share = (-frame.as_secs_f64() / tau).exp();
                    let ratio = f64::from(on_frame.residual.length()) / f64::from(before);
                    let tolerance = if scale == 1.0 { 0.017 } else { 0.06 };
                    assert!(
                        (ratio / glide_share - 1.0).abs() < tolerance,
                        "{row}: the residual keeps {ratio:.4} over the frame, the glide \
                         {glide_share:.4}"
                    );
                    tick_indices.push(detach.tick_index);
                }
            }
            assert!(tick_indices.contains(&0), "{hz} Hz, scale {scale}");
            if hz == 30 {
                assert!(
                    tick_indices.contains(&1),
                    "{hz} Hz, scale {scale}: a detach on a frame's second tick"
                );
            }
        }
    }
}

/// An eye endpoint for a pawn standing at `LOCAL` on mover `mover_id`.
fn riding_on(mover_id: u32, entity: EntityId, pose: Transform) -> InterpolableState {
    let centre = on(&pose);
    InterpolableState::following(
        centre + Vec3::Y * EYE_HEIGHT,
        EyeBody {
            centre,
            offset: Vec3::ZERO,
            mover: Some(EyeMover {
                mover_id,
                entity,
                pose,
            }),
        },
    )
}

// Changing decks: the interval whose ends stand on different decks presents in
// world space, so the push that opens it detaches from the gliding old deck by
// the detach law, and the next push attaches to the gliding new one. The eye
// steps at neither.
#[test]
fn changing_decks_detaches_from_the_old_then_attaches_to_the_new() {
    const OTHER: u32 = MOVER + 1;
    let (mut registry, old) = gliding_mover();
    let new = registry.spawn(at(3.0, 0.0));
    registry.correct_transform(new, at(3.2, 0.0), true).unwrap();
    let mut timing = timing(
        riding_on(MOVER, old, at(0.1, 0.05)),
        riding_on(MOVER, old, at(0.3, 0.15)),
    );
    let next_tick = |registry: &mut EntityRegistry, old_pose: Transform| {
        registry.snapshot_transforms();
        registry.set_component(old, old_pose).unwrap();
    };

    next_tick(&mut registry, at(0.5, 0.25));
    let before = boundary_end(&timing, &registry).0;
    let pushed = riding_on(OTHER, new, at(3.2, 0.0));
    let pushed_eye = pushed.position;
    let handed = push_eye_endpoint(&mut timing, pushed, &registry);
    let step = crate::netcode::PRESENTATION_OFFSET_DECAY_PER_TICK;
    let glide = before - (on(&at(0.3, 0.15)) + Vec3::Y * EYE_HEIGHT);
    assert!(glide.length() > 0.05, "the old deck glides: {glide}");
    assert!((eye_at(&timing, &registry, 0.0).0 - before).length() < 1.0e-4);
    assert!(
        (handed - glide * step * step).length() < 1.0e-4,
        "detach law: {handed} vs {}",
        glide * step * step
    );
    assert!((timing.current_state.position - (pushed_eye + glide * step)).length() < 1.0e-4);

    next_tick(&mut registry, at(0.7, 0.35));
    let before = boundary_end(&timing, &registry).0;
    let handed = push_eye_endpoint(&mut timing, riding_on(OTHER, new, at(3.2, 0.0)), &registry);
    let after = present_eye(&timing.previous_state, &timing.current_state, 0.0, |m| {
        registry.interpolated_transform(m, 0.0).ok()
    });
    assert_eq!(after.riding.map(|mover| mover.mover_id), Some(OTHER));
    assert!(
        (after.eye - before).length() < 1.0e-4,
        "attach keeps the eye"
    );
    assert!(handed.length() > 0.05, "the new deck's glide is cancelled");
}
