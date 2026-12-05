// An opt-in probe the relay harness runs after every snapshot apply and every
// predicted tick: it checks the client mover clock's invariants as the frame
// loop runs them (E17--client-mover-clock-alignment AC 2, 3 with its
// first-bind hold, 4, 6 and the one-tick live advance).
// See: context/plans/in-progress/E17--client-mover-clock-alignment/index.md
// §Acceptance · context/lib/networking.md §Snapshot apply ordering
//
// Test infrastructure only. The probe reads what production left behind; the
// only state it touches is the replay pose memo, a cache keyed by history
// generation that every reconcile reseeds.

#![cfg(test)]

use postretro_entities::{EntityId, EntityRegistry, Transform};

use super::client::ClientReplication;
use super::endpoint::AppliedSnapshotSample;
use super::predict_reconcile_harness_test_fixtures::DT;
use super::prediction::ClientPrediction;

/// A pose is the same pose within this, in metres and in radians. The angle is
/// a hundredth of one tick of the harness rotator (0.01 rad per tick).
const SAME_POSITION_M: f32 = 1.0e-5;
const SAME_ANGLE_RAD: f32 = 1.0e-4;

/// The fewest checks of each kind a probed run must make. About half the
/// smallest count any probed row made (2026-12-05): the 120 Hz client's 600
/// frames made 2 108 pose, 644 replay and 300 replay-vs-live checks. A row
/// probing a much shorter run needs a lower floor of its own.
const MIN_POSE_CHECKS: usize = 1_000;
const MIN_REPLAY_CHECKS: usize = 300;
const MIN_REPLAY_LIVE_CHECKS: usize = 150;

/// One clock event the probe saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeEvent {
    /// A frame's snapshot apply: the predicted tick before and after it.
    Apply {
        frame: u64,
        before: Option<u32>,
        after: Option<u32>,
        newest_applied: usize,
        entry_set: bool,
        acked: bool,
    },
    /// One predicted tick: the command it allocated and the predicted tick
    /// after it.
    Tick {
        frame: u64,
        client_tick: u32,
        predicted: Option<u32>,
    },
    /// The end of an unacked entry frame moved the clock past the frame's
    /// own commands: the predicted tick before and after.
    EntryFrameEnd {
        frame: u64,
        before: Option<u32>,
        after: Option<u32>,
    },
}

/// The probe's record and its failures. Every check that fails pushes a line;
/// a run passes when `failures` is empty.
#[derive(Debug, Default)]
pub(crate) struct MoverClockProbe {
    /// `(mover_id, client entity)` for each predicted mover the probe checks.
    pub(crate) movers: Vec<(u32, EntityId)>,
    pub(crate) events: Vec<ProbeEvent>,
    pub(crate) failures: Vec<String>,
    /// AC 3: poses compared with the newest sample stepped to the predicted tick.
    pub(crate) pose_checks: usize,
    /// AC 3: of those, a mover first bound ahead of the clock, held at its
    /// sample while the predicted tick has not reached it.
    pub(crate) held_checks: usize,
    /// AC 2: retained inputs whose replay tick and pose were compared with live.
    pub(crate) replay_checks: usize,
    /// AC 2: of those, the newest input, compared with the live mover itself.
    pub(crate) replay_live_checks: usize,
    /// AC 4: frames that applied two or more newest snapshots.
    pub(crate) multi_newest_frames: usize,
    /// AC 4: of those, frames in a participation entry before its first ack.
    pub(crate) multi_newest_pre_ack_frames: usize,
    /// AC 4: frames that applied snapshots and ran no fixed tick after.
    pub(crate) zero_tick_apply_frames: usize,
    /// AC 6: overtaken snapshots applied.
    pub(crate) overtaken_applied: usize,
    /// Entry frames whose end moved the clock.
    pub(crate) entry_frame_ends: usize,
    /// The ack the clock maps by, as the probe tracks it from the samples.
    last_ack: Option<u32>,
    last_predicted: Option<u32>,
    /// The latest entry frame and the tick of the newest snapshot it applied.
    entry_frame: Option<(u64, u32)>,
}

impl MoverClockProbe {
    pub(crate) fn new(movers: Vec<(u32, EntityId)>) -> Self {
        Self {
            movers,
            ..Self::default()
        }
    }

    /// No check failed, and enough checks ran that "no failure" means
    /// something: each check skips a mover it cannot resolve, so a run that
    /// resolved none would otherwise pass.
    pub(crate) fn assert_clean(&self, label: &str) {
        assert!(
            self.failures.is_empty(),
            "{label}: {} probe failures, first {:#?}",
            self.failures.len(),
            &self.failures[..self.failures.len().min(8)]
        );
        assert!(
            self.pose_checks >= MIN_POSE_CHECKS
                && self.replay_checks >= MIN_REPLAY_CHECKS
                && self.replay_live_checks >= MIN_REPLAY_LIVE_CHECKS,
            "{label}: too few probe checks ran: {} pose (min {MIN_POSE_CHECKS}), {} replay \
             (min {MIN_REPLAY_CHECKS}), {} replay-vs-live (min {MIN_REPLAY_LIVE_CHECKS})",
            self.pose_checks,
            self.replay_checks,
            self.replay_live_checks
        );
    }

    /// After one predicted tick: the predicted tick advanced by exactly one
    /// (design D), and each mover stands at its newest sample stepped there
    /// (AC 3).
    pub(crate) fn on_tick(
        &mut self,
        frame: u64,
        registry: &EntityRegistry,
        prediction: &ClientPrediction,
        replication: &ClientReplication,
        client_tick: u32,
    ) {
        let predicted = prediction.predicted_server_tick();
        if let (Some(before), Some(after)) = (self.last_predicted, predicted)
            && after != before.wrapping_add(1)
        {
            self.failures.push(format!(
                "frame {frame}: a predicted tick moved the clock {before} -> {after}, not +1"
            ));
        }
        self.last_predicted = predicted;
        self.events.push(ProbeEvent::Tick {
            frame,
            client_tick,
            predicted,
        });
        if let Some(tick) = predicted {
            self.check_poses(frame, "tick", registry, replication, tick);
        }
    }

    /// After one frame's snapshot applies (`samples`, in apply order).
    pub(crate) fn on_apply(
        &mut self,
        frame: u64,
        registry: &EntityRegistry,
        prediction: &ClientPrediction,
        replication: &mut ClientReplication,
        samples: &[AppliedSnapshotSample],
    ) {
        if samples.is_empty() {
            return;
        }
        let before = self.last_predicted;
        let after = prediction.predicted_server_tick();
        let newest: Vec<&AppliedSnapshotSample> = samples
            .iter()
            .filter(|sample| sample.accepted_newest)
            .collect();
        let entry_set = samples.iter().any(|sample| sample.entry_set);
        if entry_set {
            self.last_ack = None;
            self.entry_frame = newest.last().map(|sample| (frame, sample.server_tick));
        }
        let acked_now = newest.last().and_then(|sample| sample.acked_tick);

        // AC 6: an overtaken snapshot leaves the predicted tick where the
        // snapshot before it in the frame (or the frame's start) left it.
        let mut running = before;
        for sample in samples {
            if sample.accepted_newest {
                running = sample.predicted_tick;
                continue;
            }
            self.overtaken_applied += 1;
            if running.is_some() && sample.predicted_tick != running {
                self.failures.push(format!(
                    "frame {frame}: overtaken snapshot {} moved the predicted tick {running:?} -> {:?}",
                    sample.server_tick, sample.predicted_tick
                ));
            }
        }
        if running != after && !newest.is_empty() {
            self.failures.push(format!(
                "frame {frame}: the clock ended at {after:?}, the last newest snapshot left {running:?}"
            ));
        }

        // AC 4: the frame's predicted tick is the newest snapshot's alone: its
        // tick plus the commands sent after the ack the clock maps by.
        if let Some(newest_sample) = newest.last() {
            if acked_now.is_some() {
                self.last_ack = acked_now;
            }
            let newest_sent = prediction.newest_sent_client_tick();
            let expected = match self.last_ack {
                Some(ack) => {
                    let unacked = newest_sent.wrapping_sub(ack);
                    Some(if (unacked as i32) < 0 {
                        newest_sample.server_tick
                    } else {
                        newest_sample.server_tick.wrapping_add(unacked)
                    })
                }
                None if entry_set => Some(newest_sample.server_tick),
                // Before the entry's first ack a later snapshot does not rebase.
                None => before,
            };
            if let Some(expected) = expected
                && after != Some(expected)
            {
                self.failures.push(format!(
                    "frame {frame}: predicted tick {after:?} after {} newest snapshot(s), the newest \
                     alone names {expected} (S {}, ack {:?}, newest sent {newest_sent})",
                    newest.len(),
                    newest_sample.server_tick,
                    self.last_ack
                ));
            }
            if newest.len() >= 2 {
                self.multi_newest_frames += 1;
                if self.last_ack.is_none() {
                    self.multi_newest_pre_ack_frames += 1;
                }
            }
        }

        self.events.push(ProbeEvent::Apply {
            frame,
            before,
            after,
            newest_applied: newest.len(),
            entry_set,
            acked: acked_now.is_some(),
        });
        self.last_predicted = after;
        let Some(predicted) = after else {
            return;
        };
        self.check_poses(frame, "apply", registry, replication, predicted);

        // AC 2: every retained unacked input replays at the tick the clock
        // gives it, against the pose the live path would hold there; the
        // newest one replays against the live mover itself.
        if let (Some(newest_sample), Some(ack)) = (newest.last(), acked_now) {
            let newest_sent = prediction.newest_sent_client_tick();
            let commands: Vec<u32> = prediction
                .history()
                .iter()
                .map(|entry| entry.client_tick)
                .filter(|&tick| (tick.wrapping_sub(ack) as i32) > 0)
                .collect();
            for client_tick in commands {
                let replay_tick = newest_sample
                    .server_tick
                    .wrapping_add(client_tick.wrapping_sub(ack));
                let live_tick = prediction.clock().server_tick_for_command(client_tick);
                if live_tick != Some(replay_tick) {
                    self.failures.push(format!(
                        "frame {frame}: input {client_tick} replays at {replay_tick}, live maps it to {live_tick:?}"
                    ));
                }
                let is_newest = client_tick == newest_sent;
                if is_newest && replay_tick != predicted {
                    self.failures.push(format!(
                        "frame {frame}: newest input {client_tick} replays at {replay_tick}, live stands at {predicted}"
                    ));
                }
                let history = replication.mover_history_mut();
                history.resolve_replay_tick(replay_tick, DT);
                for &(mover_id, entity) in &self.movers {
                    let Some(replayed) = history.replay_pose(mover_id) else {
                        continue;
                    };
                    let Some(oracle) = history.pose_at_tick(mover_id, replay_tick, DT) else {
                        continue;
                    };
                    self.replay_checks += 1;
                    if !same_pose(&replayed.transform, &oracle.transform) {
                        self.failures.push(format!(
                            "frame {frame}: mover {mover_id} replays input {client_tick} at tick \
                             {replay_tick} against {:?}, live stepping names {:?}",
                            replayed.transform, oracle.transform
                        ));
                    }
                    if is_newest {
                        self.replay_live_checks += 1;
                        if let Ok(live) = registry.get_component::<Transform>(entity)
                            && !same_pose(&replayed.transform, live)
                        {
                            self.failures.push(format!(
                                "frame {frame}: mover {mover_id} replays the newest input against {:?}, \
                                 the live mover stands at {live:?}",
                                replayed.transform
                            ));
                        }
                    }
                }
            }
        }
    }

    /// After the frame's close, past its ticks: only the end of an unacked
    /// entry frame moves the clock, to the newest snapshot it applied (its
    /// tick plus no command, since every command sent so far was sent in or
    /// before the entry frame), and every mover stands at its newest sample
    /// stepped there (AC 3). Every other frame's close leaves the clock.
    pub(crate) fn on_end_frame_rebase(
        &mut self,
        frame: u64,
        registry: &EntityRegistry,
        prediction: &ClientPrediction,
        replication: &ClientReplication,
    ) {
        let before = self.last_predicted;
        let after = prediction.predicted_server_tick();
        if after == before {
            return;
        }
        let expected = match self.entry_frame {
            Some((entry, newest_tick)) if entry == frame && self.last_ack.is_none() => {
                Some(newest_tick)
            }
            _ => before,
        };
        if after != expected {
            self.failures.push(format!(
                "frame {frame}: the frame's close moved the clock {before:?} -> {after:?}, \
                 expected {expected:?}"
            ));
        }
        self.entry_frame_ends += 1;
        self.events.push(ProbeEvent::EntryFrameEnd {
            frame,
            before,
            after,
        });
        self.last_predicted = after;
        if let Some(tick) = after {
            self.check_poses(frame, "entry frame end", registry, replication, tick);
        }
    }

    /// At a frame's end: the clock and every mover stand where the frame's last
    /// apply, tick or close left them (AC 4's zero-tick frame).
    pub(crate) fn on_frame_end(
        &mut self,
        frame: u64,
        registry: &EntityRegistry,
        prediction: &ClientPrediction,
        replication: &ClientReplication,
    ) {
        let predicted = prediction.predicted_server_tick();
        if predicted != self.last_predicted {
            self.failures.push(format!(
                "frame {frame}: the clock moved {:?} -> {predicted:?} with no apply or tick",
                self.last_predicted
            ));
        }
        if matches!(
            self.events.last(),
            Some(ProbeEvent::Apply { frame: applied, .. }) if *applied == frame
        ) {
            self.zero_tick_apply_frames += 1;
        }
        if let Some(tick) = predicted {
            self.check_poses(frame, "frame end", registry, replication, tick);
        }
    }

    /// AC 3: each mover with history stands at its newest authoritative sample
    /// stepped to `predicted`, or, first bound by a sample ahead of it, holds
    /// that sample until `predicted` reaches it, and nothing else.
    fn check_poses(
        &mut self,
        frame: u64,
        when: &str,
        registry: &EntityRegistry,
        replication: &ClientReplication,
        predicted: u32,
    ) {
        let history = replication.mover_history();
        for &(mover_id, entity) in &self.movers {
            if !history.has_samples(mover_id) {
                continue;
            }
            let Some(expected) = history.pose_at_tick(mover_id, predicted, DT) else {
                continue;
            };
            let Ok(live) = registry.get_component::<Transform>(entity) else {
                continue;
            };
            self.pose_checks += 1;
            // Standing before every sample is a hold: only a mover first bound
            // by a sample ahead of the predicted tick may, and only at that
            // sample (`expected` is then its pose, unstepped).
            if history
                .authoritative_transform_at_or_before(mover_id, predicted)
                .is_none()
            {
                let first = history
                    .samples(mover_id)
                    .map(|sample| sample.server_tick)
                    .min_by_key(|tick| tick.wrapping_sub(predicted));
                if history.held_tick(mover_id).is_none() || history.held_tick(mover_id) != first {
                    self.failures.push(format!(
                        "frame {frame} after {when}: mover {mover_id} stands before its every \
                         sample at tick {predicted} but is not held at its first one ({:?}, held \
                         {:?})",
                        first,
                        history.held_tick(mover_id)
                    ));
                }
                self.held_checks += 1;
            }
            if !same_pose(live, &expected.transform) {
                self.failures.push(format!(
                    "frame {frame} after {when}: mover {mover_id} at {live:?}, its newest sample \
                     stepped to tick {predicted} is {:?}",
                    expected.transform
                ));
            }
        }
    }
}

pub(crate) fn same_pose(a: &Transform, b: &Transform) -> bool {
    // The relative rotation's vector part is half the angle between the
    // poses, precise for small angles. `1 − |q·q'|` is not: it falls below
    // f32 resolution, and a slightly non-unit quaternion differs from itself.
    let relative = a.rotation.normalize().inverse() * b.rotation.normalize();
    (a.position - b.position).length() <= SAME_POSITION_M
        && 2.0 * relative.xyz().length() <= SAME_ANGLE_RAD
}
