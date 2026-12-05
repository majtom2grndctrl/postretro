// The dual-clock jittered harness: a host and a predicting client over the relay
// link, each on its own frame clock. Each side draws a seeded, jittered series of
// frame times and drains a real fixed-tick accumulator, so host and client run
// whole ticks per frame on independent grids; snapshots and time-sync echoes leave
// on host frames, and the relay link conditions them on top. Kept as a permanent
// asset for the client mover clock work (E17--client-mover-clock-alignment).
// See: context/lib/networking.md §Testing the conditioned link, §Time sync,
// §Host input command queue · context/lib/testing_guide.md §4
//
// Test infrastructure only. The peers are `RelayHarness`'s production seams;
// this module owns the clocks, the world (a ping-pong mover, a steady rotator and
// a deck-carried remote entity) and the counters.

#![cfg(test)]

use std::collections::HashSet;
use std::fmt;
use std::time::Duration;

use glam::Vec3;
use postretro_entities::{
    EntityId, EntityRegistry, KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode,
    Transform,
};
use postretro_net::harness::{LinkConfig, ScriptedDrop, VirtualMillis};

use super::NetworkId;
use super::client::MoverCorrection;
use super::command_queue::ResolutionSource;
use super::endpoint::NetEndpoint;
use super::predict_reconcile_harness_test_fixtures::{
    DT, MOVING_PLATFORM_SPEED_MPS, NO_CORRECTION_M, idle_command,
};
use super::predict_reconcile_relay_test_fixtures::{QueueTickTrace, RelayHarness};
use super::replication::host_register_loaded_movers;
use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::frame_timing::{FrameTiming, InterpolableState};

/// The ping-pong mover the client's pawn and the lift rider stand on.
pub(crate) const PING_PONG_ID: u32 = 77;
/// The rotator, turning about its own origin away from everything else.
pub(crate) const ROTATOR_ID: u32 = 78;
/// The ping-pong path's far end. Long enough that a ten-second run never
/// reaches a reversal, so every correction is a whole number of ticks of
/// steady travel.
const PING_PONG_END: Vec3 = Vec3::new(20.0, 0.0, 0.0);
const ROTATOR_ORIGIN: Vec3 = Vec3::new(0.0, 0.0, -10.0);
/// 0.6 rad/s: 0.01 rad per tick, so a point a metre out moves about as far
/// per tick as the ping-pong deck (1 cm).
pub(crate) const ROTATOR_RATE_RAD_S: f32 = 0.6;
/// Where the lift rider stands on the ping-pong deck, in the deck's frame.
const LIFT_RIDER_OFFSET: Vec3 = Vec3::new(1.0, 1.0, 1.0);

/// A correction smaller than this, in metres and radians, is no correction.
const NONZERO_POSITION_M: f32 = 1.0e-4;
const NONZERO_ANGLE_RAD: f32 = 1.0e-5;

/// The nominal 60 Hz frame period, in µs.
pub(crate) const FRAME_60HZ_US: u64 = 16_667;

// --- Clock model ---------------------------------------------------------

/// A frame whose start is held back by `extra_us` (a load or stall): the
/// frame after `after_frame` starts that much late, so its elapsed time can
/// exceed the 250 ms accumulator cap.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Hitch {
    pub(crate) after_frame: u64,
    pub(crate) extra_us: u64,
}

/// One side's frame clock.
#[derive(Debug, Clone)]
pub(crate) struct SideClockConfig {
    /// Nominal frame period in true virtual µs (16 667 for 60 Hz frames,
    /// 33 333 for 30 Hz).
    pub(crate) frame_us: u64,
    /// Each frame period draws uniformly from `frame_us ± jitter_us`.
    pub(crate) jitter_us: u64,
    /// The side's clock rate error: it measures `1 + skew_ppm·10⁻⁶` local
    /// seconds per true second, so its fixed ticks run that much fast.
    pub(crate) skew_ppm: f64,
    /// True virtual time of the side's first frame: the phase between the
    /// two sides' frame grids.
    pub(crate) origin_us: u64,
    pub(crate) hitches: Vec<Hitch>,
    pub(crate) seed: u64,
}

impl SideClockConfig {
    /// 60 Hz frames, each period jittered by up to `jitter_us` either way.
    pub(crate) fn jittered_60hz(jitter_us: u64, seed: u64) -> Self {
        Self {
            frame_us: FRAME_60HZ_US,
            jitter_us,
            skew_ppm: 0.0,
            origin_us: 0,
            hitches: Vec::new(),
            seed,
        }
    }

    pub(crate) fn with_origin_us(mut self, origin_us: u64) -> Self {
        self.origin_us = origin_us;
        self
    }

    /// Frames at `hz` instead of 60 (the tick rate stays 60 Hz).
    #[allow(dead_code)]
    pub(crate) fn at_frame_rate_hz(mut self, hz: u64) -> Self {
        self.frame_us = 1_000_000 / hz;
        self
    }

    #[allow(dead_code)]
    pub(crate) fn with_skew_ppm(mut self, skew_ppm: f64) -> Self {
        self.skew_ppm = skew_ppm;
        self
    }

    #[allow(dead_code)]
    pub(crate) fn with_hitch(mut self, after_frame: u64, extra_us: u64) -> Self {
        self.hitches.push(Hitch {
            after_frame,
            extra_us,
        });
        self
    }
}

/// SplitMix64: the harness's own seeded stream, so a side's frame times
/// depend on nothing but its seed.
#[derive(Debug, Clone)]
struct FrameRng(u64);

impl FrameRng {
    fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Uniform in `[-bound, bound]`.
    fn symmetric(&mut self, bound: u64) -> i64 {
        if bound == 0 {
            return 0;
        }
        (self.next_u64() % (2 * bound + 1)) as i64 - bound as i64
    }
}

/// One frame a side began.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SideFrame {
    /// The side's frame index, from 0.
    pub(crate) index: u64,
    /// True virtual time of the frame's start.
    pub(crate) now_us: u64,
    /// The side's own clock at the frame's start, µs since its first frame.
    pub(crate) local_us: u64,
    /// Local time since the side's previous frame: what its accumulator took.
    pub(crate) elapsed: Duration,
    /// Fixed ticks the accumulator drained this frame.
    pub(crate) ticks: u32,
    /// Sub-tick render alpha after those ticks.
    pub(crate) alpha: f32,
}

/// One side's jittered frame clock driving the production fixed-tick
/// accumulator (`FrameTiming`), so the side runs `floor(acc / tick)` ticks
/// per frame with the 250 ms cap.
pub(crate) struct SideClock {
    config: SideClockConfig,
    rng: FrameRng,
    timing: FrameTiming,
    next_index: u64,
    next_us: u64,
    previous_us: Option<u64>,
    /// Local clock in fractional µs; whole µs feed the accumulator, the
    /// remainder carries so skew never rounds away.
    local_us: f64,
}

impl SideClock {
    pub(crate) fn new(config: SideClockConfig) -> Self {
        Self {
            rng: FrameRng(config.seed),
            timing: FrameTiming::new(InterpolableState::new(Vec3::ZERO)),
            next_index: 0,
            next_us: config.origin_us,
            previous_us: None,
            local_us: 0.0,
            config,
        }
    }

    /// True virtual time of the side's next frame.
    pub(crate) fn next_frame_us(&self) -> u64 {
        self.next_us
    }

    /// Begin the next frame: accumulate the local time since the previous
    /// one, drain whole ticks, and schedule the frame after.
    pub(crate) fn begin_frame(&mut self) -> SideFrame {
        let now_us = self.next_us;
        let true_elapsed = self.previous_us.map_or(0, |previous| now_us - previous);
        let before = self.local_us.floor() as u64;
        self.local_us += true_elapsed as f64 * (1.0 + self.config.skew_ppm * 1.0e-6);
        let local_us = self.local_us.floor() as u64;
        let elapsed = Duration::from_micros(local_us - before);
        let result = self.timing.accumulate(elapsed);
        let index = self.next_index;

        let hitch: u64 = self
            .config
            .hitches
            .iter()
            .filter(|hitch| hitch.after_frame == index)
            .map(|hitch| hitch.extra_us)
            .sum();
        let period = self.config.frame_us as i64 + self.rng.symmetric(self.config.jitter_us);
        self.next_us = now_us + period.max(1) as u64 + hitch;
        self.previous_us = Some(now_us);
        self.next_index += 1;
        SideFrame {
            index,
            now_us,
            local_us,
            elapsed,
            ticks: result.ticks,
            alpha: result.alpha,
        }
    }
}

// --- Harness -------------------------------------------------------------

/// A scripted change to both link directions at `at_ms` of link time.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LinkStep {
    pub(crate) at_ms: VirtualMillis,
    pub(crate) to_server: LinkConfig,
    pub(crate) to_client: LinkConfig,
}

/// Everything one run varies.
#[derive(Debug, Clone)]
pub(crate) struct ClockHarnessConfig {
    pub(crate) host: SideClockConfig,
    pub(crate) client: SideClockConfig,
    pub(crate) to_server: LinkConfig,
    pub(crate) to_client: LinkConfig,
    /// Every host datagram flushed in `[start, end)` of link time is lost.
    pub(crate) downlink_outage: Option<(VirtualMillis, VirtualMillis)>,
    pub(crate) link_step: Option<LinkStep>,
}

impl ClockHarnessConfig {
    /// Both sides at jittered 60 Hz frames on independent seeds, the client's
    /// grid offset from the host's, over `to_server` / `to_client`.
    pub(crate) fn jittered(
        to_server: LinkConfig,
        to_client: LinkConfig,
        jitter_us: u64,
        seed: u64,
    ) -> Self {
        Self {
            host: SideClockConfig::jittered_60hz(jitter_us, seed),
            client: SideClockConfig::jittered_60hz(jitter_us, seed ^ 0xC11E_0000)
                .with_origin_us(5_300),
            to_server,
            to_client,
            downlink_outage: None,
            link_step: None,
        }
    }
}

/// A no-delay, lossless link with its own seed.
pub(crate) fn zero_delay_link(seed: u64) -> LinkConfig {
    LinkConfig {
        seed,
        ..LinkConfig::perfect()
    }
}

/// Which side a step ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Side {
    Host,
    Client,
}

/// One mover as both peers hold it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MoverPair {
    pub(crate) mover_id: u32,
    pub(crate) host: EntityId,
    pub(crate) client: EntityId,
}

/// What one client frame drew of the lift rider against its deck.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LiftSample {
    /// `|(drawn rider − drawn deck) − (host rider − host deck)|`, metres.
    pub(crate) offset_m: f32,
}

/// Where the counters start: the snapshot that first acked the client's
/// input, and each record stream's length then.
#[derive(Debug, Clone, Copy)]
struct MeasureStart {
    applied_snapshot: usize,
    pawn_correction: usize,
    lift_sample: usize,
    host_tick: usize,
    client_frames: u64,
}

/// A host and a predicting client, each on its own [`SideClock`], over the
/// relay link. [`Self::step`] runs whichever side's frame is due next on the
/// shared virtual timeline (the host first on a tie), each frame running the
/// ticks its accumulator drained.
pub(crate) struct ClientMoverClockHarness {
    pub(crate) relay: RelayHarness,
    pub(crate) host_clock: SideClock,
    pub(crate) client_clock: SideClock,
    link_us: u64,
    link_step: Option<LinkStep>,
    pub(crate) ping_pong: MoverPair,
    pub(crate) rotator: MoverPair,
    host_lift_rider: EntityId,
    lift_rider_network_id: NetworkId,
    pub(crate) host_frames: u64,
    pub(crate) client_frames: u64,
    pub(crate) lift_samples: Vec<LiftSample>,
    measure_start: Option<MeasureStart>,
}

impl ClientMoverClockHarness {
    /// The level both peers load: the client's pawn on a steadily moving
    /// ping-pong deck (1 cm per tick), a rotator turning steadily about its
    /// origin (0.01 rad per tick), and a replicated host entity the host
    /// carries on the deck, which the client draws as an interpolated remote
    /// (the enemy-on-lift stand-in).
    pub(crate) fn new(config: ClockHarnessConfig) -> Self {
        let mut relay = RelayHarness::new(config.to_server, config.to_client);
        relay.world = CollisionWorld::new();
        relay.sample_remotes = true;

        let ping_pong_host = spawn_ping_pong(&mut relay.host_registry);
        let ping_pong_client = spawn_ping_pong(&mut relay.client_registry);
        let rotator_host = spawn_rotator(&mut relay.host_registry);
        let rotator_client = spawn_rotator(&mut relay.client_registry);
        relay.mover_colliders.push(deck_collider(PING_PONG_ID));
        relay.mover_colliders.push(deck_collider(ROTATOR_ID));
        host_register_loaded_movers(
            &relay.host_registry,
            &mut relay.allocator,
            &mut relay.replicable,
            &mut HashSet::new(),
        );
        relay.allocator.stamp(ping_pong_host);
        relay.allocator.stamp(rotator_host);

        let (host_lift_rider, lift_rider_network_id) =
            relay.spawn_replicated_host_entity(Transform {
                position: LIFT_RIDER_OFFSET,
                ..Transform::default()
            });
        relay.post_movement = Some(Box::new(
            move |registry: &mut EntityRegistry, _: EntityId, _: u32| {
                carry_on_deck(registry, ping_pong_host, host_lift_rider);
            },
        ));

        if let Some((start, end)) = config.downlink_outage {
            relay
                .to_client
                .script_drop(ScriptedDrop::Window { start, end });
        }

        Self {
            relay,
            host_clock: SideClock::new(config.host),
            client_clock: SideClock::new(config.client),
            link_us: 0,
            link_step: config.link_step,
            ping_pong: MoverPair {
                mover_id: PING_PONG_ID,
                host: ping_pong_host,
                client: ping_pong_client,
            },
            rotator: MoverPair {
                mover_id: ROTATOR_ID,
                host: rotator_host,
                client: rotator_client,
            },
            host_lift_rider,
            lift_rider_network_id,
            host_frames: 0,
            client_frames: 0,
            lift_samples: Vec::new(),
            measure_start: None,
        }
    }

    /// Run the next frame due on the virtual timeline.
    pub(crate) fn step(&mut self) -> Side {
        let host_us = self.host_clock.next_frame_us();
        let client_us = self.client_clock.next_frame_us();
        if host_us <= client_us {
            self.advance_link_to(host_us);
            let frame = self.host_clock.begin_frame();
            debug_assert_eq!((frame.index, frame.now_us), (self.host_frames, host_us));
            self.relay.host_frame_with_dt(frame.ticks, frame.elapsed);
            self.host_frames += 1;
            Side::Host
        } else {
            self.advance_link_to(client_us);
            let frame = self.client_clock.begin_frame();
            debug_assert_eq!((frame.index, frame.now_us), (self.client_frames, client_us));
            self.relay.set_client_clock_us(frame.local_us);
            self.relay
                .client_frame_with_ticks(frame.ticks, frame.elapsed, frame.alpha, |_| {
                    idle_command()
                });
            self.client_frames += 1;
            self.sample_lift(frame.alpha);
            Side::Client
        }
    }

    /// Step until `frames` more client frames have run.
    pub(crate) fn run_client_frames(&mut self, frames: u64) {
        let target = self.client_frames + frames;
        while self.client_frames < target {
            self.step();
        }
    }

    /// Step until the client applies the snapshot that first acks its input,
    /// then start the counters there. Panics past `max_client_frames`.
    pub(crate) fn join(&mut self, max_client_frames: u64) {
        while self.first_ack_index().is_none() {
            assert!(
                self.client_frames < max_client_frames,
                "the client's input is acked within {max_client_frames} client frames"
            );
            self.step();
        }
        let applied_snapshot = self.first_ack_index().expect("acked");
        self.measure_start = Some(MeasureStart {
            applied_snapshot,
            pawn_correction: self.relay.corrections.len(),
            lift_sample: self.lift_samples.len(),
            host_tick: self.relay.queue_trace.len(),
            client_frames: self.client_frames,
        });
    }

    fn first_ack_index(&self) -> Option<usize> {
        self.relay
            .applied_snapshots
            .iter()
            .position(|(_, sample)| sample.accepted_newest && sample.acked_tick.is_some())
    }

    fn advance_link_to(&mut self, now_us: u64) {
        let elapsed_ms: VirtualMillis = now_us / 1000 - self.link_us / 1000;
        self.relay.to_server.advance(elapsed_ms);
        self.relay.to_client.advance(elapsed_ms);
        self.link_us = now_us;
        if let Some(step) = self.link_step
            && self.relay.to_server.now() >= step.at_ms
        {
            self.relay.to_server.set_link(step.to_server);
            self.relay.to_client.set_link(step.to_client);
            self.link_step = None;
        }
    }

    /// After a client frame: how far out of step the client drew the lift
    /// rider against its deck.
    fn sample_lift(&mut self, alpha: f32) {
        let NetEndpoint::Client { replication, .. } = &self.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        let Some(client_rider) = replication.entity_for_network_id(self.lift_rider_network_id)
        else {
            return;
        };
        let presented = self.relay.client_registry.presentation();
        let (Some(rider), Some(deck)) = (
            presented.interpolated_transform(client_rider, alpha).ok(),
            presented
                .interpolated_transform(self.ping_pong.client, alpha)
                .ok(),
        ) else {
            return;
        };
        let host = &self.relay.host_registry;
        let host_relative = position(host, self.host_lift_rider) - position(host, self.ping_pong.host);
        self.lift_samples.push(LiftSample {
            offset_m: ((rider.position - deck.position) - host_relative).length(),
        });
    }

    // --- Counters ---

    /// The counters from the first ack to now.
    pub(crate) fn report(&self) -> ClockRunReport {
        let start = self.measure_start.expect("join() starts the counters");
        let snapshots = &self.relay.applied_snapshots[start.applied_snapshot..];
        let host_ticks = &self.relay.queue_trace[start.host_tick..];
        let pawn = &self.relay.corrections[start.pawn_correction..];
        let lift = &self.lift_samples[start.lift_sample..];

        let mut queue = QueueCounts::default();
        for trace in host_ticks {
            queue.add(trace);
        }

        let pawn_magnitudes: Vec<f32> = pawn.iter().map(|c| c.sample.magnitude).collect();
        let nontrivial: Vec<f32> = pawn_magnitudes
            .iter()
            .copied()
            .filter(|magnitude| *magnitude > NO_CORRECTION_M)
            .collect();
        let lift_offsets: Vec<f32> = lift.iter().map(|sample| sample.offset_m).collect();
        let lift_per_tick = MOVING_PLATFORM_SPEED_MPS * DT;
        let ac1 = self.ac1_rows();

        ClockRunReport {
            client_frames: self.client_frames - start.client_frames,
            host_ticks: host_ticks.len(),
            applied_snapshots: snapshots
                .iter()
                .filter(|(_, sample)| sample.accepted_newest)
                .count(),
            ping_pong: MoverStats::of(snapshots, self.ping_pong.mover_id),
            rotator: MoverStats::of(snapshots, self.rotator.mover_id),
            pawn_reconciles: pawn.len(),
            pawn_nontrivial: nontrivial.len(),
            pawn_cm: Summary::of(nontrivial.iter().map(|m| m * 100.0)),
            queue,
            lead: Summary::of(
                host_ticks
                    .iter()
                    .filter_map(|trace| lead_ticks(trace).map(|lead| lead as f32)),
            ),
            depth: Summary::of(host_ticks.iter().map(|trace| trace.pending_after as f32)),
            lift_cm: Summary::of(lift_offsets.iter().map(|m| m * 100.0)),
            lift_ticks: Summary::of(lift_offsets.iter().map(|m| m / lift_per_tick)),
            corrections_without_hold_or_trim: ac1
                .iter()
                .filter(|row| row.held == 0 && row.trimmed == 0)
                .count(),
            ac1_violations: ac1.iter().filter(|row| row.is_violation()).count(),
            ac1_rows: ac1.len(),
        }
    }

    /// AC 1's rows: every non-zero correction of either mover on a newest
    /// snapshot after the first ack, beside the host ticks held and the
    /// commands trimmed since the previous applied snapshot.
    pub(crate) fn ac1_rows(&self) -> Vec<Ac1Row> {
        let start = self.measure_start.expect("join() starts the counters");
        let trace = &self.relay.queue_trace;
        let mut rows = Vec::new();
        let mut previous_tick: Option<u32> = None;
        for (frame, sample) in &self.relay.applied_snapshots[start.applied_snapshot..] {
            if !sample.accepted_newest {
                continue;
            }
            let Some(previous) = previous_tick.replace(sample.server_tick) else {
                continue;
            };
            let window = host_ticks_between_snapshots(trace, previous, sample.server_tick);
            let (held, trimmed) = window.fold((0, 0), |(held, trimmed), tick| {
                let (h, t) = hold_and_trim(tick);
                (held + h, trimmed + t)
            });
            for correction in &sample.mover_corrections {
                if !is_nonzero(correction) {
                    continue;
                }
                rows.push(Ac1Row {
                    client_frame: *frame,
                    server_tick: sample.server_tick,
                    mover_id: correction.mover_id,
                    correction_ticks: correction_ticks(correction),
                    held,
                    trimmed,
                });
            }
        }
        rows
    }

    /// AC 1's check: the rows whose correction, in whole ticks of the mover's
    /// own motion, differs from the net ticks the host re-timed the client by
    /// (held minus trimmed) since the previous applied snapshot.
    pub(crate) fn ac1_violations(&self) -> Vec<Ac1Row> {
        self.ac1_rows()
            .into_iter()
            .filter(Ac1Row::is_violation)
            .collect()
    }
}

/// The host ticks a snapshot stamped `to` covers past one stamped `from`. A
/// snapshot sent after the tick whose in-tick counter is `c` is stamped
/// `c + 2` (`production_snapshot_stamp` of the completed count), so `to`
/// covers counters `(from − 2, to − 2]`.
fn host_ticks_between_snapshots(
    trace: &[QueueTickTrace],
    from: u32,
    to: u32,
) -> impl Iterator<Item = &QueueTickTrace> {
    // One trace per host tick from counter 0, so a counter is its index.
    let first = from.saturating_sub(1) as usize;
    let last = to.saturating_sub(2) as usize;
    trace
        .iter()
        .skip(first)
        .take((last + 1).saturating_sub(first))
        .inspect(move |tick| debug_assert!((tick.server_tick as usize) >= first))
}

/// A host tick's re-time of the client's input axis: 1 held when its cursor
/// stood still after the stream resolved, and the commands a catch-up trim
/// skipped when it jumped.
fn hold_and_trim(trace: &QueueTickTrace) -> (u32, u32) {
    let (Some(before), Some(after)) = (trace.cursor_before, trace.cursor_after) else {
        return (0, 0);
    };
    match after.wrapping_sub(before) as i32 {
        0 => (1, 0),
        advance if advance > 1 => (0, (advance - 1) as u32),
        _ => (0, 0),
    }
}

/// Newest predicted client command tick minus the host's resolved cursor.
fn lead_ticks(trace: &QueueTickTrace) -> Option<i32> {
    Some(trace.newest_client_tick?.wrapping_sub(trace.cursor_after?) as i32)
}

fn is_nonzero(correction: &MoverCorrection) -> bool {
    correction.magnitude > NONZERO_POSITION_M || correction.angle > NONZERO_ANGLE_RAD
}

/// A correction in ticks of its mover's own motion: travel, else spin.
fn correction_ticks(correction: &MoverCorrection) -> f32 {
    correction
        .position_ticks
        .into_iter()
        .chain(correction.angle_ticks)
        .fold(0.0, f32::max)
}

fn position(registry: &EntityRegistry, id: EntityId) -> Vec3 {
    registry
        .get_component::<Transform>(id)
        .expect("live entity")
        .position
}

/// Host: stand `rider` on `deck` at [`LIFT_RIDER_OFFSET`] after the tick's
/// movement, as a host enemy rides a lift.
fn carry_on_deck(registry: &mut EntityRegistry, deck: EntityId, rider: EntityId) {
    let deck = position(registry, deck);
    registry
        .set_component(
            rider,
            Transform {
                position: deck + LIFT_RIDER_OFFSET,
                ..Transform::default()
            },
        )
        .expect("lift rider");
}

fn spawn_ping_pong(registry: &mut EntityRegistry) -> EntityId {
    spawn_mover(
        registry,
        PING_PONG_ID,
        KinematicMoverConfig {
            waypoints: vec![Vec3::ZERO, PING_PONG_END],
            waypoint_names: vec!["start".to_string(), "finish".to_string()],
            speed_mps: MOVING_PLATFORM_SPEED_MPS,
            wait_ms: 0.0,
            mode: KinematicMoverMode::PingPong,
            started: true,
            spin_axis: Vec3::ZERO,
            initial_spin_rate_rad_s: 0.0,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    )
}

fn spawn_rotator(registry: &mut EntityRegistry) -> EntityId {
    spawn_mover(
        registry,
        ROTATOR_ID,
        KinematicMoverConfig {
            waypoints: vec![ROTATOR_ORIGIN],
            waypoint_names: vec!["center".to_string()],
            speed_mps: 0.0,
            wait_ms: 0.0,
            mode: KinematicMoverMode::Once,
            started: true,
            spin_axis: Vec3::Y,
            initial_spin_rate_rad_s: ROTATOR_RATE_RAD_S,
            spin_accel_rad_s2: 0.0,
            carry_yaw: false,
        },
    )
}

fn spawn_mover(
    registry: &mut EntityRegistry,
    mover_id: u32,
    config: KinematicMoverConfig,
) -> EntityId {
    let id = registry.spawn(Transform {
        position: config.waypoints[0],
        ..Transform::default()
    });
    registry
        .set_component(id, KinematicMoverComponent::new(mover_id, config))
        .unwrap();
    id
}

/// A 3.5 m square deck at the mover's origin.
fn deck_collider(mover_id: u32) -> MoverCollider {
    MoverCollider::from_local_triangles(
        mover_id,
        &[
            Vec3::new(-1.75, 0.0, -1.75),
            Vec3::new(1.75, 0.0, -1.75),
            Vec3::new(1.75, 0.0, 1.75),
            Vec3::new(-1.75, 0.0, 1.75),
        ],
        &[[0, 1, 2], [0, 2, 3]],
    )
    .unwrap()
}

// --- Report --------------------------------------------------------------

/// Count, mean and max of a series.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Summary {
    pub(crate) count: usize,
    pub(crate) mean: f32,
    pub(crate) max: f32,
}

impl Summary {
    fn of(values: impl Iterator<Item = f32>) -> Self {
        let (mut count, mut sum, mut max) = (0usize, 0.0f64, f32::MIN);
        for value in values {
            count += 1;
            sum += f64::from(value);
            max = max.max(value);
        }
        if count == 0 {
            return Self::default();
        }
        Self {
            count,
            mean: (sum / count as f64) as f32,
            max,
        }
    }
}

/// One mover's corrections over the newest applied snapshots.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct MoverStats {
    /// Newest applied snapshots that carried this mover.
    pub(crate) applied: usize,
    pub(crate) nonzero: usize,
    pub(crate) ticks: Summary,
    pub(crate) cm: Summary,
    pub(crate) rad: Summary,
}

impl MoverStats {
    fn of(snapshots: &[(u64, super::endpoint::AppliedSnapshotSample)], mover_id: u32) -> Self {
        let corrections: Vec<&MoverCorrection> = snapshots
            .iter()
            .filter(|(_, sample)| sample.accepted_newest)
            .flat_map(|(_, sample)| &sample.mover_corrections)
            .filter(|correction| correction.mover_id == mover_id)
            .collect();
        let nonzero: Vec<&&MoverCorrection> =
            corrections.iter().filter(|c| is_nonzero(c)).collect();
        Self {
            applied: corrections.len(),
            nonzero: nonzero.len(),
            ticks: Summary::of(nonzero.iter().map(|c| correction_ticks(c))),
            cm: Summary::of(nonzero.iter().map(|c| c.magnitude * 100.0)),
            rad: Summary::of(nonzero.iter().map(|c| c.angle)),
        }
    }
}

/// How the host resolved the client's command on each tick, once its
/// stream had resolved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct QueueCounts {
    /// Cursor stood still: the frontier freeze (or a buildup withhold).
    pub(crate) held: u32,
    /// Deep-buffer yield: held intent, cursor advanced.
    pub(crate) yielded: u32,
    /// Give-up or neutral-walk: synthesized neutral, cursor advanced.
    pub(crate) neutral: u32,
    /// Catch-up trims, and the commands they skipped.
    pub(crate) trims: u32,
    pub(crate) trimmed_commands: u32,
}

impl QueueCounts {
    fn add(&mut self, trace: &QueueTickTrace) {
        let (held, trimmed) = hold_and_trim(trace);
        self.held += held;
        if trimmed > 0 {
            self.trims += 1;
            self.trimmed_commands += trimmed;
        }
        let advanced = held == 0 && trace.cursor_before.is_some();
        match trace.source {
            Some(ResolutionSource::Held) if advanced && trimmed == 0 => self.yielded += 1,
            Some(ResolutionSource::Neutral) if advanced && trimmed == 0 => self.neutral += 1,
            _ => {}
        }
    }
}

/// One non-zero mover correction beside the host's re-time of the client's
/// input axis since the previous applied snapshot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Ac1Row {
    pub(crate) client_frame: u64,
    pub(crate) server_tick: u32,
    pub(crate) mover_id: u32,
    pub(crate) correction_ticks: f32,
    pub(crate) held: u32,
    pub(crate) trimmed: u32,
}

impl Ac1Row {
    fn is_violation(&self) -> bool {
        let expected = (i64::from(self.held) - i64::from(self.trimmed)).unsigned_abs();
        self.correction_ticks.round() as u64 != expected
    }
}

/// The counters of one run, from the first ack.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ClockRunReport {
    pub(crate) client_frames: u64,
    pub(crate) host_ticks: usize,
    pub(crate) applied_snapshots: usize,
    pub(crate) ping_pong: MoverStats,
    pub(crate) rotator: MoverStats,
    pub(crate) pawn_reconciles: usize,
    pub(crate) pawn_nontrivial: usize,
    pub(crate) pawn_cm: Summary,
    pub(crate) queue: QueueCounts,
    /// Newest client command tick minus the host's resolved cursor, per host tick.
    pub(crate) lead: Summary,
    /// Host pending depth after each tick's resolution.
    pub(crate) depth: Summary,
    pub(crate) lift_cm: Summary,
    pub(crate) lift_ticks: Summary,
    pub(crate) corrections_without_hold_or_trim: usize,
    pub(crate) ac1_violations: usize,
    pub(crate) ac1_rows: usize,
}

impl fmt::Display for ClockRunReport {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mover = |f: &mut fmt::Formatter<'_>, name: &str, stats: &MoverStats| {
            writeln!(
                f,
                "  {name:<9} corrections {:>3}/{:<3} non-zero | ticks mean {:>5.2} max {:>5.2} | cm mean {:>5.2} max {:>5.2} | rad mean {:.4} max {:.4}",
                stats.nonzero,
                stats.applied,
                stats.ticks.mean,
                stats.ticks.max,
                stats.cm.mean,
                stats.cm.max,
                stats.rad.mean,
                stats.rad.max,
            )
        };
        writeln!(
            f,
            "  run       {} client frames, {} host ticks, {} newest snapshots applied",
            self.client_frames, self.host_ticks, self.applied_snapshots
        )?;
        mover(f, "ping-pong", &self.ping_pong)?;
        mover(f, "rotator", &self.rotator)?;
        writeln!(
            f,
            "  pawn      reconciles {} | non-trivial {} | cm mean {:.2} max {:.2}",
            self.pawn_reconciles, self.pawn_nontrivial, self.pawn_cm.mean, self.pawn_cm.max
        )?;
        writeln!(
            f,
            "  host      held {} | yield {} | give-up/neutral {} | trims {} ({} commands)",
            self.queue.held,
            self.queue.yielded,
            self.queue.neutral,
            self.queue.trims,
            self.queue.trimmed_commands
        )?;
        writeln!(
            f,
            "  lead      mean {:.2} max {:.0} ticks | host depth mean {:.2} max {:.0}",
            self.lead.mean, self.lead.max, self.depth.mean, self.depth.max
        )?;
        writeln!(
            f,
            "  lift      enemy-on-lift offset cm mean {:.2} max {:.2} (ticks of lift motion mean {:.2} max {:.2})",
            self.lift_cm.mean, self.lift_cm.max, self.lift_ticks.mean, self.lift_ticks.max
        )?;
        write!(
            f,
            "  AC 1      non-zero corrections {} | with no host hold/trim {} | violations {}",
            self.ac1_rows, self.corrections_without_hold_or_trim, self.ac1_violations
        )
    }
}
