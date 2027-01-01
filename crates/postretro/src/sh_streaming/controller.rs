//! The SH residency controller: per-cluster state and the ledgers its
//! targeting, drain, lifecycle and outcome modules share.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Bounded SH pool)

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use postretro_level_loader::{
    PreparedShCluster, PrlLoadError, ShDrainBatch, ShDrainOutcome, ShStreamManifest,
};
use thiserror::Error;

use super::budget::CpuPhaseLedger;
use super::generation::{GenerationClock, ProcessGenerationClock};
use super::reach::ShReach;
use super::topology::PlannerTopology;
use crate::streaming::cluster_hints::ClusterHints;
use crate::streaming::drain_budget::DrainClass;

#[path = "beside.rs"]
mod beside;
#[path = "classes.rs"]
mod classes;
#[path = "drain.rs"]
mod drain;
#[path = "failure.rs"]
mod failure;
#[path = "hold.rs"]
mod hold;
#[path = "in_hand.rs"]
mod in_hand;
#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "misses.rs"]
mod misses;
#[path = "outcome.rs"]
mod outcome;
#[path = "pressure.rs"]
mod pressure;
#[path = "report.rs"]
mod report;
#[path = "target_index.rs"]
mod target_index;
#[path = "targeting.rs"]
mod targeting;
#[cfg(test)]
#[path = "targeting_reference.rs"]
mod targeting_reference;
#[path = "waits.rs"]
mod waits;

use classes::{TargetClass, TargetDirective};
pub(crate) use drain::OfferedShDrain;
use failure::{FailureCause, FailureState};
pub(crate) use report::{ShResidencyControllerSnapshot, ShResidencyCounters, ShStreamFacts};
pub(crate) use target_index::WorkerTargets;

pub(crate) const HYSTERESIS_SECONDS: f64 = 2.0;
/// A permit covers one cluster from request until install, drop, or failure.
pub(crate) const MAX_STREAM_PERMITS: usize = 8;
/// Optional requests stop once this many permits are held, so the band can
/// never hold every permit and delay fresh mandatory work behind it.
pub(crate) const MAX_OPTIONAL_STREAM_PERMITS: usize = MAX_STREAM_PERMITS / 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ClusterResidencyState {
    Absent,
    Queued,
    Ready,
    /// The renderer placed it and its writes are out on the stream: it keeps
    /// its permit and ready charge until they land.
    Placed,
    InstalledUncomposed,
    Sampleable,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ShDrainAdmission {
    Ready,
    DroppedStale,
    DroppedNotTargeted,
    DroppedDuplicate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ShClusterRequest {
    pub(crate) generation: u64,
    pub(crate) content_tag: [u8; 32],
    pub(crate) cluster_id: u32,
    pub(crate) chunk_hash: [u8; 32],
    /// The cluster's class on the shared drain scale when requested. Its
    /// read and decode follow the cluster's live class once the session
    /// publishes targets; this is the fallback until then.
    pub(crate) class: DrainClass,
}

impl ShClusterRequest {
    /// Requested in the mandatory tier (`Visible`, `Pinned` or `Lead`).
    #[cfg(test)]
    pub(crate) const fn mandatory(&self) -> bool {
        matches!(
            self.class.tier(),
            crate::streaming::request::ReadTier::Mandatory
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SyncReadResult {
    NoTargetReady,
    Prepared(u32),
}

#[derive(Debug, Error)]
pub(crate) enum ShResidencyControllerError {
    #[error("SH streaming residency generation is exhausted")]
    GenerationExhausted,
    #[error("SH streaming planner has no retained manifest for synchronous reads")]
    MissingManifest,
    #[error("SH streaming planner time must be finite, nonnegative, and monotonic")]
    InvalidMonotonicTime,
    #[error("SH streaming planner topology is invalid: {0}")]
    InvalidTopology(String),
    #[error("SH streaming accounting overflow while charging {0}")]
    AccountingOverflow(&'static str),
    #[error("SH streaming accounting underflow while releasing {0}")]
    AccountingUnderflow(&'static str),
    #[error("SH streaming drain outcome is invalid: {0}")]
    InvalidDrainOutcome(String),
    #[error("SH streaming synchronous chunk read failed: {0}")]
    SourceRead(#[source] PrlLoadError),
}

#[derive(Debug, Clone)]
struct ClusterState {
    state: ClusterResidencyState,
    /// When it was last drawn as a target, and last targeted in a class other
    /// than Hysteresis: `last_visible` and `last_target` hold the time of the
    /// last target update that saw it, read only while it is not seen now
    /// (`visible_live`, `target_live`). See `target_index::Seen`.
    last_visible: target_index::Seen,
    last_target: target_index::Seen,
    visible_live: bool,
    target_live: bool,
    hysteresis_started_at: Option<f64>,
    class: Option<TargetClass>,
    effective_priority: u32,
    suppressed: bool,
    failure: Option<FailureState>,
    /// Evicted since its last read: the next request is a re-read.
    evicted: bool,
    /// Ready, and the in-hand cap held it out of the latest hand-off, as an
    /// offer or a rider (`in_hand.rs`).
    cap_held: bool,
    /// Ready, and returned by the renderer to wait: its placement is open,
    /// its room is being made, or it waits on one that is or on a growth; or
    /// a replacement clear is out and the in-hand cap leaves it room. It is
    /// offered to no admission and rides each hand-off the cap leaves it
    /// room in, ahead of admitted work, uncharged (`waits.rs`), except a
    /// growth's charged waiter, which is offered and charged.
    waiting: bool,
    /// It waited as mandatory work: should it stop being mandatory, it
    /// leaves the wait and is offered and charged as optional work.
    waiting_mandatory: bool,
    /// It returned to wait as mandatory work after its own try in the last
    /// drain, not held back before it: its room is being made (an open
    /// placement the renderer does not name,
    /// `ShDrainOutcome::open_placement`), or it has just asked or joined a
    /// growth, which from the next drain holds it back before its try and
    /// so ends this. While set and mandatory, it rides every hand-off.
    waiting_tried: bool,
    /// Ready while the renderer holds its pool for a growth's sizing: no
    /// hand-off carries it, and its miss counts in the wait's bucket.
    sizing_held: bool,
    /// It waited on a growth that has swapped and is still mandatory:
    /// charged in every drain until placed, ahead of other SH items of its
    /// class (`waits.rs`). It leaves the charged set the first drain its own
    /// try fails to place it, or once it stops being mandatory.
    growth_charged: bool,
    /// Waiting, and the renderer's one open placement is its: it rides
    /// every hand-off while it stays a target, whatever its class, so its
    /// part-taken records are never undone and begun again for being left
    /// out of an offer.
    placing: bool,
    /// Sampleable no more: the renderer's eviction limit stopped its
    /// eviction part-way. It finishes leaving whatever its targets do, and
    /// is confirmed in a later drain.
    evicting: bool,
    /// Its place in the per-drain orderings (`target_index.rs`).
    indexed: target_index::Indexed,
}

impl Default for ClusterState {
    fn default() -> Self {
        Self {
            state: ClusterResidencyState::Absent,
            last_visible: target_index::Seen::Never,
            last_target: target_index::Seen::Never,
            visible_live: false,
            target_live: false,
            hysteresis_started_at: None,
            class: None,
            effective_priority: 0,
            suppressed: false,
            failure: None,
            evicted: false,
            cap_held: false,
            waiting: false,
            waiting_mandatory: false,
            waiting_tried: false,
            sizing_held: false,
            growth_charged: false,
            placing: false,
            evicting: false,
            indexed: target_index::Indexed::default(),
        }
    }
}

impl ClusterState {
    /// Leaving the ready phase, or entering it with a fresh payload: no wait,
    /// charge or placement an earlier pass through it set still applies.
    fn clear_ready_flags(&mut self) {
        self.cap_held = false;
        self.waiting = false;
        self.waiting_mandatory = false;
        self.waiting_tried = false;
        self.sizing_held = false;
        self.growth_charged = false;
        self.placing = false;
    }
}

#[derive(Debug)]
struct ReadyCluster {
    prepared: PreparedShCluster,
    byte_charge: u64,
}

/// A streamed level's planner topology: derived from its manifest and id-49
/// hints once per load, checked there, and handed to the controller that
/// the level's streaming session builds. Pure CPU and `Send`, so load prep
/// derives it off the main thread after the parse installs the manifest's
/// cluster topology.
#[derive(Debug)]
pub(crate) struct ShLevelTopology {
    topology: PlannerTopology,
}

impl ShLevelTopology {
    /// Every planner-topology check on the level's data. Reads the
    /// manifest's cluster adjacency and seam portals, which the parse
    /// installs last: call only on a completed parse's manifest.
    pub(crate) fn decode(
        manifest: &ShStreamManifest,
        hints: Arc<ClusterHints>,
    ) -> Result<Self, ShResidencyControllerError> {
        Ok(Self {
            topology: PlannerTopology::from_manifest(manifest, hints)?,
        })
    }

    /// A summary for equivalence tests: every derived table.
    #[cfg(test)]
    pub(crate) fn summary(&self) -> String {
        format!("{:?}", self.topology)
    }

    /// Drop the last cluster's chunk hash, so the controller refuses the
    /// topology (its tables' lengths disagree): a stand-in for a rejection
    /// no checked level provokes.
    #[cfg(test)]
    pub(crate) fn break_for_tests(&mut self) {
        self.topology.chunk_hashes.pop();
    }
}

/// Session-local SH policy. It has no renderer or wgpu types: a renderer sees
/// only the loader-owned `ShDrainBatch`, then returns `ShDrainOutcome`.
#[derive(Debug)]
pub(crate) struct ShResidencyController {
    manifest: Option<Arc<ShStreamManifest>>,
    topology: PlannerTopology,
    /// The level's reach from the cell-demand stage; recomputed only when
    /// the camera cell or L changes.
    reach: ShReach,
    generation: u64,
    content_tag: [u8; 32],
    states: Vec<ClusterState>,
    targets: BTreeSet<u32>,
    last_horizon: BTreeSet<u32>,
    last_seam_warm: BTreeSet<u32>,
    horizon_revision: u64,
    last_time: Option<f64>,
    needs_target_reset: bool,
    /// The per-drain orderings and what the target update reads to stay
    /// bounded by change.
    index: target_index::TargetIndex,
    /// Tests: the targets the renderer was last told, to check the hand-off's
    /// deltas.
    #[cfg(test)]
    sent_targets: BTreeSet<u32>,
    ready: BTreeMap<u32, ReadyCluster>,
    /// Placed clusters whose writes are out: what the in-hand cap counts.
    placed: BTreeMap<u32, in_hand::PlacedCluster>,
    /// Clusters whose eviction a limit stopped part-way, until a drain
    /// confirms it, each with whether the hand-off named it a departure.
    /// Bounded by what the eviction limit leaves open.
    part_evicted: BTreeMap<u32, bool>,
    /// Outcomes applied: the controller's drain count.
    drains: u64,
    /// Clusters in the stream wait, by the drain whose outcome first found
    /// them there.
    stream_waits: BTreeMap<u32, u64>,
    /// Those of a mandatory class now, by the drain whose outcome first
    /// found them mandatory in the wait: a turn optional ends the entry.
    mandatory_waits: BTreeMap<u32, u64>,
    /// Mandatory targets whose stream wait broke off on their way back to
    /// the stream, with both starts, until they wait again or stop being
    /// mandatory.
    paused_waits: BTreeMap<u32, in_hand::PausedWait>,
    stream_facts: ShStreamFacts,
    in_drain: BTreeMap<u32, u64>,
    /// Ready clusters admitted by a drain that did not run, in admission
    /// order: charged once already, they ride the next drain that runs, and
    /// nothing is offered before it.
    parked: Vec<u32>,
    /// How many departures this drain's hand-off named, `None` when it
    /// named none: each is the departure order's member at the hand-off.
    departures_requested: Option<usize>,
    /// This drain's hand-off named the victim order. Evicted victims yield
    /// until the horizon changes; departures have no such wait.
    victims_requested: bool,
    /// The latest outcome's report that every pool holds the whole map and
    /// has never released a range: the next drain evicts nothing.
    pool_holds_whole_map: bool,
    /// The latest outcome's report that the renderer is still clearing the
    /// pool a previous controller left (a replacement clear): nothing of
    /// this generation places until it lands, and the settle waits on it.
    renderer_clearing: bool,
    /// The latest outcome's report that a held set's sampled rows are behind
    /// their storage: the settle waits until a held frame composed them.
    renderer_composing: bool,
    /// The latest outcome's report that the renderer holds its pool while
    /// the stream thread sizes a growth: the next hand-off carries no ready
    /// cluster.
    renderer_sizing: bool,
    /// The latest outcome's report that a shrink found no room below the
    /// pool's new size: the next hand-off names the capacity victims, mandatory
    /// work ready or not.
    renderer_wants_victims: bool,
    permits_in_use: usize,
    cpu: CpuPhaseLedger,
    /// The host row for `cpu.ready`: decoded chunks the controller holds
    /// until a drain installs or drops them. Moved wherever that phase moves.
    ready_row: postretro_memory::HostRow,
    /// Each drawn cluster's open miss episode, by the bucket it counts in.
    open_misses: BTreeMap<u32, misses::MissCause>,
    /// Clusters the frame draws for its mirror alone, while the mirror's cells
    /// are an optional demand; and those of them with an open miss episode.
    mirror_only: BTreeSet<u32>,
    open_mirror_misses: BTreeSet<u32>,
    /// Mirror clusters optional residents left for since the horizon changed.
    mirror_made_room: BTreeSet<u32>,
    /// Clusters this frame's drain made sampleable, after its misses counted.
    sampleable_this_frame: Vec<u32>,
    /// Clusters this frame draws that its targets do not name: a mirror's, on
    /// a path whose `visible` leaves them out. No capacity victim comes from
    /// here, for the frame still draws them.
    drawn_outside_targets: BTreeSet<u32>,
    /// Targets have been derived from a view at least once. Until then an
    /// empty target set means "not yet asked", not "nothing to hold".
    demand_updated: bool,
    /// Settling and capture's preload: the frame waits on its whole view, so
    /// every path demands what it draws, and no frame is presented, so no
    /// visible miss is counted.
    full_demand: bool,
    /// The level streams beside the running one (`beside.rs`).
    beside: bool,
    hold: hold::HoldState,
    counters: ShResidencyCounters,
    /// The latest target update's drawn, not-Sampleable clusters by cause,
    /// classified every frame rather than once per episode: the walk
    /// measurement's per-frame tally, in cluster-frames.
    #[cfg(test)]
    latest_update_miss_frames: postretro_renderer::ShMissBuckets,
}

impl ShResidencyController {
    /// `hints` is the level's id 49, decoded once at level scope for every
    /// resource. The reach arrives each frame from the cell-demand stage.
    pub(crate) fn new(
        manifest: Arc<ShStreamManifest>,
        hints: Arc<ClusterHints>,
    ) -> Result<Self, ShResidencyControllerError> {
        Self::with_clock(manifest, hints, &ProcessGenerationClock)
    }

    pub(crate) fn with_clock(
        manifest: Arc<ShStreamManifest>,
        hints: Arc<ClusterHints>,
        clock: &impl GenerationClock,
    ) -> Result<Self, ShResidencyControllerError> {
        let topology = ShLevelTopology::decode(&manifest, hints)?;
        Self::from_parts(Some(manifest), topology.topology, clock)
    }

    /// A controller over a topology the level's load already derived (see
    /// [`ShLevelTopology::decode`]), for the same `manifest`. Fails only on
    /// what is not level data: the generation clock.
    pub(crate) fn with_topology(
        manifest: Arc<ShStreamManifest>,
        topology: ShLevelTopology,
    ) -> Result<Self, ShResidencyControllerError> {
        Self::from_parts(Some(manifest), topology.topology, &ProcessGenerationClock)
    }

    fn from_parts(
        manifest: Option<Arc<ShStreamManifest>>,
        topology: PlannerTopology,
        clock: &impl GenerationClock,
    ) -> Result<Self, ShResidencyControllerError> {
        let generation = clock
            .take_generation()
            .filter(|&generation| generation != 0)
            .ok_or(ShResidencyControllerError::GenerationExhausted)?;
        let cluster_count = topology.cluster_count();
        if topology.encoded_chunk_bytes.len() != cluster_count
            || topology.chunk_hashes.len() != cluster_count
        {
            return Err(ShResidencyControllerError::InvalidTopology(
                "planner topology lengths disagree".into(),
            ));
        }
        let content_tag = manifest
            .as_ref()
            .map_or([0; 32], |manifest| manifest.content_tag());
        let index = target_index::TargetIndex::new(&topology);
        Ok(Self {
            manifest,
            topology,
            reach: ShReach::default(),
            generation,
            content_tag,
            states: vec![ClusterState::default(); cluster_count],
            targets: BTreeSet::new(),
            last_horizon: BTreeSet::new(),
            last_seam_warm: BTreeSet::new(),
            horizon_revision: 0,
            last_time: None,
            needs_target_reset: true,
            index,
            #[cfg(test)]
            sent_targets: BTreeSet::new(),
            ready: BTreeMap::new(),
            placed: BTreeMap::new(),
            part_evicted: BTreeMap::new(),
            drains: 0,
            stream_waits: BTreeMap::new(),
            mandatory_waits: BTreeMap::new(),
            paused_waits: BTreeMap::new(),
            stream_facts: ShStreamFacts::default(),
            in_drain: BTreeMap::new(),
            parked: Vec::new(),
            departures_requested: None,
            victims_requested: false,
            pool_holds_whole_map: false,
            renderer_clearing: false,
            renderer_composing: false,
            renderer_sizing: false,
            renderer_wants_victims: false,
            permits_in_use: 0,
            cpu: CpuPhaseLedger::default(),
            ready_row: postretro_memory::HostRow::new("sh streaming", "ready payloads"),
            open_misses: BTreeMap::new(),
            mirror_only: BTreeSet::new(),
            open_mirror_misses: BTreeSet::new(),
            mirror_made_room: BTreeSet::new(),
            sampleable_this_frame: Vec::new(),
            drawn_outside_targets: BTreeSet::new(),
            demand_updated: false,
            full_demand: false,
            beside: false,
            hold: hold::HoldState::default(),
            counters: ShResidencyCounters::default(),
            #[cfg(test)]
            latest_update_miss_frames: postretro_renderer::ShMissBuckets::default(),
        })
    }

    #[cfg(test)]
    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    #[cfg(test)]
    pub(crate) fn content_tag(&self) -> [u8; 32] {
        self.content_tag
    }

    #[cfg(test)]
    pub(crate) fn cpu(&self) -> CpuPhaseLedger {
        self.cpu
    }

    #[cfg(test)]
    pub(crate) fn ready_row(&self) -> &postretro_memory::HostRow {
        &self.ready_row
    }

    #[cfg(test)]
    pub(crate) fn state(&self, cluster_id: u32) -> Option<ClusterResidencyState> {
        self.states
            .get(cluster_id as usize)
            .map(|state| state.state)
    }

    #[cfg(test)]
    pub(crate) fn is_targeted(&self, cluster_id: u32) -> bool {
        self.targets.contains(&cluster_id)
    }

    /// The current target set.
    #[cfg(test)]
    pub(crate) fn targets(&self) -> &BTreeSet<u32> {
        &self.targets
    }

    /// Every target with its class on the shared drain scale, published
    /// with the target set so a queued read or decode follows its cluster's
    /// live class. Every target has a class; membership never depends on it.
    pub(crate) fn target_classes(&self) -> impl Iterator<Item = (u32, DrainClass)> + '_ {
        self.targets.iter().map(|&cluster_id| {
            let class = self.states[cluster_id as usize].class;
            debug_assert!(class.is_some(), "target {cluster_id} has a class");
            // Hysteresis, the least urgent targeted class, should a target
            // ever lack one: it never displaces another target's work.
            let class = class.map_or(DrainClass::Hysteresis, TargetClass::drain_class);
            (cluster_id, class)
        })
    }

    /// While true (Settling, capture's preload), every path demands what it
    /// draws as Visible, so no frame holds and a level never starts dark.
    /// Target updates count no visible miss and leave the per-episode record
    /// alone, so the commit frame counts fresh.
    pub(crate) fn set_full_demand(&mut self, full_demand: bool) {
        self.full_demand = full_demand;
    }

    /// Settle-set targets (the mandatory tier: Visible, Pinned and Lead) not
    /// yet Sampleable, as of the latest target update. `None` before the
    /// first update: the controller has not been asked for a view yet. A
    /// failed target stays unsettled; the settle timeout bounds it.
    /// A replacement clear the renderer has not finished counts as one more:
    /// A settled level draws its first frame with the clear complete, even with no
    /// settle target. So does a held level's compose while it is behind its
    /// storage, which that frame would otherwise catch up on.
    pub(crate) fn unsettled_targets(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            self.targets
                .iter()
                .filter(|&&cluster_id| {
                    let state = &self.states[cluster_id as usize];
                    state.class.is_some_and(TargetClass::is_settle_target)
                        && (state.state != ClusterResidencyState::Sampleable || state.evicting)
                })
                .count()
                + usize::from(self.renderer_clearing)
                + usize::from(self.renderer_composing)
        })
    }

    /// The settle set's size: every settle-set target, Sampleable or not, as
    /// of the latest target update; `None` before the first. The Settling
    /// log reports its peak.
    pub(crate) fn settle_set_targets(&self) -> Option<usize> {
        self.demand_updated.then(|| {
            self.targets
                .iter()
                .filter(|&&cluster_id| {
                    self.states[cluster_id as usize]
                        .class
                        .is_some_and(TargetClass::is_settle_target)
                })
                .count()
        })
    }

    /// True only when every current target, optional classes included, has
    /// crossed the renderer-confirmed one-frame compose boundary.
    #[cfg(test)]
    pub(crate) fn all_targets_sampleable(&self) -> bool {
        self.targets.iter().all(|&cluster_id| {
            self.states
                .get(cluster_id as usize)
                .is_some_and(|state| state.state == ClusterResidencyState::Sampleable)
        })
    }

    #[cfg(test)]
    pub(crate) fn permits_in_use(&self) -> usize {
        self.permits_in_use
    }

    fn increment_counter(
        counter: &mut u64,
        label: &'static str,
    ) -> Result<(), ShResidencyControllerError> {
        Self::add_to_counter(counter, 1, label)
    }

    fn add_to_counter(
        counter: &mut u64,
        amount: u64,
        label: &'static str,
    ) -> Result<(), ShResidencyControllerError> {
        *counter = counter
            .checked_add(amount)
            .ok_or(ShResidencyControllerError::AccountingOverflow(label))?;
        Ok(())
    }

    /// A cluster's reach lead; clusters outside the reach rank farthest.
    fn reach_lead(&self, cluster_id: u32) -> u32 {
        self.reach.lead_of(cluster_id)
    }

    fn request_permit_limit(&self, cluster_id: u32) -> usize {
        if self.states[cluster_id as usize]
            .class
            .is_some_and(TargetClass::is_mandatory)
        {
            MAX_STREAM_PERMITS
        } else {
            MAX_OPTIONAL_STREAM_PERMITS
        }
    }

    fn release_ready_charge(&mut self, bytes: u64) -> Result<(), ShResidencyControllerError> {
        self.cpu.ready.remove(bytes, "ready bytes")?;
        self.ready_row.set_reserved(self.cpu.ready.current_bytes);
        Ok(())
    }

    fn release_permit(&mut self) -> Result<(), ShResidencyControllerError> {
        self.permits_in_use = self.permits_in_use.checked_sub(1).ok_or(
            ShResidencyControllerError::AccountingUnderflow("stream permits"),
        )?;
        Ok(())
    }

    /// Test controllers carry no reach until a test passes a demand frame to
    /// `update_targets`.
    #[cfg(test)]
    fn for_test(
        topology: PlannerTopology,
        clock: &impl GenerationClock,
    ) -> Result<Self, ShResidencyControllerError> {
        Self::from_parts(None, topology, clock)
    }
}

#[cfg(test)]
#[path = "controller_capacity_tests.rs"]
mod capacity_tests;
#[cfg(test)]
#[path = "controller_reach_and_budget_tests.rs"]
mod reach_and_budget_tests;
#[cfg(test)]
#[path = "controller_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "controller_trace_tests.rs"]
mod trace_tests;

#[cfg(test)]
#[path = "controller_refusal_tests.rs"]
mod refusal_tests;

#[cfg(test)]
#[path = "controller_planar_tests.rs"]
mod planar_tests;

#[cfg(test)]
#[path = "controller_optional_mirror_tests.rs"]
mod optional_mirror_tests;

#[cfg(test)]
#[path = "controller_hold_tests.rs"]
mod hold_tests;

#[cfg(test)]
#[path = "controller_stream_tests.rs"]
mod stream_tests;

#[cfg(test)]
#[path = "controller_in_hand_tests.rs"]
mod in_hand_tests;

#[cfg(test)]
#[path = "controller_in_hand_mix_tests.rs"]
mod in_hand_mix_tests;

#[cfg(test)]
#[path = "controller_beside_tests.rs"]
mod beside_tests;

#[cfg(test)]
#[path = "controller_limit_tests.rs"]
mod limit_tests;

#[cfg(test)]
#[path = "controller_bucket_tests.rs"]
mod bucket_tests;

#[cfg(test)]
#[path = "controller_walk_tests.rs"]
mod walk_tests;

#[cfg(test)]
#[path = "controller_growth_tests.rs"]
mod growth_tests;
