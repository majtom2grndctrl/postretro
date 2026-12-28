// Replay pose memo: each historical mover's pose, resolved once per replayed tick.
// See: context/lib/networking.md

use postretro_entities::{KinematicMoverComponent, Transform};

use super::mover_history::{oldest_index, seed_index};
use super::{MoverHistoryBuffer, tick_le, ticks_between};
use crate::collision::moving::{MoverPose, MoverPoseSource, MoverTranslationLeg};
use crate::kinematic_mover::advance_mover_phase_one_tick_reusing_legs;

/// Scratch owned by [`MoverHistoryBuffer`]. Resolution is eager per replayed
/// tick and matches `MoverHistoryBuffer::pose_at_tick` bit for bit: the same
/// seed choice and the same deterministic step sequence, with one working phase
/// stepped forward instead of re-extrapolating from the seed on every query.
/// A working phase continues only while the history generation that seeded it
/// is current. The generation is buffer-wide and every snapshot records, so in
/// practice each reconcile reseeds every mover once; entries persist so that
/// reseed reuses their phase buffers through `clone_from`.
#[derive(Debug, Default)]
pub(crate) struct ReplayPoseMemo {
    /// Sorted by `mover_id`. Grows only when a new mover id appears in history.
    entries: Vec<ReplayPoseEntry>,
    translation_legs: Vec<MoverTranslationLeg>,
}

#[derive(Debug)]
struct ReplayPoseEntry {
    mover_id: u32,
    /// Pose for the tick most recently passed to `resolve_replay_tick`.
    resolved: Option<MoverPose>,
    /// Working phase stepped from a seed sample; `None` until first seeded.
    working: Option<WorkingPhase>,
}

#[derive(Debug)]
struct WorkingPhase {
    /// History generation and deque index of the seed sample.
    generation: u64,
    seed: usize,
    tick_dt_bits: u32,
    at_tick: u32,
    phase: KinematicMoverComponent,
    transform: Transform,
    pose: MoverPose,
}

impl MoverHistoryBuffer {
    /// Resolve every historical mover's pose at `server_tick`. Replay calls this
    /// once per replayed tick, in increasing tick order, before its queries.
    pub(crate) fn resolve_replay_tick(&mut self, server_tick: u32, tick_dt: f32) {
        let generation = self.generation;
        let memo = &mut self.replay;
        for entry in &mut memo.entries {
            entry.resolved = None;
        }
        for (&mover_id, samples) in &self.samples {
            let index = match memo
                .entries
                .binary_search_by_key(&mover_id, |entry| entry.mover_id)
            {
                Ok(index) => index,
                Err(index) => {
                    memo.entries.insert(
                        index,
                        ReplayPoseEntry {
                            mover_id,
                            resolved: None,
                            working: None,
                        },
                    );
                    index
                }
            };
            let entry = &mut memo.entries[index];

            // The seed `pose_at_tick` picks: the highest-tick sample at or before
            // the tick (an exact one resolves as is), else the lowest-tick one,
            // at rest: a tick before every sample is one a mover first bound
            // ahead of the clock stood held through. Recording order never
            // matters.
            let Some(seed_index) =
                seed_index(samples, server_tick).or_else(|| oldest_index(samples))
            else {
                continue;
            };
            let seed_sample = &samples[seed_index];
            if seed_sample.server_tick == server_tick {
                entry.resolved = Some(seed_sample.pose);
                continue;
            }
            if !tick_le(seed_sample.server_tick, server_tick) {
                entry.resolved = Some(seed_sample.pose.at_rest());
                continue;
            }

            let tick_dt_bits = tick_dt.to_bits();
            let continues = entry.working.as_ref().is_some_and(|working| {
                working.generation == generation
                    && working.seed == seed_index
                    && working.tick_dt_bits == tick_dt_bits
                    && tick_le(working.at_tick, server_tick)
            });
            if !continues {
                match &mut entry.working {
                    Some(working) => {
                        working.phase.clone_from(&seed_sample.phase);
                        working.generation = generation;
                        working.seed = seed_index;
                        working.tick_dt_bits = tick_dt_bits;
                        working.at_tick = seed_sample.server_tick;
                        working.transform = seed_sample.pose.transform;
                        working.pose = seed_sample.pose;
                    }
                    None => {
                        entry.working = Some(WorkingPhase {
                            generation,
                            seed: seed_index,
                            tick_dt_bits,
                            at_tick: seed_sample.server_tick,
                            phase: seed_sample.phase.clone(),
                            transform: seed_sample.pose.transform,
                            pose: seed_sample.pose,
                        });
                    }
                }
            }
            let Some(working) = &mut entry.working else {
                continue;
            };
            let steps = ticks_between(working.at_tick, server_tick);
            for _ in 0..steps {
                working.pose = advance_mover_phase_one_tick_reusing_legs(
                    &mut working.phase,
                    &mut working.transform,
                    tick_dt,
                    &mut memo.translation_legs,
                );
            }
            if steps > 0 {
                working.at_tick = server_tick;
            }
            entry.resolved = Some(working.pose);
        }
    }

    /// The pose `resolve_replay_tick` produced for `mover_id`, or `None` when the
    /// mover has no history (callers fall back to the live table).
    pub(crate) fn replay_pose(&self, mover_id: u32) -> Option<MoverPose> {
        let entries = &self.replay.entries;
        entries
            .binary_search_by_key(&mover_id, |entry| entry.mover_id)
            .ok()
            .and_then(|index| entries[index].resolved)
    }
}

/// The poses of the tick last resolved, where history has the mover, and the
/// live ones where it does not.
pub(crate) struct MoverPosesAtTick<'a> {
    pub(super) history: &'a MoverHistoryBuffer,
    pub(super) live: &'a dyn MoverPoseSource,
}

impl MoverPoseSource for MoverPosesAtTick<'_> {
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        self.history
            .replay_pose(mover_id)
            .or_else(|| self.live.pose(mover_id))
    }
}

#[cfg(test)]
#[path = "replay_poses_tests.rs"]
mod tests;
