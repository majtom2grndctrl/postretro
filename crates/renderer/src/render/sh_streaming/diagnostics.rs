//! Always-on streaming counters and the plain-data live diagnostics view.
//!
//! Nothing here is feature-gated: the application's periodic log line reads
//! these values in every build, and the dev-tools panel only renders them.

use std::time::Duration;

/// One streamed SH compose pass's current-frame work and remaining lag.
///
/// These values are gauges, not lifetime counters: the renderer replaces them
/// on every planned frame so diagnostics describe the work consumers can
/// correlate with that frame's timing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShComposePassDiagnostics {
    pub rows_composed: u64,
    /// Composed rows whose pass input carries a CSR entry: the pass's own
    /// section, or for Pass B also any row Pass A rewrote that frame,
    /// whatever made Pass A plan it. On a settled frame without control
    /// changes this equals `rows_composed`.
    pub entry_rows_composed: u64,
    pub dispatches: u64,
    pub lagged_rows_composed: u64,
    pub resident_rows_still_lagging: u64,
}

/// A plain-data read of renderer residency.  This intentionally reports pool
/// capacity and logical occupancy separately: one is physical GPU backing,
/// while the other is only the live subset within it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ShResidencySnapshot {
    pub generation: u64,
    pub target_clusters: usize,
    pub installed_clusters: usize,
    pub sampleable_clusters: usize,
    pub dense_slot_capacity: u32,
    pub dense_live_slots: u32,
    pub indirect_sparse_entry_capacity: u32,
    pub direct_sparse_entry_capacity: u32,
    pub animated_direct_sparse_entry_capacity: u32,
    pub dirty_affinity_rows: usize,
    /// Bytes of persistent streamed metadata (the compose indirection,
    /// compose CSR metadata, and the fixed sample-side grid uniform).
    pub fixed_metadata_bytes: u64,
    /// Bytes physically allocated by the active streamed generation.
    pub active_capacity_bytes: u64,
    /// Bytes addressed by currently live pool allocations only.
    pub logical_occupancy_bytes: u64,
    /// Bytes kept alive by the single retiring generation, if any.
    pub retiring_capacity_bytes: u64,
    /// Temporary active-plus-retiring peak during a replacement transaction.
    pub replacement_peak_bytes: u64,
    /// Whole-resident billboard scatter ids 47/48; deliberately separate
    /// from streamable SH-pool savings.
    pub whole_resident_scatter_bytes: u64,
    /// Cumulative CPU microseconds spent installing ready clusters, summed
    /// over drains that carried ready work.
    pub install_cpu_total_micros: u64,
    /// Largest single-drain install time, in microseconds.
    pub install_cpu_max_drain_micros: u64,
    /// Install time of the most recent drain that carried ready work, in
    /// microseconds.
    pub install_cpu_last_drain_micros: u64,
    /// Largest install time of a drain that grew no pool, in microseconds.
    pub install_cpu_max_steady_drain_micros: u64,
    /// Streamed pool families whose physical capacity grew, cumulative.
    pub pool_growth_events: u64,
    /// Active physical capacity those growths added, cumulative.
    pub pool_growth_bytes: u64,
    /// Cumulative CPU microseconds spent inside pool growth transactions;
    /// part of `install_cpu_total_micros`.
    pub pool_growth_cpu_micros: u64,
    /// Current-frame streamed indirect compose work.
    pub indirect_compose: ShComposePassDiagnostics,
    /// Current-frame streamed static-direct (promotion) compose work.
    pub static_direct_compose: ShComposePassDiagnostics,
    /// Current-frame streamed animated-direct compose work.
    pub animated_direct_compose: ShComposePassDiagnostics,
    /// Current-frame CPU time spent planning all streamed compose passes.
    pub compose_planning_cpu_micros: u64,
    /// Row-passes the last planned frame took for rows that never composed,
    /// on a set held or entering play. A playing set takes every waiting row
    /// at once and counts none here.
    pub first_time_row_passes: u64,
    /// Rows that frame left waiting for a later one.
    pub rows_left_waiting: u64,
}

/// Cumulative CPU time the renderer spent installing ready clusters, measured
/// once per drain that carried at least one ready cluster. A drain that grew
/// no pool is a steady-state drain; its maximum is tracked apart so a growth
/// transaction cannot hide the steady per-drain cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct InstallCpuCounters {
    pub(super) total_micros: u64,
    pub(super) max_drain_micros: u64,
    pub(super) last_drain_micros: u64,
    pub(super) max_steady_drain_micros: u64,
}

impl InstallCpuCounters {
    pub(super) fn record_drain(&mut self, elapsed: Duration, grew_pool: bool) {
        let micros = duration_micros(elapsed);
        self.total_micros = self.total_micros.saturating_add(micros);
        self.max_drain_micros = self.max_drain_micros.max(micros);
        self.last_drain_micros = micros;
        if !grew_pool {
            self.max_steady_drain_micros = self.max_steady_drain_micros.max(micros);
        }
    }
}

/// Cumulative physical growth of the streamed pools. One event is one pool
/// family (the coupled dense atlas, or one sparse CSR family) whose capacity
/// grew; bytes are the active physical capacity each growth transaction added;
/// CPU time covers each successful growth transaction.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct PoolGrowthCounters {
    pub(super) events: u64,
    pub(super) bytes: u64,
    pub(super) cpu_micros: u64,
}

impl PoolGrowthCounters {
    pub(super) fn record(
        &mut self,
        pools_grown: usize,
        previous_bytes: u64,
        grown_bytes: u64,
        elapsed: Duration,
    ) {
        self.events = self
            .events
            .saturating_add(u64::try_from(pools_grown).unwrap_or(u64::MAX));
        self.bytes = self
            .bytes
            .saturating_add(grown_bytes.saturating_sub(previous_bytes));
        self.cpu_micros = self.cpu_micros.saturating_add(duration_micros(elapsed));
    }
}

fn duration_micros(elapsed: Duration) -> u64 {
    u64::try_from(elapsed.as_micros()).unwrap_or(u64::MAX)
}

/// Visible SH misses by cause, each pointing at the lever a later change
/// would pull. Every miss lands in exactly one bucket, read from the cluster's
/// own state: no cluster waits on another. A bucket counts episodes, each in
/// its first missing frame's bucket, except that an episode with any drawn
/// frame in a wait counts in `waiting_on_stream` and in no other: an episode
/// another bucket counted first moves there, so between two readings that
/// bucket can fall while the wait's rises.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShMissBuckets {
    /// Not targeted before it became visible: outside the reach.
    pub outside_reach: u64,
    /// Yielded its place to mandatory work at real pool capacity: evicted as
    /// a victim, or its optional install refused.
    pub trimmed_by_pressure: u64,
    /// Targeted, its read waiting for a permit, queued or in flight.
    pub read_in_flight: u64,
    /// Read, waiting on the per-drain install budget. A chunk the renderer
    /// defers while a pool growth waits on a retiring generation counts
    /// here too.
    pub held_by_drain_budget: u64,
    /// The wait's bucket: read and waiting on the write stream or the
    /// renderer's per-drain limits. Its install batch is out (placed, not
    /// yet landed); the in-hand cap kept it from being offered; its own
    /// placement or room is being made across drains, or another cluster's
    /// open placement went first; a replacement clear is out; a growth's
    /// sizing held it out of the hand-off, or it waits for a growth's swap;
    /// or, a target, its own eviction a limit stopped part-way is still
    /// finishing.
    pub waiting_on_stream: u64,
    /// Installed, waiting for its compose to be submitted.
    pub awaiting_compose: u64,
    /// Its read failed.
    pub failed: u64,
    /// Its install was refused at a device limit.
    pub device_limited: u64,
    /// Fragmentation refused its install at the whole-map cap.
    pub at_whole_map_cap: u64,
}

/// One frame's view of SH streaming for the dev-tools Streaming tab and the
/// periodic log. Plain data: residency and compose work are current-frame
/// gauges; controller, worker, install, and growth fields are cumulative
/// counts since their owning state was created.
///
/// The application fills controller and worker fields; the renderer fields
/// come from [`ShResidencySnapshot`] via [`Self::record_renderer_snapshot`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ShStreamingLiveDiagnostics {
    // Gauges.
    pub target_clusters: u64,
    /// Clusters in the mandatory reach: the id-51 set within lead L.
    pub lead_clusters: u64,
    pub sampleable_clusters: u64,
    pub queued_clusters: u64,
    pub ready_clusters: u64,
    pub permits_in_use: u64,
    pub active_capacity_bytes: u64,
    pub logical_occupancy_bytes: u64,
    // Controller counters.
    pub misses: u64,
    /// `misses` by cause; the buckets sum to it.
    pub miss_buckets: ShMissBuckets,
    /// Miss episodes of clusters only the planar mirror draws, while its cells
    /// are an optional demand: none of `misses`.
    pub mirror_misses: u64,
    /// Requests issued for a cluster evicted earlier in the level, whatever
    /// class requests it: a hysteresis-class read of a departing cluster
    /// counts as well as one the view or reach waits on.
    pub rereads: u64,
    pub installs: u64,
    pub evictions: u64,
    pub retries: u64,
    pub cancelled_requests: u64,
    pub discarded_reads: u64,
    pub discarded_read_bytes: u64,
    pub decoded_bytes_installed: u64,
    pub last_drain_decoded_bytes: u64,
    pub max_drain_decoded_bytes: u64,
    pub budget_limited_drains: u64,
    // Worker counters. `reads_issued` counts physical reads;
    // `coalesced_reads` counts physical reads that covered more than one chunk.
    pub reads_issued: u64,
    pub coalesced_reads: u64,
    pub read_bytes: u64,
    pub gap_bytes: u64,
    pub read_latency_p50_ms: f32,
    pub read_latency_p95_ms: f32,
    pub read_latency_max_ms: f32,
    pub decode_latency_max_ms: f32,
    // Renderer counters.
    pub install_cpu_total_micros: u64,
    pub install_cpu_max_drain_micros: u64,
    pub install_cpu_last_drain_micros: u64,
    pub install_cpu_max_steady_drain_micros: u64,
    pub pool_growth_events: u64,
    pub pool_growth_bytes: u64,
    pub pool_growth_cpu_micros: u64,
    // Current-frame renderer compose gauges.
    pub indirect_compose: ShComposePassDiagnostics,
    pub static_direct_compose: ShComposePassDiagnostics,
    pub animated_direct_compose: ShComposePassDiagnostics,
    pub compose_planning_cpu_micros: u64,
}

impl ShStreamingLiveDiagnostics {
    /// Copy the renderer-owned gauges and counters from a residency snapshot.
    /// Controller and worker fields are left untouched.
    pub fn record_renderer_snapshot(&mut self, snapshot: &ShResidencySnapshot) {
        self.sampleable_clusters = u64::try_from(snapshot.sampleable_clusters).unwrap_or(u64::MAX);
        self.active_capacity_bytes = snapshot.active_capacity_bytes;
        self.logical_occupancy_bytes = snapshot.logical_occupancy_bytes;
        self.install_cpu_total_micros = snapshot.install_cpu_total_micros;
        self.install_cpu_max_drain_micros = snapshot.install_cpu_max_drain_micros;
        self.install_cpu_last_drain_micros = snapshot.install_cpu_last_drain_micros;
        self.install_cpu_max_steady_drain_micros = snapshot.install_cpu_max_steady_drain_micros;
        self.pool_growth_events = snapshot.pool_growth_events;
        self.pool_growth_bytes = snapshot.pool_growth_bytes;
        self.pool_growth_cpu_micros = snapshot.pool_growth_cpu_micros;
        self.indirect_compose = snapshot.indirect_compose;
        self.static_direct_compose = snapshot.static_direct_compose;
        self.animated_direct_compose = snapshot.animated_direct_compose;
        self.compose_planning_cpu_micros = snapshot.compose_planning_cpu_micros;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_cpu_counters_track_total_max_and_last_drain() {
        let mut counters = InstallCpuCounters::default();
        counters.record_drain(Duration::from_micros(40), false);
        counters.record_drain(Duration::from_micros(90), true);
        counters.record_drain(Duration::from_micros(15), false);
        assert_eq!(
            counters,
            InstallCpuCounters {
                total_micros: 145,
                max_drain_micros: 90,
                last_drain_micros: 15,
                // The 90 µs drain grew a pool, so it is not a steady drain.
                max_steady_drain_micros: 40,
            }
        );
    }

    #[test]
    fn install_cpu_counters_saturate_instead_of_wrapping() {
        let mut counters = InstallCpuCounters {
            total_micros: u64::MAX - 1,
            ..InstallCpuCounters::default()
        };
        counters.record_drain(Duration::from_micros(10), false);
        assert_eq!(counters.total_micros, u64::MAX);
    }

    #[test]
    fn pool_growth_counts_each_family_and_the_capacity_added() {
        let mut counters = PoolGrowthCounters::default();
        counters.record(1, 1024, 4096, Duration::from_micros(700));
        counters.record(2, 4096, 6144, Duration::from_micros(300));
        assert_eq!(
            counters,
            PoolGrowthCounters {
                events: 3,
                bytes: 3072 + 2048,
                cpu_micros: 1_000,
            }
        );
    }

    #[test]
    fn renderer_snapshot_fills_only_renderer_owned_fields() {
        let mut live = ShStreamingLiveDiagnostics {
            target_clusters: 9,
            reads_issued: 4,
            ..ShStreamingLiveDiagnostics::default()
        };
        live.record_renderer_snapshot(&ShResidencySnapshot {
            sampleable_clusters: 3,
            active_capacity_bytes: 2048,
            logical_occupancy_bytes: 512,
            install_cpu_total_micros: 700,
            install_cpu_max_drain_micros: 300,
            install_cpu_last_drain_micros: 100,
            install_cpu_max_steady_drain_micros: 80,
            pool_growth_events: 2,
            pool_growth_bytes: 4096,
            pool_growth_cpu_micros: 250,
            indirect_compose: ShComposePassDiagnostics {
                rows_composed: 21,
                entry_rows_composed: 20,
                dispatches: 2,
                lagged_rows_composed: 5,
                resident_rows_still_lagging: 8,
            },
            compose_planning_cpu_micros: 77,
            ..ShResidencySnapshot::default()
        });
        assert_eq!(live.target_clusters, 9);
        assert_eq!(live.reads_issued, 4);
        assert_eq!(live.sampleable_clusters, 3);
        assert_eq!(live.active_capacity_bytes, 2048);
        assert_eq!(live.logical_occupancy_bytes, 512);
        assert_eq!(live.install_cpu_total_micros, 700);
        assert_eq!(live.install_cpu_max_drain_micros, 300);
        assert_eq!(live.install_cpu_last_drain_micros, 100);
        assert_eq!(live.install_cpu_max_steady_drain_micros, 80);
        assert_eq!(live.pool_growth_events, 2);
        assert_eq!(live.pool_growth_bytes, 4096);
        assert_eq!(live.pool_growth_cpu_micros, 250);
        assert_eq!(live.indirect_compose.rows_composed, 21);
        assert_eq!(live.indirect_compose.dispatches, 2);
        assert_eq!(live.indirect_compose.lagged_rows_composed, 5);
        assert_eq!(live.indirect_compose.resident_rows_still_lagging, 8);
        assert_eq!(live.compose_planning_cpu_micros, 77);
    }
}
