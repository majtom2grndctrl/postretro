// The client mover clock's rows on the dual-clock jittered harness: live and
// replay agreement, the pose invariant, frame shapes, host holds, ring
// overflow, wraps, participation entries, host-decided events and the outage.
// See: context/plans/in-progress/E17--client-mover-clock-alignment/index.md
// §Acceptance · context/lib/networking.md §Testing the conditioned link

#![cfg(test)]

use std::cell::Cell;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::{KinematicMoverComponent, MoverCommand, Transform};
use postretro_net::transport::Channel;

use super::client::MoverCorrection;
use super::client_mover_clock_harness_test_fixtures::{
    Ac1Row, CLOCK_SEED, ClientMoverClockHarness, ClockHarnessConfig, FRAME_JITTER_US, HostAction,
    HostEvent, PING_PONG_ID, ROTATOR_ID, Side, TimeScaleMode, correction_ticks, is_nonzero,
    mandated, retime_ticks, zero_delay,
};
use super::client_mover_clock_probe_test_fixtures::ProbeEvent;
use super::command_queue::{INPUT_BUFFER_MAX, INPUT_HOLD_TICKS, ResolutionSource};
use super::endpoint::{AppliedSnapshotSample, NetEndpoint};
use super::predict_reconcile_relay_link_test_fixtures::DatagramDrop;
use super::predict_reconcile_relay_test_fixtures::DrainedControl;

const JOIN_FRAMES_MAX: u64 = 600;
const MEASURED_FRAMES: u64 = 600;

fn light_link() -> ClockHarnessConfig {
    let link = super::predict_reconcile_harness_test_fixtures::light_link();
    ClockHarnessConfig::jittered(link, link, FRAME_JITTER_US, CLOCK_SEED)
}

fn probed(mut config: ClockHarnessConfig) -> ClockHarnessConfig {
    config.probe = true;
    config
}

fn run(config: ClockHarnessConfig, frames: u64) -> ClientMoverClockHarness {
    let mut harness = ClientMoverClockHarness::new(config);
    harness.join(JOIN_FRAMES_MAX);
    harness.run_client_frames(frames);
    harness
}

fn tick_le(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) <= 0
}

/// Every newest snapshot the client applied, with its frame.
fn newest(h: &ClientMoverClockHarness) -> Vec<(u64, &AppliedSnapshotSample)> {
    h.relay
        .applied_snapshots
        .iter()
        .filter(|(_, sample)| sample.accepted_newest)
        .map(|(frame, sample)| (*frame, sample))
        .collect()
}

/// [`newest`], each with the clock's floor gap on it
/// ([`ClientMoverClockHarness::floor_gaps`]).
fn newest_with_floor_gaps(h: &ClientMoverClockHarness) -> Vec<(u64, &AppliedSnapshotSample, u32)> {
    h.relay
        .applied_snapshots
        .iter()
        .zip(h.floor_gaps())
        .filter(|((_, sample), _)| sample.accepted_newest)
        .map(|((frame, sample), floor)| (*frame, sample, floor))
        .collect()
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

// AC 2, AC 3 and design D: with a short ping-pong path that reverses every
// 2.5 s and a rotator ramping its spin through the whole run, at zero delay
// and the mandated profile, every retained unacked input replays at the tick
// the live clock gives it and against the pose live stepping holds there (the
// newest against the live mover itself); after every apply and every
// predicted tick each mover stands at its newest sample stepped to the
// predicted tick; each predicted tick advances the clock by exactly one.
#[test]
fn live_and_replay_resolve_the_same_mover_tick_and_pose_through_reversals_and_a_spin_ramp() {
    for (label, config) in [("zero delay", zero_delay()), ("mandated", mandated())] {
        let mut config = probed(config);
        config.ping_pong_end = Vec3::new(1.5, 0.0, 0.0);
        config.rotator_spin = (0.0, 1.5, 0.1);
        let h = run(config, MEASURED_FRAMES);
        let probe = h.probe();
        probe.assert_clean(label);
        assert!(
            probe.replay_checks > 1_000
                && probe.replay_live_checks > 200
                && probe.pose_checks > 2_000,
            "{label}: the checks ran: {} replay, {} replay-vs-live, {} pose",
            probe.replay_checks,
            probe.replay_live_checks,
            probe.pose_checks
        );

        let side = h.host_side.borrow();
        let mut reversals = 0;
        let mut previous_dx = 0.0_f32;
        for pair in side.poses.windows(2) {
            let dx = pair[1].1.position.x - pair[0].1.position.x;
            if dx * previous_dx < 0.0 {
                reversals += 1;
            }
            if dx != 0.0 {
                previous_dx = dx;
            }
        }
        assert!(
            reversals >= 3,
            "{label}: the run crosses reversals ({reversals})"
        );
        let rate = h
            .relay
            .host_registry
            .get_component::<KinematicMoverComponent>(h.rotator.host)
            .unwrap()
            .spin_rate_rad_s;
        assert!(
            rate > 0.5 && rate < 1.5,
            "{label}: the rotator is still ramping at the end ({rate} rad/s)"
        );

        // AC 19: every sample the client keeps is one a snapshot delivered,
        // at that snapshot's tick.
        let NetEndpoint::Client { replication, .. } = &h.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        let delivered: std::collections::HashSet<u32> = h
            .relay
            .applied_snapshots
            .iter()
            .map(|(_, sample)| sample.server_tick)
            .collect();
        for mover_id in [PING_PONG_ID, ROTATOR_ID] {
            let samples: Vec<u32> = replication
                .mover_history()
                .samples(mover_id)
                .map(|sample| sample.server_tick)
                .collect();
            assert!(!samples.is_empty());
            assert!(
                samples.iter().all(|tick| delivered.contains(tick)),
                "{label}: mover {mover_id} history holds only snapshot ticks: {samples:?}"
            );
            let mut sorted = samples.clone();
            sorted.dedup();
            assert_eq!(
                sorted.len(),
                samples.len(),
                "{label}: one sample per snapshot tick"
            );
        }
    }
}

// AC 4: with the client at 20 Hz, slower than the snapshot rate, many frames
// apply two snapshots, from the entry's first frames before the first ack;
// each such frame leaves the clock and every mover where the newer alone
// would. At 120 Hz most frames run no fixed tick; a frame that applied and
// ran none leaves both where the apply put them.
#[test]
fn two_snapshots_in_one_frame_land_as_the_newer_alone_and_a_tickless_frame_keeps_the_apply() {
    let mut config = probed(zero_delay());
    config.client = config.client.clone().at_frame_rate_hz(20);
    let h = run(config, 300);
    let probe = h.probe();
    probe.assert_clean("20 Hz client");
    assert!(
        probe.multi_newest_frames > 50,
        "two newest snapshots in one frame: {} frames",
        probe.multi_newest_frames
    );

    // At zero delay the first ack lands within a frame or two; the light
    // link's round trip leaves several frames before it.
    let mut config = probed(light_link());
    config.client = config.client.clone().at_frame_rate_hz(20);
    let h = run(config, 300);
    let probe = h.probe();
    probe.assert_clean("20 Hz client, light link");
    assert!(
        probe.multi_newest_pre_ack_frames >= 1,
        "two newest snapshots in one frame before the first ack: {} of {} frames",
        probe.multi_newest_pre_ack_frames,
        probe.multi_newest_frames
    );

    let mut config = probed(zero_delay());
    config.client = config.client.clone().at_frame_rate_hz(120);
    let h = run(config, 600);
    let probe = h.probe();
    probe.assert_clean("120 Hz client");
    assert!(
        probe.zero_tick_apply_frames > 50,
        "frames that applied and ran no tick: {}",
        probe.zero_tick_apply_frames
    );
}

/// AC 5's late-command windows: the count of newest snapshot pairs whose
/// window holds a host tick that advanced past a command not yet arrived and
/// no hold or trim, and the count of those whose later snapshot corrected
/// either mover.
fn late_command_windows(h: &ClientMoverClockHarness) -> (usize, usize) {
    let start = h.first_ack_snapshot().expect("joined");
    let mut previous: Option<u32> = None;
    let (mut windows, mut corrected) = (0, 0);
    for (_, sample) in &h.relay.applied_snapshots[start..] {
        if !sample.accepted_newest {
            continue;
        }
        let Some(from) = previous.replace(sample.server_tick) else {
            continue;
        };
        if h.late_command_advances_between(from, sample.server_tick) == 0
            || h.held_and_trimmed_between(from, sample.server_tick) != (0, 0)
        {
            continue;
        }
        windows += 1;
        if sample.mover_corrections.iter().any(is_nonzero) {
            corrected += 1;
        }
    }
    (windows, corrected)
}

// AC 5: a host tick on which the client's cursor stood still re-times the
// predicted tick by exactly one on the next snapshot, for an idle pawn and a
// moving one, and each mover's correction is one tick of its motion. Client
// stalls of three ticks starve the host queue. A host tick that advanced past
// a late command re-times nothing.
#[test]
fn a_held_host_tick_retimes_by_one_tick_of_motion_and_a_late_command_advance_by_none() {
    for moving in [false, true] {
        let label = if moving { "moving pawn" } else { "idle pawn" };
        let mut config = probed(zero_delay());
        config.moving_pawn = moving;
        for frame in [150, 230, 310, 390, 470] {
            config.client = config.client.clone().with_hitch(frame, 50_000);
        }
        let h = run(config, MEASURED_FRAMES);
        h.probe().assert_clean(label);
        let violations = h.ac1_violations();
        assert!(violations.is_empty(), "{label}: {violations:?}");
        // The adaptive target deepens the queue after the first hitch, so a
        // later hitch may hold more than one tick or none; each held tick
        // re-times exactly one.
        let rows = h.ac1_rows();
        let held: Vec<&Ac1Row> = rows
            .iter()
            .filter(|row| row.held >= 1 && row.trimmed == 0)
            .collect();
        assert!(
            held.len() >= 2 && held.iter().any(|row| row.held == 1),
            "{label}: held ticks re-time both movers, one of them a single tick: {rows:?}"
        );
        for row in held {
            assert!(
                (row.correction_ticks - row.held as f32).abs() < 0.02,
                "{label}: each held tick corrects one tick of motion: {row:?}"
            );
        }
    }

    // The mandated profile with a moving pawn and no stall: only holds and
    // trims re-time.
    let mut config = probed(mandated());
    config.moving_pawn = true;
    let h = run(config, MEASURED_FRAMES);
    h.probe().assert_clean("mandated, moving");
    assert!(h.ac1_violations().is_empty());

    // An advance past a late command. Input resends ride the next datagram
    // with the following command, so on this harness's links a loss or a
    // reorder arrives as a delay and the adaptive target absorbs it: no
    // deep-buffer yield occurs. A client stall past the hold grace does it:
    // the host holds three ticks, then gives up and advances past the stalled
    // command, which arrives late. The give-up advances the cursor by one, as
    // a real command does, so the ack mapping re-times nothing. With 117 ms
    // stalls on the mandated profile one give-up lands in a snapshot window
    // with no hold; the other give-ups share a window with the holds before
    // them. The clock half is
    // `clock_a_gap_filled_advance_retimes_nothing_and_a_hold_retimes_one`.
    let mut config = probed(mandated());
    config.moving_pawn = true;
    for frame in (150..560).step_by(40) {
        config.client = config.client.clone().with_hitch(frame, 117_000);
    }
    let h = run(config, MEASURED_FRAMES);
    h.probe()
        .assert_clean("mandated, moving, stalls past the hold grace");
    assert!(h.ac1_violations().is_empty());
    let (windows, corrected) = late_command_windows(&h);
    println!(
        "late-command windows with stalls past the hold grace: {windows}, corrected {corrected}"
    );
    assert!(
        windows > 0,
        "a host tick advances past a late command with no hold or trim beside it"
    );
    assert_eq!(
        corrected, 0,
        "an advance past a late command re-times nothing"
    );
}

/// What the clock's floor did over one stalled run, from the first ack.
#[derive(Debug)]
#[allow(dead_code, reason = "read through Debug in the printed rows")]
struct FloorRun {
    /// Newest snapshots whose ack passed the newest command sent.
    floored: usize,
    largest_gap: u32,
    /// The largest gap a snapshot gave back: the previous snapshot's.
    largest_give_back: u32,
    /// The most negative net re-time on a snapshot that gave a gap back: the
    /// backward correction the give-back draws when no hold offsets it.
    most_backward: i64,
    /// AC 1 rows, and those whose correction the floor's gap moved.
    ac1_rows: usize,
    floor_rows: usize,
    /// Every floored or give-back snapshot.
    trace: Vec<FloorStep>,
}

/// One newest snapshot the floor moved or gave back on.
#[derive(Debug)]
#[allow(dead_code, reason = "read through Debug in the printed rows")]
struct FloorStep {
    frame: u64,
    server_tick: u32,
    ack: Option<u32>,
    newest_sent: u32,
    /// Since the previous newest snapshot.
    held: u32,
    trimmed: u32,
    /// The floor's gap on the previous newest snapshot and on this one.
    gap_before: u32,
    gap_after: u32,
    /// The ping-pong mover's correction, in ticks of its motion.
    ping_pong_ticks: Option<f32>,
}

/// Run `config` with client stalls of `stall_us` every 51 frames from frame
/// 100, probed, 600 frames past the join; assert the probe, AC 1 and every
/// re-time's direction, and return what the floor did.
fn stalled_floor_run(label: &str, config: ClockHarnessConfig, stall_us: u64) -> FloorRun {
    let mut config = probed(config);
    for frame in (100..1200).step_by(51) {
        config.client = config.client.clone().with_hitch(frame, stall_us);
    }
    let h = run(config, MEASURED_FRAMES);
    h.probe().assert_clean(label);

    let start = h.first_ack_snapshot().expect("joined");
    let floors = h.floor_gaps();
    let mut floor = FloorRun {
        floored: 0,
        largest_gap: 0,
        largest_give_back: 0,
        most_backward: 0,
        ac1_rows: 0,
        floor_rows: 0,
        trace: Vec::new(),
    };
    let mut previous: Option<(u32, u32)> = None;
    for (index, (frame, sample)) in h.relay.applied_snapshots.iter().enumerate().skip(start) {
        if !sample.accepted_newest {
            continue;
        }
        let gap = floors[index];
        if gap > 0 {
            floor.floored += 1;
            floor.largest_gap = floor.largest_gap.max(gap);
        }
        let Some((previous_tick, previous_gap)) = previous.replace((sample.server_tick, gap))
        else {
            continue;
        };
        if gap == 0 && previous_gap == 0 {
            continue;
        }
        let (held, trimmed) = h.held_and_trimmed_between(previous_tick, sample.server_tick);
        if previous_gap > 0 {
            floor.largest_give_back = floor.largest_give_back.max(previous_gap);
            floor.most_backward =
                floor
                    .most_backward
                    .min(retime_ticks(held, trimmed, previous_gap, gap));
        }
        floor.trace.push(FloorStep {
            frame: *frame,
            server_tick: sample.server_tick,
            ack: sample.acked_tick,
            newest_sent: sample.newest_sent,
            held,
            trimmed,
            gap_before: previous_gap,
            gap_after: gap,
            ping_pong_ticks: sample
                .mover_corrections
                .iter()
                .find(|c| c.mover_id == PING_PONG_ID && is_nonzero(c))
                .map(correction_ticks),
        });
    }

    let rows = h.ac1_rows();
    floor.ac1_rows = rows.len();
    floor.floor_rows = rows
        .iter()
        .filter(|row| row.floor_before != row.floor_after)
        .count();
    println!(
        "{label}: floored {} snapshots (largest gap {}), largest give-back {}, most backward \
         re-time {}, {} AC 1 rows ({} moved by the floor)",
        floor.floored,
        floor.largest_gap,
        floor.largest_give_back,
        floor.most_backward,
        floor.ac1_rows,
        floor.floor_rows
    );
    for entry in &floor.trace {
        println!("    {entry:?}");
    }
    let violations = h.ac1_violations();
    assert!(
        violations.is_empty(),
        "{label}: every correction is the held and trimmed ticks plus the floor's gap moved on \
         and given back; {} violations: {violations:#?}",
        violations.len()
    );
    // A correction reports only its size; the clock's own step carries the
    // direction.
    let first_ack_frame = h.relay.applied_snapshots[start].0;
    let wrong_way: Vec<_> = h
        .retimes()
        .into_iter()
        .filter(|r| r.frame > first_ack_frame && r.step != r.expected())
        .collect();
    assert!(
        wrong_way.is_empty(),
        "{label}: every re-time steps the clock by held − trimmed + gap − previous gap: \
         {wrong_way:#?}"
    );
    floor
}

// AC 1 with the clock's floor (owner ruling A, plan.md Block "AC 1 against
// AC 23's floor"). A 200 ms client stall outlasts the host's hold grace; at
// zero delay the host then neutral-walks its cursor past the newest command
// the client has sent, so a snapshot's ack passes it. The clock never names a
// tick before that snapshot's: it moves on by the gap there and the next
// snapshot gives it back. Every correction equals the held and trimmed ticks
// plus that pair, and the floor fires.
//
// Measured 2026-12-05 (seed `CLOCK_SEED`): the floor fired on 2 snapshots,
// each by a gap of 1 (ack one past the newest sent), each re-timing 2 ticks
// where the host held 1; the next snapshot, a frame or two later, gave the 1
// back and re-timed 1 where 2 were held. Largest give-back 1 tick,
// and no give-back drew a backward re-time: a hold beside it always outweighed
// it. 84 AC 1 rows, 8 of them moved by the floor (both movers, 4 snapshots).
#[test]
fn a_stall_past_the_hold_grace_at_zero_delay_floors_the_clock_and_the_next_snapshot_gives_it_back()
{
    let run = stalled_floor_run("zero delay, 200 ms stalls", zero_delay(), 200_000);
    assert!(
        run.floored > 0,
        "the host's cursor passes the client's newest command: {run:?}"
    );
    assert!(
        run.floor_rows > 0,
        "the floor's gap reaches a mover correction: {run:?}"
    );
    // The owner's concern: the forward-then-back split stays small. Each
    // give-back is one or two ticks, drawn through the correction glide.
    assert!(
        run.largest_give_back <= 2,
        "a give-back is at most two ticks: {run:?}"
    );
}

// The mandated twin: with the command in flight the ack stays at or below the
// newest command sent, so AC 1 holds; whether the floor fires is reported
// (2026-12-05: on no snapshot of 144 AC 1 rows).
#[test]
fn a_stall_past_the_hold_grace_on_the_mandated_profile_retimes_by_holds_trims_and_the_floor() {
    let run = stalled_floor_run("mandated, 200 ms stalls", mandated(), 200_000);
    println!(
        "mandated, 200 ms stalls: the floor fired on {} snapshots",
        run.floored
    );
}

// 300 ms stalls at zero delay: the longer stall walks further past the newest
// command sent. Under the old accounting (held − trimmed alone) these stalls
// gave 20 AC 1 violations, every one a floored snapshot or the one after it,
// and a probe without the floor gave 12 untraced ones (plan.md Block "AC 1
// against AC 23's floor"); with the floor's gap counted, none.
// Measured 2026-12-05: the floor fired on 26 snapshots, gaps up to 3, often on
// several snapshots drained in one frame after a stall, the gap growing to 2
// or 3 across them before a later frame gives it back; largest give-back 3
// ticks, but
// the holds beside each give-back offset all but at most 1 tick of it: the
// most backward net re-time was 1 tick. 152 AC 1 rows, 42 moved by the floor.
#[test]
fn a_300_ms_stall_at_zero_delay_floors_the_clock_and_the_next_snapshot_gives_it_back() {
    let run = stalled_floor_run("zero delay, 300 ms stalls", zero_delay(), 300_000);
    assert!(run.floored > 0, "the floor fires: {run:?}");
    assert!(
        run.most_backward >= -2,
        "a give-back draws a backward correction of at most two ticks: {run:?}"
    );
}

// AC 6: on the mandated profile snapshots overtake each other; an overtaken
// snapshot leaves the predicted tick unchanged and its movers land at it (the
// probe's per-sample check). The late first mover baseline is
// `late_first_mover_baseline_binds_and_advances_after_newer_empty`.
#[test]
fn an_overtaken_snapshot_leaves_the_predicted_tick() {
    let h = run(probed(mandated()), MEASURED_FRAMES);
    let probe = h.probe();
    probe.assert_clean("mandated");
    assert!(
        probe.overtaken_applied > 0,
        "the mandated profile reorders snapshots"
    );
}

// AC 7: a teleport-floor correction of the pawn, and a 1.5 s downlink outage
// that stalls the ack past the 64-input ring, leave the clock advancing one
// per tick and every mover at its newest sample stepped to it; after the
// outage live and replay agree per retained input, and every mover
// correction is a host hold or trim.
#[test]
fn a_teleport_floor_correction_and_ring_overflow_leave_the_clock_and_movers() {
    const OUTAGE: (u64, u64) = (9_000, 10_500);
    let mut config = probed(zero_delay());
    config.host_events = vec![HostEvent {
        at_counter: 300,
        action: HostAction::TeleportPawn(Vec3::new(0.0, 4.0, 0.0)),
    }];
    config.downlink_outage = Some(OUTAGE);
    let mut h = ClientMoverClockHarness::new(config);
    h.join(JOIN_FRAMES_MAX);
    let end_frame = h.client_frames + 900;
    // Through the outage, then to the frame that applies its first snapshot
    // after it: the ack it carries is the first past the overflowed ring.
    while h.relay.to_client.now() < OUTAGE.1 {
        h.step();
    }
    let applied = h.relay.applied_snapshots.len();
    let before_resume = h.probe().replay_checks;
    while h.relay.applied_snapshots.len() == applied {
        h.step();
    }
    let on_resume = h.probe().replay_checks - before_resume;
    h.run_client_frames(end_frame - h.client_frames);
    let after_outage = h.probe().replay_checks - before_resume;
    println!(
        "replay checks on the first apply after the outage {on_resume}, after it {after_outage}"
    );
    assert!(
        on_resume > 0,
        "the first apply after the outage replays its retained inputs against live"
    );
    assert!(
        after_outage > on_resume,
        "later applies keep replaying against live"
    );
    let probe = h.probe();
    probe.assert_clean("teleport and outage");
    assert!(
        h.relay
            .corrections
            .iter()
            .any(|correction| correction.sample.magnitude >= 3.0),
        "the host teleport reaches the client as a teleport-floor correction"
    );
    let violations = h.ac1_violations();
    assert!(violations.is_empty(), "{violations:?}");
    let longest_gap = newest(&h)
        .windows(2)
        .map(|pair| pair[1].1.server_tick.wrapping_sub(pair[0].1.server_tick))
        .max()
        .unwrap();
    assert!(
        longest_gap > 64,
        "the outage stalls the ack past the ring ({longest_gap} ticks)"
    );
}

// AC 9: across the command-tick wrap and the server-tick wrap the predicted
// tick advances one per tick and movers take no correction but holds and
// trims.
#[test]
fn the_predicted_tick_crosses_both_wraps_one_per_tick() {
    let mut h = ClientMoverClockHarness::new(probed(zero_delay()));
    h.relay.host_tick = u32::MAX - 500;
    {
        let NetEndpoint::Client { prediction, .. } = &mut h.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        prediction.set_next_client_tick_for_test(u32::MAX - 300);
    }
    h.join(JOIN_FRAMES_MAX);
    h.run_client_frames(MEASURED_FRAMES);
    let probe = h.probe();
    probe.assert_clean("wraps");
    let violations = h.ac1_violations();
    assert!(violations.is_empty(), "{violations:?}");
    let ticks: Vec<(u32, u32)> = probe
        .events
        .iter()
        .filter_map(|event| match *event {
            ProbeEvent::Tick {
                client_tick,
                predicted: Some(predicted),
                ..
            } => Some((client_tick, predicted)),
            _ => None,
        })
        .collect();
    assert!(
        ticks.windows(2).any(|pair| pair[1].0 < pair[0].0),
        "the command tick wraps"
    );
    assert!(
        ticks.windows(2).any(|pair| pair[1].1 < pair[0].1),
        "the predicted tick wraps"
    );
    assert!(h.report().ping_pong.applied > 200);
}

/// One participation entry as the client saw it; each row prints it.
#[derive(Debug)]
#[allow(dead_code, reason = "read through Debug in the printed rows")]
struct EntryRow {
    entry_frame: u64,
    first_ack_frame: u64,
    /// The predicted tick's step at the unacked entry frame's close: back by
    /// the commands the frame sent after its applies.
    entry_frame_end: i32,
    /// The predicted tick's step on the entry's first ack.
    retime: i32,
    /// Round trip in ticks plus the trim trigger depth.
    bound: u32,
    /// Host held ticks and trimmed commands from entry to first ack.
    held: u32,
    trimmed: u32,
}

/// Check the entry after probe event `from_event`: the entry frame sets the
/// clock and draws no glide; nothing re-times until the first ack; the first
/// ack re-times each mover at most once, forward within the bound; then
/// every correction until `until_frame` is a host hold or trim. The clock is
/// never cleared.
fn check_entry(
    h: &ClientMoverClockHarness,
    from_event: usize,
    until_frame: u64,
    label: &str,
) -> EntryRow {
    let probe = h.probe();
    probe.assert_clean(label);
    let events = &probe.events[from_event..];
    let entry = events
        .iter()
        .position(|event| {
            matches!(
                event,
                ProbeEvent::Apply {
                    entry_set: true,
                    ..
                }
            )
        })
        .unwrap_or_else(|| panic!("{label}: an entry"));
    let ProbeEvent::Apply {
        frame: entry_frame,
        acked: entry_acked,
        ..
    } = events[entry]
    else {
        unreachable!()
    };
    let mut first_ack = entry_acked.then_some((entry_frame, 0));
    let mut frame_end_rebase = 0;
    for event in &events[entry + 1..] {
        if first_ack.is_some() {
            break;
        }
        match *event {
            ProbeEvent::EntryFrameEnd {
                frame,
                before,
                after,
            } => {
                // The entry frame's close moves the clock past its own
                // commands, back to the newest snapshot it applied.
                assert_eq!(
                    frame, entry_frame,
                    "{label}: only the entry frame's close moves the clock"
                );
                frame_end_rebase = after.unwrap().wrapping_sub(before.unwrap()) as i32;
            }
            ProbeEvent::Apply {
                frame,
                before,
                after,
                acked,
                entry_set,
                ..
            } => {
                assert!(!entry_set, "{label}: one entry");
                let step = after.unwrap().wrapping_sub(before.unwrap()) as i32;
                if acked {
                    first_ack = Some((frame, step));
                } else {
                    assert_eq!(
                        step, 0,
                        "{label}: frame {frame} re-timed before the first ack"
                    );
                }
            }
            ProbeEvent::Tick { predicted, .. } => {
                assert!(predicted.is_some(), "{label}: the clock is never cleared")
            }
        }
    }
    let (first_ack_frame, retime) = first_ack.unwrap_or_else(|| panic!("{label}: a first ack"));
    // The close that moved the clock landed both movers on it.
    if frame_end_rebase != 0 {
        let landed: Vec<u32> = h
            .relay
            .end_frame_mover_corrections
            .iter()
            .filter(|(frame, _)| *frame == entry_frame)
            .map(|(_, correction)| correction.mover_id)
            .collect();
        assert!(
            landed.contains(&PING_PONG_ID) && landed.contains(&ROTATOR_ID),
            "{label}: the entry frame's close lands both movers: {landed:?}"
        );
    }
    // From the entry on: at connect nothing has set the clock before it.
    assert!(
        events[entry..].iter().all(|event| match event {
            ProbeEvent::Tick { predicted, .. } => predicted.is_some(),
            ProbeEvent::Apply { after, .. } | ProbeEvent::EntryFrameEnd { after, .. } =>
                after.is_some(),
        }),
        "{label}: the clock is never cleared"
    );

    // The entry frame lands every mover whole.
    let drawn = h
        .drawn
        .iter()
        .find(|drawn| drawn.client_frame == entry_frame)
        .unwrap_or_else(|| {
            let near: Vec<u64> = h
                .drawn
                .iter()
                .map(|drawn| drawn.client_frame)
                .filter(|frame| frame.abs_diff(entry_frame) < 5)
                .collect();
            let registry = &h.relay.client_registry;
            panic!(
                "{label}: drawn at the entry frame {entry_frame}; near: {near:?}, last {:?}; \
                 ping-pong exists {} -> {:?}",
                h.drawn.last().map(|d| d.client_frame),
                registry.exists(h.ping_pong.client),
                registry
                    .presentation()
                    .interpolated_transform(h.ping_pong.client, 0.5)
            )
        });
    assert!(
        drawn.ping_pong_glide_m < 1.0e-6 && drawn.rotator_glide_rad < 1.0e-6,
        "{label}: the entry frame draws no correction: {drawn:?}"
    );

    let newest = newest(h);
    let entry_tick = newest
        .iter()
        .find(|(frame, _)| *frame == entry_frame)
        .unwrap()
        .1
        .server_tick;
    let ack_tick = newest
        .iter()
        .rev()
        .find(|(frame, _)| *frame == first_ack_frame)
        .unwrap()
        .1
        .server_tick;
    for (frame, sample) in &newest {
        if *frame > entry_frame && *frame < first_ack_frame {
            assert!(
                !sample.mover_corrections.iter().any(is_nonzero),
                "{label}: frame {frame}: no mover correction before the first ack"
            );
        }
    }
    // Up to the first acked snapshot. A later snapshot drained in the same
    // frame re-times only by the host's holds and trims since the one before
    // it, as every snapshot after the first ack does.
    let ping_pong = |sample: &AppliedSnapshotSample| {
        sample
            .mover_corrections
            .iter()
            .find(|c| c.mover_id == PING_PONG_ID && is_nonzero(c))
            .map(correction_ticks)
    };
    let window: Vec<(u64, &AppliedSnapshotSample, u32)> = newest_with_floor_gaps(h)
        .into_iter()
        .filter(|(frame, _, _)| *frame > entry_frame && *frame <= first_ack_frame)
        .collect();
    let acked_at = window
        .iter()
        .position(|(_, sample, _)| sample.acked_tick.is_some())
        .unwrap_or(window.len().saturating_sub(1));
    // Empty when the entry frame itself acked: the set took the ack mapping.
    let ping_pong_retimes = window
        .iter()
        .take(acked_at + 1)
        .filter(|(_, sample, _)| ping_pong(sample).is_some())
        .count();
    for pair in window[acked_at..].windows(2) {
        let (_, before, floor_before) = pair[0];
        let (frame, after, floor_after) = pair[1];
        if let Some(ticks) = ping_pong(after) {
            let (held, trimmed) = h.held_and_trimmed_between(before.server_tick, after.server_tick);
            let expected = retime_ticks(held, trimmed, floor_before, floor_after);
            assert!(
                (ticks - expected.unsigned_abs() as f32).abs() <= 0.05,
                "{label}: frame {frame}: a snapshot after the first ack in its frame re-times \
                 {ticks} ticks, not the {} that the {held} held and {trimmed} trimmed since the \
                 one before give, with the floor gap {floor_before} then {floor_after}",
                expected.unsigned_abs()
            );
        }
    }
    assert!(
        ping_pong_retimes <= 1,
        "{label}: the first ack re-times at most once; entry {entry_frame}, ack {first_ack_frame}: {:?}",
        newest
            .iter()
            .filter(|(frame, _)| *frame >= entry_frame && *frame <= first_ack_frame + 1)
            .map(|(frame, sample)| (
                frame,
                sample.server_tick,
                sample.acked_tick,
                sample.predicted_tick,
                sample
                    .mover_corrections
                    .iter()
                    .map(|c| (c.mover_id, c.position_ticks, c.angle_ticks))
                    .collect::<Vec<_>>()
            ))
            .collect::<Vec<_>>()
    );

    let bound = h.rtt_ticks() + INPUT_BUFFER_MAX as u32;
    let (held_to_ack, trimmed_to_ack) = h.held_and_trimmed_between(entry_tick, ack_tick);
    assert!(
        retime >= 0 && retime as u32 <= bound,
        "{label}: the first ack re-times forward within {bound} ticks, not {retime} \
         (host held {held_to_ack}, trimmed {trimmed_to_ack} from entry to first ack); \
         events {:#?}; snapshots {:?}",
        events
            .iter()
            .filter(|event| match event {
                ProbeEvent::Apply { frame, .. }
                | ProbeEvent::Tick { frame, .. }
                | ProbeEvent::EntryFrameEnd { frame, .. } =>
                    *frame + 1 >= entry_frame && *frame <= first_ack_frame,
            })
            .collect::<Vec<_>>(),
        newest
            .iter()
            .filter(|(frame, _)| *frame + 1 >= entry_frame && *frame <= first_ack_frame)
            .map(|(frame, sample)| (
                frame,
                sample.server_tick,
                sample.acked_tick,
                sample.predicted_tick
            ))
            .collect::<Vec<_>>()
    );
    let violations: Vec<Ac1Row> = h
        .ac1_rows()
        .into_iter()
        .filter(|row| row.client_frame > first_ack_frame && row.client_frame <= until_frame)
        .filter(Ac1Row::is_violation)
        .collect();
    assert!(
        violations.is_empty(),
        "{label}: after the first ack only holds and trims re-time: {violations:?}"
    );
    let (held, trimmed) = h.held_and_trimmed_between(entry_tick, ack_tick);
    EntryRow {
        entry_frame,
        first_ack_frame,
        entry_frame_end: frame_end_rebase,
        retime,
        bound,
        held,
        trimmed,
    }
}

fn run_until_frame_with(h: &mut ClientMoverClockHarness, frames: u64) {
    h.run_client_frames(frames);
}

// AC 12 and 13 at connect: the entry's first frame sets the clock with no
// drawn correction; the first ack re-times forward within the round trip
// plus the trim depth, once; then only holds and trims.
#[test]
fn connect_entry_sets_the_clock_silently_and_the_first_ack_retimes_forward_once() {
    for (label, config) in [("zero delay", zero_delay()), ("mandated", mandated())] {
        let h = run(probed(config), MEASURED_FRAMES);
        let row = check_entry(&h, 0, u64::MAX, label);
        println!("{label} connect: {row:?}");
    }
}

// AC 12, 13 and 1 with an idle pawn. The connect row's pawn rides the moving
// deck, so its baseline id moves every tick and every snapshot resends it. A
// pawn standing still on static ground keeps its baseline id, so the host
// sends its record only while its cursor is unconfirmed: once the client acks
// a snapshot carrying the cursor and the cursor still stands, the host omits
// the record, and the clock reads that omission as "the host's cursor is the
// newest one this client received". The first ack still re-times at most
// once, forward, and afterwards every correction is a host hold or trim, the
// omitting snapshots' included.
//
// Lead control keeps the host's buffer deep enough that the cursor never
// stands for a round trip, so 120 frames after the first ack the row starves
// the host of commands until it omits the record at its frontier freeze, or
// holds through its grace (`stand_idle_pawns_cursor`). The client resumes
// before the host's give-up could pass its newest command: past that, the
// clock's zero floor re-times too, and this row tests the omission, not the
// floor (the floor's rows are `a_stall_past_the_hold_grace_…` above), so it
// asserts the host never resolves past it. On the mandated
// link the ack lands after the freeze ends, so only the zero-delay run must
// omit; the mandated run reports its count.
//
// Each entry loses its first snapshot, so the pawn's first baseline re-pends
// and goes out again once the stream has resolved: it carries a cursor, and
// that cursor advances every tick while the baseline is in flight for a round
// trip. That is where the premise is tested hardest.
#[test]
fn idle_pawn_entry_retimes_once_forward_and_then_only_by_holds_and_trims() {
    for (label, config, must_omit) in [
        ("zero delay", zero_delay(), true),
        ("mandated", mandated(), false),
    ] {
        let mut config = probed(config);
        config.idle_pawn = true;
        let mut h = ClientMoverClockHarness::new(config);
        let connect_dropped = Rc::new(Cell::new(false));
        h.relay.down_drop = Some(drop_next_snapshot_datagram(connect_dropped.clone()));
        h.join(JOIN_FRAMES_MAX);
        let joined = h.client_frames;
        let pawn = h.relay.allocator.stamp(h.relay.host_pawn).0;
        let settled = h.relay.server_replication.current_baseline_id(pawn);
        h.run_client_frames(STARVE_AFTER_FRAMES);
        let stand_from = h.relay.queue_trace.len();
        let starved = stand_idle_pawns_cursor(&mut h);
        h.run_client_frames(MEASURED_FRAMES.saturating_sub(h.client_frames - joined));
        let past_newest: Vec<u32> = h.relay.queue_trace[stand_from..]
            .iter()
            .filter(|t| match (t.cursor_after, t.newest_client_tick) {
                (Some(cursor), Some(newest)) => !tick_le(cursor, newest),
                _ => false,
            })
            .map(|t| t.server_tick)
            .collect();
        assert!(
            past_newest.is_empty(),
            "{label}: the host resolves past the client's newest command at host ticks \
             {past_newest:?}, where the clock's zero floor re-times"
        );
        assert_eq!(
            h.relay.server_replication.current_baseline_id(pawn),
            settled,
            "{label}: the pawn stands still, so only its cursor moves"
        );
        assert!(
            connect_dropped.get(),
            "{label}: the connect entry lost a snapshot"
        );
        let row = check_entry(&h, 0, u64::MAX, label);
        let omitted = own_pawn_omissions_after(&h, row.first_ack_frame);
        assert!(
            !must_omit || omitted > 0,
            "{label}: the host omitted the idle pawn's record after the first ack"
        );
        println!(
            "{label} idle-pawn connect: {row:?}; {omitted} omitted after the first ack, \
             {starved} client frames starved"
        );

        let mark = h.probe().events.len();
        let epoch = h.participation_epoch();
        h.host_holds();
        h.run_client_frames(60);
        assert_ne!(
            h.participation_epoch(),
            epoch,
            "{label}: the client demoted"
        );
        let repromotion_dropped = Rc::new(Cell::new(false));
        h.relay.down_drop = Some(drop_next_snapshot_datagram(repromotion_dropped.clone()));
        h.host_repromotes();
        h.run_client_frames(MEASURED_FRAMES);
        assert!(
            repromotion_dropped.get(),
            "{label}: the re-promotion entry lost a snapshot"
        );
        let row = check_entry(&h, mark, u64::MAX, label);
        let omitted = own_pawn_omissions_after(&h, row.first_ack_frame);
        println!("{label} idle-pawn re-promotion: {row:?}; {omitted} omitted after the first ack");
    }
}

/// Client frames after the idle-pawn row's join before it starves the host.
const STARVE_AFTER_FRAMES: u64 = 120;
/// The host's fixed-tick time scale while the idle-pawn row starves it. A
/// frontier freeze stands a cursor for at most `INPUT_HOLD_TICKS` + 1 host
/// ticks. The client's ack of the snapshot that first carries it reaches the
/// host about three frames later: the snapshot leaves at the host's next poll,
/// the ack at the client's poll after the frame that applied it. At 60 Hz
/// frames on both sides that misses the next snapshot, two ticks on, unless
/// frame jitter lines up. A fixed starve of 2 to 6 frames omitted in at most 4
/// of 19 starve phases and frame seeds; from 5 frames some runs walked past
/// the client's newest command, and from 6 some failed AC 1. Slowed ticks
/// leave the host's frames polling, reading acks and sending, so the ack
/// lands inside the freeze, as on frames well above the tick rate. Every
/// scale from 0.5 to 0.1 omitted once, at the freeze, in all 59 zero-delay
/// phase and seed variants measured, with no walk; this is the middle.
const HOST_STAND_TIME_SCALE: f64 = 0.25;
/// Client frames the stand may take before the row fails: the zero-delay run
/// measured 17 to 32, the mandated run up to 59.
const STAND_FRAMES_MAX: u64 = 120;

/// Starve the host of the idle pawn's commands until it omits the pawn's
/// record, and resume before its give-up can pass the client's newest command.
/// Returns the client frames starved.
///
/// The client runs at a time scale too small to drain a tick: its frames still
/// receive, apply and ack snapshots, and its accumulator drains at most the
/// tick it had left. The host, at [`HOST_STAND_TIME_SCALE`], spends its
/// buffered depth and freezes the cursor at the frontier. The client resumes
/// once it applies a snapshot without the record, or once the host has held
/// through its grace, so it stamps a command before any give-up snapshot
/// reaches it. The host's scale returns once its cursor moves on.
fn stand_idle_pawns_cursor(h: &mut ClientMoverClockHarness) -> u64 {
    let frontier_holds = |h: &ClientMoverClockHarness, from: usize| {
        h.relay.queue_trace[from..]
            .iter()
            .rev()
            .take_while(|t| {
                t.source == Some(ResolutionSource::Held)
                    && t.cursor_before.is_some()
                    && t.cursor_before == t.cursor_after
                    && t.pending_after == 0
            })
            .count() as u32
    };
    let omitted = |h: &ClientMoverClockHarness, from: usize| {
        h.relay.applied_snapshots[from..]
            .iter()
            .any(|(_, sample)| sample.accepted_newest && sample.acked_tick.is_none())
    };
    let cursor = |h: &ClientMoverClockHarness| {
        h.relay
            .queue_trace
            .last()
            .and_then(|trace| trace.cursor_after)
    };
    let (trace_from, applied_from, frames_from) = (
        h.relay.queue_trace.len(),
        h.relay.applied_snapshots.len(),
        h.client_frames,
    );
    let host_scale = h.host_clock.time_scale();
    let resume = h.set_time_scale_mode(TimeScaleMode::Forced(0.01));
    h.host_clock.set_time_scale(HOST_STAND_TIME_SCALE);
    while !omitted(h, applied_from) && frontier_holds(h, trace_from) < INPUT_HOLD_TICKS {
        assert!(
            h.client_frames - frames_from < STAND_FRAMES_MAX,
            "the host omits the record or holds through its grace"
        );
        h.step();
    }
    let starved = h.client_frames - frames_from;
    let stood = cursor(h);
    h.set_time_scale_mode(resume);
    while cursor(h) == stood {
        assert!(
            h.client_frames - frames_from < STAND_FRAMES_MAX,
            "the host's cursor moves on once the client resumes"
        );
        h.step();
    }
    h.host_clock.set_time_scale(host_scale);
    starved
}

/// Newest snapshots applied after `first_ack_frame` with no own-pawn record,
/// so no reconcile ack: the host had the client's ack of its standing cursor.
fn own_pawn_omissions_after(h: &ClientMoverClockHarness, first_ack_frame: u64) -> usize {
    newest(h)
        .iter()
        .filter(|(frame, sample)| *frame > first_ack_frame && sample.acked_tick.is_none())
        .count()
}

/// Drop the next host datagram on the snapshot channel, once, marking
/// `dropped`.
fn drop_next_snapshot_datagram(dropped: Rc<Cell<bool>>) -> DatagramDrop {
    Box::new(move |datagram| {
        let drop = !dropped.get() && datagram.channel == Some(Channel::Snapshot);
        if drop {
            dropped.set(true);
        }
        drop
    })
}

// AC 12 and 13 across a re-promotion without reload: the clock runs on
// through the hold, the new entry sets it silently, and the boarding client
// sees the first ack's re-time and then only holds and trims.
#[test]
fn repromotion_without_reload_sets_the_clock_silently() {
    for (label, config) in [("zero delay", zero_delay()), ("mandated", mandated())] {
        let mut h = run(probed(config), 120);
        let mark = h.probe().events.len();
        let epoch = h.participation_epoch();
        h.host_holds();
        run_until_frame_with(&mut h, 60);
        assert_ne!(
            h.participation_epoch(),
            epoch,
            "{label}: the client demoted"
        );
        h.host_repromotes();
        h.run_client_frames(400);
        let row = check_entry(&h, mark, u64::MAX, label);
        println!("{label} re-promotion: {row:?}");
    }
}

// AC 12 and 13 across a relevel whose client side stalls 1.4 s while held,
// so host ticks and client commands across the hold differ by over a second.
#[test]
fn relevel_with_holds_a_second_apart_sets_the_clock_silently() {
    for (label, config) in [("zero delay", zero_delay()), ("mandated", mandated())] {
        let mut h = run(probed(config), 120);
        let mark = h.probe().events.len();
        h.host_relevels();
        h.run_client_frames(20);
        h.client_clock.hitch_next_frame(1_400_000);
        h.run_client_frames(3);
        h.client_follows_relevel();
        h.run_client_frames(400);
        let row = check_entry(&h, mark, u64::MAX, label);
        println!("{label} relevel: {row:?}");
    }
}

// AC 12: a demotion and a re-promotion drained in one client frame. The
// client stalls 100 ms while the host holds and re-promotes, so the Holding
// and the re-promotion land in one frame; its catch-up burst stays under the
// trim trigger, and the host trims nothing before the first ack. The 300 ms
// stall below puts a trimmed backlog in the entry frame.
#[test]
fn demotion_and_repromotion_in_one_frame_set_the_clock_silently() {
    let _ = demote_and_repromote_in_one_frame("100 ms stall", 100_000);
}

// The 300 ms stall puts a hitch inside the entry frame: the frame applies the
// entry, then runs 14 catch-up ticks whose commands the host's stream start
// trims. The entry counts only commands sent after the entry frame (owner
// ruling A, plan.md Block), so the frame's close rebases the clock back to the
// entry snapshot's tick and lands movers whole there, and the first ack
// re-times forward, as at every other entry.
#[test]
fn demotion_and_repromotion_in_one_hitched_frame_keep_a_trimmed_backlog_out() {
    let label = "300 ms stall, trimmed backlog";
    let row = demote_and_repromote_in_one_frame(label, 300_000);
    assert!(
        row.entry_frame_end < -2,
        "{label}: the entry frame's close takes back its catch-up commands: {row:?}"
    );
}

fn demote_and_repromote_in_one_frame(label: &str, stall_us: u64) -> EntryRow {
    {
        let mut h = run(probed(zero_delay()), 120);
        while h.step() != Side::Client {}
        h.client_clock.hitch_next_frame(stall_us);
        while h.step() != Side::Client {}
        let mark = h.probe().events.len();
        let drained_mark = h.relay.drained_controls.len();
        let epoch = h.participation_epoch();
        h.host_holds();
        while h.step() != Side::Host {}
        h.host_repromotes();
        while h.step() != Side::Host {}
        while h.step() != Side::Client {}
        let holding_frames: Vec<u64> = h.relay.drained_controls[drained_mark..]
            .iter()
            .filter(|(_, control)| *control == DrainedControl::Holding)
            .map(|(frame, _)| *frame)
            .collect();
        assert_eq!(
            holding_frames,
            vec![h.client_frames],
            "{label}: the Holding drained in the stalled frame"
        );
        assert!(
            !holding_frames.is_empty(),
            "{label}: the Holding drained ({holding_frames:?})"
        );
        let new_epoch = h.participation_epoch();
        assert!(
            new_epoch.is_some() && new_epoch != epoch,
            "{label}: demoted and re-promoted in one frame ({epoch:?} -> {new_epoch:?})"
        );
        h.run_client_frames(400);
        let row = check_entry(&h, mark, u64::MAX, label);
        println!("{label} demote+re-promote in one frame: {row:?}");
        row
    }
}

/// The first newest snapshot at or after `label` and the frame it applied in.
fn first_snapshot_showing(
    h: &ClientMoverClockHarness,
    label: u32,
) -> (u64, &AppliedSnapshotSample) {
    let start = h.first_ack_snapshot().expect("joined");
    h.relay.applied_snapshots[start..]
        .iter()
        .find(|(_, sample)| sample.accepted_newest && tick_le(label, sample.server_tick))
        .map(|(frame, sample)| (*frame, sample))
        .expect("a snapshot carries the event")
}

// AC 16 and 17: a host block reversal, a stop hold, a trigger start from
// rest and a spin-rate change each correct the client's mover; on every apply
// the collision pose equals the host's pose at the predicted tick unless the
// host decided something between the snapshot's tick and it; the drawn pose
// stays continuous and converges; and the riding pawn's replay against the
// corrected path leaves the next snapshots nothing to correct.
#[test]
fn host_decided_events_correct_once_and_land_on_the_host_pose() {
    let events = [
        (
            220,
            HostAction::PingPong(MoverCommand::Reverse),
            PING_PONG_ID,
        ),
        (320, HostAction::PingPong(MoverCommand::Stop), PING_PONG_ID),
        (420, HostAction::PingPong(MoverCommand::Start), PING_PONG_ID),
        (
            520,
            HostAction::Rotator(MoverCommand::SetSpinRate(60.0)),
            ROTATOR_ID,
        ),
    ];
    let mut config = probed(zero_delay());
    config.host_events = events
        .iter()
        .map(|(at_counter, action, _)| HostEvent {
            at_counter: *at_counter,
            action: action.clone(),
        })
        .collect();
    let h = run(config, 700);
    h.probe().assert_clean("events");
    let side = h.host_side.borrow();
    assert_eq!(
        side.event_labels.len(),
        events.len(),
        "every event ran after the join"
    );

    // Collision pose = host pose at the predicted tick.
    let mut compared = 0;
    for pose in &h.apply_poses {
        if side
            .event_labels
            .iter()
            .any(|&label| !tick_le(label, pose.server_tick) && tick_le(label, pose.predicted_tick))
        {
            continue;
        }
        let Some((ping_pong, rotator)) = side.pose_at_label(pose.predicted_tick) else {
            continue;
        };
        compared += 1;
        assert!(
            close(&pose.ping_pong, &ping_pong) && close(&pose.rotator, &rotator),
            "frame {}: the client's collision pose at tick {} is the host's: {pose:?} vs {ping_pong:?} {rotator:?}",
            pose.client_frame,
            pose.predicted_tick
        );
    }
    assert!(compared > 300, "compared {compared} applies");

    let start_frame = h.relay.applied_snapshots[h.first_ack_snapshot().unwrap()].0;
    for ((_, _, mover_id), &label) in events.iter().zip(&side.event_labels) {
        let (frame, sample) = first_snapshot_showing(&h, label);
        let correction = sample
            .mover_corrections
            .iter()
            .find(|c| c.mover_id == *mover_id)
            .expect("the mover is in the snapshot");
        assert!(
            is_nonzero(correction),
            "the event at label {label} corrects mover {mover_id} on frame {frame}"
        );
        // Converges: a second later nothing is left to glide.
        let later = h
            .drawn
            .iter()
            .find(|drawn| drawn.client_frame == frame + 60)
            .expect("drawn a second later");
        assert!(
            later.ping_pong_glide_m < 1.0e-3 && later.rotator_glide_rad < 1.0e-3,
            "the correction at frame {frame} converges: {later:?}"
        );
    }

    // Continuous: a drawn frame step is at most one frame of motion (a frame
    // runs up to two ticks) plus the share of the largest correction the
    // glide releases in that time. A snap would release all of it.
    let dt = super::predict_reconcile_harness_test_fixtures::DT;
    let glide_share = 1.0 - (-2.0 * dt / crate::mover_glide::mover_glide_tau_secs()).exp();
    let largest = |mover_id: u32, measure: fn(&MoverCorrection) -> f32| {
        h.relay
            .applied_snapshots
            .iter()
            .flat_map(|(_, sample)| &sample.mover_corrections)
            .filter(|c| c.mover_id == mover_id)
            .map(measure)
            .fold(0.0_f32, f32::max)
    };
    let step_m_bound =
        2.0 * super::predict_reconcile_harness_test_fixtures::MOVING_PLATFORM_SPEED_MPS * dt
            + glide_share * largest(PING_PONG_ID, |c| c.magnitude)
            + 1.0e-3;
    let step_rad_bound =
        2.0 * 60.0_f32.to_radians() * dt + glide_share * largest(ROTATOR_ID, |c| c.angle) + 1.0e-3;
    println!("continuity bounds: {step_m_bound} m, {step_rad_bound} rad per frame");
    for pair in h.drawn.windows(2) {
        if pair[0].client_frame < start_frame {
            continue;
        }
        let step_m = (pair[1].ping_pong.position - pair[0].ping_pong.position).length();
        let step_rad = pair[1]
            .rotator
            .rotation
            .angle_between(pair[0].rotator.rotation);
        assert!(
            step_m <= step_m_bound && step_rad <= step_rad_bound,
            "frame {}: drawn step {step_m} m, {step_rad} rad",
            pair[1].client_frame
        );
    }

    // AC 17: after the reversal's correction, the riding pawn's next
    // reconciles find nothing to correct, and the next snapshot, with no host
    // hold or trim before it, brings no second mover correction.
    let (reverse_frame, reverse_sample) = first_snapshot_showing(&h, side.event_labels[0]);
    let next = newest(&h)
        .into_iter()
        .find(|(frame, sample)| {
            *frame > reverse_frame && sample.server_tick != reverse_sample.server_tick
        })
        .expect("a snapshot after the reversal's");
    let (held, trimmed) =
        h.held_and_trimmed_between(reverse_sample.server_tick, next.1.server_tick);
    assert_eq!(
        (held, trimmed),
        (0, 0),
        "the host neither holds nor trims between the reversal's snapshot and the next, so \
         any correction there would be a second one for the reversal"
    );
    let second = next
        .1
        .mover_corrections
        .iter()
        .find(|correction| correction.mover_id == PING_PONG_ID)
        .expect("the next snapshot carries the ping-pong mover");
    assert!(
        !is_nonzero(second),
        "no second correction for the reversal: {second:?}"
    );
    let pawn_after: Vec<f32> = h
        .relay
        .corrections
        .iter()
        .filter(|c| c.frame > reverse_frame && c.frame <= reverse_frame + 30)
        .map(|c| c.sample.magnitude)
        .collect();
    let pawn_at: Vec<f32> = h
        .relay
        .corrections
        .iter()
        .filter(|c| c.frame == reverse_frame)
        .map(|c| c.sample.magnitude)
        .collect();
    println!("pawn corrections at the reversal's frame {pawn_at:?}, after {pawn_after:?}");
    assert!(
        !pawn_after.is_empty(),
        "the riding pawn reconciles in the 30 frames after the reversal"
    );
    assert!(
        pawn_after.iter().all(|m| *m < 1.0e-3),
        "the rider's replay against the corrected path leaves nothing: {pawn_after:?}"
    );
}

// AC 19's outage clause, through the history it rests on: across a
// one-second snapshot outage the mover history gains no sample and still
// resolves the newest sample from before it. Rider presentation places a
// remote rider's last samples in the drawn mover's frame through the mover
// samples at those samples' ticks (`rider_rebase::rebase_rider`), so the
// rider stays on the deck while history still holds them; this row proves
// the retention, not the drawn rider. The Transform-only enemy-on-lift
// stand-in is no rider: its drift through the outage is the non-goal's
// drawn-past gap, printed here and reported with AC 33.
#[test]
fn mover_history_retains_a_remote_riders_samples_through_a_one_second_outage() {
    let mut config = zero_delay();
    config.downlink_outage = Some((8_000, 9_000));
    let mut h = ClientMoverClockHarness::new(config);
    h.join(JOIN_FRAMES_MAX);
    let mut frames_in_outage = Vec::new();
    // The newest mover sample before the outage and the history's size then.
    let mut held: Option<(u32, usize)> = None;
    while h.client_frames < 900 {
        if h.step() != Side::Client {
            continue;
        }
        let now = h.relay.to_client.now();
        let NetEndpoint::Client { replication, .. } = &h.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        let history = replication.mover_history();
        let newest_tick = history
            .samples(PING_PONG_ID)
            .map(|sample| sample.server_tick)
            .max()
            .expect("the mover has history");
        let count = history.sample_count(PING_PONG_ID);
        if now < 8_000 {
            held = Some((newest_tick, count));
        } else if now < 9_000 {
            frames_in_outage.push(h.client_frames);
            let (tick, before) = held.expect("frames ran before the outage");
            assert_eq!(
                count, before,
                "frame {}: no sample enters history without a snapshot",
                h.client_frames
            );
            assert!(
                history
                    .authoritative_transform_at_or_before(PING_PONG_ID, tick)
                    .is_some(),
                "frame {}: the rider's last sample tick {tick} still resolves",
                h.client_frames
            );
        }
    }
    assert!(
        frames_in_outage.len() > 55,
        "{} frames in the outage",
        frames_in_outage.len()
    );
    let (first, last) = (frames_in_outage[0], *frames_in_outage.last().unwrap());
    let (mut during, mut outside) = (0.0_f32, 0.0_f32);
    for sample in &h.lift_samples {
        if sample.client_frame >= first && sample.client_frame <= last {
            during = during.max(sample.offset_m);
        } else if sample.client_frame > 120 {
            outside = outside.max(sample.offset_m);
        }
    }
    println!(
        "Transform-only enemy-on-lift stand-in: offset max during outage {during} m, outside {outside} m"
    );
}
