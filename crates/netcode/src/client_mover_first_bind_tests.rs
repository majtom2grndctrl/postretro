// A mover first bound by a pre-ack snapshot ahead of the predicted tick
// (E17--client-mover-clock-alignment AC 3 as restated; plan.md Block
// "Pre-ack first bind ahead of the clock", ruling B). The mover holds its
// sample's pose, unstepped, until the predicted tick reaches the sample's
// tick, then runs on from it: no glide back, no correction, and the entry's
// first ack re-times it forward only.
// See: context/plans/in-progress/E17--client-mover-clock-alignment/index.md
// §Acceptance · context/lib/networking.md §Snapshot apply ordering

#![cfg(test)]

use std::collections::HashMap;

use postretro_entities::Transform;
use postretro_net::harness::LinkConfig;

use super::client::MoverCorrection;
use super::client_mover_clock_harness_test_fixtures::{
    CLOCK_SEED, ClientMoverClockHarness, ClockHarnessConfig, FRAME_JITTER_US, PING_PONG_ID,
    ROTATOR_ID, is_nonzero,
};
use super::client_mover_clock_probe_test_fixtures::ProbeEvent;
use super::kinematic_mover::world_up_yaw;

const JOIN_FRAMES_MAX: u64 = 600;
const MEASURED_FRAMES: u64 = 600;

fn link(delay: u64, seed: u64) -> LinkConfig {
    LinkConfig {
        delay,
        jitter: 0,
        loss_probability: 0.0,
        seed,
    }
}

fn close(a: &Transform, b: &Transform) -> bool {
    (a.position - b.position).length() <= 1.0e-4
        && super::client_mover_clock_probe_test_fixtures::same_pose(
            &Transform {
                position: b.position,
                ..*a
            },
            b,
        )
}

/// The predicted tick each client frame ended at, from the probe's events.
fn frame_end_ticks(h: &ClientMoverClockHarness) -> HashMap<u64, u32> {
    let mut ends = HashMap::new();
    for event in &h.probe().events {
        let (frame, tick) = match *event {
            ProbeEvent::Apply { frame, after, .. }
            | ProbeEvent::EntryFrameEnd { frame, after, .. } => (frame, after),
            ProbeEvent::Tick {
                frame, predicted, ..
            } => (frame, predicted),
        };
        if let Some(tick) = tick {
            ends.insert(frame, tick);
        }
    }
    ends
}

/// The rotator's turn a correction made, in radians about world up: positive
/// is the way it spins.
fn signed_turn(correction: &MoverCorrection) -> f32 {
    let turn = world_up_yaw(correction.authoritative_state.transform.rotation)
        - world_up_yaw(correction.pre_correction.rotation);
    (turn + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI
}

// The rotator becomes replicable only after the entry, as a mover the join
// budget defers or one that becomes replicable late. The downlink then
// shortens from 120 ms to 20 ms, as a jittered link delivers a later snapshot
// faster than the entry's, so every pre-ack snapshot after it names a tick
// about six ticks past the predicted tick; the long uplink keeps the first
// ack about 300 ms out. The rotator's first baseline lands ahead of the clock.
//
// Before the hold (2026-12-05), the rotator landed whole on its own sample and
// stepped on from it, leading the clock: its next record seeded it at the
// clock, a glided step back of S − P ticks, and the first ack stepped it
// forward again.
#[test]
fn a_mover_first_bound_ahead_of_the_clock_holds_its_sample_until_the_tick_reaches_it() {
    let label = "late rotator";
    let mut config = ClockHarnessConfig::jittered(
        link(250, 0x1A7E),
        link(120, 0x1A7F),
        FRAME_JITTER_US,
        CLOCK_SEED,
    );
    config.probe = true;
    config.late_rotator = true;
    let mut h = ClientMoverClockHarness::new(config);

    // Run through the entry frame and one more.
    while !h.probe().events.iter().any(|event| {
        matches!(
            event,
            ProbeEvent::Apply {
                entry_set: true,
                ..
            }
        )
    }) {
        assert!(h.client_frames < JOIN_FRAMES_MAX, "{label}: an entry");
        h.step();
    }
    let entry_frame = h.client_frames;
    h.run_client_frames(2);
    assert!(
        h.first_ack_snapshot().is_none(),
        "{label}: the entry's first ack is still out"
    );
    h.relay.to_client.set_link(link(20, 0x1A7F));
    h.release_rotator();
    h.join(JOIN_FRAMES_MAX);
    h.run_client_frames(MEASURED_FRAMES);
    h.probe().assert_clean(label);

    let first_ack = h.first_ack_snapshot().expect("joined");
    let first_ack_frame = h.relay.applied_snapshots[first_ack].0;

    // The rotator's first bind: ahead of the clock, before the first ack.
    let (bind_index, (bind_frame, bind)) = h
        .relay
        .applied_snapshots
        .iter()
        .enumerate()
        .find(|(_, (_, sample))| {
            sample
                .mover_corrections
                .iter()
                .any(|correction| correction.mover_id == ROTATOR_ID)
        })
        .expect("the rotator binds");
    let sample_tick = bind.server_tick;
    let bound_at = bind.predicted_tick.expect("the entry set the clock");
    let ahead = sample_tick.wrapping_sub(bound_at) as i32;
    assert!(
        ahead >= 2 && bind_index < first_ack && *bind_frame > entry_frame,
        "{label}: the rotator first binds by a pre-ack snapshot after the entry, ahead of the \
         clock: S {sample_tick}, P {bound_at}, frame {bind_frame} (entry {entry_frame}, first \
         ack {first_ack_frame})"
    );
    let host_pose = h
        .host_side
        .borrow()
        .pose_at_label(sample_tick)
        .expect("the host's pose at the sample")
        .1;
    let bind_correction = bind
        .mover_corrections
        .iter()
        .find(|correction| correction.mover_id == ROTATOR_ID)
        .unwrap();
    assert!(
        close(&bind_correction.authoritative_state.transform, &host_pose),
        "{label}: the first bind lands whole on the sample"
    );

    // Held: every frame that ends before the clock passes the sample's tick
    // draws the sample's pose, still and with nothing to glide out.
    let ends = frame_end_ticks(&h);
    let held_frames: Vec<u64> = (*bind_frame..first_ack_frame)
        .filter(|frame| {
            ends.get(frame)
                .is_some_and(|&tick| (tick.wrapping_sub(sample_tick) as i32) <= 0)
        })
        .collect();
    assert!(
        held_frames.len() >= 2,
        "{label}: the hold spans frames: {held_frames:?} (S {sample_tick}, P {bound_at})"
    );
    for frame in &held_frames {
        let drawn = h
            .drawn
            .iter()
            .find(|drawn| drawn.client_frame == *frame)
            .unwrap_or_else(|| panic!("{label}: drawn at frame {frame}"));
        assert!(
            close(&drawn.rotator, &host_pose) && drawn.rotator_glide_rad < 1.0e-6,
            "{label}: frame {frame} draws the held sample with no glide: {drawn:?}, sample \
             {host_pose:?}"
        );
    }
    let probe = h.probe();
    assert!(
        probe.held_checks >= ahead as usize,
        "{label}: the probe accepted the hold at every tick before the sample's: {} checks for \
         {ahead} ticks",
        probe.held_checks
    );

    // No correction of either mover from the bind to the first ack: the
    // applies, the live ticks' reseeds and the frames' closes. The bind itself
    // lands whole, a cut from the unbound rotator's own pose, not a glide.
    let pre_ack = |frame: u64| frame >= *bind_frame && frame < first_ack_frame;
    let nonzero: Vec<(u64, u32, f32)> = h
        .relay
        .applied_snapshots
        .iter()
        .enumerate()
        .filter(|(_, (frame, _))| pre_ack(*frame))
        .flat_map(|(index, (frame, sample))| {
            sample
                .mover_corrections
                .iter()
                .filter(move |c| index != bind_index || c.mover_id != ROTATOR_ID)
                .map(move |c| (*frame, c))
        })
        .chain(
            h.relay
                .tick_mover_corrections
                .iter()
                .chain(&h.relay.end_frame_mover_corrections)
                .filter(|(frame, _)| pre_ack(*frame))
                .map(|(frame, c)| (*frame, c)),
        )
        .filter(|(_, correction)| is_nonzero(correction))
        .map(|(frame, correction)| {
            (
                frame,
                correction.mover_id,
                correction.magnitude.max(correction.angle),
            )
        })
        .collect();
    assert!(
        nonzero.is_empty(),
        "{label}: nothing corrects either mover before the first ack: {nonzero:?}"
    );
    let reseeds = h
        .relay
        .tick_mover_corrections
        .iter()
        .filter(|(frame, c)| pre_ack(*frame) && c.mover_id == ROTATOR_ID)
        .count();
    assert!(
        reseeds >= 1,
        "{label}: the live tick reaching the sample hands it to the rotator"
    );

    // The first ack re-times the clock forward only, and the rotator with it.
    for event in &probe.events {
        if let ProbeEvent::Apply {
            frame,
            before: Some(before),
            after: Some(after),
            acked: true,
            ..
        } = *event
            && frame == first_ack_frame
        {
            assert!(
                (after.wrapping_sub(before) as i32) >= 0,
                "{label}: the first ack re-times forward: {before} -> {after}"
            );
        }
    }
    for (frame, sample) in h.relay.applied_snapshots.iter() {
        if *frame != first_ack_frame {
            continue;
        }
        for correction in &sample.mover_corrections {
            if correction.mover_id == ROTATOR_ID && is_nonzero(correction) {
                assert!(
                    signed_turn(correction) > 0.0,
                    "{label}: the first ack turns the rotator forward: {correction:?}"
                );
            }
        }
    }

    // After the first ack only host holds and trims re-time either mover.
    let violations = h.ac1_violations();
    assert!(
        violations.is_empty(),
        "{label}: after the first ack every correction is a hold or trim: {violations:?}"
    );
    let report = h.report();
    assert!(
        report.rotator.applied > 200 && report.ping_pong.applied > 200,
        "{label}: both movers replicate through the window\n{report}"
    );
    println!(
        "{label}: S {sample_tick}, P at bind {bound_at} ({ahead} ahead), bind frame {bind_frame}, \
         held frames {held_frames:?}, first ack frame {first_ack_frame}, {} held checks; \
         ping-pong {PING_PONG_ID} and rotator corrected by nothing before the first ack",
        probe.held_checks
    );
}
