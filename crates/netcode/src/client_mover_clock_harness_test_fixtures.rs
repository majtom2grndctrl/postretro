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

use std::cell::RefCell;
use std::collections::HashSet;
use std::fmt;
use std::rc::Rc;
use std::time::Duration;

use glam::{Quat, Vec3};
use postretro_entities::presentation_correction::PoseCorrection;
use postretro_entities::{
    EntityId, EntityRegistry, KinematicMoverComponent, KinematicMoverConfig, KinematicMoverMode,
    MoverCommand, Transform,
};
use postretro_net::harness::{LinkConfig, ScriptedDrop, VirtualMillis};

use super::NetworkId;
use super::client::MoverCorrection;
use super::client_mover_clock_probe_test_fixtures::{MoverClockProbe, ProbeEvent};
use super::command_queue::ResolutionSource;
use super::endpoint::NetEndpoint;
use super::predict_reconcile_harness_test_fixtures::{
    DT, MOVING_PLATFORM_SPEED_MPS, NO_CORRECTION_M, floor_world, forward_command, idle_command,
};
use super::predict_reconcile_relay_link_test_fixtures::{
    RELAY_FINGERPRINT, RELAY_LEVEL, dev_links,
};
use super::predict_reconcile_relay_test_fixtures::{QueueTickTrace, RelayHarness};
use super::replication::host_register_loaded_movers;
use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::frame_timing::{FrameTiming, InterpolableState};
use crate::kinematic_mover::apply_mover_command;
use crate::sim::SimCommand;

/// The level a relevel moves both peers to.
const NEXT_LEVEL: &str = "test-level-2";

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
/// An idle pawn's spot on the static floor, clear of the ping-pong deck's
/// sweep (|z| ≤ 1.75) and the rotator (z = −10).
const IDLE_PAWN_START: Vec3 = Vec3::new(0.0, 1.21, 6.0);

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
    pub(crate) fn at_frame_rate_hz(mut self, hz: u64) -> Self {
        self.frame_us = 1_000_000 / hz;
        self
    }

    pub(crate) fn with_skew_ppm(mut self, skew_ppm: f64) -> Self {
        self.skew_ppm = skew_ppm;
        self
    }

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

    /// Stall the frame after the next one by `extra_us`, from now.
    pub(crate) fn hitch_next_frame(&mut self, extra_us: u64) {
        self.config.hitches.push(Hitch {
            after_frame: self.next_index,
            extra_us,
        });
    }

    /// The fixed-tick time scale the next frame's accumulator applies.
    pub(crate) fn set_time_scale(&mut self, scale: f64) {
        self.timing.set_time_scale(scale);
    }

    pub(crate) fn time_scale(&self) -> f64 {
        self.timing.time_scale()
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
    /// Every client datagram enqueued in each `[start, end)` of link time is
    /// lost: short windows make single commands arrive late.
    pub(crate) uplink_drops: Vec<(VirtualMillis, VirtualMillis)>,
    pub(crate) link_step: Option<LinkStep>,
    /// The ping-pong path's far end; a short path reverses within a run.
    pub(crate) ping_pong_end: Vec3,
    /// The rotator's spin: initial rate, target rate and ramp (rad/s, rad/s²).
    pub(crate) rotator_spin: (f32, f32, f32),
    /// The client walks back and forth on the deck instead of standing.
    pub(crate) moving_pawn: bool,
    /// The client's pawn stands still on static ground away from both movers
    /// instead of riding the deck, so its replicated state, and with it its
    /// baseline id, never changes: only its resolved cursor moves. Without
    /// this the deck carries the pawn every tick and every snapshot resends it.
    pub(crate) idle_pawn: bool,
    /// Run the mover clock probe after every apply and predicted tick.
    pub(crate) probe: bool,
    /// The host withholds the rotator from replication until
    /// [`ClientMoverClockHarness::release_rotator`], as a mover that becomes
    /// replicable late, or one the join budget defers, binds by a later
    /// snapshot than the entry's.
    pub(crate) late_rotator: bool,
    /// Host decisions, each applied after the movement of the host tick
    /// whose in-tick counter it names.
    pub(crate) host_events: Vec<HostEvent>,
    /// The client's fixed-tick time scale: lead control's, as production runs
    /// it, or a forced value (AC 28's band edges), or 1 throughout.
    pub(crate) time_scale: TimeScaleMode,
}

/// Where the harness client's fixed-tick time scale comes from.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum TimeScaleMode {
    /// `client_time_scale` before every client frame, as the frame loop does.
    LeadControl,
    /// A fixed scale every frame.
    Forced(f64),
}

/// A host decision the harness scripts: a block reaction, spin-rate change,
/// trigger start or pawn teleport.
#[derive(Debug, Clone)]
pub(crate) struct HostEvent {
    pub(crate) at_counter: u32,
    pub(crate) action: HostAction,
}

#[derive(Debug, Clone)]
pub(crate) enum HostAction {
    /// A mover command on the ping-pong mover (block reversal, stop, start).
    PingPong(MoverCommand),
    /// A mover command on the rotator (spin-rate change).
    Rotator(MoverCommand),
    /// Move the client's host pawn by this much (a teleport-floor correction).
    TeleportPawn(Vec3),
}

/// The host's mover poses by snapshot label, and its scripted decisions.
#[derive(Default)]
pub(crate) struct HostSide {
    /// `(label, ping-pong, rotator)`: the poses a snapshot stamped `label`
    /// carries, which the client predicts at predicted tick `label`.
    pub(crate) poses: Vec<(u32, Transform, Transform)>,
    events: Vec<HostEvent>,
    /// The labels from which each applied event first shows.
    pub(crate) event_labels: Vec<u32>,
}

impl HostSide {
    pub(crate) fn pose_at_label(&self, label: u32) -> Option<(Transform, Transform)> {
        self.poses
            .iter()
            .rev()
            .find(|(at, _, _)| *at == label)
            .map(|(_, ping_pong, rotator)| (*ping_pong, *rotator))
    }
}

/// What the client held of one mover right after a frame's apply.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ApplyPose {
    pub(crate) client_frame: u64,
    /// The newest snapshot the frame applied.
    pub(crate) server_tick: u32,
    pub(crate) predicted_tick: u32,
    pub(crate) ping_pong: Transform,
    pub(crate) rotator: Transform,
}

/// What the client drew of both movers at the end of a frame.
#[derive(Debug, Clone, Copy)]
pub(crate) struct DrawnPose {
    pub(crate) client_frame: u64,
    pub(crate) ping_pong: Transform,
    pub(crate) rotator: Transform,
    /// The ping-pong's presentation correction still to glide out, metres.
    pub(crate) ping_pong_glide_m: f32,
    /// The rotator's presentation correction still to glide out, radians.
    pub(crate) rotator_glide_rad: f32,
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
            uplink_drops: Vec::new(),
            link_step: None,
            ping_pong_end: PING_PONG_END,
            rotator_spin: (ROTATOR_RATE_RAD_S, ROTATOR_RATE_RAD_S, 0.0),
            moving_pawn: false,
            idle_pawn: false,
            probe: false,
            late_rotator: false,
            host_events: Vec::new(),
            time_scale: TimeScaleMode::LeadControl,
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

/// Each side's frame period draws from 16.667 ms ± this in the rows' runs.
pub(crate) const FRAME_JITTER_US: u64 = 1_500;
/// The mandated profile's seed (`predict_reconcile_harness_test_fixtures::mandated_link`).
pub(crate) const MANDATED_SEED: u64 = 0x1502;
/// The rows' frame-clock seed.
pub(crate) const CLOCK_SEED: u64 = 0xE17C;

/// The rows' zero-delay run: lossless links, jittered frames.
pub(crate) fn zero_delay() -> ClockHarnessConfig {
    ClockHarnessConfig::jittered(
        zero_delay_link(0x2E50),
        zero_delay_link(0x2E51),
        FRAME_JITTER_US,
        CLOCK_SEED,
    )
}

/// The rows' mandated-profile run: the dev links, jittered frames.
pub(crate) fn mandated() -> ClockHarnessConfig {
    let (to_server, to_client) = dev_links(MANDATED_SEED);
    ClockHarnessConfig::jittered(to_server, to_client, FRAME_JITTER_US, CLOCK_SEED)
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
    pub(crate) client_frame: u64,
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
    pub(crate) host_side: Rc<RefCell<HostSide>>,
    moving_pawn: bool,
    pub(crate) apply_poses: Vec<ApplyPose>,
    pub(crate) drawn: Vec<DrawnPose>,
    time_scale: TimeScaleMode,
    /// The time scale each client frame's accumulator applied, by frame.
    pub(crate) client_scales: Vec<f64>,
}

impl ClientMoverClockHarness {
    /// The level both peers load: the client's pawn on a steadily moving
    /// ping-pong deck (1 cm per tick), a rotator turning steadily about its
    /// origin (0.01 rad per tick), and a replicated host entity the host
    /// carries on the deck, which the client draws as an interpolated remote
    /// (the enemy-on-lift stand-in).
    pub(crate) fn new(config: ClockHarnessConfig) -> Self {
        let mut relay = RelayHarness::new(config.to_server, config.to_client);
        if config.idle_pawn {
            relay.world = floor_world();
            relay
                .host_registry
                .set_component(
                    relay.host_pawn,
                    Transform {
                        position: IDLE_PAWN_START,
                        ..Transform::default()
                    },
                )
                .expect("host pawn");
        } else {
            relay.world = CollisionWorld::new();
        }
        relay.sample_remotes = true;

        let ping_pong_host = spawn_ping_pong(&mut relay.host_registry, config.ping_pong_end);
        let ping_pong_client = spawn_ping_pong(&mut relay.client_registry, config.ping_pong_end);
        let rotator_host = spawn_rotator(&mut relay.host_registry, config.rotator_spin);
        let rotator_client = spawn_rotator(&mut relay.client_registry, config.rotator_spin);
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
        if config.late_rotator {
            relay.replicable.unregister(rotator_host);
        }

        let (host_lift_rider, lift_rider_network_id) =
            relay.spawn_replicated_host_entity(Transform {
                position: LIFT_RIDER_OFFSET,
                ..Transform::default()
            });
        let host_side = Rc::new(RefCell::new(HostSide {
            events: config.host_events.clone(),
            ..HostSide::default()
        }));
        let side = Rc::clone(&host_side);
        relay.post_movement = Some(Box::new(
            move |registry: &mut EntityRegistry, pawn: EntityId, counter: u32| {
                let mut side = side.borrow_mut();
                let due: Vec<HostAction> = side
                    .events
                    .iter()
                    .filter(|event| event.at_counter == counter)
                    .map(|event| event.action.clone())
                    .collect();
                for action in due {
                    match action {
                        HostAction::PingPong(command) => {
                            command_mover(registry, ping_pong_host, &command)
                        }
                        HostAction::Rotator(command) => {
                            command_mover(registry, rotator_host, &command)
                        }
                        HostAction::TeleportPawn(offset) => {
                            let mut transform =
                                *registry.get_component::<Transform>(pawn).expect("pawn");
                            transform.position += offset;
                            registry.set_component(pawn, transform).expect("pawn");
                        }
                    }
                    side.event_labels.push(counter.wrapping_add(2));
                }
                carry_on_deck(registry, ping_pong_host, host_lift_rider);
                // The snapshot sent after this tick is stamped `counter + 2`
                // (see `host_ticks_between_snapshots`).
                let ping_pong = *registry
                    .get_component::<Transform>(ping_pong_host)
                    .expect("ping-pong");
                let rotator = *registry
                    .get_component::<Transform>(rotator_host)
                    .expect("rotator");
                side.poses
                    .push((counter.wrapping_add(2), ping_pong, rotator));
            },
        ));
        if config.probe {
            relay.mover_probe = Some(MoverClockProbe::new(vec![
                (PING_PONG_ID, ping_pong_client),
                (ROTATOR_ID, rotator_client),
            ]));
        }

        if let Some((start, end)) = config.downlink_outage {
            relay
                .to_client
                .script_drop(ScriptedDrop::Window { start, end });
        }
        for &(start, end) in &config.uplink_drops {
            relay
                .to_server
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
            host_side,
            moving_pawn: config.moving_pawn,
            apply_poses: Vec::new(),
            drawn: Vec::new(),
            time_scale: config.time_scale,
            client_scales: Vec::new(),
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
            // As the frame loop does: the scale for this frame before it begins.
            let scale = match self.time_scale {
                TimeScaleMode::LeadControl => {
                    super::client_time_scale(Some(&mut self.relay.endpoint), false)
                }
                TimeScaleMode::Forced(scale) => scale,
            };
            self.client_clock.set_time_scale(scale);
            self.client_scales.push(self.client_clock.time_scale());
            let frame = self.client_clock.begin_frame();
            debug_assert_eq!((frame.index, frame.now_us), (self.client_frames, client_us));
            self.relay.set_client_clock_us(frame.local_us);
            let applied_before = self.relay.applied_snapshots.len();
            let moving = self.moving_pawn;
            let client_frame = self.client_frames;
            self.relay
                .client_frame_with_ticks(frame.ticks, frame.elapsed, frame.alpha, |tick| {
                    if moving {
                        pacing_command(client_frame, tick)
                    } else {
                        idle_command()
                    }
                });
            self.client_frames += 1;
            self.sample_lift(frame.alpha);
            self.record_poses(applied_before, frame.alpha);
            Side::Client
        }
    }

    /// Where the client's fixed-tick time scale comes from, from its next
    /// frame on. Returns where it came from until now.
    pub(crate) fn set_time_scale_mode(&mut self, mode: TimeScaleMode) -> TimeScaleMode {
        std::mem::replace(&mut self.time_scale, mode)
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
        let host_relative =
            position(host, self.host_lift_rider) - position(host, self.ping_pong.host);
        self.lift_samples.push(LiftSample {
            offset_m: ((rider.position - deck.position) - host_relative).length(),
            client_frame: self.client_frames,
        });
    }

    /// After a client frame: the movers' collision poses as the frame's last
    /// newest snapshot left them (its sample stepped to the predicted tick it
    /// named, which the probe's AC 3 check proves the registry held), and what
    /// the frame drew of both movers.
    fn record_poses(&mut self, applied_before: usize, alpha: f32) {
        let NetEndpoint::Client { replication, .. } = &self.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        let newest = self.relay.applied_snapshots[applied_before..]
            .iter()
            .rev()
            .find(|(_, sample)| sample.accepted_newest);
        if let Some((_, sample)) = newest
            && let Some(predicted_tick) = sample.predicted_tick
        {
            let history = replication.mover_history();
            if let (Some(ping_pong), Some(rotator)) = (
                history.pose_at_tick(PING_PONG_ID, predicted_tick, DT),
                history.pose_at_tick(ROTATOR_ID, predicted_tick, DT),
            ) {
                self.apply_poses.push(ApplyPose {
                    client_frame: self.client_frames,
                    server_tick: sample.server_tick,
                    predicted_tick,
                    ping_pong: ping_pong.transform,
                    rotator: rotator.transform,
                });
            }
        }
        let registry = &self.relay.client_registry;
        let presented = registry.presentation();
        if let (Ok(ping_pong), Ok(rotator)) = (
            presented.interpolated_transform(self.ping_pong.client, alpha),
            presented.interpolated_transform(self.rotator.client, alpha),
        ) {
            let glide = |id| {
                registry
                    .presentation_correction(id)
                    .unwrap_or(PoseCorrection::IDENTITY)
            };
            let ping_pong_glide = glide(self.ping_pong.client);
            let rotator_glide = glide(self.rotator.client);
            self.drawn.push(DrawnPose {
                client_frame: self.client_frames,
                ping_pong,
                rotator,
                ping_pong_glide_m: ping_pong_glide.translation.length(),
                rotator_glide_rad: rotator_glide.rotation.angle_between(Quat::IDENTITY),
            });
        }
    }

    /// The host starts replicating the rotator it withheld
    /// ([`ClockHarnessConfig::late_rotator`]): its first baseline goes out
    /// with the host's next snapshot.
    pub(crate) fn release_rotator(&mut self) {
        self.relay.replicable.register(self.rotator.host);
    }

    /// Hold the slot on the host's next poll, as a parity change does; the
    /// client demotes when the Holding lands.
    pub(crate) fn host_holds(&mut self) {
        self.relay.server.set_level_parity(None);
    }

    /// Restore the host's parity: the slot re-promotes without a reload.
    pub(crate) fn host_repromotes(&mut self) {
        self.relay
            .server
            .set_level_parity(Some((RELAY_LEVEL.to_string(), RELAY_FINGERPRINT)));
    }

    /// The host installs and reveals another level, which holds every slot.
    pub(crate) fn host_relevels(&mut self) {
        self.relay
            .server
            .set_level_parity(Some((NEXT_LEVEL.to_string(), RELAY_FINGERPRINT)));
        self.relay
            .server
            .set_revealed_level(Some(NEXT_LEVEL.to_string()));
    }

    /// The client unloads and follows the host to its new level. Its movers
    /// stay spawned, as the same level content loads again.
    pub(crate) fn client_follows_relevel(&mut self) {
        let relay = &mut self.relay;
        relay
            .endpoint
            .reset_level_scoped_client_state(&mut relay.client_registry);
        let NetEndpoint::Client { client, .. } = &mut relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        client.set_level_parity(Some((NEXT_LEVEL.to_string(), RELAY_FINGERPRINT)));
        client.set_revealed_level(Some(postretro_net::wire::RevealedLevel::new(
            NEXT_LEVEL, None,
        )));
    }

    /// The client's participation epoch.
    pub(crate) fn participation_epoch(&self) -> Option<u64> {
        let NetEndpoint::Client { client, .. } = &self.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        client.participation_epoch()
    }

    /// Client RTT in whole ticks, rounded up.
    pub(crate) fn rtt_ticks(&self) -> u32 {
        let micros = self.relay.time_sync().rtt_micros().unwrap_or(0.0);
        (micros / (f64::from(DT) * 1.0e6)).ceil() as u32
    }

    /// The probe, which `ClockHarnessConfig::probe` turned on.
    pub(crate) fn probe(&self) -> &MoverClockProbe {
        self.relay.mover_probe.as_ref().expect("probe on")
    }

    /// The host ticks held and commands trimmed in the window a snapshot
    /// stamped `to` covers past one stamped `from`.
    pub(crate) fn held_and_trimmed_between(&self, from: u32, to: u32) -> (u32, u32) {
        host_ticks_between_snapshots(&self.relay.queue_trace, from, to).fold(
            (0, 0),
            |(held, trimmed), tick| {
                let (h, t) = hold_and_trim(tick);
                (held + h, trimmed + t)
            },
        )
    }

    /// How many host ticks in the window a snapshot stamped `to` covers past
    /// one stamped `from` advanced past a command that had not arrived (the
    /// gap policy filled it), each with no hold or trim of its own.
    pub(crate) fn late_command_advances_between(&self, from: u32, to: u32) -> usize {
        host_ticks_between_snapshots(&self.relay.queue_trace, from, to)
            .filter(|tick| {
                matches!(
                    tick.source,
                    Some(ResolutionSource::Held | ResolutionSource::Neutral)
                ) && hold_and_trim(tick) == (0, 0)
                    && tick.cursor_before.is_some()
            })
            .count()
    }

    /// The first-ack index the counters start at.
    pub(crate) fn first_ack_snapshot(&self) -> Option<usize> {
        self.first_ack_index()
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
    /// commands trimmed since the previous applied snapshot, and the clock's
    /// floor gap on that snapshot and on the previous one.
    pub(crate) fn ac1_rows(&self) -> Vec<Ac1Row> {
        let start = self.measure_start.expect("join() starts the counters");
        let trace = &self.relay.queue_trace;
        let floors = self.floor_gaps();
        let mut rows = Vec::new();
        // (server tick, floor gap) of the previous newest snapshot.
        let mut previous: Option<(u32, u32)> = None;
        let mut entry_frame: Option<u64> = None;
        for (index, (frame, sample)) in self
            .relay
            .applied_snapshots
            .iter()
            .enumerate()
            .skip(start.applied_snapshot)
        {
            if !sample.accepted_newest {
                continue;
            }
            // A participation entry starts a new stream: the old one's tick
            // is no baseline for it, as `floor_gaps` forgets the ack.
            if sample.entry_set && entry_frame != Some(*frame) {
                previous = None;
                entry_frame = Some(*frame);
            }
            let floor_after = floors[index];
            let Some((previous_tick, floor_before)) =
                previous.replace((sample.server_tick, floor_after))
            else {
                continue;
            };
            let window = host_ticks_between_snapshots(trace, previous_tick, sample.server_tick);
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
                    floor_before,
                    floor_after,
                });
            }
        }
        rows
    }

    /// AC 1's check: the rows whose correction, in whole ticks of the mover's
    /// own motion, differs from the net ticks the clock re-timed by since the
    /// previous applied snapshot (held minus trimmed, plus the floor's gap
    /// moved on and given back: [`retime_ticks`]).
    pub(crate) fn ac1_violations(&self) -> Vec<Ac1Row> {
        self.ac1_rows()
            .into_iter()
            .filter(Ac1Row::is_violation)
            .collect()
    }

    /// The clock's floor gap on each applied snapshot, by index into
    /// `relay.applied_snapshots` (0 on an overtaken one): how far the ack the
    /// clock maps by stood past the newest command sent at the apply,
    /// [`floor_gap`]. The ack is tracked from the samples as the clock keeps
    /// it: a snapshot with no own-pawn record leaves the last one standing,
    /// and a participation entry's first frame forgets it.
    pub(crate) fn floor_gaps(&self) -> Vec<u32> {
        let mut ack: Option<u32> = None;
        let mut entry_frame: Option<u64> = None;
        self.relay
            .applied_snapshots
            .iter()
            .map(|(frame, sample)| {
                if !sample.accepted_newest {
                    return 0;
                }
                if sample.entry_set && entry_frame != Some(*frame) {
                    ack = None;
                    entry_frame = Some(*frame);
                }
                if sample.acked_tick.is_some() {
                    ack = sample.acked_tick;
                }
                floor_gap(ack, sample.newest_sent)
            })
            .collect()
    }

    /// Every acked newest snapshot's signed re-time of the predicted tick,
    /// from the probe's clock events, beside the host's held ticks and
    /// trimmed commands since the previous newest snapshot and the clock's
    /// floor gap on both. AC 1's rows see only a correction's size; this
    /// sees its direction.
    pub(crate) fn retimes(&self) -> Vec<Retime> {
        // The clock at the start of each frame that applied.
        let mut frame_start = std::collections::HashMap::new();
        for event in &self.probe().events {
            if let ProbeEvent::Apply { frame, before, .. } = *event {
                frame_start.insert(frame, before);
            }
        }
        let floors = self.floor_gaps();
        let mut out = Vec::new();
        // (frame, server tick, predicted tick, floor gap)
        let mut previous: Option<(u64, u32, u32, u32)> = None;
        let mut entry_frame: Option<u64> = None;
        for (index, (frame, sample)) in self.relay.applied_snapshots.iter().enumerate() {
            if !sample.accepted_newest {
                continue;
            }
            // A participation entry starts a new stream, as in `ac1_rows`.
            if sample.entry_set && entry_frame != Some(*frame) {
                previous = None;
                entry_frame = Some(*frame);
            }
            let (Some(&before), Some(predicted)) = (frame_start.get(frame), sample.predicted_tick)
            else {
                continue;
            };
            let floor = floors[index];
            if let Some((previous_frame, previous_tick, previous_predicted, previous_floor)) =
                previous
                && sample.acked_tick.is_some()
            {
                let clock_before = if previous_frame == *frame {
                    Some(previous_predicted)
                } else {
                    before
                };
                if let Some(clock_before) = clock_before {
                    let (held, trimmed) =
                        self.held_and_trimmed_between(previous_tick, sample.server_tick);
                    out.push(Retime {
                        frame: *frame,
                        server_tick: sample.server_tick,
                        step: i64::from(predicted.wrapping_sub(clock_before) as i32),
                        held,
                        trimmed,
                        floor_before: previous_floor,
                        floor_after: floor,
                    });
                }
            }
            if sample.acked_tick.is_some() || previous.is_some() {
                previous = Some((*frame, sample.server_tick, predicted, floor));
            }
        }
        out
    }
}

/// One acked newest snapshot's re-time of the predicted tick against the
/// host's cursor since the previous newest snapshot.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Retime {
    pub(crate) frame: u64,
    #[allow(dead_code, reason = "read through Debug in the printed rows")]
    pub(crate) server_tick: u32,
    /// Predicted tick after the rebase minus the clock just before it.
    pub(crate) step: i64,
    /// Host ticks the cursor stood still.
    pub(crate) held: u32,
    /// Commands a catch-up trim skipped (the cursor's jump past one).
    pub(crate) trimmed: u32,
    /// The clock's floor gap on the previous newest snapshot and on this one.
    pub(crate) floor_before: u32,
    pub(crate) floor_after: u32,
}

impl Retime {
    /// The step the clock's mapping gives: [`retime_ticks`].
    pub(crate) fn expected(&self) -> i64 {
        retime_ticks(self.held, self.trimmed, self.floor_before, self.floor_after)
    }
}

/// The clock's floor gap on a newest snapshot: how far `ack`, the ack the
/// clock maps by, stands past `newest_sent`, the newest command sent at the
/// apply; 0 when it does not (wrapping, as the clock compares). The clock then
/// bases on `(S, newest sent)` rather than `(S, ack)`, naming the snapshot's
/// own tick: it moves on by the gap on this snapshot and gives it back on the
/// next (`PredictedTickClock::rebase_on_newest`).
pub(crate) fn floor_gap(ack: Option<u32>, newest_sent: u32) -> u32 {
    ack.map_or(0, |ack| {
        (ack.wrapping_sub(newest_sent) as i32).max(0) as u32
    })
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
    // One trace per host tick from the first traced counter, so a counter's
    // wrapping offset from that one is its index.
    let origin = trace.first().map_or(0, |tick| tick.server_tick);
    let index = |counter: u32| counter.wrapping_sub(origin) as i32;
    let first = index(from.wrapping_sub(1)).max(0) as usize;
    let last = index(to.wrapping_sub(2));
    let take = if last < 0 {
        0
    } else {
        (last as usize + 1).saturating_sub(first)
    };
    trace.iter().skip(first).take(take)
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

/// Whether a mover correction is one: past a tenth of a millimetre or a
/// hundred-thousandth of a radian.
pub(crate) fn is_nonzero(correction: &MoverCorrection) -> bool {
    correction.magnitude > NONZERO_POSITION_M || correction.angle > NONZERO_ANGLE_RAD
}

/// A correction in ticks of its mover's own motion: travel, else spin.
pub(crate) fn correction_ticks(correction: &MoverCorrection) -> f32 {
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

/// Host: one mover command, as a script or block reaction issues it.
fn command_mover(registry: &mut EntityRegistry, mover: EntityId, command: &MoverCommand) {
    let mut phase = registry
        .get_component::<KinematicMoverComponent>(mover)
        .expect("mover")
        .clone();
    apply_mover_command(&mut phase, command);
    registry.set_component(mover, phase).expect("mover");
}

/// The client walking back and forth across the deck: eight frames forward,
/// eight back, at a walk.
fn pacing_command(client_frame: u64, tick: u32) -> SimCommand {
    let mut command = forward_command(false);
    command.movement.running = false;
    if ((client_frame + u64::from(tick)) / 8) % 2 == 1 {
        command.movement.wish_dir = glam::Vec2::new(0.0, -1.0);
    }
    command
}

pub(crate) fn spawn_ping_pong(registry: &mut EntityRegistry, end: Vec3) -> EntityId {
    spawn_mover(
        registry,
        PING_PONG_ID,
        KinematicMoverConfig {
            waypoints: vec![Vec3::ZERO, end],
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

fn spawn_rotator(
    registry: &mut EntityRegistry,
    (initial, target, accel): (f32, f32, f32),
) -> EntityId {
    let id = spawn_mover(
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
            initial_spin_rate_rad_s: initial,
            spin_accel_rad_s2: accel,
            carry_yaw: false,
        },
    );
    let mut phase = registry
        .get_component::<KinematicMoverComponent>(id)
        .expect("rotator")
        .clone();
    phase.spin_target_rate_rad_s = target;
    registry.set_component(id, phase).expect("rotator");
    id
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
pub(crate) fn deck_collider(mover_id: u32) -> MoverCollider {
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
    /// The clock's floor gap on the previous newest snapshot and on this one
    /// ([`floor_gap`]).
    pub(crate) floor_before: u32,
    pub(crate) floor_after: u32,
}

impl Ac1Row {
    /// The clock's signed re-time on this snapshot: [`retime_ticks`].
    pub(crate) fn expected(&self) -> i64 {
        retime_ticks(self.held, self.trimmed, self.floor_before, self.floor_after)
    }

    /// The correction's size differs from the re-time's by more than a
    /// twentieth of a tick. A correction reports only its size, so it is
    /// compared with the re-time's magnitude; an expected 0 still requires
    /// no correction. The re-time's direction is checked on the clock itself
    /// ([`ClientMoverClockHarness::retimes`]).
    pub(crate) fn is_violation(&self) -> bool {
        (self.correction_ticks - self.expected().unsigned_abs() as f32).abs() > 0.05
    }
}

/// The signed re-time, in ticks of a steadily moving mover's own motion, the
/// clock takes on a newest snapshot. A held tick re-times the client forward
/// by one and a trim back by the commands it dropped, so they net to
/// `held − trimmed`. When a snapshot's ack passes the newest command sent the
/// clock never names a tick before the snapshot's, so it moves on by that gap
/// (`floor_after`) and the next snapshot gives it back (`floor_before`, the
/// previous snapshot's gap): `held − trimmed + floor_after − floor_before`.
pub(crate) fn retime_ticks(held: u32, trimmed: u32, floor_before: u32, floor_after: u32) -> i64 {
    i64::from(held) - i64::from(trimmed) + i64::from(floor_after) - i64::from(floor_before)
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
