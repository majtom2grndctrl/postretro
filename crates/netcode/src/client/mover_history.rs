// Client mover history: the authoritative mover samples snapshots delivered,
// read by reconcile replay and rider presentation.
// See: context/lib/networking.md §Snapshot apply ordering

use super::*;

pub(super) const MOVER_HISTORY_LIMIT: usize = 128;

/// One snapshot-delivered mover sample: the tick and pose of the snapshot
/// that carried it. Nothing a client predicts is ever recorded here, so no
/// prediction goes stale in history or evicts what rider presentation reads.
#[derive(Debug, Clone)]
pub(crate) struct MoverHistorySample {
    pub(crate) server_tick: u32,
    pub(crate) pose: MoverPose,
    pub(crate) phase: KinematicMoverComponent,
}

/// A mover sample that arrived ahead of the predicted tick. Before an entry's
/// first ack, snapshot arrival jitter can deliver a tick past the clock. The
/// sample waits in history and the mover keeps stepping from its older sample
/// on the clock, as replay seeds, until an apply's target or a live tick
/// (`reseed_reached_movers_on_tick`) reaches this tick.
///
/// A mover first bound by such a sample has no older one to step from: it
/// lands whole on the sample and holds there (`hold`), unstepped by the live
/// mover tick, until the clock reaches the sample's tick, then runs on from
/// it. Replay at a tick before it resolves the same still pose.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PendingReseed {
    pub(crate) server_tick: u32,
    pub(crate) entity: EntityId,
    pub(crate) network_id: NetworkId,
    /// The mover stands at this sample's pose until the clock reaches it.
    pub(crate) hold: bool,
}

impl PendingReseed {
    /// `pose`, the mover's at `target`, as the reseed that spends this sample
    /// publishes it. A hold spent on the tick that reaches its sample stood
    /// still through that tick, so riders and carry yaw read the deck at rest
    /// rather than with the motion the host gave the sample's tick.
    pub(super) fn reseed_pose(&self, target: u32, pose: MoverPose) -> MoverPose {
        if self.hold && self.server_tick == target {
            pose.at_rest()
        } else {
            pose
        }
    }
}

#[derive(Debug, Default)]
pub(crate) struct MoverHistoryBuffer {
    pub(super) samples: HashMap<u32, VecDeque<MoverHistorySample>>,
    /// Bumped by every change to `samples`; keys the replay memo's working phases.
    pub(super) generation: u64,
    pub(super) replay: replay_poses::ReplayPoseMemo,
    /// Per mover, the lowest-tick sample the clock has not spent: one ahead of
    /// the predicted tick, or one a live tick has just reached, until the
    /// reseed after that tick takes it.
    pub(super) pending: HashMap<u32, PendingReseed>,
}

impl MoverHistoryBuffer {
    pub(super) fn clear(&mut self) {
        self.samples.clear();
        self.pending.clear();
        self.generation = self.generation.wrapping_add(1);
        self.replay = replay_poses::ReplayPoseMemo::default();
    }

    /// Hold `pending` until the clock reaches it. A mover keeps its lowest
    /// waiting tick: the reseed at that tick finds any later one. A first
    /// bind's held sample is always the lowest, so a later sample never ends
    /// the hold early. A sample waiting for an earlier binding of the mover is
    /// dead, since its reseed would find the binding gone, so the current
    /// binding's sample replaces it whatever its tick.
    pub(super) fn defer(&mut self, mover_id: u32, pending: PendingReseed) {
        match self.pending.get(&mover_id) {
            Some(existing)
                if existing.entity == pending.entity
                    && existing.network_id == pending.network_id
                    && tick_le(existing.server_tick, pending.server_tick) => {}
            _ => {
                self.pending.insert(mover_id, pending);
            }
        }
    }

    /// An ordinary apply seeded `mover_id` from a sample at `applied_tick`:
    /// every waiting sample at or before it is spent.
    pub(super) fn settle_pending_through(&mut self, mover_id: u32, applied_tick: u32) {
        if self
            .pending
            .get(&mover_id)
            .is_some_and(|pending| tick_le(pending.server_tick, applied_tick))
        {
            self.pending.remove(&mover_id);
        }
    }

    /// The binding `network_id` ended: a sample waiting for it, held or not,
    /// would leave its mover frozen or reseed a mover the host no longer
    /// replicates. A later binding of the mover keeps its own.
    pub(super) fn forget_binding(&mut self, mover_id: u32, network_id: NetworkId) {
        if self
            .pending
            .get(&mover_id)
            .is_some_and(|pending| pending.network_id == network_id)
        {
            self.pending.remove(&mover_id);
        }
    }

    /// Remove and return every waiting sample the clock at `target` has
    /// reached. Allocates only while samples wait, which happens only before
    /// an entry's first ack.
    pub(super) fn take_reached(&mut self, target: u32) -> Vec<(u32, PendingReseed)> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        let reached: Vec<(u32, PendingReseed)> = self
            .pending
            .iter()
            .filter(|(_, pending)| tick_le(pending.server_tick, target))
            .map(|(&mover_id, &pending)| (mover_id, pending))
            .collect();
        for (mover_id, _) in &reached {
            self.pending.remove(mover_id);
        }
        reached
    }

    /// The movers a live mover tick to `target` must not step: each stands
    /// held at its first-bound sample, which `target` has not passed. On the
    /// tick that reaches the sample the mover already stands there; the
    /// reseed after the tick spends the hold. Allocates only while a mover is
    /// held, which happens only before an entry's first ack.
    pub(super) fn held_entities(&self, target: u32) -> Vec<EntityId> {
        if self.pending.is_empty() {
            return Vec::new();
        }
        self.pending
            .values()
            .filter(|pending| pending.hold && tick_le(target, pending.server_tick))
            .map(|pending| pending.entity)
            .collect()
    }

    /// The tick of the sample `mover_id` stands held at, if it is held.
    #[cfg(test)]
    pub(crate) fn held_tick(&self, mover_id: u32) -> Option<u32> {
        self.pending
            .get(&mover_id)
            .filter(|pending| pending.hold)
            .map(|pending| pending.server_tick)
    }

    /// The lowest sample tick of `mover_id` after `server_tick`.
    pub(super) fn first_tick_after(&self, mover_id: u32, server_tick: u32) -> Option<u32> {
        self.samples
            .get(&mover_id)?
            .iter()
            .map(|sample| sample.server_tick)
            .filter(|&tick| !tick_le(tick, server_tick))
            .reduce(|lowest, tick| if tick_le(tick, lowest) { tick } else { lowest })
    }

    /// The phase and pose of `mover_id` at `server_tick`: its newest sample at
    /// or before the tick, stepped to it with the live driver. `None` when no
    /// retained sample reaches back that far.
    pub(super) fn seeded_at_tick(
        &self,
        mover_id: u32,
        server_tick: u32,
        tick_dt: f32,
    ) -> Option<(KinematicMoverComponent, MoverPose)> {
        let samples = self.samples.get(&mover_id)?;
        let seed = &samples[seed_index(samples, server_tick)?];
        let mut phase = seed.phase.clone();
        let mut transform = seed.pose.transform;
        let mut pose = seed.pose;
        for _ in 0..ticks_between(seed.server_tick, server_tick) {
            pose = advance_mover_phase_one_tick(&mut phase, &mut transform, tick_dt);
        }
        Some((phase, pose))
    }

    pub(crate) fn record(&mut self, mover_id: u32, sample: MoverHistorySample) {
        self.generation = self.generation.wrapping_add(1);
        let samples = self.samples.entry(mover_id).or_default();
        if samples
            .back()
            .is_some_and(|existing| existing.server_tick == sample.server_tick)
        {
            samples.pop_back();
        }
        samples.push_back(sample);
        while samples.len() > MOVER_HISTORY_LIMIT {
            samples.pop_front();
        }
    }

    /// Whether any sample of `mover_id` is held.
    pub(crate) fn has_samples(&self, mover_id: u32) -> bool {
        self.samples
            .get(&mover_id)
            .is_some_and(|samples| !samples.is_empty())
    }

    /// The newest authoritative pose at or before `server_tick`. A mover the
    /// host did not resend has not changed, so an older sample still holds. `None`
    /// when no retained sample reaches back that far, never the oldest sample in
    /// its place (rider rebase treats it as missing history). A late first
    /// baseline from an overtaken snapshot records out of tick order, so this
    /// scans the mover's bounded history; it never allocates.
    pub(crate) fn authoritative_transform_at_or_before(
        &self,
        mover_id: u32,
        server_tick: u32,
    ) -> Option<Transform> {
        let samples = self.samples.get(&mover_id)?;
        seed_index(samples, server_tick).map(|index| samples[index].pose.transform)
    }

    #[cfg(test)]
    pub(crate) fn sample_count(&self, mover_id: u32) -> usize {
        self.samples.get(&mover_id).map_or(0, VecDeque::len)
    }

    /// Every sample held for `mover_id`, in recording order.
    #[cfg(test)]
    pub(crate) fn samples(&self, mover_id: u32) -> impl Iterator<Item = &MoverHistorySample> {
        self.samples.get(&mover_id).into_iter().flatten()
    }

    /// Reference extrapolation the replay memo must reproduce exactly; see
    /// `replay_poses`. Production replay reads `replay_pose` instead; this stays
    /// as the oracle the memo and snapshot tests compare against. A tick
    /// before every sample resolves the oldest sample's pose at rest, as a
    /// mover first bound ahead of the clock stands held there.
    #[cfg(test)]
    pub(crate) fn pose_at_tick(
        &self,
        mover_id: u32,
        server_tick: u32,
        tick_dt: f32,
    ) -> Option<MoverPose> {
        let samples = self.samples.get(&mover_id)?;
        let seed = &samples[seed_index(samples, server_tick).or_else(|| oldest_index(samples))?];
        if seed.server_tick == server_tick {
            return Some(seed.pose);
        }
        if !tick_le(seed.server_tick, server_tick) {
            // Before every sample: the mover stands held at its first one.
            return Some(seed.pose.at_rest());
        }
        let mut phase = seed.phase.clone();
        let mut transform = seed.pose.transform;
        let mut pose = seed.pose;
        let advance_ticks = ticks_between(seed.server_tick, server_tick);
        for _ in 0..advance_ticks {
            pose = advance_mover_phase_one_tick(&mut phase, &mut transform, tick_dt);
        }
        Some(pose)
    }
}

/// The index of the highest-tick sample at or before `server_tick`; among
/// samples at that tick, the most recently recorded. Recording order never
/// matters: a late first baseline from an overtaken snapshot records after
/// newer ticks.
pub(super) fn seed_index(
    samples: &VecDeque<MoverHistorySample>,
    server_tick: u32,
) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, sample) in samples.iter().enumerate() {
        if !tick_le(sample.server_tick, server_tick) {
            continue;
        }
        if best.is_none_or(|best| tick_le(samples[best].server_tick, sample.server_tick)) {
            best = Some(index);
        }
    }
    best
}

/// The index of the lowest-tick sample, for a tick before every sample.
pub(super) fn oldest_index(samples: &VecDeque<MoverHistorySample>) -> Option<usize> {
    let mut best: Option<usize> = None;
    for (index, sample) in samples.iter().enumerate() {
        if best.is_none_or(|best| !tick_le(samples[best].server_tick, sample.server_tick)) {
            best = Some(index);
        }
    }
    best
}

impl MoverPoseSource for MoverHistoryBuffer {
    /// The newest authoritative sample's pose.
    fn pose(&self, mover_id: u32) -> Option<MoverPose> {
        let samples = self.samples.get(&mover_id)?;
        let newest = samples.iter().enumerate().fold(
            None,
            |best: Option<usize>, (index, sample)| match best {
                Some(best) if !tick_le(samples[best].server_tick, sample.server_tick) => Some(best),
                _ => Some(index),
            },
        )?;
        Some(samples[newest].pose)
    }
}

#[derive(Debug, Clone)]
pub(super) struct MoverApplyPlan {
    pub(super) mover_id: u32,
    pub(super) phase: KinematicMoverComponent,
    pub(super) pose: MoverPose,
    /// The snapshot's own sample, the only one an apply records.
    pub(super) history_sample: MoverHistorySample,
    /// The snapshot's tick is after the predicted tick. A mover cannot step
    /// back, so the plan's pose is the sample's own, not the clock's.
    pub(super) ahead_of_clock: bool,
}

/// Seed a mover's phase from its snapshot record and step it, with the
/// driver live prediction uses, from the snapshot's tick to `predicted_tick`
/// (the predicted-tick clock after this snapshot's rebase). Records only the
/// snapshot's own sample.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_mover_apply(
    registry: &EntityRegistry,
    id: EntityId,
    network_id: NetworkId,
    bound_mover_id: Option<u32>,
    wire: WireKinematicMoverState,
    server_tick: u32,
    predicted_tick: u32,
    anchor_transform: Transform,
    tick_dt: f32,
) -> Option<MoverApplyPlan> {
    let mut phase = bindings::validate_kinematic_mover_state_binding(
        registry,
        id,
        network_id,
        bound_mover_id,
        &wire,
    )?;
    seed_kinematic_mover_phase(&mut phase, &wire)?;

    let phase_pose = mover_pose_for_current_phase(anchor_transform, &phase, tick_dt);
    let mut server_pose = phase_pose;
    server_pose.transform = anchor_transform;
    server_pose.tick_delta = if tick_dt.is_finite() && tick_dt > 0.0 {
        server_pose.linear_velocity * tick_dt
    } else {
        Vec3::ZERO
    };
    let anchor_drift = (phase_pose.transform.position - anchor_transform.position).length();
    if anchor_drift > 0.01 {
        log::warn!(
            "[Net] mover {network_id:?}/{} Transform anchor differs from phase pose by {anchor_drift:.3} m",
            wire.mover_id
        );
    }
    let history_sample = MoverHistorySample {
        server_tick,
        pose: server_pose,
        phase: phase.clone(),
    };

    let mut predicted_phase = phase;
    let mut predicted_transform = server_pose.transform;
    let mut predicted_pose = server_pose;
    for _ in 0..ticks_between(server_tick, predicted_tick) {
        predicted_pose =
            advance_mover_phase_one_tick(&mut predicted_phase, &mut predicted_transform, tick_dt);
    }

    Some(MoverApplyPlan {
        mover_id: wire.mover_id,
        phase: predicted_phase,
        pose: predicted_pose,
        history_sample,
        ahead_of_clock: !tick_le(server_tick, predicted_tick),
    })
}

pub(super) fn seed_kinematic_mover_phase(
    mover: &mut KinematicMoverComponent,
    wire: &WireKinematicMoverState,
) -> Option<()> {
    if !matches!(wire.direction, -1 | 1) {
        return None;
    }
    mover.segment_index = wire.segment_index;
    mover.direction_sign = wire.direction;
    mover.mode = match wire.mode {
        0 => KinematicMoverMode::Once,
        1 => KinematicMoverMode::PingPong,
        _ => return None,
    };
    mover.segment_elapsed_ms = wire.segment_elapsed_ms;
    mover.wait_remaining_ms = wire.wait_remaining_ms;
    mover.started = wire.started;
    mover.completed = wire.completed;
    mover.blocked = wire.blocked;
    mover.current_linear_velocity = Vec3::from_array(wire.velocity);
    mover.target_segment = wire.target_segment;
    mover.spin_angle_rad = wire.spin_angle_rad;
    mover.spin_angle_before_tick_rad = wire.spin_angle_before_tick_rad;
    mover.was_active_this_tick = wire.was_active_this_tick;
    mover.spin_rate_rad_s = wire.spin_rate_rad_s;
    mover.spin_target_rate_rad_s = wire.spin_target_rate_rad_s;
    Some(())
}

pub(super) fn tick_le(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) <= 0
}

pub(super) fn ticks_between(from: u32, to: u32) -> u32 {
    if tick_le(to, from) {
        0
    } else {
        to.wrapping_sub(from)
    }
}
