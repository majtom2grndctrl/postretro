// What the client's predicted-tick clock is isolated from: a time-sync reseed
// or offset step moves remote presentation only (AC 8), and a fixed-tick time
// scale at either edge of lead control's band trips none of the host's cadence
// rules for shots and switches (AC 28).
// See: context/plans/done/E17--client-mover-clock-alignment/index.md
// §Acceptance · context/lib/networking.md §Current contract (Predicted-tick
// clock), §Time sync, §Host input command queue (Lead control), §Combat authority
//
// Both rows run the dual-clock jittered harness on the mandated profile. AC 8
// runs two copies in lockstep, identical except for one estimator sample fed
// into the second's real `ClientTimeSync` through its production ingest path.
// AC 28 drives the client's fire and switch lanes through the production
// switch resolver and command lanes; the engine's host weapon machine is
// stood in for by the netcode half of its admission (`guard_initiation`'s
// cadence and switch-gate checks, and the recovery it reports back).

#![cfg(test)]

use std::cell::RefCell;
use std::rc::Rc;

use glam::Vec3;
use postretro_entities::components::inventory::Inventory;
use postretro_entities::components::weapon::WeaponComponent;
use postretro_entities::provenance::DescriptorSpawnPath;
use postretro_entities::{EntityId, EntityRegistry, Transform};
use postretro_foundation::{ActivationLane, ActivationToken, WeaponDescriptor};
use postretro_net::timesync::{EchoOutcome, TimeSyncEcho};
use postretro_net::wire::SwitchDeclarationKind;

use super::client_mover_clock_harness_test_fixtures::{
    ClientMoverClockHarness, ClockHarnessConfig, PING_PONG_ID, ROTATOR_ID, Side, TimeScaleMode,
};
use super::command_queue::{
    CadenceVerdict, HostCommandQueues, ResolutionSource, ResolvedPawnCommand,
};
use super::endpoint::NetEndpoint;
use super::predict_reconcile_harness_test_fixtures::{CLIENT_ID, DT};
use super::predict_reconcile_relay_link_test_fixtures::dev_links;
use super::{CurrentSwitchResolution, NetworkId};
use crate::sim::SimCommand;

const JOIN_FRAMES_MAX: u64 = 600;
const FRAME_JITTER_US: u64 = 1_500;
const MANDATED_SEED: u64 = 0x1502;
const CLOCK_SEED: u64 = 0xE17C;

fn mandated(time_scale: TimeScaleMode) -> ClockHarnessConfig {
    let (to_server, to_client) = dev_links(MANDATED_SEED);
    let mut config =
        ClockHarnessConfig::jittered(to_server, to_client, FRAME_JITTER_US, CLOCK_SEED);
    config.time_scale = time_scale;
    config
}

/// Run whole steps until `h` completes one more client frame, calling
/// `after_host` after each host frame.
fn client_frame(
    h: &mut ClientMoverClockHarness,
    mut after_host: impl FnMut(&mut ClientMoverClockHarness),
) {
    let target = h.client_frames + 1;
    while h.client_frames < target {
        if h.step() == Side::Host {
            after_host(h);
        }
    }
}

// --- AC 8 ----------------------------------------------------------------

/// Client frames from the first ack before run B's estimator is stepped.
const SETTLE_FRAMES: u64 = 240;
/// Client frames compared from the step on: past the 3.2 s min-RTT window a
/// reseed's sample holds the estimate for, and the folds back after it.
const COMPARED_FRAMES: u64 = 600;
/// Where the remote pawn walks, clear of both movers and the deck.
const REMOTE_PAWN_ORIGIN: Vec3 = Vec3::new(-30.0, 0.0, 30.0);
/// The remote pawn's walk: 2 cm per host tick (1.2 m/s) along +x.
const REMOTE_PAWN_STEP_M: f32 = 0.02;

/// One run of the AC 8 pair: the harness and a moving remote pawn.
struct IsolationRun {
    h: ClientMoverClockHarness,
    remote_host: EntityId,
    remote_network_id: NetworkId,
}

impl IsolationRun {
    fn joined() -> Self {
        let mut h = ClientMoverClockHarness::new(mandated(TimeScaleMode::LeadControl));
        let (remote_host, remote_network_id) = h.relay.spawn_replicated_host_shooter(
            Transform {
                position: REMOTE_PAWN_ORIGIN,
                ..Transform::default()
            },
            DescriptorSpawnPath::NetworkSlot,
        );
        let mut run = Self {
            h,
            remote_host,
            remote_network_id,
        };
        while run.h.first_ack_snapshot().is_none() {
            assert!(
                run.h.client_frames < JOIN_FRAMES_MAX,
                "the client's input is acked within {JOIN_FRAMES_MAX} client frames"
            );
            run.client_frame();
        }
        run.h.join(JOIN_FRAMES_MAX);
        run
    }

    /// One client frame; after each host frame the host walks the remote
    /// pawn to where its tick count puts it, as another client's input would.
    fn client_frame(&mut self) {
        let remote = self.remote_host;
        client_frame(&mut self.h, |h| {
            let position =
                REMOTE_PAWN_ORIGIN + Vec3::X * (REMOTE_PAWN_STEP_M * h.relay.host_tick as f32);
            h.relay
                .host_registry
                .set_component(
                    remote,
                    Transform {
                        position,
                        ..Transform::default()
                    },
                )
                .expect("remote pawn");
        });
    }

    fn observe(&self) -> FrameObservation {
        let NetEndpoint::Client { replication, .. } = &self.h.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        let registry = &self.h.relay.client_registry;
        let transform = |id: EntityId| {
            let transform = registry
                .get_component::<Transform>(id)
                .expect("live entity");
            (transform.position.to_array(), transform.rotation.to_array())
        };
        let history = replication.mover_history();
        let samples = |mover_id: u32| {
            history
                .samples(mover_id)
                .map(|sample| {
                    (
                        sample.server_tick,
                        sample.pose.transform.position.to_array(),
                        sample.pose.transform.rotation.to_array(),
                    )
                })
                .collect::<Vec<_>>()
        };
        let drawn = self
            .h
            .drawn
            .last()
            .filter(|drawn| drawn.client_frame == self.h.client_frames);
        FrameObservation {
            client_frame: self.h.client_frames,
            predicted_tick: super::client_predicted_server_tick(Some(&self.h.relay.endpoint)),
            ping_pong: transform(self.h.ping_pong.client),
            rotator: transform(self.h.rotator.client),
            drawn: drawn.map(|drawn| {
                (
                    drawn.ping_pong.position.to_array(),
                    drawn.ping_pong.rotation.to_array(),
                    drawn.rotator.position.to_array(),
                    drawn.rotator.rotation.to_array(),
                )
            }),
            ping_pong_history: samples(PING_PONG_ID),
            rotator_history: samples(ROTATOR_ID),
            render_tick: self.h.relay.render_ticks.last().copied().flatten(),
            remote_pawn: replication
                .entity_for_network_id(self.remote_network_id)
                .and_then(|id| registry.get_component::<Transform>(id).ok())
                .map(|transform| transform.position),
        }
    }

    fn time_sync_estimator(&mut self) -> &mut postretro_net::timesync::ClockEstimator {
        let NetEndpoint::Client { time_sync, .. } = &mut self.h.relay.endpoint else {
            unreachable!("the relay endpoint is a client");
        };
        &mut time_sync.estimator
    }

    /// Feed the client's estimator, through its production ingest, one round
    /// trip of `rtt_us` ending now whose sample offset sits `delta_ticks` from
    /// the current estimate. Returns what it did. The probe id is the next one
    /// after the sender's newest, recorded as sent; the sender's own echo for
    /// that id is then stale, which only the estimator sees.
    fn feed_echo(&mut self, rtt_us: u64, delta_ticks: f64) -> EchoOutcome {
        let now = self.h.relay.client_clock_us();
        let estimator = self.time_sync_estimator();
        let sample_id = estimator.last_issued_id().map_or(0, |id| id + 1);
        estimator.record_sent(sample_id);
        let send = now - rtt_us;
        let midpoint = send + rtt_us / 2;
        let server_tick =
            (estimator.estimated_server_tick_at(midpoint) + delta_ticks).round() as u32;
        let echo = TimeSyncEcho {
            sample_id,
            client_send_tick: 0,
            client_send_time_us: send,
            server_tick,
            server_echo_time_us: 0,
        };
        assert!(
            estimator.ingest_echo(&echo, now),
            "the fed echo is accepted"
        );
        estimator
            .echo_fates()
            .last()
            .expect("the fed echo is logged")
            .outcome
    }

    fn estimate_now(&mut self) -> f64 {
        let now = self.h.relay.client_clock_us();
        self.time_sync_estimator().estimated_server_tick_at(now)
    }
}

/// Both movers' drawn poses, `(position, rotation)` each.
type DrawnPoses = ([f32; 3], [f32; 4], [f32; 3], [f32; 4]);

/// What one client frame left of everything AC 8 names.
#[derive(Debug, Clone, PartialEq)]
struct FrameObservation {
    client_frame: u64,
    predicted_tick: Option<u32>,
    /// Collision poses, `(position, rotation)`.
    ping_pong: ([f32; 3], [f32; 4]),
    rotator: ([f32; 3], [f32; 4]),
    /// The frame's drawn poses of both movers, glide included.
    drawn: Option<DrawnPoses>,
    /// Mover history, `(tick, position, rotation)` per sample in recording order.
    ping_pong_history: Vec<(u32, [f32; 3], [f32; 4])>,
    rotator_history: Vec<(u32, [f32; 3], [f32; 4])>,
    render_tick: Option<f64>,
    remote_pawn: Option<Vec3>,
}

impl FrameObservation {
    /// Everything the predicted-tick clock owns, which no estimator change may move.
    fn clock_owned(&self) -> impl PartialEq + std::fmt::Debug + '_ {
        (
            self.client_frame,
            self.predicted_tick,
            self.ping_pong,
            self.rotator,
            self.drawn,
            &self.ping_pong_history,
            &self.rotator_history,
        )
    }
}

/// How run B's estimator is stepped.
#[derive(Debug, Clone, Copy)]
enum EstimatorStep {
    /// A sample with a new minimum RTT far below the smoothed one: the
    /// estimator adopts it outright (offset, RTT, jitter zeroed).
    Reseed,
    /// A gate-admitted sample far off the estimate: one 10 % fold moves the
    /// offset by a tenth of its error.
    OffsetStep,
}

/// The reseed's sample sits this far from the estimate, in ticks.
const RESEED_DELTA_TICKS: f64 = -4.0;
/// A 1 ms round trip: a new window minimum, more than the 20 ms gate floor
/// below the mandated profile's smoothed RTT.
const RESEED_RTT_US: u64 = 1_000;
/// The folded sample's error, in ticks: a 6-tick offset step at weight 0.1.
const FOLD_DELTA_TICKS: f64 = 60.0;

struct IsolationReport {
    frames_compared: u64,
    step_ticks: f64,
    last_predicted_tick: u32,
    history_samples: (usize, usize),
    render_delta_max: f64,
    render_frames_differing: u64,
    remote_delta_max_m: f32,
}

fn run_isolation(step: EstimatorStep) -> IsolationReport {
    let mut a = IsolationRun::joined();
    let mut b = IsolationRun::joined();
    for _ in 0..SETTLE_FRAMES {
        a.client_frame();
        b.client_frame();
        assert_eq!(
            a.observe(),
            b.observe(),
            "the twin runs agree before the step"
        );
    }

    let before = b.estimate_now();
    let outcome = match step {
        EstimatorStep::Reseed => b.feed_echo(RESEED_RTT_US, RESEED_DELTA_TICKS),
        EstimatorStep::OffsetStep => {
            let rtt = b.time_sync_estimator().rtt_micros().round() as u64;
            b.feed_echo(rtt, FOLD_DELTA_TICKS)
        }
    };
    let step_ticks = b.estimate_now() - before;
    let expected = match step {
        EstimatorStep::Reseed => EchoOutcome::Reseeded,
        EstimatorStep::OffsetStep => EchoOutcome::Folded,
    };
    assert_eq!(
        outcome, expected,
        "{step:?}: the fed sample takes the intended path"
    );
    assert!(
        step_ticks.abs() >= 3.0,
        "{step:?}: the estimate steps by whole ticks, got {step_ticks:.3}"
    );

    let mut render_delta_max = 0.0f64;
    let mut render_frames_differing = 0;
    let mut remote_delta_max_m = 0.0f32;
    let mut last = None;
    for _ in 0..COMPARED_FRAMES {
        a.client_frame();
        b.client_frame();
        let (seen_a, seen_b) = (a.observe(), b.observe());
        assert_eq!(
            seen_a.clock_owned(),
            seen_b.clock_owned(),
            "{step:?}: the estimator step leaves the predicted tick, every mover's pose and \
             mover history alone (client frame {})",
            seen_a.client_frame
        );
        if let (Some(render_a), Some(render_b)) = (seen_a.render_tick, seen_b.render_tick) {
            let delta = (render_b - render_a).abs();
            render_delta_max = render_delta_max.max(delta);
            render_frames_differing += u64::from(delta > 1.0e-9);
        }
        if let (Some(remote_a), Some(remote_b)) = (seen_a.remote_pawn, seen_b.remote_pawn) {
            remote_delta_max_m = remote_delta_max_m.max((remote_b - remote_a).length());
        }
        last = Some(seen_a);
    }
    let last = last.expect("frames compared");
    let samples = (last.ping_pong_history.len(), last.rotator_history.len());
    assert!(
        samples.0 > 0 && samples.1 > 0,
        "{step:?}: both movers hold snapshot samples"
    );
    IsolationReport {
        frames_compared: COMPARED_FRAMES,
        step_ticks,
        last_predicted_tick: last.predicted_tick.expect("the clock is set"),
        history_samples: samples,
        render_delta_max,
        render_frames_differing,
        remote_delta_max_m,
    }
}

fn check_isolation(step: EstimatorStep) {
    let report = run_isolation(step);
    println!(
        "AC 8 {step:?}: estimate stepped {:+.3} ticks; {} client frames compared, predicted \
         tick and both movers' poses and history identical (last predicted tick {}, history \
         {} / {} samples); remote render tick differed on {} frames, max |delta| {:.3} ticks; \
         remote pawn presented max {:.3} m apart",
        report.step_ticks,
        report.frames_compared,
        report.last_predicted_tick,
        report.history_samples.0,
        report.history_samples.1,
        report.render_frames_differing,
        report.render_delta_max,
        report.remote_delta_max_m,
    );
    assert!(
        report.render_delta_max > 0.5,
        "{step:?}: remotes slew to the new render target (max render-tick delta {:.3})",
        report.render_delta_max
    );
    assert!(
        report.remote_delta_max_m > 0.005,
        "{step:?}: the remote pawn's presented position follows the render target \
         (max {:.4} m)",
        report.remote_delta_max_m
    );
}

// AC 8: a time-sync reseed leaves the predicted tick, every mover's pose and
// mover history unchanged, while remote pawns still slew to the new render
// target.
#[test]
fn client_clock_isolation_reseed_moves_remotes_only() {
    check_isolation(EstimatorStep::Reseed);
}

// AC 8: an offset step does the same.
#[test]
fn client_clock_isolation_offset_step_moves_remotes_only() {
    check_isolation(EstimatorStep::OffsetStep);
}

// --- AC 28 ---------------------------------------------------------------

/// Recovery in client ticks per wieldable slot: a 130 ms press rifle
/// (`ceil(130 / 16.667)` = 8) and a 600 ms one (36).
const RECOVERY_TICKS: [u32; 2] = [8, 36];
const RECOVERY_MS: [f32; 2] = [130.0, 600.0];
const LOWER_MS: u32 = 100;
const RAISE_MS: u32 = 150;
/// Client ticks between switches, alternating slots 0 and 1.
const SWITCH_EVERY_TICKS: u32 = 150;
/// Client frames the client fires and switches for: 40 s.
const FIRE_FRAMES: u64 = 2_400;
/// Client frames after the last start or switch for the host to answer it.
const DRAIN_FRAMES: u64 = 240;

fn weapon(recovery_ms: f32) -> WeaponComponent {
    let descriptor = serde_json::from_value::<WeaponDescriptor>(serde_json::json!({
        "damage": 10, "range": 96, "resolution": "hitscan",
        "primary": { "trigger": "press", "recoveryMs": recovery_ms, "steps": [{ "kind": "shot" }] },
    }))
    .expect("weapon fixture parses")
    .validate()
    .expect("weapon fixture validates");
    let mut component = WeaponComponent::from_descriptor(&descriptor);
    component.lower_ms = LOWER_MS;
    component.raise_ms = RAISE_MS;
    component
}

/// One start the host admitted.
#[derive(Debug, Clone, Copy)]
struct Admission {
    start_tick: u32,
    firing_slot: u8,
    /// The client tick of the command whose resolution delivered it.
    delivered_with: u32,
}

/// The client's fire and switch lanes and what the host made of them.
#[derive(Debug, Default)]
struct CombatLog {
    // --- Client ---
    firing: bool,
    slot: u8,
    /// Client ticks of recovery left per slot. A weapon's countdown runs only
    /// while it is the firing slot, as a holstered weapon's cooldown freezes.
    cooldown: [u32; 2],
    /// First client tick the weapon raised by the latest switch may fire on:
    /// past the lower and the raise, as the host's raise gate judges it.
    raised_at: Option<u32>,
    next_switch_at: Option<u32>,
    commands_sent: u64,
    starts_sent: Vec<u32>,
    switches_sent: Vec<(u32, u8)>,
    switch_resolutions: Vec<CurrentSwitchResolution>,
    // --- Host ---
    admitted: Vec<Admission>,
    /// `(start tick, why)` for every start the host refused.
    refused: Vec<(u32, String)>,
    /// Client ticks the host resolved for real while the client fired.
    real_resolutions: u64,
}

impl CombatLog {
    /// The client half: one command about to be stamped `tick`.
    fn client_command(&mut self, endpoint: &mut NetEndpoint, tick: u32, command: &mut SimCommand) {
        if let NetEndpoint::Client {
            time_sync,
            pending_switch_declarations,
            ..
        } = endpoint
        {
            self.switch_resolutions.extend(
                super::client_resolve_switch_outcomes(time_sync, pending_switch_declarations)
                    .into_iter()
                    .filter(|resolution| *resolution != CurrentSwitchResolution::None),
            );
        }
        if self.firing {
            self.commands_sent += 1;
            let slot = usize::from(self.slot);
            self.cooldown[slot] = self.cooldown[slot].saturating_sub(1);
            let switch_at = *self.next_switch_at.get_or_insert(tick + SWITCH_EVERY_TICKS);
            if tick >= switch_at {
                let target = 1 - self.slot;
                endpoint.send_client_switch_declaration(
                    target,
                    tick,
                    usize::from(self.slot),
                    None,
                    SwitchDeclarationKind::Switch,
                    crate::sim::EquipDurations {
                        lower_ms: LOWER_MS,
                        raise_ms: RAISE_MS,
                    },
                );
                self.switches_sent.push((tick, target));
                self.slot = target;
                let lower = crate::sim::wieldable_equip_ticks(LOWER_MS, DT);
                let raise = crate::sim::wieldable_equip_ticks(RAISE_MS, DT);
                self.raised_at = Some(tick + lower - 1 + raise);
                self.next_switch_at = Some(switch_at + SWITCH_EVERY_TICKS);
            } else if self.raised_at.is_none_or(|raised| tick >= raised) && self.cooldown[slot] == 0
            {
                command.activation.initiation = Some(ActivationToken {
                    start_tick: tick,
                    lane: ActivationLane::Primary,
                });
                self.cooldown[slot] = RECOVERY_TICKS[slot];
                self.starts_sent.push(tick);
            }
        }
        command.firing_slot = self.slot;
    }

    /// The host half: the netcode checks `guard_initiation` runs on each
    /// delivered start, and the recovery the host machine reports back.
    fn host_resolutions(
        &mut self,
        registry: &EntityRegistry,
        queues: &mut HostCommandQueues,
        resolved: &[ResolvedPawnCommand],
    ) {
        for resolution in resolved.iter().filter(|r| r.client_id == CLIENT_ID) {
            if self.firing && resolution.source == ResolutionSource::Real {
                self.real_resolutions += 1;
            }
            if let Some(token) = resolution.rejected_activation {
                let reason = queues.lane_refusal(CLIENT_ID, token);
                self.refused
                    .push((token.start_tick, format!("lane: {reason:?}")));
            }
            let Some(token) = resolution.command.activation.initiation else {
                continue;
            };
            let firing_slot = resolution.command.firing_slot;
            let weapon = registry
                .get_component::<Inventory>(resolution.pawn)
                .ok()
                .and_then(|inventory| {
                    inventory
                        .wieldables
                        .get(usize::from(firing_slot))
                        .copied()
                        .flatten()
                });
            let Some(weapon) = weapon else {
                self.refused
                    .push((token.start_tick, format!("no weapon in slot {firing_slot}")));
                continue;
            };
            let verdict =
                queues.activation_cadence(CLIENT_ID, weapon, firing_slot, token.start_tick, false);
            let refusal = if resolution.source != ResolutionSource::Real {
                Some("delivered on a resolution that is not real".to_string())
            } else if verdict == CadenceVerdict::Refused {
                Some("cadence: client half refused at bind".to_string())
            } else if queues.switch_start_refused(CLIENT_ID, weapon, token.start_tick) {
                Some("switch lower/raise gate".to_string())
            } else {
                None
            };
            match refusal {
                Some(reason) => self.refused.push((token.start_tick, reason)),
                None => {
                    queues.activation_recovery_began(
                        CLIENT_ID,
                        token,
                        weapon,
                        RECOVERY_TICKS[usize::from(firing_slot)],
                        None,
                        false,
                    );
                    self.admitted.push(Admission {
                        start_tick: token.start_tick,
                        firing_slot,
                        delivered_with: resolution.client_tick,
                    });
                }
            }
        }
    }
}

/// One band-edge run's figures.
#[derive(Debug)]
struct CadenceReport {
    scale: f64,
    commands_sent: u64,
    real_resolutions: u64,
    trims: u32,
    trimmed_commands: u32,
    held: u32,
    starts_sent: usize,
    starts_admitted: usize,
    starts_refused: usize,
    max_delivery_lag: u32,
    switches_sent: usize,
    switches_accepted: usize,
    switches_refused: usize,
}

fn run_cadence(scale: f64) -> (CadenceReport, Rc<RefCell<CombatLog>>) {
    let mut h = ClientMoverClockHarness::new(mandated(TimeScaleMode::Forced(scale)));
    let pawn = h.relay.host_pawn;
    let mut inventory = Inventory::default();
    for (slot, &recovery_ms) in RECOVERY_MS.iter().enumerate() {
        let id = h.relay.host_registry.spawn(Transform::default());
        h.relay
            .host_registry
            .set_component(id, weapon(recovery_ms))
            .unwrap();
        inventory.wieldables[slot] = Some(id);
    }
    h.relay
        .host_registry
        .set_component(pawn, inventory)
        .unwrap();

    let log = Rc::new(RefCell::new(CombatLog::default()));
    let client_log = Rc::clone(&log);
    h.relay.client_command_hook = Some(Box::new(move |endpoint, tick, command| {
        client_log
            .borrow_mut()
            .client_command(endpoint, tick, command);
    }));
    let host_log = Rc::clone(&log);
    h.relay.host_combat_hook = Some(Box::new(move |registry, queues, resolved, _host_tick| {
        host_log
            .borrow_mut()
            .host_resolutions(registry, queues, resolved);
    }));

    h.join(JOIN_FRAMES_MAX);
    log.borrow_mut().firing = true;
    h.run_client_frames(FIRE_FRAMES);
    log.borrow_mut().firing = false;
    let queue = h.report().queue;
    h.run_client_frames(DRAIN_FRAMES);

    let report = {
        let log = log.borrow();
        let accepted = log
            .switch_resolutions
            .iter()
            .filter(|r| matches!(r, CurrentSwitchResolution::Accepted { .. }))
            .count();
        CadenceReport {
            scale: h.client_scales.last().copied().unwrap_or(scale),
            commands_sent: log.commands_sent,
            real_resolutions: log.real_resolutions,
            trims: queue.trims,
            trimmed_commands: queue.trimmed_commands,
            held: queue.held,
            starts_sent: log.starts_sent.len(),
            starts_admitted: log.admitted.len(),
            starts_refused: log.refused.len(),
            max_delivery_lag: log
                .admitted
                .iter()
                .map(|admission| admission.delivered_with - admission.start_tick)
                .max()
                .unwrap_or(0),
            switches_sent: log.switches_sent.len(),
            switches_accepted: accepted,
            switches_refused: log.switch_resolutions.len() - accepted,
        }
    };
    assert!(
        !h.relay.endpoint.has_pending_switch_declarations(),
        "scale {scale}: every switch the client declared was answered"
    );
    (report, log)
}

fn check_cadence(scale: f64) {
    let (report, log) = run_cadence(scale);
    let log = log.borrow();
    println!(
        "AC 28 scale {:.2}: {} commands sent while firing, {} resolved real; host held {}, \
         trims {} ({} commands); starts sent {}, admitted {}, refused {} (max delivery lag {} \
         client ticks); switches sent {}, accepted {}, refused {}",
        report.scale,
        report.commands_sent,
        report.real_resolutions,
        report.held,
        report.trims,
        report.trimmed_commands,
        report.starts_sent,
        report.starts_admitted,
        report.starts_refused,
        report.max_delivery_lag,
        report.switches_sent,
        report.switches_accepted,
        report.switches_refused,
    );
    assert!(
        report.starts_sent > 100 && report.switches_sent > 10,
        "scale {scale}: the run fires and switches on cadence: {report:?}"
    );
    assert!(
        log.refused.is_empty(),
        "scale {scale}: the host refuses no shot: {:?}",
        log.refused
    );
    let mut admitted: Vec<u32> = log.admitted.iter().map(|a| a.start_tick).collect();
    admitted.sort_unstable();
    assert_eq!(
        admitted, log.starts_sent,
        "scale {scale}: every start the client sent was admitted, once"
    );
    assert!(
        log.admitted
            .iter()
            .all(|admission| admission.firing_slot < 2),
        "starts fire from the two armed slots"
    );
    assert_eq!(
        (report.switches_accepted, report.switches_refused),
        (report.switches_sent, 0),
        "scale {scale}: the host accepts every switch the client declared"
    );
}

// AC 28: at either edge of the band, and at 1 as the control, the host
// refuses no command, shot or weapon switch for cadence: the client fires two
// weapons on their tightest cadence and switches between them every 2.5 s
// for 40 s with its fixed-tick time scale forced.
#[test]
fn client_clock_isolation_band_edges_refuse_no_shot_or_switch() {
    for scale in [1.0, 0.95, 1.05] {
        check_cadence(scale);
    }
}
