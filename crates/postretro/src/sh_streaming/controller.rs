//! Pure cluster-target policy and the synchronous SH streaming proof gate.
//! See: context/lib/rendering_pipeline.md §4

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

#[path = "drain.rs"]
mod drain;
#[path = "hold.rs"]
mod hold;
#[path = "in_hand.rs"]
mod in_hand;
#[path = "lifecycle.rs"]
mod lifecycle;
#[path = "pressure.rs"]
mod pressure;
#[path = "targeting.rs"]
mod targeting;
#[path = "waits.rs"]
mod waits;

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum TargetClass {
    Visible,
    Pinned,
    /// In the level's id-51 reach within lead L: mandatory, protected from eviction.
    Lead,
    SeamWarm,
    /// In the reach past L, up to the baked maximum: optional.
    Band,
    Hysteresis,
    /// Drawn on a held frame with no other class: resident or on its way. A
    /// target, so no departure takes it, but optional, and the last capacity
    /// victim. Declared last, so every other class outranks it.
    Held,
}

impl TargetClass {
    const fn is_pressure_eligible(self) -> bool {
        matches!(self, Self::SeamWarm | Self::Band)
    }

    /// The optional tier: what yields to mandatory work at real capacity.
    /// Hysteresis goes last, because it is what stops doorway thrash.
    const fn is_optional(self) -> bool {
        !self.is_mandatory()
    }

    /// The mandatory tier: protected from eviction, read before optional work.
    const fn is_mandatory(self) -> bool {
        matches!(self, Self::Visible | Self::Pinned | Self::Lead)
    }

    /// In the set a level entry waits on before its first frame: the
    /// mandatory tier.
    const fn is_settle_target(self) -> bool {
        self.is_mandatory()
    }

    /// The class on the shared drain scale. Order-preserving, so the shared
    /// drain admits SH clusters in SH's own class order.
    const fn drain_class(self) -> DrainClass {
        match self {
            Self::Visible => DrainClass::Visible,
            Self::Pinned => DrainClass::Pinned,
            Self::Lead => DrainClass::Lead,
            Self::SeamWarm => DrainClass::SeamWarm,
            Self::Band => DrainClass::Prefetch,
            Self::Hysteresis | Self::Held => DrainClass::Hysteresis,
        }
    }
}

/// A target's class and priority. Priority only belongs to cold optional
/// work; protected classes intentionally carry zero
/// so authored policy cannot reorder visible, pinned, or retained work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TargetDirective {
    class: TargetClass,
    effective_priority: u32,
}

impl TargetDirective {
    const fn new(class: TargetClass, authored_priority: u32) -> Self {
        Self {
            class,
            effective_priority: if class.is_pressure_eligible() {
                authored_priority
            } else {
                0
            },
        }
    }

    fn supersedes(self, current: Self) -> bool {
        self.class < current.class
            || (self.class == current.class
                && self.class.is_pressure_eligible()
                && self.effective_priority > current.effective_priority)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ShEvictionKey {
    pub(crate) last_visible_time: f64,
    pub(crate) last_target_time: f64,
    pub(crate) cluster_id: u32,
}

/// Cumulative since controller creation, except `last_drain_decoded_bytes`
/// (a gauge) and `max_drain_decoded_bytes` (a high-water mark).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ShResidencyCounters {
    pub(crate) misses: u64,
    /// `misses` by cause; the buckets sum to it.
    pub(crate) miss_buckets: postretro_renderer::ShMissBuckets,
    /// Requests issued for a cluster evicted earlier in the level, whatever
    /// class requests it: a hysteresis-class read of a departing cluster
    /// counts as well as one the view or reach waits on.
    pub(crate) rereads: u64,
    pub(crate) installs: u64,
    pub(crate) evictions: u64,
    pub(crate) retries: u64,
    /// Completed reads that admission dropped as stale, not targeted, or
    /// duplicate, and their decoded bytes.
    pub(crate) discarded_reads: u64,
    pub(crate) discarded_read_bytes: u64,
    pub(crate) cancelled_requests: u64,
    /// Decoded bytes handed to the renderer in drain batches. A chunk the
    /// renderer defers is counted again when it is handed over again.
    pub(crate) decoded_bytes_installed: u64,
    /// Decoded bytes of the most recent drain that handed over any cluster.
    pub(crate) last_drain_decoded_bytes: u64,
    pub(crate) max_drain_decoded_bytes: u64,
    /// Drains that left eligible ready work behind because of the byte budget.
    pub(crate) budget_limited_drains: u64,
    /// Clusters the latest frame drew while not Sampleable, whatever their
    /// episode: a gauge in cluster-frames, where `misses` counts episodes.
    /// Zero on a frame that counts no misses (full demand).
    pub(crate) last_frame_drawn_not_resident: u32,
}

/// The renderer's write stream as the controller left it after its latest
/// drain, one drain a frame: camera-route playback reads it per row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ShStreamFacts {
    /// Departures the drain requested that the renderer did not release:
    /// still resident, requested again next drain.
    pub(crate) carried_departures: u32,
    /// Clusters in the stream wait, the `waiting on stream` miss bucket's
    /// cause: placed with their writes out, or ready and held back by the
    /// in-hand cap.
    pub(crate) waiting_clusters: u32,
    /// The longest of those waits so far, in drains, the drain that began it
    /// counted; 0 with none waiting.
    pub(crate) longest_wait_drains: u64,
    /// The same over clusters of a mandatory class (Visible, Pinned, Lead):
    /// the whole wait, drains spent as optional work included.
    pub(crate) longest_mandatory_wait_drains: u64,
    /// The longest wait a cluster has spent while mandatory, counted from
    /// the drain it became mandatory in the wait: lateness as a player sees
    /// it. 0 with no mandatory cluster waiting.
    pub(crate) longest_wait_while_mandatory_drains: u64,
    /// Placed payload bytes whose writes have not landed.
    pub(crate) in_hand_bytes: u64,
    /// The largest cluster the drain installed: its payload bytes, and the
    /// drains after the one that placed it until its last slice landed (0:
    /// placed and landed in one drain). Both 0 when the drain installed
    /// nothing.
    pub(crate) largest_landed_bytes: u64,
    pub(crate) largest_landed_drains: u64,
}

/// Plain controller-owned state for the live SH report. GPU pool figures stay
/// renderer-owned; this half owns permits, CPU payload phases, and policy
/// counters so neither side has to borrow the other's lifetime state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ShResidencyControllerSnapshot {
    pub(crate) cpu: super::budget::CpuPhaseLedger,
    pub(crate) permits_in_use: usize,
    pub(crate) target_clusters: usize,
    /// Clusters in the mandatory reach (id 51 within lead L).
    pub(crate) lead_clusters: usize,
    pub(crate) absent_clusters: usize,
    pub(crate) queued_clusters: usize,
    pub(crate) ready_clusters: usize,
    /// Placed, their writes still out on the renderer's stream.
    pub(crate) placed_clusters: usize,
    pub(crate) installed_uncomposed_clusters: usize,
    pub(crate) sampleable_clusters: usize,
    pub(crate) failed_clusters: usize,
    pub(crate) counters: ShResidencyCounters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FailureIdentity {
    generation: u64,
    content_tag: [u8; 32],
    cluster_id: u32,
    chunk_hash: [u8; 32],
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum FailureCause {
    Read,
    DeviceLimit {
        refused_at: f64,
    },
    /// Fragmentation left no room at the whole-map cap. The cluster is black
    /// until victims open a range, so while it stays a target it retries one
    /// hysteresis window after each refusal, with no need to leave first.
    WholeMapCap {
        refused_at: f64,
    },
}

#[derive(Debug, Clone, Copy)]
struct FailureState {
    identity: FailureIdentity,
    retry_spent: bool,
    read_failed: bool,
    cause: FailureCause,
    left_target: bool,
    left_target_horizon_revision: Option<u64>,
}

#[derive(Debug, Clone)]
struct ClusterState {
    state: ClusterResidencyState,
    last_visible_time: Option<f64>,
    last_target_time: Option<f64>,
    hysteresis_started_at: Option<f64>,
    class: Option<TargetClass>,
    effective_priority: u32,
    suppressed: bool,
    failure: Option<FailureState>,
    /// Evicted since its last read: the next request is a re-read.
    evicted: bool,
    /// Ready, and the latest drain's in-hand cap kept it from the offer.
    cap_held: bool,
    /// Ready, and returned by the renderer to wait: its placement is open,
    /// its room is being made, or it waits on one that is. It is offered to
    /// no admission and rides every hand-off ahead of admitted work,
    /// uncharged (`waits.rs`).
    waiting: bool,
    /// It waited as mandatory work: should it stop being mandatory, it
    /// leaves the wait and is offered and charged as optional work.
    waiting_mandatory: bool,
    /// Waiting, and the renderer's one open placement is its: it rides
    /// every hand-off while it stays a target, whatever its class, so its
    /// part-taken records are never undone and begun again for being left
    /// out of an offer.
    placing: bool,
    /// Sampleable no more: the renderer's eviction limit stopped its
    /// eviction part-way. It finishes leaving whatever its targets do, and
    /// is confirmed in a later drain.
    evicting: bool,
}

impl Default for ClusterState {
    fn default() -> Self {
        Self {
            state: ClusterResidencyState::Absent,
            last_visible_time: None,
            last_target_time: None,
            hysteresis_started_at: None,
            class: None,
            effective_priority: 0,
            suppressed: false,
            failure: None,
            evicted: false,
            cap_held: false,
            waiting: false,
            waiting_mandatory: false,
            placing: false,
            evicting: false,
        }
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
/// cluster topology (pin P19).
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
    sent_targets: BTreeSet<u32>,
    ready: BTreeMap<u32, ReadyCluster>,
    /// Placed clusters whose writes are out: what the in-hand cap counts.
    placed: BTreeMap<u32, in_hand::PlacedCluster>,
    /// Outcomes applied: the controller's drain count.
    drains: u64,
    /// Clusters in the stream wait, by the drain whose outcome first found
    /// them there.
    stream_waits: BTreeMap<u32, u64>,
    /// Those of a mandatory class now, by the drain whose outcome first
    /// found them mandatory in the wait: a turn optional ends the entry.
    mandatory_waits: BTreeMap<u32, u64>,
    stream_facts: ShStreamFacts,
    in_drain: BTreeMap<u32, u64>,
    in_drain_evictions: BTreeSet<u32>,
    /// Capacity victims this drain named. Evicted ones yield until the
    /// horizon changes; departures in `in_drain_evictions` have no such wait.
    in_drain_victims: BTreeSet<u32>,
    /// The latest outcome's report that every pool holds the whole map and
    /// has never released a range: the next drain evicts nothing.
    pool_holds_whole_map: bool,
    permits_in_use: usize,
    cpu: CpuPhaseLedger,
    /// The host row for `cpu.ready`: decoded chunks the controller holds
    /// until a drain installs or drops them. Moved wherever that phase moves.
    ready_row: postretro_memory::HostRow,
    prior_visible_misses: BTreeSet<u32>,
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
            sent_targets: BTreeSet::new(),
            ready: BTreeMap::new(),
            placed: BTreeMap::new(),
            drains: 0,
            stream_waits: BTreeMap::new(),
            mandatory_waits: BTreeMap::new(),
            stream_facts: ShStreamFacts::default(),
            in_drain: BTreeMap::new(),
            in_drain_evictions: BTreeSet::new(),
            in_drain_victims: BTreeSet::new(),
            pool_holds_whole_map: false,
            permits_in_use: 0,
            cpu: CpuPhaseLedger::default(),
            ready_row: postretro_memory::HostRow::new("sh streaming", "ready payloads"),
            prior_visible_misses: BTreeSet::new(),
            drawn_outside_targets: BTreeSet::new(),
            demand_updated: false,
            full_demand: false,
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
    /// alone, so the reveal frame counts fresh.
    pub(crate) fn set_full_demand(&mut self, full_demand: bool) {
        self.full_demand = full_demand;
    }

    /// Settle-set targets (the mandatory tier: Visible, Pinned and Lead) not
    /// yet Sampleable, as of the latest target update. `None` before the
    /// first update: the controller has not been asked for a view yet. A
    /// failed target stays unsettled; the settle timeout bounds it.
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

    #[cfg(test)]
    pub(crate) fn counters(&self) -> ShResidencyCounters {
        self.counters
    }

    /// Clusters the latest frame drew while not Sampleable.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) fn last_frame_drawn_not_resident(&self) -> u32 {
        self.counters.last_frame_drawn_not_resident
    }

    /// The latest target update's drawn, not-Sampleable clusters by cause,
    /// each counted on that update whatever its episode: one frame's
    /// cluster-frames when read once per frame.
    #[cfg(test)]
    pub(crate) fn latest_update_miss_frames(&self) -> postretro_renderer::ShMissBuckets {
        self.latest_update_miss_frames
    }

    pub(crate) fn report_snapshot(&self) -> ShResidencyControllerSnapshot {
        let mut snapshot = ShResidencyControllerSnapshot {
            cpu: self.cpu,
            permits_in_use: self.permits_in_use,
            target_clusters: self.targets.len(),
            lead_clusters: self.reach.lead_count(),
            counters: self.counters,
            ..ShResidencyControllerSnapshot::default()
        };
        for state in &self.states {
            match state.state {
                ClusterResidencyState::Absent => snapshot.absent_clusters += 1,
                ClusterResidencyState::Queued => snapshot.queued_clusters += 1,
                ClusterResidencyState::Ready => snapshot.ready_clusters += 1,
                ClusterResidencyState::Placed => snapshot.placed_clusters += 1,
                ClusterResidencyState::InstalledUncomposed => {
                    snapshot.installed_uncomposed_clusters += 1
                }
                ClusterResidencyState::Sampleable => snapshot.sampleable_clusters += 1,
                ClusterResidencyState::Failed => snapshot.failed_clusters += 1,
            }
        }
        snapshot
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

    fn mark_failed(&mut self, cluster_id: u32) -> Result<bool, ShResidencyControllerError> {
        self.mark_failure(cluster_id, FailureCause::Read)
    }

    fn mark_failure(
        &mut self,
        cluster_id: u32,
        cause: FailureCause,
    ) -> Result<bool, ShResidencyControllerError> {
        let identity = FailureIdentity {
            generation: self.generation,
            content_tag: self.content_tag,
            cluster_id,
            chunk_hash: self.topology.chunk_hashes[cluster_id as usize],
        };
        self.release_permit()?;
        let state = &mut self.states[cluster_id as usize];
        let same_identity = state
            .failure
            .is_some_and(|failure| failure.identity == identity);
        let retry_spent = same_identity && state.failure.is_some_and(|failure| failure.retry_spent);
        // Device refusals retain the independent read retry and warning history.
        let prior_read_failed =
            same_identity && state.failure.is_some_and(|failure| failure.read_failed);
        let should_warn = cause == FailureCause::Read && !prior_read_failed;
        state.state = ClusterResidencyState::Failed;
        state.failure = Some(FailureState {
            identity,
            retry_spent,
            read_failed: prior_read_failed || cause == FailureCause::Read,
            cause,
            left_target: false,
            left_target_horizon_revision: None,
        });
        Ok(should_warn)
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

fn target_bitset(
    cluster_count: usize,
    targets: &BTreeSet<u32>,
) -> Result<Vec<u64>, ShResidencyControllerError> {
    let words = cluster_count.div_ceil(64);
    let mut bitset = vec![0; words];
    for &cluster_id in targets {
        let index = usize::try_from(cluster_id).map_err(|_| {
            ShResidencyControllerError::InvalidTopology("cluster id exceeds usize".into())
        })?;
        let word = bitset.get_mut(index / 64).ok_or_else(|| {
            ShResidencyControllerError::InvalidTopology("target cluster is out of range".into())
        })?;
        *word |= 1u64 << (index % 64);
    }
    Ok(bitset)
}

fn validate_outcome_lists(outcome: &ShDrainOutcome) -> Result<(), ShResidencyControllerError> {
    let mut ids = BTreeSet::new();
    for &cluster_id in outcome
        .placed
        .iter()
        .chain(&outcome.dropped)
        .chain(&outcome.refused)
        .chain(&outcome.whole_map_refused)
        .chain(&outcome.pool_refused)
        .chain(&outcome.evicted)
        .chain(&outcome.evicting)
    {
        if !ids.insert(cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "placed, dropped, refused, and evicted ids must not overlap or repeat".into(),
            ));
        }
    }
    for prepared in outcome.deferred.iter().chain(&outcome.waiting) {
        if !ids.insert(prepared.chunk.cluster_id) {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "deferred id overlaps another outcome".into(),
            ));
        }
    }
    if let Some(open) = outcome.open_placement
        && !outcome
            .waiting
            .iter()
            .any(|prepared| prepared.chunk.cluster_id == open)
    {
        return Err(ShResidencyControllerError::InvalidDrainOutcome(
            "the open placement is not among the waiting clusters".into(),
        ));
    }
    // An install lands in the drain that placed it, or a later one; it can
    // be in `placed` too, never in another list, and never twice.
    let mut installed = BTreeSet::new();
    for &cluster_id in &outcome.installed {
        if !installed.insert(cluster_id)
            || (ids.contains(&cluster_id) && !outcome.placed.contains(&cluster_id))
        {
            return Err(ShResidencyControllerError::InvalidDrainOutcome(
                "an installed id repeats or overlaps another outcome".into(),
            ));
        }
    }
    Ok(())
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
#[path = "controller_hold_tests.rs"]
mod hold_tests;

#[cfg(test)]
#[path = "controller_stream_tests.rs"]
mod stream_tests;

#[cfg(test)]
#[path = "controller_limit_tests.rs"]
mod limit_tests;
