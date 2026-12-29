//! What the controller reports: its cumulative counters, the write stream's
//! facts after each drain, and the plain snapshot the live diagnostics and
//! capture report read.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency)

use super::*;

/// Cumulative since controller creation, except `last_drain_decoded_bytes`
/// (a gauge) and `max_drain_decoded_bytes` (a high-water mark).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ShResidencyCounters {
    pub(crate) misses: u64,
    /// `misses` by cause; the buckets sum to it.
    pub(crate) miss_buckets: postretro_renderer::ShMissBuckets,
    /// Episodes of a cluster only the mirror draws, as an optional demand: in
    /// `misses`, its buckets and the last frame's gauge never.
    pub(crate) mirror_misses: u64,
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
    /// None that only an optional mirror draws. Zero on a frame that counts no
    /// misses (full demand).
    pub(crate) last_frame_drawn_not_resident: u32,
}

/// The renderer's write stream as the controller left it after its latest
/// drain, one drain a frame: camera-route playback reads it per row.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ShStreamFacts {
    /// Departures requested and not yet evicted: still resident and
    /// requested again next drain, or with their eviction stopped part-way.
    pub(crate) carried_departures: u32,
    /// Clusters in the stream wait, the `waiting on stream` miss bucket's
    /// causes: placed with their writes out; ready and held back by the
    /// in-hand cap, held out of the hand-off by a growth's sizing, or
    /// returned to wait (its placement open, its room being made under the
    /// eviction limit, behind another's open placement, on a growth, or
    /// under a replacement clear); or a target whose own eviction is still
    /// finishing.
    pub(crate) waiting_clusters: u32,
    /// The longest of those waits so far, in drains, the drain that began it
    /// counted; 0 with none waiting.
    pub(crate) longest_wait_drains: u64,
    /// The same over clusters of a mandatory class (Visible, Pinned, Lead):
    /// the whole wait, drains spent as optional work included.
    pub(crate) longest_mandatory_wait_drains: u64,
    /// The longest wait a cluster has spent while mandatory, counted from
    /// the drain it became mandatory in the wait: lateness as a player sees
    /// it. A wait set aside while its cluster stays a mandatory target on
    /// its way back to the stream resumes from both starts. 0 with no
    /// mandatory cluster waiting.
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
    pub(crate) cpu: CpuPhaseLedger,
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

impl ShResidencyController {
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

    /// Counted as states change, so a snapshot walks no cluster.
    pub(crate) fn report_snapshot(&self) -> ShResidencyControllerSnapshot {
        let mut snapshot = ShResidencyControllerSnapshot {
            cpu: self.cpu,
            permits_in_use: self.permits_in_use,
            target_clusters: self.targets.len(),
            lead_clusters: self.reach.lead_count(),
            counters: self.counters,
            ..ShResidencyControllerSnapshot::default()
        };
        let count = |state| self.index.state_count(state);
        snapshot.absent_clusters = count(ClusterResidencyState::Absent);
        snapshot.queued_clusters = count(ClusterResidencyState::Queued);
        snapshot.ready_clusters = count(ClusterResidencyState::Ready);
        snapshot.placed_clusters = count(ClusterResidencyState::Placed);
        snapshot.installed_uncomposed_clusters = count(ClusterResidencyState::InstalledUncomposed);
        snapshot.sampleable_clusters = count(ClusterResidencyState::Sampleable);
        snapshot.failed_clusters = count(ClusterResidencyState::Failed);
        snapshot
    }
}
