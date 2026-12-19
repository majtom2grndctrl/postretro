//! CPU-only ownership and drain-boundary types for streamed SH clusters.
//! See: context/lib/build_pipeline.md §PRL Compilation.

use std::sync::Arc;

use postretro_level_format::cluster_sh_payloads::DecodedClusterShPayload;

use super::manifest::ShStreamManifest;
use super::{PrlLoadError, stream_error};
/// Developer/test selection resolved after a valid id-49/id-50 pair is found.
///
/// The app consults this only for a world that is already in
/// [`ShStorage::Streaming`] mode, so a legacy world continues to ignore the
/// environment variable exactly as the loader does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShStreamingMode {
    Off,
    SyncProof,
    Async,
}

/// The SH-body ownership mode for a loaded level. Legacy keeps its original
/// decoded section bodies on `LevelWorld`; streaming retains only this immutable
/// manifest and obtains selected cluster bodies positionally.
#[derive(Debug)]
pub enum ShStorage {
    Legacy,
    Streaming(Arc<ShStreamManifest>),
}

impl ShStorage {
    pub fn manifest(&self) -> Option<&Arc<ShStreamManifest>> {
        match self {
            Self::Legacy => None,
            Self::Streaming(manifest) => Some(manifest),
        }
    }

    pub fn is_streaming(&self) -> bool {
        matches!(self, Self::Streaming(_))
    }
}
/// CPU-only prepared chunk. The planner owns these values until the renderer
/// reports an outcome; no wgpu types cross this boundary.
#[derive(Debug)]
pub struct PreparedShCluster {
    pub generation: u64,
    pub content_tag: [u8; 32],
    pub chunk: DecodedClusterShPayload,
    /// What the renderer's content checks found in `chunk`, run where it was
    /// decoded (`ShChunkChecker`).
    pub verdict: ShChunkVerdict,
}

/// The renderer's content checks of one decoded chunk, run beside its
/// decode on a read/decode worker, so no check that grows with a chunk's
/// bytes runs on the frame thread. The renderer makes the refusal from it in
/// the drain that admits the chunk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum ShChunkVerdict {
    /// No checker ran: the level's renderer names none, as one whose chunks
    /// carry nothing it checks.
    #[default]
    Unchecked,
    Valid,
    /// The chunk is malformed: the reason, for the refusal's log.
    Refused(String),
}

/// A level's content checks, which the renderer builds at load and the
/// session hands to whatever decodes the level's chunks. Pure: one chunk's
/// verdict depends on the chunk and the level alone, never on residency.
pub trait ShChunkChecker: Send + Sync + std::fmt::Debug {
    fn check(&self, chunk: &DecodedClusterShPayload) -> ShChunkVerdict;
}

/// [`ShChunkChecker::check`] through an optional checker.
pub fn check_sh_chunk(
    checker: Option<&dyn ShChunkChecker>,
    chunk: &DecodedClusterShPayload,
) -> ShChunkVerdict {
    checker.map_or(ShChunkVerdict::Unchecked, |checker| checker.check(chunk))
}

/// Bounded renderer handoff. The controller owns policy and permits; the
/// renderer owns only validation, installation, and the returned outcome.
#[derive(Debug, Default)]
pub struct ShDrainBatch {
    pub generation: u64,
    pub content_tag: [u8; 32],
    pub target_reset: Option<Vec<u64>>,
    pub target_add: Vec<u32>,
    pub target_remove: Vec<u32>,
    pub evictions: Vec<u32>,
    pub ready: Vec<PreparedShCluster>,
    /// Every mandatory target, sorted, on a drain with mandatory work ready;
    /// empty otherwise. A ready item named here may evict and grow, and an
    /// unnamed one may do neither. Growth sizes to the whole list.
    pub mandatory: Vec<u32>,
    /// Optional residents the renderer may evict to admit mandatory work, in
    /// the order they should go. Only the renderer knows what each one frees,
    /// so it walks as far as its real shortfall takes it.
    pub victims: Vec<u32>,
    /// The drain is a Settling drain: it draws no world frame, so the
    /// renderer lands its streamed writes with no per-drain bound.
    pub settling: bool,
    /// A mandatory cluster has waited on the write stream past the
    /// controller's trigger count of drains: the renderer steps its drain
    /// budget up while this holds, and back down once it does not.
    pub mandatory_wait_past_trigger: bool,
    /// A ready mandatory cluster was held back by the in-hand cap this
    /// drain only because an optional rider whose placement is open counts
    /// against its room: it would fit without that rider. The renderer
    /// yields that optional placement (undone, its cluster returned to
    /// wait, no longer placing), so the next hand-off carries the
    /// mandatory cluster.
    pub mandatory_cap_held: bool,
}

impl ShDrainBatch {
    /// Validate the complete loader-to-renderer handoff against the immutable
    /// manifest identity before either side mutates generation state.
    ///
    /// How many ready clusters a batch carries is controller policy (the
    /// decoded-byte install budget, which always admits one cluster), so the
    /// boundary checks identity and structure, never count or size.
    pub fn validate_contract(
        &self,
        cluster_count: u32,
        content_tag: [u8; 32],
    ) -> Result<(), PrlLoadError> {
        if self.generation == 0 {
            return Err(stream_error("drain batch generation must be nonzero"));
        }
        if self.content_tag != content_tag {
            return Err(stream_error(
                "drain batch content tag does not match manifest",
            ));
        }
        let words = usize::try_from(cluster_count.div_ceil(64))
            .map_err(|_| stream_error("cluster bitset word count exceeds usize"))?;
        if let Some(reset) = &self.target_reset {
            if reset.len() != words {
                return Err(stream_error(
                    "target reset bitset length disagrees with cluster count",
                ));
            }
            if let (Some(last), remainder) = (reset.last(), cluster_count % 64)
                && remainder != 0
                && (*last >> remainder) != 0
            {
                return Err(stream_error(
                    "target reset bitset names an out-of-range cluster",
                ));
            }
        }
        validate_sorted_cluster_ids(&self.target_add, cluster_count, "target-add")?;
        validate_sorted_cluster_ids(&self.target_remove, cluster_count, "target-remove")?;
        if sorted_lists_intersect(&self.target_add, &self.target_remove) {
            return Err(stream_error(
                "target-add and target-remove must not name the same cluster",
            ));
        }
        // The planner lists evictions in policy order, so eviction IDs must
        // be unique and in range, but not numerically sorted.
        validate_unique_cluster_ids(&self.evictions, cluster_count, "evictions")?;
        validate_sorted_cluster_ids(&self.mandatory, cluster_count, "mandatory")?;
        validate_unique_cluster_ids(&self.victims, cluster_count, "victims")?;
        if !self.victims.is_empty() && self.mandatory.is_empty() {
            return Err(stream_error("victims name no mandatory work to admit"));
        }
        if self
            .victims
            .iter()
            .any(|id| self.mandatory.binary_search(id).is_ok())
        {
            return Err(stream_error("a mandatory target cannot be a victim"));
        }
        let mut ready_ids = std::collections::BTreeSet::new();
        for prepared in &self.ready {
            if prepared.generation != self.generation || prepared.content_tag != self.content_tag {
                return Err(stream_error(
                    "ready cluster identity does not match drain batch",
                ));
            }
            if prepared.chunk.cluster_id >= cluster_count {
                return Err(stream_error(
                    "ready cluster id exceeds manifest cluster count",
                ));
            }
            if !ready_ids.insert(prepared.chunk.cluster_id) {
                return Err(stream_error(
                    "drain batch contains more than one ready chunk for a cluster",
                ));
            }
        }
        Ok(())
    }
}

/// Renderer-to-controller ownership return. Deferred chunks remain owned so
/// the controller can keep their permit and ready-byte accounting exactly once.
#[derive(Debug, Default)]
pub struct ShDrainOutcome {
    /// Ready clusters placed this drain: every check passed, their writes
    /// sent to the renderer's stream. Each keeps its permit and ready-byte
    /// charge until it is named in `installed`; none is offered again.
    pub placed: Vec<u32>,
    /// Placed clusters, this drain's or earlier ones', whose writes landed
    /// this drain: installed now. Their permit and ready charge go back. A
    /// cluster may have left the targets since its placement.
    pub installed: Vec<u32>,
    /// Installed clusters whose promotion landed this drain: sampleable from
    /// it, and from no earlier drain. The renderer names each once, no
    /// earlier than one drain after the compose that covered its install.
    pub sampleable: Vec<u32>,
    pub dropped: Vec<u32>,
    /// Device-limit refusals release their payload and fail only this cluster.
    /// Disjoint from the other lists; no permit is retained.
    pub refused: Vec<u32>,
    /// Mandatory installs fragmentation left no room for, at the whole-map
    /// cap. Their payload is released as `refused` is, and they are named
    /// apart so neither the miss bucket nor the warning calls it a device
    /// limit. Unlike a device limit, they retry on a timer.
    pub whole_map_refused: Vec<u32>,
    /// Optional installs the pool had no room for. Nothing was evicted or
    /// grown for them; the payload and permit are released, and the cluster
    /// yields until the horizon changes. Unlike `refused`, this is no failure.
    pub pool_refused: Vec<u32>,
    pub deferred: Vec<PreparedShCluster>,
    /// Ready clusters the drain's limits left unplaced: the one placement
    /// open across drains, its room still being made, or an install waiting
    /// on it. Each returns with its payload, keeps its permit, and rides
    /// every later hand-off ahead of admitted work, uncharged, until it is
    /// placed, dropped or refused. Disjoint from the other lists.
    pub waiting: Vec<PreparedShCluster>,
    /// Clusters of `waiting` the drain never tried to place: another
    /// cluster's open placement went first, a growth asked earlier in the
    /// drain or not yet swapped held them, or a replacement clear is out.
    /// A growth's charged waiter named here keeps its charge; one in
    /// `waiting` and not here failed to place itself and leaves the charged
    /// set. Never the open placement.
    pub waiting_blocked: Vec<u32>,
    /// Clusters of `waiting_blocked` whose own try ran as a growth's charged
    /// waiter and asked a growth the drain deferred (another waiter had yet
    /// to try): their charge is spent. Each leaves the charged set and waits
    /// as a blocked cluster does, so the waiters still untried go first.
    pub charge_spent: Vec<u32>,
    /// The one placement open after the drain, a cluster of `waiting`: its
    /// records part-taken under its journal. It rides every later hand-off
    /// while it stays a target, whatever its class, so it is never undone
    /// and begun again merely for being left out of an offer. `None` while
    /// the open placement holds room as mandatory work: should it stop being
    /// mandatory, its room returns to the pool and it is offered and charged
    /// as optional work.
    pub open_placement: Option<u32>,
    /// Clusters actually released by the renderer, not merely requested for
    /// eviction. Capacity victims are listed here too. A cluster named in an
    /// earlier drain's `evicting` is confirmed here in the drain it finishes,
    /// whether or not this drain requested it.
    pub evicted: Vec<u32>,
    /// A cluster whose eviction the drain's limit stopped part-way: it has
    /// stopped being sampleable, finishes leaving in a later drain whatever
    /// its targets do, and is confirmed in that drain's `evicted`.
    pub evicting: Vec<u32>,
    /// A replacement clear is still out: the renderer clears a pool the
    /// previous controller left, a range a drain, and places nothing of this
    /// generation until the clear's last batch lands. Every ready cluster
    /// returns in `waiting` meanwhile. A level's first generation, its pool
    /// created clean at load, never clears.
    pub clearing: bool,
    /// Every family's capacity is the whole map and nothing has ever left any
    /// pool, so first-fit has left no hole and nothing need leave now. A fact
    /// of this drain, not a latch: a level reaching the cap any other way
    /// reports false and keeps evicting, so fragmentation stays recoverable.
    pub pool_holds_whole_map: bool,
    /// The renderer holds its pool while the stream thread sizes a growth:
    /// nothing places, evicts or grows. The next hand-off carries no ready
    /// cluster, and every ready cluster counts in the wait's bucket.
    pub pool_held: bool,
    /// A growth swapped this drain: the clusters that waited on it, still
    /// targeted. Charged from the next drain until each is placed, ahead of
    /// other SH items of their class; none placed in this drain.
    pub growth_waiters: Vec<u32>,
    /// Ready clusters that waited on a growth the device limit refused, or
    /// whose creation failed, and that this drain's hand-off did not carry:
    /// failed as `refused` is.
    pub growth_refused: Vec<u32>,
    /// As `growth_refused`, a growth past the whole map: failed as
    /// `whole_map_refused` is.
    pub growth_whole_map_refused: Vec<u32>,
}

impl ShDrainOutcome {
    /// Names no cluster in any list. A renderer with no streaming session
    /// returns only such an outcome. Every field is named, so a new list
    /// cannot slip past this check.
    pub fn names_no_cluster(&self) -> bool {
        let Self {
            placed,
            installed,
            sampleable,
            dropped,
            refused,
            whole_map_refused,
            pool_refused,
            deferred,
            waiting,
            waiting_blocked,
            charge_spent,
            open_placement,
            evicted,
            evicting,
            clearing: _,
            pool_holds_whole_map: _,
            pool_held: _,
            growth_waiters,
            growth_refused,
            growth_whole_map_refused,
        } = self;
        [
            placed,
            installed,
            sampleable,
            dropped,
            refused,
            whole_map_refused,
            pool_refused,
            waiting_blocked,
            charge_spent,
            evicted,
            evicting,
            growth_waiters,
            growth_refused,
            growth_whole_map_refused,
        ]
        .iter()
        .all(|ids| ids.is_empty())
            && deferred.is_empty()
            && waiting.is_empty()
            && open_placement.is_none()
    }
}

pub(super) fn validate_sorted_cluster_ids(
    ids: &[u32],
    cluster_count: u32,
    label: &'static str,
) -> Result<(), PrlLoadError> {
    if ids.iter().any(|&id| id >= cluster_count) {
        return Err(stream_error(format!(
            "{label} contains an out-of-range cluster id"
        )));
    }
    if ids.windows(2).any(|pair| pair[0] >= pair[1]) {
        return Err(stream_error(format!(
            "{label} must be sorted and deduplicated"
        )));
    }
    Ok(())
}

fn validate_unique_cluster_ids(
    ids: &[u32],
    cluster_count: u32,
    label: &'static str,
) -> Result<(), PrlLoadError> {
    let mut seen = std::collections::BTreeSet::new();
    for &id in ids {
        if id >= cluster_count {
            return Err(stream_error(format!(
                "{label} contains an out-of-range cluster id"
            )));
        }
        if !seen.insert(id) {
            return Err(stream_error(format!(
                "{label} contains a duplicate cluster id"
            )));
        }
    }
    Ok(())
}

pub(super) fn sorted_lists_intersect(left: &[u32], right: &[u32]) -> bool {
    let mut left_index = 0;
    let mut right_index = 0;
    while left_index < left.len() && right_index < right.len() {
        match left[left_index].cmp(&right[right_index]) {
            std::cmp::Ordering::Less => left_index += 1,
            std::cmp::Ordering::Greater => right_index += 1,
            std::cmp::Ordering::Equal => return true,
        }
    }
    false
}

#[cfg(test)]
mod outcome_tests {
    use super::*;

    #[test]
    fn an_outcome_naming_any_cluster_is_not_empty() {
        assert!(ShDrainOutcome::default().names_no_cluster());
        let flags = ShDrainOutcome {
            clearing: true,
            pool_holds_whole_map: true,
            pool_held: true,
            ..ShDrainOutcome::default()
        };
        assert!(flags.names_no_cluster(), "flags name no cluster");
        let lists: [fn(&mut ShDrainOutcome) -> &mut Vec<u32>; 14] = [
            |o| &mut o.placed,
            |o| &mut o.installed,
            |o| &mut o.sampleable,
            |o| &mut o.dropped,
            |o| &mut o.refused,
            |o| &mut o.whole_map_refused,
            |o| &mut o.pool_refused,
            |o| &mut o.waiting_blocked,
            |o| &mut o.charge_spent,
            |o| &mut o.evicted,
            |o| &mut o.evicting,
            |o| &mut o.growth_waiters,
            |o| &mut o.growth_refused,
            |o| &mut o.growth_whole_map_refused,
        ];
        for (index, list) in lists.into_iter().enumerate() {
            let mut outcome = ShDrainOutcome::default();
            list(&mut outcome).push(3);
            assert!(!outcome.names_no_cluster(), "list {index}");
        }
        let prepared = || PreparedShCluster {
            verdict: ShChunkVerdict::default(),
            generation: 1,
            content_tag: [0; 32],
            chunk: DecodedClusterShPayload {
                cluster_id: 3,
                bytes: Vec::new(),
                blocks: Vec::new(),
            },
        };
        let deferred = ShDrainOutcome {
            deferred: vec![prepared()],
            ..ShDrainOutcome::default()
        };
        assert!(!deferred.names_no_cluster());
        let waiting = ShDrainOutcome {
            waiting: vec![prepared()],
            ..ShDrainOutcome::default()
        };
        assert!(!waiting.names_no_cluster());
        let open = ShDrainOutcome {
            open_placement: Some(3),
            ..ShDrainOutcome::default()
        };
        assert!(!open.names_no_cluster());
    }
}
