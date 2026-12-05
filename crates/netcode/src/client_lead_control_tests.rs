// Lead control's rows on the dual-clock jittered harness: the host's input
// depth held at its adaptive target through link jitter, two clients, clock
// skew, hitches, a jitter step, half-rate frames, an outage and a ceiling
// target; and the client's time scale inside its band throughout.
// See: context/plans/in-progress/E17--client-mover-clock-alignment/index.md
// §Acceptance (Lead control) · context/lib/networking.md §Host input command
// queue (Lead control)
//
// Every figure is the host's own: depth is the pending count after each
// tick's consume (`QueueTickTrace::pending_after`), the basis the snapshot
// record means; target, jitter statistic, held ticks and trims come from the
// stream's `PlayoutDiagnostics`.

#![cfg(test)]

use std::ops::Range;
use std::time::Instant;

use postretro_net::harness::LinkConfig;
use postretro_net::wire::{
    INPUT_PLAYOUT_TARGET_CEILING, INPUT_PLAYOUT_TARGET_FLOOR, InputCommand, WireActivationInput,
    WireFireButtonState, WireMovementInput,
};

use super::client_mover_clock_harness_test_fixtures::{
    CLOCK_SEED, ClientMoverClockHarness, ClockHarnessConfig, FRAME_JITTER_US, LinkStep, Retime,
    Side, TimeScaleMode, is_nonzero, mandated, zero_delay, zero_delay_link,
};
use super::client_mover_clock_probe_test_fixtures::ProbeEvent;
use super::command_queue::PlayoutDiagnostics;
use super::lead_control::{MAX_TIME_SCALE, MIN_TIME_SCALE, STALE_RECORD_WINDOW};
use super::predict_reconcile_relay_test_fixtures::QueueTickTrace;
use crate::frame_timing::{MAX_ACCUMULATOR, TICK_DURATION};

const JOIN_FRAMES_MAX: u64 = 600;

/// 60 Hz frames from the first ack until steady state is judged: the
/// controller drains a few ticks of error at up to 5 % in a few seconds.
const SETTLE_FRAMES: u64 = 900;
/// 60 Hz frames of steady state each row judges.
const MEASURE_FRAMES: u64 = 1_800;
/// Resolved host ticks a steady window must hold: 30 s is 1 800 host ticks,
/// each resolving the stream (1 797-1 799 measured), so an empty or short
/// window cannot pass on its default zero error.
const STEADY_HOST_TICKS_MIN: usize = 1_700;

/// The tail the jitter statistic admits: the target is the p99 of arrival
/// lateness above its one-second baseline, so up to 1 % of arrivals may land
/// past what it buffers.
const JITTER_TAIL: f64 = 0.01;

/// A steady mean depth within this of the target, in ticks (AC 26's bound).
const QUARTER_TICK: f64 = 0.25;

/// A hitch past the 250 ms accumulator cap.
const HITCH_US: u64 = 400_000;

const CEILING: u8 = INPUT_PLAYOUT_TARGET_CEILING;
const FLOOR: u8 = INPUT_PLAYOUT_TARGET_FLOOR;

// --- Configurations ------------------------------------------------------

/// A lossless link of `delay` ms plus up to `jitter` ms.
fn lossless(delay: u64, jitter: u64, seed: u64) -> LinkConfig {
    LinkConfig {
        delay,
        jitter,
        loss_probability: 0.0,
        seed,
    }
}

/// Input jitter heavy enough that the target sits at its ceiling; the
/// downlink is steady, so only arrival timing varies.
const HEAVY_JITTER_MS: u64 = 200;
const HEAVY_BASE_MS: u64 = 20;

fn ceiling_jitter() -> ClockHarnessConfig {
    uplink_jitter(HEAVY_JITTER_MS, JITTER_VARIANTS[0])
}

/// One seeding of [`uplink_jitter`]: the uplink's seed, the frame clocks'
/// seed, and the client clock's origin in µs (its phase against the host's).
type JitterVariant = (u64, u64, u64);

/// AC 29's seedings. The first is the one every other row's heavy-jitter run
/// uses.
const JITTER_VARIANTS: [JitterVariant; 10] = [
    (0x7A01, CLOCK_SEED, 5_300),
    (0x7A11, CLOCK_SEED, 5_300),
    (0x7A21, CLOCK_SEED ^ 0x55, 5_300),
    (0x7A01, CLOCK_SEED, 13_700),
    (0x7A31, CLOCK_SEED ^ 0x99, 1_100),
    (0x7A41, CLOCK_SEED, 9_900),
    (0x7A51, CLOCK_SEED ^ 0x1234, 16_000),
    (0x7A61, CLOCK_SEED ^ 0x777, 3_300),
    (0x7A71, CLOCK_SEED, 7_700),
    (0x7A81, CLOCK_SEED ^ 0xABC, 12_100),
];

/// `HEAVY_BASE_MS` plus up to `jitter_ms` of uplink jitter over a steady
/// downlink, seeded by `variant`.
fn uplink_jitter(jitter_ms: u64, variant: JitterVariant) -> ClockHarnessConfig {
    let (uplink_seed, clock_seed, client_origin_us) = variant;
    let mut config = ClockHarnessConfig::jittered(
        lossless(HEAVY_BASE_MS, jitter_ms, uplink_seed),
        lossless(HEAVY_BASE_MS, 0, 0x7A02),
        FRAME_JITTER_US,
        clock_seed,
    );
    config.client = config.client.clone().with_origin_us(client_origin_us);
    config
}

fn joined(config: ClockHarnessConfig) -> ClientMoverClockHarness {
    let mut harness = ClientMoverClockHarness::new(config);
    harness.join(JOIN_FRAMES_MAX);
    harness
}

/// Step until the link clock reaches `ms`.
fn run_until_link_ms(h: &mut ClientMoverClockHarness, ms: u64) {
    while h.relay.to_server.now() < ms {
        h.step();
    }
}

// --- Depth windows -------------------------------------------------------

/// The host's view of the client's stream over a run of host ticks.
#[derive(Debug, Clone, Copy, Default)]
struct DepthWindow {
    /// Resolved host ticks (the stream's cursor set).
    host_ticks: usize,
    /// Mean after-consume depth over those ticks: the tick-weighted mean of
    /// the records the host sent.
    depth_mean: f64,
    depth_max: usize,
    target_mean: f64,
    target_min: u8,
    target_max: u8,
    /// The jitter statistic, p99 of arrival lateness above its one-second
    /// baseline, in ticks.
    jitter_min: u32,
    jitter_max: u32,
    held: u64,
    yields: u64,
    trims: u64,
    trimmed: u64,
}

impl DepthWindow {
    fn of(trace: &[QueueTickTrace], range: Range<usize>) -> Self {
        let base: PlayoutDiagnostics = range
            .start
            .checked_sub(1)
            .and_then(|index| trace[index].playout)
            .unwrap_or_default();
        let ticks: Vec<(usize, PlayoutDiagnostics)> = trace[range]
            .iter()
            .filter(|tick| tick.cursor_after.is_some())
            .filter_map(|tick| Some((tick.pending_after, tick.playout?)))
            .collect();
        let Some(&(_, last)) = ticks.last() else {
            return Self::default();
        };
        let count = ticks.len() as f64;
        Self {
            host_ticks: ticks.len(),
            depth_mean: ticks.iter().map(|(depth, _)| *depth as f64).sum::<f64>() / count,
            depth_max: ticks.iter().map(|(depth, _)| *depth).max().unwrap_or(0),
            target_mean: ticks.iter().map(|(_, p)| f64::from(p.target)).sum::<f64>() / count,
            target_min: ticks.iter().map(|(_, p)| p.target).min().unwrap_or(0),
            target_max: ticks.iter().map(|(_, p)| p.target).max().unwrap_or(0),
            jitter_min: ticks.iter().map(|(_, p)| p.jitter_ticks).min().unwrap_or(0),
            jitter_max: ticks.iter().map(|(_, p)| p.jitter_ticks).max().unwrap_or(0),
            held: last.held_ticks.saturating_sub(base.held_ticks),
            yields: last.yield_ticks.saturating_sub(base.yield_ticks),
            trims: last.trims.saturating_sub(base.trims),
            trimmed: last.trimmed_commands.saturating_sub(base.trimmed_commands),
        }
    }

    /// Mean depth minus mean target, in ticks.
    fn error(&self) -> f64 {
        self.depth_mean - self.target_mean
    }

    fn held_fraction(&self) -> f64 {
        self.held as f64 / self.host_ticks.max(1) as f64
    }

    fn describe(&self) -> String {
        format!(
            "{} host ticks | depth mean {:.3} max {} | target mean {:.3} [{}, {}] | error {:+.3} | \
             J [{}, {}] | held {} ({:.3} %) | yields {} | trims {} ({} commands)",
            self.host_ticks,
            self.depth_mean,
            self.depth_max,
            self.target_mean,
            self.target_min,
            self.target_max,
            self.error(),
            self.jitter_min,
            self.jitter_max,
            self.held,
            100.0 * self.held_fraction(),
            self.yields,
            self.trims,
            self.trimmed,
        )
    }
}

/// [`DepthWindow`]s over consecutive runs of `chunk` host ticks.
fn chunk_windows(trace: &[QueueTickTrace], range: Range<usize>, chunk: usize) -> Vec<DepthWindow> {
    let mut windows = Vec::new();
    let mut start = range.start;
    while start + chunk <= range.end {
        windows.push(DepthWindow::of(trace, start..start + chunk));
        start += chunk;
    }
    windows
}

fn worst_error(windows: &[DepthWindow]) -> f64 {
    windows
        .iter()
        .map(|window| window.error().abs())
        .fold(0.0, f64::max)
}

// --- Records and scales --------------------------------------------------

/// One input-playout record a newest snapshot carried to the client.
#[derive(Debug, Clone, Copy)]
struct Record {
    /// The relay frame that applied it.
    frame: u64,
    server_tick: u32,
    depth: f32,
    target: u8,
}

impl Record {
    fn error(&self) -> f32 {
        self.depth - f32::from(self.target)
    }
}

fn records(h: &ClientMoverClockHarness) -> Vec<Record> {
    h.relay
        .applied_snapshots
        .iter()
        .filter(|(_, sample)| sample.accepted_newest)
        .filter_map(|(frame, sample)| {
            let record = sample.input_playout?;
            Some(Record {
                frame: *frame,
                server_tick: sample.server_tick,
                depth: record.depth_ticks(),
                target: record.target,
            })
        })
        .collect()
}

/// AC 24, harness half: every scale the client applied lies in the band, and
/// every frame before the first record reached it ran at exactly 1. Returns
/// the scale range after the first record.
fn check_scales(h: &ClientMoverClockHarness, label: &str) -> (f64, f64) {
    let scales = &h.client_scales;
    for (frame, scale) in scales.iter().enumerate() {
        assert!(
            (MIN_TIME_SCALE..=MAX_TIME_SCALE).contains(scale),
            "{label}: client frame {frame} ran at scale {scale}, outside the band"
        );
    }
    // A record applied in relay frame F (client frame F − 1) first steers
    // client frame F.
    let first = records(h)
        .first()
        .map(|record| record.frame as usize)
        .unwrap_or_else(|| panic!("{label}: a record reached the client"));
    assert!(
        scales[..first.min(scales.len())]
            .iter()
            .all(|scale| *scale == 1.0),
        "{label}: the scale is exactly 1 before the first record (frames 0..{first})"
    );
    scales[first.min(scales.len())..]
        .iter()
        .fold((f64::MAX, f64::MIN), |(lo, hi), scale| {
            (lo.min(*scale), hi.max(*scale))
        })
}

/// Newest applied snapshots in relay frames `frames` that corrected a mover.
fn mover_corrections_in(h: &ClientMoverClockHarness, frames: Range<u64>) -> Vec<(u64, u32)> {
    h.relay
        .applied_snapshots
        .iter()
        .filter(|(frame, sample)| {
            frames.contains(frame)
                && sample.accepted_newest
                && sample.mover_corrections.iter().any(is_nonzero)
        })
        .map(|(frame, sample)| (*frame, sample.server_tick))
        .collect()
}

fn trace_len(h: &ClientMoverClockHarness) -> usize {
    h.relay.queue_trace.len()
}

// --- AC 20 ---------------------------------------------------------------

// AC 20: on the mandated profile, host input depth converges to the target
// and holds; in steady state no catch-up trim fires, and held ticks stay
// within the 1 % tail the jitter statistic (a p99) admits.
#[test]
fn client_lead_control_holds_depth_at_target_on_the_mandated_profile() {
    let started = Instant::now();
    let mut h = joined(mandated());
    let joined_at = trace_len(&h);
    h.run_client_frames(SETTLE_FRAMES);
    let start = trace_len(&h);
    h.run_client_frames(MEASURE_FRAMES);
    let end = trace_len(&h);
    let trace = &h.relay.queue_trace;

    let settling = chunk_windows(trace, joined_at..start, 120);
    let steady = DepthWindow::of(trace, start..end);
    let seconds = chunk_windows(trace, start..end, 120);
    let (lo, hi) = check_scales(&h, "mandated");
    println!("AC 20 mandated, settling (2 s windows from the first ack):");
    for window in &settling {
        println!("  {}", window.describe());
    }
    println!("AC 20 mandated, steady: {}", steady.describe());
    println!(
        "AC 20 mandated: worst 2 s window error {:.3} ticks; scale [{lo:.4}, {hi:.4}]; {:.1} s",
        worst_error(&seconds),
        started.elapsed().as_secs_f64()
    );

    assert!(
        steady.host_ticks >= STEADY_HOST_TICKS_MIN && seconds.len() >= 14,
        "the steady window resolves every host tick: {}; {} two-second windows",
        steady.describe(),
        seconds.len()
    );
    assert_eq!(steady.trims, 0, "no catch-up trim in steady state");
    assert!(
        steady.error().abs() <= QUARTER_TICK,
        "steady depth holds the target: {}",
        steady.describe()
    );
    assert!(
        worst_error(&seconds) <= 1.0,
        "every 2 s of steady state holds within one tick of the target"
    );
    assert!(
        steady.held_fraction() <= JITTER_TAIL,
        "held ticks within the jitter statistic's tail: {}",
        steady.describe()
    );
}

// --- AC 21 ---------------------------------------------------------------

/// The second client: a stream fed straight into the relay host's command
/// queues, beside the relay client's own.
const PHANTOM_ID: u64 = 0xB0B;
const PHANTOM_TICK_BASE: u32 = 50_000;

fn phantom_command(client_tick: u32) -> InputCommand {
    InputCommand {
        teleport_yaw_stamp: 0.0,
        secondary_button: WireFireButtonState {
            pressed: false,
            active: false,
        },
        activation: WireActivationInput::default(),
        client_tick,
        movement: WireMovementInput {
            assist_held: false,
            wish_dir: [0.0, 0.0],
            jump_pressed: false,
            dash_pressed: false,
            running: false,
            crouch_intent: false,
            facing_yaw: 0.0,
            use_pressed: false,
            drop_pressed: false,
            aim_pitch: 0.0,
            firing_slot: 0,
        },
        fire_button: WireFireButtonState {
            pressed: false,
            active: false,
        },
        reload: false,
    }
}

/// The second client's link: one command per host tick, each landing a
/// seeded uniform `0..=late_ticks` ticks after its own.
struct Phantom {
    rng: u64,
    in_flight: Vec<(u32, u32)>,
    late_ticks: u32,
    /// `(target, after-consume depth)` after each host tick.
    ticks: Vec<(u8, usize)>,
}

impl Phantom {
    fn next_late(&mut self) -> u32 {
        self.rng = self.rng.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.rng;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        ((z ^ (z >> 31)) % u64::from(self.late_ticks + 1)) as u32
    }

    /// The host ticks `ticks` the relay host just ran: send this tick's
    /// command, take every arrival due, resolve one tick.
    fn run(&mut self, h: &mut ClientMoverClockHarness, ticks: Range<usize>) {
        for index in ticks {
            let tick = h.relay.queue_trace[index].server_tick;
            let late = self.next_late();
            self.in_flight.push((
                tick.wrapping_add(late),
                PHANTOM_TICK_BASE.wrapping_add(tick),
            ));
            let queues = &mut h.relay.command_queues;
            self.in_flight.retain(|&(arrives, client_tick)| {
                if (arrives.wrapping_sub(tick) as i32) > 0 {
                    return true;
                }
                queues.ingest_at(PHANTOM_ID, &phantom_command(client_tick), tick);
                false
            });
            queues.resolve_tick(PHANTOM_ID);
            let target = queues
                .playout_diagnostics(PHANTOM_ID)
                .map_or(0, |diagnostics| diagnostics.target);
            let depth = queues
                .queue_state_for_test(PHANTOM_ID)
                .map_or(0, |state| state.pending_ticks.len());
            self.ticks.push((target, depth));
        }
    }
}

fn target_range(targets: impl Iterator<Item = u8>) -> (u8, u8) {
    targets.fold((u8::MAX, 0), |(lo, hi), target| {
        (lo.min(target), hi.max(target))
    })
}

/// One two-client run: the relay client (its uplink gaining 60 ms of jitter
/// at 20 s when `raise_real`) beside the second client (its lateness rising
/// from 3 to 20 ticks at 40 s when `raise_second`), for 60 s.
struct TwoClientRun {
    h: ClientMoverClockHarness,
    second: Phantom,
    /// `(trace index, second-client tick index)` at the start of phases A, B
    /// and C, then at the end.
    marks: Vec<(usize, usize)>,
    /// The second client's record over each phase, as the host would send it.
    second_records: Vec<super::command_queue::PlayoutRecord>,
}

const PHASE_B_MS: u64 = 20_000;
const PHASE_C_MS: u64 = 40_000;
const PHASES_END_MS: u64 = 60_000;

fn two_client_run(raise_real: bool, raise_second: bool) -> TwoClientRun {
    let mut config = zero_delay();
    if raise_real {
        config.link_step = Some(LinkStep {
            at_ms: PHASE_B_MS,
            to_server: lossless(0, 60, 0x2E52),
            to_client: zero_delay_link(0x2E51),
        });
    }
    let mut h = ClientMoverClockHarness::new(config);
    let mut second = Phantom {
        rng: 0xB0B0,
        in_flight: Vec::new(),
        late_ticks: 3,
        ticks: Vec::new(),
    };
    let mut marks = Vec::new();
    let mut second_records = Vec::new();
    let raised = if raise_second { 20 } else { 3 };
    for (phase_end, next_late) in [
        (PHASE_B_MS, 3),
        (PHASE_C_MS, raised),
        (PHASES_END_MS, raised),
    ] {
        marks.push((trace_len(&h), second.ticks.len()));
        while h.relay.to_server.now() < phase_end {
            let before = trace_len(&h);
            if h.step() == Side::Host {
                let after = trace_len(&h);
                second.run(&mut h, before..after);
            }
        }
        second_records.push(
            h.relay
                .command_queues
                .take_playout_record(PHANTOM_ID)
                .expect("the second client's stream resolved"),
        );
        second.late_ticks = next_late;
    }
    marks.push((trace_len(&h), second.ticks.len()));
    TwoClientRun {
        h,
        second,
        marks,
        second_records,
    }
}

impl TwoClientRun {
    /// The relay client's per-tick target and depth.
    fn real_series(&self) -> Vec<(Option<u8>, usize)> {
        self.h
            .relay
            .queue_trace
            .iter()
            .map(|tick| (tick.playout.map(|p| p.target), tick.pending_after))
            .collect()
    }

    /// Phase `phase`'s last 10 s: the relay client's window and the second
    /// client's targets and mean depth.
    fn tail(&self, phase: usize) -> (DepthWindow, (u8, u8), f64) {
        let stop = self.marks[phase + 1];
        let real = DepthWindow::of(&self.h.relay.queue_trace, stop.0 - 600..stop.0);
        let second = &self.second.ticks[stop.1 - 600..stop.1];
        let targets = target_range(second.iter().map(|(target, _)| *target));
        let depth = second.iter().map(|(_, depth)| *depth as f64).sum::<f64>() / 600.0;
        (real, targets, depth)
    }

    fn describe(&self, label: &str) {
        for (phase, name) in ["A", "B", "C"].iter().enumerate() {
            let (real, targets, depth) = self.tail(phase);
            println!(
                "AC 21 {label} phase {name}: relay client {} | second client depth mean {depth:.3}, \
                 phase record depth {:.3} target {}, targets [{}, {}]",
                real.describe(),
                self.second_records[phase].depth_ticks,
                self.second_records[phase].target,
                targets.0,
                targets.1,
            );
        }
    }
}

// AC 21: two clients on links with different jitter each receive their own
// depth and target, and raising one client's jitter raises only its target,
// never past the ceiling. Route: the relay host serves its one real client
// over the conditioned link and holds a second client's stream in the same
// `HostCommandQueues`, fed its own lateness series and resolved every host
// tick. Phase A: the relay client on a clean link, the second up to 3 ticks
// late. Phase B: the relay client's uplink gains 60 ms of jitter. Phase C:
// the second client's lateness rises to 20 ticks. Runs with only one of the
// two rises show each client's per-tick target and depth unchanged by the
// other's. Every record the relay client's snapshots carry is its own: the
// target its stream held on the snapshot's last tick and the mean of its own
// after-consume depths since the previous record (`host_replicate` takes the
// record per recipient with `take_playout_record(client_id)`).
#[test]
fn client_lead_control_two_clients_get_their_own_depth_and_target() {
    let started = Instant::now();
    let both = two_client_run(true, true);
    let real_only = two_client_run(true, false);
    let second_only = two_client_run(false, true);
    both.describe("both rise");
    real_only.describe("relay client rises");
    second_only.describe("second client rises");
    println!(
        "AC 21: three 60 s runs in {:.1} s",
        started.elapsed().as_secs_f64()
    );
    assert_eq!(both.marks, real_only.marks);
    assert_eq!(both.marks, second_only.marks);

    // Never past the ceiling, either client, any tick.
    for run in [&both, &real_only, &second_only] {
        assert!(
            run.h
                .relay
                .queue_trace
                .iter()
                .filter_map(|tick| tick.playout)
                .all(|playout| playout.target <= CEILING)
        );
        assert!(
            run.second
                .ticks
                .iter()
                .all(|(target, _)| *target <= CEILING)
        );
    }

    // Raising the relay client's jitter raises its target ...
    let (raised, _, _) = both.tail(1);
    let (clean, _, _) = second_only.tail(1);
    assert!(
        raised.target_mean >= clean.target_mean + 1.0,
        "the relay client's target rises with its jitter: {:.3} against {:.3}",
        raised.target_mean,
        clean.target_mean
    );
    // ... and nothing of the second client's.
    assert_eq!(
        both.second.ticks, second_only.second.ticks,
        "the second client's target and depth are its own"
    );
    // Raising the second client's jitter raises its target to the ceiling and
    // no further ...
    assert_eq!(both.tail(2).1, (CEILING, CEILING));
    let (_, unraised, _) = real_only.tail(2);
    assert!(
        unraised.1 < CEILING,
        "the second client unraised: {unraised:?}"
    );
    // ... and nothing of the relay client's.
    assert_eq!(
        both.real_series(),
        real_only.real_series(),
        "the relay client's target and depth are its own"
    );

    // Every record the relay client received is its own stream's.
    let trace = &both.h.relay.queue_trace;
    let origin = trace[0].server_tick;
    let index_of = |counter: u32| counter.wrapping_sub(origin) as usize;
    let received = records(&both.h);
    let mut checked = 0;
    for pair in received.windows(2) {
        let (previous, record) = (pair[0], pair[1]);
        let last = index_of(record.server_tick.wrapping_sub(2));
        let first = index_of(previous.server_tick.wrapping_sub(1));
        let own_target = trace[last].playout.expect("resolved").target;
        assert_eq!(
            record.target, own_target,
            "snapshot {} carries its recipient's target",
            record.server_tick
        );
        let depths: Vec<usize> = trace[first..=last]
            .iter()
            .filter(|tick| tick.cursor_after.is_some())
            .map(|tick| tick.pending_after)
            .collect();
        if depths.is_empty() {
            continue;
        }
        let mean = depths.iter().sum::<usize>() as f32 / depths.len() as f32;
        assert!(
            (record.depth - mean).abs() <= 1.0 / 256.0,
            "snapshot {} carries its recipient's mean depth {mean}, not {}",
            record.server_tick,
            record.depth
        );
        checked += 1;
    }
    assert!(checked > 1_500, "{checked} records checked");
    check_scales(&both.h, "two clients");
}

// --- AC 22 ---------------------------------------------------------------

// AC 22: with the client's clock skewed ±100 ppm against the host's over ten
// minutes (36 000 ticks), depth does not drift. Uncontrolled, 100 ppm moves
// depth 3.6 ticks over the run: the contrast run holds the client's scale at
// exactly 1 and shows that drift, so the controlled runs' flat error is the
// controller's work.
#[test]
fn client_lead_control_holds_depth_through_a_hundred_ppm_skew_for_ten_minutes() {
    const MINUTE_FRAMES: u64 = 3_600;
    for (skew_ppm, controlled) in [(100.0, true), (-100.0, true), (100.0, false)] {
        let started = Instant::now();
        let mut config = zero_delay();
        config.client = config.client.clone().with_skew_ppm(skew_ppm);
        if !controlled {
            config.time_scale = TimeScaleMode::Forced(1.0);
        }
        let mut h = joined(config);
        h.run_client_frames(MINUTE_FRAMES);
        let start = trace_len(&h);
        let mut minutes = Vec::new();
        for _ in 0..10 {
            let from = trace_len(&h);
            h.run_client_frames(MINUTE_FRAMES);
            minutes.push(DepthWindow::of(&h.relay.queue_trace, from..trace_len(&h)));
        }
        let whole = DepthWindow::of(&h.relay.queue_trace, start..trace_len(&h));
        let label = if controlled { "" } else { " uncontrolled" };
        println!("AC 22 skew {skew_ppm:+} ppm{label}, per minute:");
        for minute in &minutes {
            println!("  {}", minute.describe());
        }
        // Depth against the target: the target moves with the jitter
        // statistic, so drift is the change in the error, not in depth.
        let drift = minutes.last().unwrap().error() - minutes[0].error();
        println!(
            "AC 22 skew {skew_ppm:+} ppm{label}: whole run {}; drift first→last minute \
             {drift:+.4} ticks; {:.1} s",
            whole.describe(),
            started.elapsed().as_secs_f64()
        );
        assert!(whole.host_ticks >= 35_000, "ten minutes of host ticks");
        if !controlled {
            // Nine minutes apart at 100 ppm: 3.24 ticks.
            assert!(
                drift >= 2.5,
                "uncontrolled, the client's fast clock grows depth: {drift:+.4} ticks"
            );
            continue;
        }
        let (lo, hi) = check_scales(&h, "skew");
        println!("AC 22 skew {skew_ppm:+} ppm: scale [{lo:.5}, {hi:.5}]");
        assert_eq!(whole.trims, 0, "{skew_ppm:+} ppm: no catch-up trim");
        assert!(
            drift.abs() <= 0.1,
            "{skew_ppm:+} ppm: depth drifted {drift:+.4} ticks"
        );
        assert!(
            worst_error(&minutes) <= QUARTER_TICK,
            "{skew_ppm:+} ppm: every minute holds the target"
        );
    }
}

// --- AC 23 ---------------------------------------------------------------

/// AC 23 for one hitch: the backstop recovers depth (the reported depth
/// comes back within one tick of the target, and the last 10 s hold it
/// within a quarter tick with no trim); every re-time is the host's held
/// ticks less its trimmed commands (through the clock's floor when the
/// cursor passed the newest command sent); no predicted tick names the
/// newest snapshot's tick or earlier. Records past one tick after depth came
/// back are printed, not asserted: AC 23 does not bound them.
fn hitch_row(label: &str, host: bool) {
    let started = Instant::now();
    let mut config = zero_delay();
    config.probe = true;
    let mut h = joined(config);
    h.run_client_frames(600);
    let hitch_frame = h.relay.frame;
    let hitch_trace = trace_len(&h);
    if host {
        h.host_clock.hitch_next_frame(HITCH_US);
    } else {
        h.client_clock.hitch_next_frame(HITCH_US);
    }
    h.run_client_frames(1_200);
    h.probe().assert_clean(label);
    let end = trace_len(&h);
    let trace = &h.relay.queue_trace;

    // The hitch ran past the accumulator cap.
    if !host {
        let mut ticks_per_frame = std::collections::HashMap::<u64, usize>::new();
        for event in &h.probe().events {
            if let ProbeEvent::Tick { frame, .. } = event {
                *ticks_per_frame.entry(*frame).or_default() += 1;
            }
        }
        let most = ticks_per_frame.values().copied().max().unwrap_or(0);
        let capped = (MAX_ACCUMULATOR.as_micros() / TICK_DURATION.as_micros()) as usize;
        assert_eq!(
            most, capped,
            "{label}: the hitched frame runs the capped ticks"
        );
    }

    let before = DepthWindow::of(trace, hitch_trace - 600..hitch_trace);
    let episode = DepthWindow::of(trace, hitch_trace..hitch_trace + 600);
    let after = DepthWindow::of(trace, end - 600..end);
    println!("AC 23 {label}: before {}", before.describe());
    println!("AC 23 {label}: 10 s from the hitch {}", episode.describe());
    println!("AC 23 {label}: last 10 s {}", after.describe());

    // Re-times equal held ticks less trimmed commands, plus the floor's gap
    // moved on and given back.
    let all = h.retimes();
    let bad: Vec<&Retime> = all.iter().filter(|r| r.step != r.expected()).collect();
    let hitched: Vec<&Retime> = all
        .iter()
        .filter(|r| r.frame >= hitch_frame && (r.step != 0 || r.held != 0 || r.trimmed != 0))
        .collect();
    println!("AC 23 {label}: re-times from the hitch: {hitched:?}");
    let (sum_step, sum_held, sum_trimmed) = hitched.iter().fold((0, 0, 0), |(s, hd, t), r| {
        (s + r.step, hd + i64::from(r.held), t + i64::from(r.trimmed))
    });
    println!(
        "AC 23 {label}: net re-time {sum_step:+} = held {sum_held} − trimmed {sum_trimmed}; \
         host trims {} ({} commands)",
        episode.trims, episode.trimmed
    );
    assert!(
        bad.is_empty(),
        "{label}: every re-time is held − trimmed (with the floor): {bad:?}"
    );
    assert!(
        hitched.iter().any(|r| r.held > 0 || r.trimmed > 0),
        "{label}: the hitch re-timed the clock"
    );
    assert_eq!(
        sum_step,
        sum_held - sum_trimmed,
        "{label}: net re-time over the hitch"
    );

    // No predicted tick at or before the newest snapshot's tick.
    let mut newest_by_frame = std::collections::HashMap::<u64, u32>::new();
    for (frame, sample) in &h.relay.applied_snapshots {
        if sample.accepted_newest {
            newest_by_frame.insert(*frame, sample.server_tick);
        }
    }
    let mut newest: Option<u32> = None;
    let mut checked = 0;
    for event in &h.probe().events {
        match *event {
            ProbeEvent::Apply { frame, after, .. } => {
                if let Some(tick) = newest_by_frame.get(&frame) {
                    newest = Some(*tick);
                }
                if let (Some(after), Some(newest)) = (after, newest) {
                    assert!(
                        (after.wrapping_sub(newest) as i32) >= 0,
                        "{label}: frame {frame}: the clock {after} names a tick before snapshot {newest}"
                    );
                }
            }
            ProbeEvent::Tick {
                frame,
                predicted: Some(predicted),
                ..
            } => {
                if let Some(newest) = newest {
                    checked += 1;
                    assert!(
                        (predicted.wrapping_sub(newest) as i32) > 0,
                        "{label}: frame {frame}: predicted tick {predicted} at or before snapshot {newest}"
                    );
                }
            }
            // An entry frame's close names the newest snapshot's own tick, as
            // the entry's apply did.
            ProbeEvent::Tick { .. } | ProbeEvent::EntryFrameEnd { .. } => {}
        }
    }
    assert!(checked > 1_000);

    // The reported depth comes back within one tick; excursions past one
    // tick afterwards are reported only.
    let received: Vec<Record> = records(&h)
        .into_iter()
        .filter(|record| record.frame > hitch_frame)
        .collect();
    let left = received
        .iter()
        .position(|record| record.error().abs() > 1.0);
    let back = left.and_then(|left| {
        received[left..]
            .iter()
            .position(|record| record.error().abs() <= 1.0)
            .map(|offset| left + offset)
    });
    let outside: Vec<&Record> = received[back.unwrap_or(0)..]
        .iter()
        .filter(|record| record.error().abs() > 1.0)
        .collect();
    let worst_after = outside
        .iter()
        .map(|record| record.error().abs())
        .fold(0.0_f32, f32::max);
    let (lo, hi) = check_scales(&h, label);
    println!(
        "AC 23 {label}: reported depth left the band at {:?}, back within one tick at {:?}, \
         worst afterwards {worst_after:.3}; scale [{lo:.4}, {hi:.4}]; {:.1} s",
        left.map(|index| (
            received[index].frame,
            received[index].depth,
            received[index].target
        )),
        back.map(|index| (
            received[index].frame,
            received[index].depth,
            received[index].target
        )),
        started.elapsed().as_secs_f64()
    );
    println!(
        "AC 23 {label}: {} records past one tick after it came back (reported only): {outside:?}",
        outside.len()
    );
    assert!(
        left.is_none() || back.is_some(),
        "{label}: depth comes back within one tick"
    );
    assert!(
        after.error().abs() <= QUARTER_TICK && after.trims == 0,
        "{label}: depth recovered: {}",
        after.describe()
    );
}

// AC 23 on the client: a 400 ms client stall.
#[test]
fn client_lead_control_recovers_from_a_client_hitch_past_the_accumulator_cap() {
    hitch_row("client hitch", false);
}

// AC 23 on the host: a 400 ms host stall.
#[test]
fn client_lead_control_recovers_from_a_host_hitch_past_the_accumulator_cap() {
    hitch_row("host hitch", true);
}

// --- AC 25 ---------------------------------------------------------------

/// AC 25 for one frame clock: the ceiling-holding input jitter drops to none
/// at 30 s. `expect_floor` asserts the target reaches the floor; every case
/// asserts it ends where the statistic admits, and where the same run with the
/// client held at scale 1 ends.
fn jitter_step_row(label: &str, frame_jitter_us: u64, expect_floor: bool) {
    const STEP_MS: u64 = 30_000;
    const END_MS: u64 = STEP_MS + 25_000;
    let started = Instant::now();
    let mut config = ceiling_jitter();
    config.host.jitter_us = frame_jitter_us;
    config.client.jitter_us = frame_jitter_us;
    config.link_step = Some(LinkStep {
        at_ms: STEP_MS,
        to_server: lossless(HEAVY_BASE_MS, 0, 0x7A03),
        to_client: lossless(HEAVY_BASE_MS, 0, 0x7A02),
    });
    // The twin holds the client at scale 1: its lateness carries the links'
    // and frames' timing and no controller drift, so the statistic it ends on
    // is the spread the target exists to cover.
    let mut twin_config = config.clone();
    twin_config.time_scale = TimeScaleMode::Forced(1.0);
    let mut twin = joined(twin_config);
    run_until_link_ms(&mut twin, END_MS);
    let unscaled = twin
        .relay
        .queue_trace
        .last()
        .and_then(|tick| tick.playout)
        .expect("resolved")
        .jitter_ticks;
    let mut h = joined(config);
    run_until_link_ms(&mut h, STEP_MS);
    let step_trace = trace_len(&h);
    let step_frame = h.relay.frame;
    run_until_link_ms(&mut h, END_MS);
    let end = trace_len(&h);
    let trace = &h.relay.queue_trace;

    let held_at_ceiling = DepthWindow::of(trace, step_trace - 300..step_trace);
    let after = DepthWindow::of(trace, step_trace..end);
    println!(
        "AC 25 {label}: 5 s before the step {}",
        held_at_ceiling.describe()
    );
    println!("AC 25 {label}: after the step {}", after.describe());
    for window in chunk_windows(trace, step_trace..end, 300) {
        println!("  {}", window.describe());
    }
    let last = trace[end - 1].playout.expect("resolved");
    let settled_at = trace[step_trace..end]
        .iter()
        .position(|tick| tick.playout.is_some_and(|p| p.target == last.target));
    let corrections = mover_corrections_in(&h, step_frame..u64::MAX);
    let (lo, hi) = check_scales(&h, label);
    println!(
        "AC 25 {label}: target {} (J {}, J at scale 1 {unscaled}) from {:.1} s after the step; \
         mover corrections after it {corrections:?}; scale [{lo:.4}, {hi:.4}]; {:.1} s",
        last.target,
        last.jitter_ticks,
        settled_at.unwrap_or(0) as f64 / 60.0,
        started.elapsed().as_secs_f64()
    );

    assert_eq!(
        (held_at_ceiling.target_min, held_at_ceiling.target_max),
        (CEILING, CEILING),
        "{label}: the jitter holds the target at its ceiling before the step"
    );
    let targets: Vec<u8> = trace[step_trace..end]
        .iter()
        .filter_map(|tick| tick.playout.map(|p| p.target))
        .collect();
    // The fall: from the step until the target first reaches where it ends
    // (the floor when the jitter stops entirely). After it, the statistic's
    // own one- or two-tick spread may lift it again.
    let first_floor = targets.iter().position(|target| *target == FLOOR);
    let fall_end = targets
        .iter()
        .position(|target| *target == last.target)
        .expect("the last target is in the series");
    let rises = targets[..=fall_end]
        .windows(2)
        .filter(|pair| pair[1] > pair[0])
        .count();
    println!(
        "AC 25 {label}: floor first reached {:?} s after the step; fall to {} took {:.1} s with \
         {rises} rises on the way down; targets after it [{}, {}]",
        first_floor.map(|index| index as f64 / 60.0),
        last.target,
        fall_end as f64 / 60.0,
        targets[fall_end..].iter().min().unwrap(),
        targets[fall_end..].iter().max().unwrap(),
    );
    assert!(
        fall_end > 0 && targets[0] > last.target,
        "{label}: the target falls after the step ({} to {})",
        targets[0],
        last.target
    );
    assert_eq!(
        rises, 0,
        "{label}: the target falls without rising on the way down"
    );
    if expect_floor {
        assert!(
            first_floor.is_some(),
            "{label}: the target falls to the floor"
        );
    }
    assert_eq!(
        u32::from(last.target),
        last.jitter_ticks
            .clamp(u32::from(FLOOR), u32::from(CEILING)),
        "{label}: the target falls all the way to what the statistic admits"
    );
    // The controller's own drift (lateness moves 60·(1 − s) ticks a second)
    // must not hold the target above the spread a scale-1 client shows.
    assert_eq!(
        u32::from(last.target),
        unscaled.clamp(u32::from(FLOOR), u32::from(CEILING)),
        "{label}: the target ends where the client held at scale 1 leaves the statistic"
    );
    assert_eq!(
        after.trims, 0,
        "{label}: no catch-up trim as the target falls"
    );
    assert!(
        corrections.is_empty(),
        "{label}: no mover takes a correction"
    );
}

// AC 25: input jitter that holds the target at its ceiling drops to none in
// one step. The target falls to the floor, never rising on the way down, with
// no catch-up trim, and no mover takes a correction. "None" is the steady-frames case: both frame clocks
// steady, so the link alone carried the jitter. With the harness's ±1.5 ms
// frame jitter, frames that run 0 or 2 ticks keep a tick or two of genuine
// lateness spread, so the target falls to what the statistic admits and no
// lower; that case asserts the fall, no trim and no correction. Both cases
// also end on the target a twin run with the client held at scale 1 gives, so
// the controller's own drift cannot hold the target up.
#[test]
fn client_lead_control_target_falls_to_the_floor_when_jitter_stops() {
    jitter_step_row("steady frames", 0, true);
    jitter_step_row("jittered frames", FRAME_JITTER_US, false);
}

// --- AC 26 ---------------------------------------------------------------

/// AC 26 for one configuration whose client presents `client_hz` frames.
fn half_rate_row(label: &str, config: ClockHarnessConfig, client_hz: u64) {
    let started = Instant::now();
    let per_second = client_hz;
    let mut h = joined(config);
    h.run_client_frames(SETTLE_FRAMES * per_second / 60);
    let start = trace_len(&h);
    h.run_client_frames(MEASURE_FRAMES * per_second / 60);
    let end = trace_len(&h);
    let trace = &h.relay.queue_trace;
    let steady = DepthWindow::of(trace, start..end);
    let (lo, hi) = check_scales(&h, label);
    println!(
        "AC 26 {label}: steady {}; worst 2 s window error {:.3}; scale [{lo:.4}, {hi:.4}]; {:.1} s",
        steady.describe(),
        worst_error(&chunk_windows(trace, start..end, 120)),
        started.elapsed().as_secs_f64()
    );
    assert!(
        steady.host_ticks >= STEADY_HOST_TICKS_MIN,
        "{label}: the steady window resolves every host tick: {}",
        steady.describe()
    );
    assert!(
        steady.error().abs() <= QUARTER_TICK,
        "{label}: mean depth within a quarter tick of the target: {}",
        steady.describe()
    );
    assert!(
        steady.held_fraction() <= JITTER_TAIL,
        "{label}: held ticks within the jitter statistic's tail: {}",
        steady.describe()
    );
}

// AC 26: a client presenting at half the tick rate, and separately a host
// presenting at half the tick rate, on the mandated profile. Depth is
// averaged per host tick over 30 s of steady state (the tick-weighted mean of
// the records the client received) against the target averaged the same
// way.
#[test]
fn client_lead_control_holds_depth_with_either_side_at_half_the_tick_rate() {
    let mut config = mandated();
    config.client = config.client.clone().at_frame_rate_hz(30);
    half_rate_row("client at 30 Hz", config, 30);

    let mut config = mandated();
    config.host = config.host.clone().at_frame_rate_hz(30);
    half_rate_row("host at 30 Hz", config, 60);
}

// --- AC 27 ---------------------------------------------------------------

// AC 27: through a one-second downlink outage the
// time scale returns to exactly 1 once the stale window passes; afterward
// depth reconverges without a catch-up trim.
#[test]
fn client_lead_control_scale_returns_to_one_through_a_downlink_outage() {
    const OUTAGE: (u64, u64) = (20_000, 21_000);
    const END_MS: u64 = 40_000;
    let started = Instant::now();
    let mut config = mandated();
    config.downlink_outage = Some(OUTAGE);
    let mut h = joined(config);
    // Per client frame: relay frame, local clock µs, and whether it applied a
    // record.
    let mut frames: Vec<(u64, u64, bool)> = Vec::new();
    let mut outage_trace = None;
    while h.relay.to_server.now() < END_MS {
        let applied_before = h.relay.applied_snapshots.len();
        if h.step() != Side::Client {
            continue;
        }
        if outage_trace.is_none() && h.relay.to_client.now() >= OUTAGE.0 {
            outage_trace = Some(trace_len(&h));
        }
        let record = h.relay.applied_snapshots[applied_before..]
            .iter()
            .any(|(_, sample)| sample.accepted_newest && sample.input_playout.is_some());
        frames.push((h.relay.frame, h.relay.client_clock_us(), record));
    }
    let outage_trace = outage_trace.expect("the run reaches the outage");
    let end = trace_len(&h);

    // Frame i's receive is the clock the scale of frame i + 1 reads.
    let stale_us = STALE_RECORD_WINDOW.as_micros() as u64;
    let mut last_record_us: Option<u64> = None;
    let mut stale_frames = 0;
    let mut longest_gap_us = 0;
    for pair in frames.windows(2) {
        let (_, local_us, record) = pair[0];
        if record {
            last_record_us = Some(local_us);
        }
        let Some(last) = last_record_us else {
            continue;
        };
        longest_gap_us = longest_gap_us.max(local_us - last);
        if local_us - last > stale_us {
            stale_frames += 1;
            // `client_scales` is indexed by client frame, relay frame − 1.
            let next_relay_frame = pair[1].0;
            let scale = h.client_scales[(next_relay_frame - 1) as usize];
            assert_eq!(
                scale,
                1.0,
                "relay frame {next_relay_frame}: {} ms without a record runs at 1",
                (local_us - last) / 1000
            );
        }
    }
    let before = DepthWindow::of(&h.relay.queue_trace, outage_trace - 600..outage_trace);
    let since = DepthWindow::of(&h.relay.queue_trace, outage_trace..end);
    let last_10s = DepthWindow::of(&h.relay.queue_trace, end - 600..end);
    let off_one_before = h.client_scales[..h.client_scales.len() / 2]
        .iter()
        .filter(|scale| **scale != 1.0)
        .count();
    let (lo, hi) = check_scales(&h, "outage");
    println!(
        "AC 27: longest record gap {} ms; {stale_frames} frames past the stale window ran at 1; \
         {off_one_before} frames before it ran off 1; scale [{lo:.4}, {hi:.4}]; {:.1} s",
        longest_gap_us / 1000,
        started.elapsed().as_secs_f64()
    );
    println!("AC 27: 10 s before the outage {}", before.describe());
    println!("AC 27: from the outage on {}", since.describe());
    println!("AC 27: last 10 s {}", last_10s.describe());

    // The outage drops a second of host sends; link jitter (up to 60 ms)
    // and the 30 Hz snapshot cadence blur the gap's edges.
    assert!(
        longest_gap_us >= 900_000,
        "the outage held records back about a second"
    );
    assert!(
        stale_frames >= 25,
        "{stale_frames} frames past the stale window"
    );
    assert!(
        off_one_before > 0,
        "the controller steered before the outage"
    );
    assert_eq!(since.trims, 0, "no catch-up trim from the outage on");
    assert!(
        last_10s.error().abs() <= QUARTER_TICK,
        "depth reconverges: {}",
        last_10s.describe()
    );
}

// --- AC 29 ---------------------------------------------------------------

/// Uplink jitter the ceiling covers with the client at half rate: no
/// variant of [`JITTER_VARIANTS`] trims at 70, 75, 80 or 90 ms. 85 and 95 ms
/// each trim once on one variant (0x7A21), and from 100 ms trims grow with
/// the jitter, so 70 ms keeps 15 ms below the lowest level seen to trim.
const COVERED_JITTER_MS: u64 = 70;

/// One catch-up trim, read off the host's per-tick trace.
#[derive(Debug, Clone, Copy)]
struct Trim {
    /// Index into the queue trace.
    index: usize,
    server_tick: u32,
    /// Commands it dropped.
    commands: u64,
    /// The target it judged against: the previous tick's.
    target: u8,
    /// After-consume depth the trim saw: what it left plus what it dropped.
    depth: usize,
}

/// Every catch-up trim in `trace`.
fn trims(trace: &[QueueTickTrace]) -> Vec<Trim> {
    let mut found = Vec::new();
    let mut previous: Option<PlayoutDiagnostics> = None;
    for (index, tick) in trace.iter().enumerate() {
        let Some(playout) = tick.playout else {
            continue;
        };
        if let Some(before) = previous
            && playout.trims > before.trims
        {
            let commands = playout.trimmed_commands - before.trimmed_commands;
            found.push(Trim {
                index,
                server_tick: tick.server_tick,
                commands,
                target: before.target,
                depth: tick.pending_after + commands as usize,
            });
        }
        previous = Some(playout);
    }
    found
}

/// One AC 29 run: joined, settled, then 30 s of steady state.
struct CeilingRun {
    steady: DepthWindow,
    /// The steady window's trace range.
    window: Range<usize>,
    /// Every trim from the join on.
    trims: Vec<Trim>,
    trace: Vec<QueueTickTrace>,
}

impl CeilingRun {
    /// Runs `config` with the client presenting `client_hz` frames.
    fn new(label: &str, mut config: ClockHarnessConfig, client_hz: u64) -> Self {
        if client_hz != 60 {
            config.client = config.client.clone().at_frame_rate_hz(client_hz);
        }
        let mut h = joined(config);
        h.run_client_frames(SETTLE_FRAMES * client_hz / 60);
        let start = trace_len(&h);
        h.run_client_frames(MEASURE_FRAMES * client_hz / 60);
        let end = trace_len(&h);
        check_scales(&h, label);
        let trace = std::mem::take(&mut h.relay.queue_trace);
        let steady = DepthWindow::of(&trace, start..end);
        assert!(
            steady.host_ticks >= STEADY_HOST_TICKS_MIN,
            "{label}: the steady window resolves every host tick: {}",
            steady.describe()
        );
        Self {
            steady,
            window: start..end,
            trims: trims(&trace),
            trace,
        }
    }

    fn steady_trims(&self) -> impl Iterator<Item = &Trim> {
        self.trims
            .iter()
            .filter(|trim| self.window.contains(&trim.index))
    }

    /// Steady-window trims that fired with the target below the ceiling
    /// other than on its way back up from an earlier trim: no earlier trim in
    /// the run, or the target reached the ceiling after the latest one.
    fn trims_below_the_ceiling_outside_a_reset(&self) -> Vec<Trim> {
        let mut found = Vec::new();
        for (position, trim) in self.trims.iter().enumerate() {
            if !self.window.contains(&trim.index) || trim.target == CEILING {
                continue;
            }
            let climbing = position.checked_sub(1).is_some_and(|earlier| {
                !self.trace[self.trims[earlier].index + 1..trim.index]
                    .iter()
                    .any(|tick| tick.playout.is_some_and(|p| p.target == CEILING))
            });
            if !climbing {
                found.push(*trim);
            }
        }
        found
    }
}

// AC 29 at the full tick rate: with heavy uplink jitter holding the target at
// its ceiling, steady-state depth trips no catch-up trim.
#[test]
fn client_lead_control_ceiling_target_trips_no_trim_at_full_rate() {
    let started = Instant::now();
    let run = CeilingRun::new("full rate", ceiling_jitter(), 60);
    println!(
        "AC 29 full rate: steady {}; {:.1} s",
        run.steady.describe(),
        started.elapsed().as_secs_f64()
    );
    assert_eq!(
        run.steady.trims, 0,
        "full rate: no catch-up trim at the ceiling"
    );
    assert_eq!(
        (run.steady.target_min, run.steady.target_max),
        (CEILING, CEILING),
        "full rate: the jitter holds the target at its ceiling"
    );
}

// AC 29 with the client presenting at half the tick rate, on uplink jitter
// the ceiling covers: over every seeding, the target stays below the ceiling
// and steady-state depth trips no catch-up trim.
#[test]
fn client_lead_control_half_rate_client_trips_no_trim_on_jitter_the_ceiling_covers() {
    let started = Instant::now();
    for variant in JITTER_VARIANTS {
        let label = format!("client at 30 Hz, {COVERED_JITTER_MS} ms jitter, {variant:x?}");
        let run = CeilingRun::new(&label, uplink_jitter(COVERED_JITTER_MS, variant), 30);
        println!("AC 29 {label}: steady {}", run.steady.describe());
        assert!(
            run.steady.target_max < CEILING,
            "{label}: the ceiling covers the jitter: {}",
            run.steady.describe()
        );
        assert_eq!(
            run.steady.trims,
            0,
            "{label}: no catch-up trim on jitter the ceiling covers: {}",
            run.steady.describe()
        );
    }
    println!(
        "AC 29 covered jitter: {:.1} s",
        started.elapsed().as_secs_f64()
    );
}

// AC 29 with the client presenting at half the tick rate, on heavy uplink
// jitter past what the ceiling covers: arrival bursts trip trims, whose count
// and size are reported per seeding. Asserted: the jitter reaches the
// ceiling, and a steady-state trim fires below the ceiling only while the
// target climbs back from an earlier trim's reset to the floor.
#[test]
fn client_lead_control_half_rate_client_trims_past_the_ceiling_only_at_it_or_after_a_reset() {
    let started = Instant::now();
    for variant in JITTER_VARIANTS {
        let label = format!("client at 30 Hz, {HEAVY_JITTER_MS} ms jitter, {variant:x?}");
        let run = CeilingRun::new(&label, uplink_jitter(HEAVY_JITTER_MS, variant), 30);
        let steady: Vec<(u32, u64, u8, usize)> = run
            .steady_trims()
            .map(|trim| (trim.server_tick, trim.commands, trim.target, trim.depth))
            .collect();
        println!(
            "AC 29 {label}: steady {}; trims from the join on {}; steady trims \
             (host tick, commands dropped, target, after-consume depth seen): {steady:?}",
            run.steady.describe(),
            run.trims.len()
        );
        assert_eq!(
            run.steady.target_max,
            CEILING,
            "{label}: the jitter reaches the ceiling: {}",
            run.steady.describe()
        );
        let outside = run.trims_below_the_ceiling_outside_a_reset();
        assert!(
            outside.is_empty(),
            "{label}: trims below the ceiling with no earlier trim's reset behind them: \
             {outside:?}"
        );
    }
    println!(
        "AC 29 past the ceiling: {:.1} s",
        started.elapsed().as_secs_f64()
    );
}
