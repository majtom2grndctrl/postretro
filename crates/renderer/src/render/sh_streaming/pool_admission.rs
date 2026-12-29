//! Making room for an install: carried departures first, then (mandatory
//! work only) optional residents, then growth; a refusal only past that.
//! Every eviction draws on the drain's eviction limit.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::collections::BTreeMap;

use super::drain_limits::LimitedStep;
use super::gpu::{DenseGrowthInputs, SparseGrowth};
use super::growth::{warn_dense_outgrown, warn_sparse_outgrown};
use super::install::Placement;
use super::placement::{OpenPlacement, PlaceAdvance, PlacePhase};
use super::placement_split::PlacementStep;
use super::pool_demand::PoolDemand;
use super::requests::WordRequest;
use super::*;

/// One drain's capacity policy, as the controller named it. The renderer knows
/// what a free is worth and the controller knows what may go, so neither has
/// to estimate the other's figures.
#[derive(Debug, Default)]
pub(super) struct PoolAdmission {
    pub(super) mandatory: Vec<u32>,
    /// Consumed across the drain's installs: one pass over the list at most.
    victims: std::vec::IntoIter<u32>,
    /// The controller's in-hand cap kept a ready mandatory cluster out of
    /// this hand-off only because optional placing riders hold room.
    mandatory_cap_held: bool,
}

impl PoolAdmission {
    pub(super) fn new(mandatory: Vec<u32>, victims: Vec<u32>, mandatory_cap_held: bool) -> Self {
        Self {
            mandatory,
            victims: victims.into_iter(),
            mandatory_cap_held,
        }
    }

    pub(super) fn is_mandatory(&self, cluster_id: u32) -> bool {
        self.mandatory.binary_search(&cluster_id).is_ok()
    }

    /// The next named victim that can leave: only a landed install can.
    fn next_victim(&mut self, state: &ShResidencyState) -> Option<u32> {
        self.victims.by_ref().find(|victim| {
            state
                .installed
                .get(victim)
                .is_some_and(|installed| installed.landed)
        })
    }
}

/// The drain's departures in the controller's order, least recently seen
/// first. Each is carried until it is evicted: the first capacity victim of
/// any install, optional or mandatory, then evicted for itself as the limit
/// leaves room once the drain's installs are done.
#[derive(Debug, Default)]
pub(super) struct Departures {
    order: Vec<u32>,
    next: usize,
}

impl Departures {
    pub(super) fn new(order: Vec<u32>) -> Self {
        Self { order, next: 0 }
    }

    /// The next departure still departing: installed, landed and not
    /// re-targeted. One re-targeted before its turn stays resident.
    pub(super) fn next(&mut self, state: &ShResidencyState) -> Option<u32> {
        while let Some(&cluster_id) = self.order.get(self.next) {
            self.next += 1;
            if !state.targets.contains(&cluster_id)
                && state
                    .installed
                    .get(&cluster_id)
                    .is_some_and(|installed| installed.landed)
            {
                return Some(cluster_id);
            }
        }
        None
    }

    /// A departure [`Self::next`] would still return.
    pub(super) fn any_left(&self, state: &ShResidencyState) -> bool {
        self.order[self.next..].iter().any(|cluster_id| {
            !state.targets.contains(cluster_id)
                && state
                    .installed
                    .get(cluster_id)
                    .is_some_and(|installed| installed.landed)
        })
    }
}

/// What an admitted install came to this drain.
pub(super) enum Admit {
    Placed(Box<Placement>),
    /// Its placement is open, or its room is still being made: it waits
    /// with the controller, uncharged, and rides the next hand-off.
    Waiting,
    /// It never tried: an undo the limit stopped, or another cluster's open
    /// placement, holds placement this drain. It waits as `Waiting` does,
    /// named in `ShDrainOutcome::waiting_blocked`.
    Blocked,
}

/// How a walk for room ended.
enum Walk {
    Placed,
    /// The eviction limit stopped it.
    Stopped,
    /// Nothing left to evict.
    Exhausted,
}

impl ShResidencyState {
    /// Place `prepared` as far as the drain's limits let it, making room for
    /// it if it is short: carried departures first, then, for mandatory
    /// work, the controller's victims, then growth. Optional work that the
    /// departures cannot make room for is refused (`PoolShortfall`). Each
    /// victim round's request is sent here, ahead of the placement's own.
    /// The one open placement is this cluster's, or none is open.
    pub(super) fn install_admitted(
        &mut self,
        mut gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
        admission: &mut PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<Admit, ShResidencyDrainError> {
        let cluster_id = prepared.chunk.cluster_id;
        if self.gpu.is_some() && gpu.is_none() {
            return Err(ShResidencyDrainError::GpuCapacity {
                reason: "streamed install requires device handles while GPU pools exist",
            });
        }
        // A part-undone journal still holds storage: nothing places until
        // its undo is done.
        if !self.continue_undos(gpu.as_deref_mut())? {
            // Its own restart's undo is its own placement waiting; anyone
            // else's holds it back untried.
            return Ok(if self.open_placement_cluster() == Some(cluster_id) {
                Admit::Waiting
            } else {
                Admit::Blocked
            });
        }
        let mut open = match self.open_placement.take() {
            Some(open) if open.cluster_id == cluster_id => open,
            Some(other) => {
                self.open_placement = Some(other);
                return Ok(Admit::Blocked);
            }
            None => {
                self.meter.placement.step(PlacementStep::Begin);
                // From here the pool holds more than a clear leaves.
                self.mark_pool_written();
                if let Some(placement) = self.place_if_empty(prepared) {
                    return Ok(Admit::Placed(Box::new(placement)));
                }
                // A chunk the decode workers refused fails here, before it
                // holds the placement or evicts anything: on every level
                // whose chunks carry checks, whatever cells wait this drain,
                // so the same PRL is refused alike in every order.
                if gpu
                    .as_ref()
                    .is_some_and(|gpu| gpu.sh.mover_channel.checks_streamed_chunks())
                {
                    super::mover_cells::check_chunk_verdict(prepared)?;
                }
                let has_dense = self.validate_isolated_atlases(cluster_id, &prepared.chunk)?;
                OpenPlacement::new(prepared, has_dense)
            }
        };
        let mandatory = admission.is_mandatory(cluster_id);
        match self.advance_admission(
            &mut open,
            gpu.as_deref_mut(),
            prepared,
            mandatory,
            admission,
            departures,
            outcome,
        ) {
            Ok(Some(staged)) => {
                self.meter.placement.step(PlacementStep::Commit);
                let journal = std::mem::take(&mut open.journal);
                self.commit_placement(gpu, prepared, staged, journal)
                    .map(|placement| Admit::Placed(Box::new(placement)))
            }
            Ok(None) => {
                open.walked_mandatory |= mandatory && open.walking;
                self.open_placement = Some(open);
                Ok(Admit::Waiting)
            }
            Err(error) => {
                self.abandon_placement(open, gpu)?;
                Err(error)
            }
        }
    }

    /// The open placement yields to mandatory work ready this drain when it
    /// is optional work still at the fit, its journal empty: evictions that
    /// make room for mandatory work go first. It is undone with its walk,
    /// and any room its walk made returns to the pool, so the mandatory
    /// install takes the placement, that room and the eviction limit.
    /// It yields too when the controller's in-hand cap kept mandatory work
    /// out of this hand-off for the room optional placing riders hold:
    /// returned waiting and placing nothing, it frees that room for the next
    /// hand-off. Returns its cluster, which waits with the controller this
    /// drain, uncharged, as any cluster an open placement holds back does.
    pub(super) fn yield_optional_placement(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        ready: &[PreparedShCluster],
        admission: &PoolAdmission,
    ) -> Result<Option<u32>, ShResidencyDrainError> {
        let Some(cluster_id) = self.yielding_placement(admission) else {
            return Ok(None);
        };
        let mandatory_waits = admission.mandatory_cap_held
            || ready.iter().any(|prepared| {
                prepared.chunk.cluster_id != cluster_id
                    && self.mandatory_places_this_drain(prepared, admission)
            });
        if !mandatory_waits {
            return Ok(None);
        }
        let open = self.open_placement.take().expect("checked open");
        self.abandon_placement(open, gpu)?;
        Ok(Some(cluster_id))
    }

    /// [`Self::yield_optional_placement`] mid-drain, for `prepared` as it
    /// meets another cluster's placement: one opened earlier this drain, as
    /// optional work, would otherwise hold mandatory work back a drain. The
    /// yielding cluster already returned waiting. Returns whether it
    /// yielded.
    pub(super) fn yield_placement_to(
        &mut self,
        gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
        admission: &PoolAdmission,
    ) -> Result<bool, ShResidencyDrainError> {
        let Some(cluster_id) = self.yielding_placement(admission) else {
            return Ok(false);
        };
        if cluster_id == prepared.chunk.cluster_id
            || !self.mandatory_places_this_drain(prepared, admission)
        {
            return Ok(false);
        }
        let open = self.open_placement.take().expect("checked open");
        self.abandon_placement(open, gpu)?;
        Ok(true)
    }

    /// The open placement's cluster, when it would yield to mandatory work:
    /// optional, still at the fit, its journal empty, in a drain where
    /// anything can place (no undo out, no sizing hold).
    fn yielding_placement(&self, admission: &PoolAdmission) -> Option<u32> {
        let open = self.open_placement.as_ref()?;
        if open.phase != PlacePhase::Fit
            || !open.journal.is_empty()
            || admission.is_mandatory(open.cluster_id)
            || !self.open_undos.is_empty()
            || self.growth.holds_pool()
        {
            return None;
        }
        Some(open.cluster_id)
    }

    /// `prepared` is mandatory work that can place this drain: a target of
    /// this generation, neither installed, leaving nor waiting on a growth,
    /// with no growth refusal pending, and not deferred behind a generation
    /// still retiring. A yield to anything else undoes a walk for nothing.
    fn mandatory_places_this_drain(
        &self,
        prepared: &PreparedShCluster,
        admission: &PoolAdmission,
    ) -> bool {
        let id = prepared.chunk.cluster_id;
        admission.is_mandatory(id)
            && prepared.generation == self.generation
            && prepared.content_tag == self.content_tag
            && self.targets.contains(&id)
            && !self.installed.contains_key(&id)
            && self.open_eviction_cluster() != Some(id)
            && !self.growth.is_waiter(id)
            && !self.growth.has_refusal(id)
            && !self.growth.retirement_deferred(id)
    }

    #[allow(clippy::too_many_arguments)]
    fn advance_admission(
        &mut self,
        open: &mut OpenPlacement,
        mut gpu: Option<&mut InstallGpu<'_>>,
        prepared: &PreparedShCluster,
        mandatory: bool,
        admission: &mut PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<Option<super::install::StagedInstall>, ShResidencyDrainError> {
        loop {
            match self.advance_placement(open, prepared) {
                Ok(PlaceAdvance::Staged(staged)) => return Ok(Some(*staged)),
                Ok(PlaceAdvance::Open) if open.phase == PlacePhase::Fit => {
                    if !self.fit_or_make_room(
                        open,
                        gpu.as_deref_mut(),
                        mandatory,
                        admission,
                        departures,
                        outcome,
                    )? {
                        return Ok(None);
                    }
                    open.phase = PlacePhase::NodeRefs;
                }
                Ok(PlaceAdvance::Open) => return Ok(None),
                // Storage the fit counted as live left between drains, so
                // the pools came up short at the end: back to the fit, with
                // nothing allocated.
                Err(ShResidencyDrainError::PoolShortfall)
                    if open.phase == PlacePhase::Finish && self.gpu.is_some() =>
                {
                    let journal = std::mem::take(&mut open.journal);
                    self.undo_journal(journal, gpu.as_deref_mut())?;
                    open.restart_allocation();
                    #[cfg(test)]
                    {
                        self.placement_churn.restarts += 1;
                    }
                    // An undo the limit stopped finishes next drain, before
                    // the fit runs again.
                    if !self.open_undos.is_empty() {
                        return Ok(None);
                    }
                }
                Err(error) => return Err(error),
            }
        }
    }

    /// The fit check over the survey's demand; when short, make room.
    /// Returns whether the demand now places.
    fn fit_or_make_room(
        &mut self,
        open: &mut OpenPlacement,
        gpu: Option<&mut InstallGpu<'_>>,
        mandatory: bool,
        admission: &mut PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<bool, ShResidencyDrainError> {
        if self.gpu.is_none() {
            return Ok(true);
        }
        let demand = self.survey_demand(open)?;
        let fit = self.fit_demand(
            open, &demand, gpu, mandatory, admission, departures, outcome,
        );
        open.demand = Some(demand);
        fit
    }

    #[allow(clippy::too_many_arguments)]
    fn fit_demand(
        &mut self,
        open: &mut OpenPlacement,
        demand: &PoolDemand,
        gpu: Option<&mut InstallGpu<'_>>,
        mandatory: bool,
        admission: &mut PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<bool, ShResidencyDrainError> {
        #[cfg(test)]
        if mandatory && !self.grows_whole() && self.growth.short.contains(&open.cluster_id) {
            return Err(self.ask_growth(open.cluster_id, demand, &mut admission.mandatory));
        }
        let placement = self.place(demand)?;
        if self.holds(&placement) {
            return Ok(true);
        }
        let gpu = gpu.ok_or(ShResidencyDrainError::GpuCapacity {
            reason: "streamed capacity admission requires device handles",
        })?;
        // Mandatory work behind a retiring generation waits for it, evicting
        // nothing and starting no growth, however many frames that takes. Its
        // generation was sized to the mandatory tier, so it usually needs
        // neither. Checked on every mandatory fit, not only as a walk
        // begins: a walk begun as optional, or before a growth's swap began
        // a retirement, waits as well once it is mandatory work.
        if mandatory && let Some(family) = self.retirement_wait_for(&placement)? {
            return Err(ShResidencyDrainError::GpuRetirementPressure { family });
        }
        open.walking = true;
        match self.walk_for_room(gpu, demand, mandatory, admission, departures, outcome)? {
            Walk::Placed => Ok(true),
            Walk::Stopped => Ok(false),
            // A growth open past its size, or the ask of one: the install
            // waits for the swap, its open placement ending with nothing
            // held. Capture's synchronous path grows here.
            Walk::Exhausted if mandatory && !self.grows_whole() => {
                Err(self.ask_growth(open.cluster_id, demand, &mut admission.mandatory))
            }
            Walk::Exhausted if mandatory => {
                let resume = self.meter.pin(ShDrainPhase::PoolGrowth);
                let grown = self.grow_to_mandatory_demand(gpu, demand, &admission.mandatory);
                self.meter.unpin(resume);
                grown?;
                let placement = self.place(demand)?;
                if self.holds(&placement) {
                    Ok(true)
                } else {
                    Err(ShResidencyDrainError::GpuCapacity {
                        reason: "streamed pools still lack room after admission",
                    })
                }
            }
            Walk::Exhausted => Err(ShResidencyDrainError::PoolShortfall),
        }
    }

    fn retirement_wait_for(
        &self,
        placement: &super::pool_demand::PoolPlacement,
    ) -> Result<Option<&'static str>, ShResidencyDrainError> {
        let Some(pools) = self.gpu.as_ref() else {
            return Ok(None);
        };
        pools.retirement_wait(
            placement.dense_slots,
            &placement.sparse,
            &self.source_metadata,
        )
    }

    /// Evict until `demand` places, under the eviction limit: carried
    /// departures first, then (mandatory work only) the named victims.
    /// Every zero this asks for is one request, sent here before the caller
    /// sends a placement that reuses the freed ranges: the stream lands them
    /// in that order.
    fn walk_for_room(
        &mut self,
        gpu: &mut InstallGpu<'_>,
        demand: &PoolDemand,
        mandatory: bool,
        admission: &mut PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<Walk, ShResidencyDrainError> {
        let mut request = WordRequest::default();
        let references = gpu.sh.depth_tiles.references();
        let walked = self.walk_victims(
            &mut request,
            references,
            demand,
            mandatory,
            admission,
            departures,
            outcome,
        );
        // The round's victims share one capture; the drain's other
        // evictions are captured apart.
        let staged = self.stage_word_changes(&mut request, references);
        let walked = walked
            .and_then(|walk| staged.map(|()| walk))
            .and_then(|walk| {
                self.flush_mover_releases(&mut request, &mut gpu.sh.mover_channel)
                    .map(|()| walk)
            });
        let sent = self.send_words(
            gpu.device,
            gpu.queue,
            &gpu.sh.mover_channel,
            gpu.sh.depth_tiles.references(),
            request,
        );
        let walk = walked?;
        sent?;
        Ok(walk)
    }

    #[allow(clippy::too_many_arguments)]
    fn walk_victims(
        &mut self,
        request: &mut WordRequest,
        references: &ProbeDepthTileReferences,
        demand: &PoolDemand,
        mandatory: bool,
        admission: &mut PoolAdmission,
        departures: &mut Departures,
        outcome: &mut ShDrainOutcome,
    ) -> Result<Walk, ShResidencyDrainError> {
        // The caller found it short; a victim that frees something asks
        // again.
        let mut check = false;
        loop {
            if check {
                let placement = self.place(demand)?;
                if self.holds(&placement) {
                    return Ok(Walk::Placed);
                }
                check = false;
            }
            if self.open_eviction.is_some() {
                match self.continue_eviction(request, references)? {
                    Some((victim, freed)) => {
                        outcome.evicted.push(victim);
                        check = freed;
                        continue;
                    }
                    None => return Ok(Walk::Stopped),
                }
            }
            if !self.budget.may_continue(LimitedStep::Eviction) {
                return Ok(Walk::Stopped);
            }
            // A victim sharing everything it names frees nothing, yet it goes
            // all the same: it is what keeps the next victim's storage live.
            let next = departures
                .next(self)
                .or_else(|| mandatory.then(|| admission.next_victim(self)).flatten());
            let Some(victim) = next else {
                return Ok(Walk::Exhausted);
            };
            self.start_eviction(victim)?;
        }
    }

    /// Every family's capacity is the whole map and nothing has ever left any
    /// pool, so first-fit from empty has left no hole, and no shrink is about
    /// to take the size away. Eviction has no work here, and without eviction
    /// this stays true. A level reaching the cap any other way reports false
    /// and keeps evicting, because victims are what recover fragmentation.
    pub(super) fn pool_holds_whole_map(&self) -> bool {
        self.gpu
            .as_ref()
            .is_some_and(StreamingGpuPools::holds_whole_map)
            && self.growth.cap().is_none()
            && !self.dense_slots.has_released()
            && !self.sparse_pools.values().any(SparsePool::has_released)
    }

    /// A pool at the whole map holds every node and row if first-fit lets it,
    /// so this refusal means fragmentation stranded free slots. Nothing moves
    /// live storage, so the cluster stays dark until eviction opens a range
    /// that fits. The controller retries one hysteresis window after each
    /// refusal, for as long as the cluster stays a target.
    pub(super) fn warn_whole_map_refusal(&mut self, family: &str, cluster_id: u32) {
        if !std::mem::replace(&mut self.whole_map_refusal_warned, true) {
            log::warn!(
                "[SH streaming] fragmentation refused cluster {cluster_id} at the SH {family} \
                 pool's whole-map cap; surfaces it lights stay black"
            );
        }
    }

    /// Grow once, to the whole targeted mandatory demand: a second growth
    /// would wait behind this one's retirement, and doubling is what overshot
    /// the live set. The device limit and whole map clamp the size, and refuse
    /// only what `demand` itself cannot do without.
    fn grow_to_mandatory_demand(
        &mut self,
        gpu: &mut InstallGpu<'_>,
        demand: &PoolDemand,
        mandatory: &[u32],
    ) -> Result<(), ShResidencyDrainError> {
        let super::growth::GrowthSize { needed, wanted, .. } =
            self.size_growth_here(demand, mandatory)?;
        // Capture's synchronous path lands every request as it is sent, so
        // nothing is out to land first.
        debug_assert!(
            !self.stream_has_out(),
            "a synchronous growth finds nothing out"
        );
        let probe_occlusion_enabled = self.probe_occlusion_enabled();
        let Some(pools) = self.gpu.as_mut() else {
            return Ok(());
        };
        let layers = pools.shape.layers;
        pools.grow_dense(
            needed.dense_slots,
            wanted.dense_slots,
            DenseGrowthInputs {
                device: gpu.device,
                queue: gpu.queue,
                base: &self.base_metadata,
                sources: &self.source_metadata,
                probe_occlusion_enabled,
                sh: gpu.sh,
                selection_weights: gpu.selection_weights,
            },
        )?;
        if pools.shape.layers != layers {
            warn_dense_outgrown(layers, pools.shape.layers);
        }
        let growth: BTreeMap<u32, SparseGrowth> = needed
            .sparse
            .iter()
            .map(|(&section_id, &needed)| {
                let wanted = wanted.sparse.get(&section_id).copied().unwrap_or(needed);
                (section_id, SparseGrowth { needed, wanted })
            })
            .collect();
        let capacity = |pools: &StreamingGpuPools, section_id: u32| {
            (
                pools.sparse_entry_capacity(section_id),
                pools.sparse_tile_f16_capacity(section_id),
            )
        };
        let before: BTreeMap<u32, (u32, u32)> = growth
            .keys()
            .map(|&section_id| (section_id, capacity(pools, section_id)))
            .collect();
        pools.grow_sparse(
            gpu.device,
            gpu.queue,
            &self.base_metadata,
            &self.source_metadata,
            &growth,
            gpu.sh,
            gpu.selection_weights,
        )?;
        for (section_id, before) in before {
            let after = capacity(pools, section_id);
            if after != before {
                warn_sparse_outgrown(section_id, before, after);
            }
        }
        Ok(())
    }
}
