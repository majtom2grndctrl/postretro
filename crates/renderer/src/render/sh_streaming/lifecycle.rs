//! Target-generation transitions and the atomic drain boundary.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency).

use postretro_level_loader::DrainBounds;

use super::drain_limits::{DrainBudget, LimitedStep};
use super::placement_split::PlacementStep;
use super::pool_admission::{Admit, Departures};
use super::requests::WordRequest;
use super::*;
use crate::render::GpuDevice;

impl ShResidencyState {
    pub(in crate::render) fn drain(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &mut crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        mut batch: ShDrainBatch,
    ) -> Result<ShDrainOutcome, ShResidencyDrainError> {
        // Every byte of SH streaming work this drain does on the frame thread
        // counts here (tests); the stream thread counts its own.
        #[cfg(test)]
        let _streaming = crate::render::uploads::work_counters::scope();
        self.meter.enter(ShDrainPhase::Targets);
        // Validate the complete public handoff before target transitions,
        // retirement, promotion, eviction, or installation can mutate state.
        self.validate_batch_contract(&batch)?;
        self.apply_targets(&batch, Some(&mut sh.mover_channel))?;
        self.settle_before_compose(std::mem::take(&mut batch.settle));
        self.meter.enter(ShDrainPhase::Other);
        // A growth's retired generation, dropped once its work is done: the
        // growth's work.
        if self
            .gpu
            .as_ref()
            .is_some_and(|gpu| gpu.retiring_capacity_bytes() > 0)
        {
            self.meter.enter(ShDrainPhase::PoolGrowth);
            self.release_retired_generations();
            self.meter.enter(ShDrainPhase::Other);
        }
        // Promotion, eviction and placement share one budget, and landing has
        // a bound; a lifted drain and capture's synchronous path have
        // neither. A play drain's both follow the waiting budget.
        let in_force = self.budget_in_force(&batch);
        self.growth.lane.open_drain(match batch.bounds {
            DrainBounds::Left(left) => left.zeroes,
            DrainBounds::Play | DrainBounds::Lifted => true,
        });
        // What the stream thread built since the last drain lands first, in
        // request order: a lifted drain draws no world, so it lands all.
        self.land_stream(queue, in_force.as_ref().map(|limits| limits.1))?;
        // The growth's frame-thread work: a swap its last slice made due, a
        // size back, a generation's arrival and the next slice.
        if self.growth.has_work() {
            let resume = self.meter.enter(ShDrainPhase::PoolGrowth);
            let advanced =
                self.advance_growth(device, queue, sh, selection_weights, &batch.mandatory);
            self.meter.enter(resume);
            advanced?;
        }
        self.budget = match &in_force {
            None => DrainBudget::unlimited(),
            Some((limits, _)) if matches!(batch.bounds, DrainBounds::Left(_)) => {
                DrainBudget::leftover(limits)
            }
            Some((limits, _)) => DrainBudget::play(limits),
        };
        // A replacement clear's next records go first, under the same limits.
        // Until its last batch lands and its fresh mirrors are in, the drain
        // does nothing else of the session: the old mirrors are not read, and
        // every ready cluster waits.
        let drained = self
            .continue_session_clear(device, queue, sh)
            .and_then(|()| {
                if self.clearing() {
                    let mut outcome = ShDrainOutcome::default();
                    self.wait_on_session_clear(batch.ready, &mut outcome);
                    Ok(outcome)
                } else {
                    self.drain_limited(device, queue, sh, selection_weights, batch)
                }
            });
        #[cfg(test)]
        {
            self.last_drain_work = self.budget.work;
        }
        self.meter.note_ceilings(self.budget.at_ceiling);
        self.budget = DrainBudget::unlimited();
        let mut outcome = drained?;
        // A swapped growth closes; a growth asked this drain is sized from
        // here, after everything the drain placed.
        if self.growth.has_work() {
            let resume = self.meter.enter(ShDrainPhase::PoolGrowth);
            self.finish_growth_drain(&mut outcome);
            let sent = self.send_growth_sizing();
            self.meter.enter(resume);
            sent?;
        }
        self.meter.enter(ShDrainPhase::Other);
        // After eviction, growth and every install: a growth's retiring
        // generation is still held here, so the footprint peak keeps it.
        self.observe_pool_high_water();
        outcome.pool_holds_whole_map = self.pool_holds_whole_map();
        // Every install whose batch landed this drain, placed in it or
        // earlier: its permit and ready charge go back now.
        outcome.installed = self.take_landed_installs();
        // Every cluster whose promotion landed this drain: sampleable now.
        outcome.sampleable = self.take_landed_promotions();
        // A cluster the limit stopped part-way leaves in a later drain.
        outcome.evicting = self.open_eviction_cluster().into_iter().collect();
        // A replacement clear still out: the new generation's clusters wait.
        outcome.clearing = self.clearing();
        // The one placement open across drains, unless it holds room as
        // mandatory work: its cluster rides every hand-off while it stays a
        // target, whatever its class.
        outcome.open_placement = self
            .open_placement
            .as_ref()
            .filter(|open| !open.holds_mandatory_room())
            .map(|open| open.cluster_id);
        self.meter.count_drain_end(self.stream_has_out());
        #[cfg(feature = "dev-tools")]
        {
            self.meter.enter(ShDrainPhase::Diagnostics);
            self.probe_readback
                .reconcile(self.grid_dimensions, &self.sampled_words);
        }
        self.eviction_split.finish_drain();
        self.meter
            .placement
            .finish_drain(self.open_placement.is_some());
        self.meter.enter(ShDrainPhase::Other);
        Ok(outcome)
    }

    /// The drain's limited work, in order: promotion and the eviction a
    /// limit left open (one request, sent before any install can reuse a
    /// released range, so its zeroing lands first); then each ready install,
    /// making its room from carried departures and victims (each victim round
    /// its own request); then the departures the limit leaves room for, in
    /// the controller's order (one request); then an open shrink's moves.
    fn drain_limited(
        &mut self,
        device: &GpuDevice,
        queue: &crate::render::uploads::UploadQueue,
        sh: &mut crate::render::sh_volume::ShVolumeResources,
        selection_weights: &wgpu::Buffer,
        batch: ShDrainBatch,
    ) -> Result<ShDrainOutcome, ShResidencyDrainError> {
        let mut outcome = ShDrainOutcome::default();
        // A shrink short of room evicts what installs leave of them.
        let any_mandatory = !batch.mandatory.is_empty();
        let shrink_victims = if self.growth.wants_victims() {
            batch.victims.clone()
        } else {
            Vec::new()
        };
        let mut request = WordRequest::default();
        let references = sh.depth_tiles.references();
        let released = self
            .promote_and_evict(&mut request, references, Vec::new(), &mut outcome)
            .and_then(|()| self.flush_mover_releases(&mut request, &mut sh.mover_channel));
        let sent = self.send_words(device, queue, &sh.mover_channel, references, request);
        released?;
        sent?;
        // After promotion and eviction, so each queued texel carries the word
        // this drain leaves it with; G is the table's either way.
        self.flush_depth_tile_texels(Some(queue), references)?;
        let mut departures = Departures::new(batch.evictions);
        let admission =
            PoolAdmission::new(batch.mandatory, batch.victims, batch.mandatory_cap_held);
        {
            let mut gpu = InstallGpu {
                device,
                queue,
                sh,
                selection_weights,
            };
            self.install_ready(
                Some(&mut gpu),
                batch.ready,
                admission,
                &mut departures,
                &mut outcome,
            )?;
        }
        let references = sh.depth_tiles.references();
        let mut request = WordRequest::default();
        let resume = self.meter.enter(ShDrainPhase::EvictionBookkeeping);
        let left = self
            .evict_departures(&mut request, references, &mut departures, &mut outcome)
            .and_then(|()| {
                self.evict_for_shrink(
                    &mut request,
                    references,
                    shrink_victims,
                    any_mandatory,
                    &departures,
                    &mut outcome,
                )
            })
            .and_then(|()| self.stage_word_changes(&mut request, references))
            .and_then(|()| self.flush_mover_releases(&mut request, &mut sh.mover_channel));
        self.meter.enter(resume);
        let sent = self.send_words(device, queue, &sh.mover_channel, references, request);
        left?;
        sent?;
        // A shrink's moves last: what they copy, every request above wrote.
        if self.growth.cap().is_some() {
            let resume = self.meter.enter(ShDrainPhase::PoolGrowth);
            let cleared = self.clear_for_shrink(device, queue, sh, &departures);
            self.meter.enter(resume);
            cleared?;
        }
        Ok(outcome)
    }

    /// Promotion, then the eviction a limit left open, then `evictions` in
    /// their order as far as the budget allows, all captured into `request`.
    pub(super) fn promote_and_evict(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        evictions: Vec<u32>,
        outcome: &mut ShDrainOutcome,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::Promotion);
        let released = self.promote_completed(request, references).and_then(|()| {
            self.meter.enter(ShDrainPhase::EvictionBookkeeping);
            let mut departures = Departures::new(evictions);
            self.evict_departures(request, references, &mut departures, outcome)
        });
        // Every word promotion and the departures changed, captured once.
        let staged = self.stage_word_changes(request, references);
        self.meter.enter(resume);
        released.and(staged)
    }

    /// The open eviction first, then each departure in order, while the
    /// eviction limit allows. Each is confirmed in `outcome.evicted` in the
    /// drain it finishes; a departure re-targeted before its turn stays.
    pub(super) fn evict_departures(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<(), ShResidencyDrainError> {
        // The sizing hold: nothing leaves until the size returns, and the
        // controller requests the departures again.
        if self.growth.holds_pool() {
            return Ok(());
        }
        loop {
            if self.open_eviction.is_some() {
                match self.continue_eviction(request, references)? {
                    Some((cluster_id, _)) => {
                        outcome.evicted.push(cluster_id);
                        continue;
                    }
                    None => return Ok(()),
                }
            }
            if !self.budget.may_continue(LimitedStep::Eviction) {
                return Ok(());
            }
            let Some(cluster_id) = departures.next(self) else {
                return Ok(());
            };
            self.start_eviction(cluster_id)?;
        }
    }

    /// Place every admissible ready cluster, as far as the drain's limits
    /// allow, and send each completed placement's request, timing the whole
    /// per-drain pass into the renderer counters. A placed cluster's payload
    /// moves to the stream thread; it is installed in the drain its batch
    /// lands (`outcome.installed`). While one placement is open, its room
    /// made or being made, it goes first and every other install waits with
    /// the controller (`outcome.waiting`), unless it is optional work still
    /// at the fit and mandatory work is ready: then it yields
    /// (`yield_optional_placement`). A drain with no ready clusters
    /// records nothing, so the last-drain figure always describes real work.
    pub(super) fn install_ready(
        &mut self,
        mut gpu: Option<&mut InstallGpu<'_>>,
        mut ready: Vec<PreparedShCluster>,
        mut admission: PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<(), ShResidencyDrainError> {
        // A replacement clear still out: every ready cluster of the new
        // generation waits with the controller until its last batch lands.
        if self.clearing() {
            self.wait_on_session_clear(ready, outcome);
            return Ok(());
        }
        // The sizing hold: every ready cluster waits, untried, and nothing
        // of the pool changes, an undo or a release included.
        if self.growth.holds_pool() {
            outcome
                .waiting_blocked
                .extend(ready.iter().map(|prepared| prepared.chunk.cluster_id));
            outcome.waiting.extend(ready);
            return Ok(());
        }
        // An undo a limit stopped goes on first: until it is done nothing
        // places.
        self.continue_undos(gpu.as_deref_mut())?;
        self.release_unheld_placement(gpu.as_deref_mut(), &ready, &admission)?;
        let yielded = self.yield_optional_placement(gpu.as_deref_mut(), &ready, &admission)?;
        if let Some(at) = ready
            .iter()
            .position(|prepared| Some(prepared.chunk.cluster_id) == yielded)
        {
            outcome.waiting.push(ready.remove(at));
        }
        // After a swap, its waiters try first: riders ahead of them would
        // otherwise ask a growth whose hold keeps them out of this drain.
        self.growth
            .begin_charged_drain(&mut ready, &self.targets, |cluster_id| {
                admission.is_mandatory(cluster_id)
            });
        if let Some(open) = self.open_placement_cluster()
            && let Some(at) = ready
                .iter()
                .position(|prepared| prepared.chunk.cluster_id == open)
        {
            let first = ready.remove(at);
            ready.insert(0, first);
        }
        if ready.is_empty() {
            return Ok(());
        }
        let started = std::time::Instant::now();
        let growth_events_before = self.pool_growth_events();
        let result = (|| {
            for prepared in ready {
                self.meter.placement.step(PlacementStep::Other);
                self.meter.enter(ShDrainPhase::InstallPlacement);
                let cluster_id = prepared.chunk.cluster_id;
                let charged = self.growth.tried(cluster_id);
                if prepared.generation != self.generation
                    || prepared.content_tag != self.content_tag
                    || !self.targets.contains(&cluster_id)
                    || self.installed.contains_key(&cluster_id)
                    || self.open_eviction_cluster() == Some(cluster_id)
                {
                    if self.open_placement_cluster() == Some(cluster_id)
                        && let Some(open) = self.open_placement.take()
                    {
                        self.abandon_placement(open, gpu.as_deref_mut())?;
                    }
                    outcome.dropped.push(cluster_id);
                    self.meter.enter(ShDrainPhase::Release);
                    drop(prepared);
                    continue;
                }
                // A growth refused under this cluster, which waited on it.
                match self.growth.take_refusal(cluster_id) {
                    Some(super::growth::GrowthRefusal::DeviceLimit) => {
                        outcome.refused.push(cluster_id);
                        self.meter.enter(ShDrainPhase::Release);
                        drop(prepared);
                        continue;
                    }
                    Some(super::growth::GrowthRefusal::WholeMap(_)) => {
                        outcome.whole_map_refused.push(cluster_id);
                        self.meter.enter(ShDrainPhase::Release);
                        drop(prepared);
                        continue;
                    }
                    None => {}
                }
                // An optional placement still at the fit, opened earlier
                // this drain, yields to mandatory work that can place.
                if self
                    .open_placement_cluster()
                    .is_some_and(|open| open != cluster_id)
                {
                    self.yield_placement_to(gpu.as_deref_mut(), &prepared, &admission)?;
                }
                // An open placement goes first; a growth's waiter waits for
                // its swap, and through the drain that swaps; and a growth
                // asked this drain holds the pool from the ask. Each waits
                // untried.
                if self
                    .open_placement_cluster()
                    .is_some_and(|open| open != cluster_id)
                    || self.growth.is_waiter(cluster_id)
                    || self.growth.holds_pool()
                {
                    if charged {
                        self.growth.untried(cluster_id);
                    }
                    outcome.waiting_blocked.push(cluster_id);
                    outcome.waiting.push(prepared);
                    continue;
                }
                let admitted = self.install_admitted(
                    gpu.as_deref_mut(),
                    &prepared,
                    &mut admission,
                    departures,
                    outcome,
                );
                self.meter.placement.step(PlacementStep::Other);
                match admitted {
                    Ok(Admit::Placed(placement)) => {
                        outcome.placed.push(cluster_id);
                        self.meter
                            .count_placement(prepared.chunk.bytes.len() as u64);
                        self.meter
                            .placement
                            .count_placed(prepared.chunk.bytes.len());
                        // Victims for a later install may leave before the
                        // drain ends; the peak is after each one is placed.
                        self.observe_pool_high_water();
                        self.send_install(gpu.as_deref_mut(), *placement, prepared.chunk)?;
                        continue;
                    }
                    Ok(Admit::Waiting) => {
                        outcome.waiting.push(prepared);
                        continue;
                    }
                    // An undo or another cluster's open placement held it
                    // back before it tried.
                    Ok(Admit::Blocked) => {
                        if charged {
                            self.growth.untried(cluster_id);
                        }
                        outcome.waiting_blocked.push(cluster_id);
                        outcome.waiting.push(prepared);
                        continue;
                    }
                    // A growth transaction may be blocked behind its one
                    // retiring generation. Keep the ready payload/permit in
                    // the outcome rather than treating capacity pressure as a
                    // malformed completion or silently losing visible
                    // lighting.
                    Err(error) if error.is_retryable_retirement_pressure() => {
                        self.growth.defer_behind_retirement(cluster_id);
                        outcome.deferred.push(prepared);
                        continue;
                    }
                    // Its room lies past the pool's size: it waits for a
                    // growth's swap, a counted miss. An ask the drain
                    // deferred (`ask_growth`) returns blocked, holding
                    // nothing, and asks again next drain; a charged waiter's
                    // ask spends its charge, so the waiters still untried go
                    // ahead of it and its ask is not deferred for ever.
                    Err(ShResidencyDrainError::GrowthWait) => {
                        if self.growth.take_ask_deferred() {
                            outcome.waiting_blocked.push(cluster_id);
                            if charged {
                                outcome.charge_spent.push(cluster_id);
                            }
                        }
                        outcome.waiting.push(prepared);
                        continue;
                    }
                    Err(ShResidencyDrainError::GpuDeviceLimit { .. }) => {
                        outcome.refused.push(cluster_id);
                    }
                    Err(ShResidencyDrainError::PoolAtWholeMap { family }) => {
                        self.warn_whole_map_refusal(family, cluster_id);
                        outcome.whole_map_refused.push(cluster_id);
                    }
                    Err(ShResidencyDrainError::PoolShortfall) => {
                        outcome.pool_refused.push(cluster_id);
                    }
                    Err(error) => return Err(error),
                }
                // The payload's bytes free here, on the frame thread.
                self.meter.enter(ShDrainPhase::Release);
                drop(prepared);
            }
            Ok(())
        })();
        let grew_pool = self.pool_growth_events() != growth_events_before;
        self.install_cpu.record_drain(started.elapsed(), grew_pool);
        result
    }

    /// The open placement ends here, undone, when its cluster rides no
    /// hand-off this drain (it left the targets or the controller dropped
    /// it), or when it was making room as mandatory work and is mandatory no
    /// more: the room it made returns to the pool, and its journal, at the
    /// fit, holds nothing to undo. (The controller keeps any other open
    /// placement's cluster riding while it stays a target, whatever its
    /// class, so it is never undone and begun again for being left out of an
    /// offer: `ShDrainOutcome::open_placement`.)
    fn release_unheld_placement(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        ready: &[PreparedShCluster],
        admission: &PoolAdmission,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(open) = self.open_placement.as_ref() else {
            return Ok(());
        };
        let cluster_id = open.cluster_id;
        let rides = ready
            .iter()
            .any(|prepared| prepared.chunk.cluster_id == cluster_id);
        let demoted = open.holds_mandatory_room() && !admission.is_mandatory(cluster_id);
        if !rides || demoted {
            let open = self.open_placement.take().expect("checked open");
            return self.abandon_placement(open, gpu);
        }
        Ok(())
    }

    fn pool_growth_events(&self) -> u64 {
        self.gpu.as_ref().map_or(0, |gpu| gpu.growth.events)
    }

    pub(super) fn validate_batch_contract(
        &self,
        batch: &ShDrainBatch,
    ) -> Result<(), ShResidencyDrainError> {
        batch
            .validate_contract(self.cluster_count, self.content_tag)
            .map_err(|error| ShResidencyDrainError::InvalidBatch(error.to_string()))
    }

    /// Apply a batch's target transition: a new generation drops the old
    /// session's requests and begins its clear (`session_clear.rs`).
    /// `mover_channel` is `None` only for a state without GPU pools (tests).
    pub(super) fn apply_targets(
        &mut self,
        batch: &ShDrainBatch,
        mover_channel: Option<&mut crate::render::mover_channel::MoverChannelResources>,
    ) -> Result<(), ShResidencyDrainError> {
        let (new_generation, next_targets) = self.plan_target_transition(batch)?;
        if new_generation {
            // Nothing of the old session lands in the new one, and this
            // drain waits on none of it: a clear it replaces included. Its
            // open eviction, placement and promotion end with it: the clear
            // resets every mirror they touched. A pool still in the state a
            // clear leaves (a level's first generation) needs no clear.
            let handed_back = self.reset_stream();
            let mut mover_channel = mover_channel;
            if let Some(mover_channel) = mover_channel.as_deref_mut() {
                mover_channel.hand_back_cells(&handed_back);
            }
            self.reset_growth();
            self.open_eviction = None;
            self.open_placement = None;
            self.open_undos.clear();
            self.promotion_cursor = None;
            self.hold_uncomposed_over_clear();
            let resume = self.meter.pin(ShDrainPhase::Targets);
            let begun = self.begin_session_clear(mover_channel);
            self.meter.unpin(resume);
            begun?;
            self.generation = batch.generation;
            self.generation_has_reset = false;
        }
        let old_targets = std::mem::replace(&mut self.targets, next_targets);
        if new_generation {
            // A reset's old set can be the level's every cluster: it drops
            // on the stream thread.
            self.discard_on_stream(old_targets);
        }
        // This is a generation-scoped latch, not a property of each delta.
        // Ordinary subsequent target deltas must remain valid after the one
        // accepted reset established the generation.
        if batch.target_reset.is_some() {
            self.generation_has_reset = true;
        }
        Ok(())
    }

    /// Validate an entire controller target transition without mutating
    /// renderer CPU/GPU state. Keeping this pure planning seam makes a bad
    /// reset/delta batch incapable of tearing down a live session.
    pub(super) fn plan_target_transition(
        &self,
        batch: &ShDrainBatch,
    ) -> Result<(bool, BTreeSet<u32>), ShResidencyDrainError> {
        let new_generation = validate_generation_transition(
            self.generation,
            batch.generation,
            batch.target_reset.is_some(),
        )?;
        if !new_generation && !self.generation_has_reset {
            return Err(ShResidencyDrainError::InvalidTargetResetLifecycle);
        }
        // Validate and derive the complete next target set first. A malformed
        // reset or delta must never clear a valid live generation or apply a
        // prefix of a same-generation target update.
        let mut next_targets = self.targets.clone();
        if let Some(words) = &batch.target_reset {
            let expected_words = self.cluster_count.div_ceil(64) as usize;
            if words.len() != expected_words {
                return Err(ShResidencyDrainError::InvalidTargetBitset);
            }
            let mut reset = BTreeSet::new();
            for cluster_id in 0..self.cluster_count {
                if words[cluster_id as usize / 64] & (1u64 << (cluster_id % 64)) != 0 {
                    reset.insert(cluster_id);
                }
            }
            if !self.cluster_count.is_multiple_of(64)
                && words
                    .last()
                    .is_some_and(|word| *word >> (self.cluster_count % 64) != 0)
            {
                return Err(ShResidencyDrainError::InvalidTargetBitset);
            }
            next_targets = reset;
        }
        for &cluster_id in &batch.target_remove {
            self.validate_cluster_id(cluster_id)?;
            if batch.target_add.binary_search(&cluster_id).is_ok() {
                return Err(ShResidencyDrainError::DuplicateTargetDelta(cluster_id));
            }
            next_targets.remove(&cluster_id);
        }
        for &cluster_id in &batch.target_add {
            self.validate_cluster_id(cluster_id)?;
            next_targets.insert(cluster_id);
        }
        Ok((new_generation, next_targets))
    }

    pub(super) fn validate_cluster_id(&self, cluster_id: u32) -> Result<(), ShResidencyDrainError> {
        if cluster_id >= self.cluster_count {
            return Err(ShResidencyDrainError::TargetOutOfRange(cluster_id));
        }
        Ok(())
    }

    /// While a replacement clear is out: a ready cluster the drain would
    /// drop is dropped as ever; every other waits, untried and uncharged,
    /// riding the next hand-off.
    pub(super) fn wait_on_session_clear(
        &mut self,
        ready: Vec<PreparedShCluster>,
        outcome: &mut ShDrainOutcome,
    ) {
        for prepared in ready {
            let cluster_id = prepared.chunk.cluster_id;
            if prepared.generation != self.generation
                || prepared.content_tag != self.content_tag
                || !self.targets.contains(&cluster_id)
            {
                outcome.dropped.push(cluster_id);
                continue;
            }
            outcome.waiting_blocked.push(cluster_id);
            outcome.waiting.push(prepared);
        }
    }
}
