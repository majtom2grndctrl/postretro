//! SH and lightmap streaming windows as telemetry events, built from the
//! same baseline, live snapshot and pool rows each window's log line formats.
//! A session that ends having counted something since its last line emits
//! one final `partial` window, which has no line.
//!
//! Units: every pool figure is the memory ledger's pool row, in physical
//! bytes of the pool's own buffers and textures, under `now.pools`. Every
//! other byte field names its kind: `decoded` (decoded upload bytes),
//! `read` (bytes read from the level file) or `physical`. No field pairs a
//! source figure with a physical one. Pool high-water figures are peeked,
//! and each pool's `high_water_since` names their baseline: the pool's
//! creation with its level, or the playback memory window that last took them.
//! See: context/lib/rendering_pipeline.md §Cluster SH residency, §12 (Memory Accounting) · context/lib/development_guide.md §6.5

use std::sync::atomic::{AtomicU64, Ordering};

use postretro_memory::{
    Amount, HighWaterSince, LayerRoom, Pool, PoolId, PoolPart, PoolRoom, PoolRow,
};
use postretro_renderer::{LightmapStreamingLiveDiagnostics, ShStreamingLiveDiagnostics};
use postretro_telemetry::Kind;
use serde::Serialize;

#[cfg(test)]
#[path = "streaming_window_events_tests.rs"]
pub(crate) mod tests;

static NEXT_STREAMING_SESSION: AtomicU64 = AtomicU64::new(1);

/// A process-unique id for one streaming session's windows: totals restart
/// with it, so differencing is valid only within one id.
pub(crate) fn next_streaming_session() -> u64 {
    NEXT_STREAMING_SESSION.fetch_add(1, Ordering::Relaxed)
}

/// Declares a counter struct whose fields copy from a live snapshot, and
/// its field-wise window delta. Counters only rise; a `signed` group's
/// fields can also fall (SH's miss buckets: an episode moving into the
/// wait's bucket leaves the one it was first counted in), so their delta is
/// signed and window deltas sum to the totals, less what a load beside a
/// running level counted before its commit.
macro_rules! counters {
    (
        $name:ident, $live:ty, { $($field:ident: $pick:expr),* $(,)? }
        $(, signed { $($signed:ident: $signed_pick:expr),* $(,)? })?
    ) => {
        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
        #[cfg_attr(test, derive(serde::Deserialize))]
        pub(crate) struct $name {
            $(pub(crate) $field: u64,)*
            $($(pub(crate) $signed: i64,)*)?
        }

        impl $name {
            pub(crate) fn from_live(live: &$live) -> Self {
                Self {
                    $($field: ($pick)(live),)*
                    $($($signed: i64::try_from(($signed_pick)(live)).unwrap_or(i64::MAX),)*)?
                }
            }

            pub(crate) fn minus(&self, before: &Self) -> Self {
                Self {
                    $($field: self.$field.saturating_sub(before.$field),)*
                    $($($signed: self.$signed.saturating_sub(before.$signed),)*)?
                }
            }
        }
    };
}

counters!(ShCounters, ShStreamingLiveDiagnostics, {
    reads: |d: &ShStreamingLiveDiagnostics| d.reads_issued,
    coalesced_reads: |d: &ShStreamingLiveDiagnostics| d.coalesced_reads,
    read_bytes: |d: &ShStreamingLiveDiagnostics| d.read_bytes,
    gap_read_bytes: |d: &ShStreamingLiveDiagnostics| d.gap_bytes,
    installs: |d: &ShStreamingLiveDiagnostics| d.installs,
    installed_decoded_bytes: |d: &ShStreamingLiveDiagnostics| d.decoded_bytes_installed,
    misses: |d: &ShStreamingLiveDiagnostics| d.misses,
    // Apart from `misses`: only a planar mirror draws them, optionally.
    mirror_misses: |d: &ShStreamingLiveDiagnostics| d.mirror_misses,
    rereads: |d: &ShStreamingLiveDiagnostics| d.rereads,
    evictions: |d: &ShStreamingLiveDiagnostics| d.evictions,
    retries: |d: &ShStreamingLiveDiagnostics| d.retries,
    cancelled: |d: &ShStreamingLiveDiagnostics| d.cancelled_requests,
    discarded: |d: &ShStreamingLiveDiagnostics| d.discarded_reads,
    discarded_read_bytes: |d: &ShStreamingLiveDiagnostics| d.discarded_read_bytes,
    budget_limited_drains: |d: &ShStreamingLiveDiagnostics| d.budget_limited_drains,
    pool_growths: |d: &ShStreamingLiveDiagnostics| d.pool_growth_events,
    // The active capacity those growths added: a physical count of growth,
    // not a pool row's state.
    pool_growth_physical_bytes: |d: &ShStreamingLiveDiagnostics| d.pool_growth_bytes,
    install_cpu_micros: |d: &ShStreamingLiveDiagnostics| d.install_cpu_total_micros,
    pool_growth_cpu_micros: |d: &ShStreamingLiveDiagnostics| d.pool_growth_cpu_micros,
}, signed {
    // `misses` by cause, in episodes. `miss_stream` is the wait's bucket.
    miss_reach: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.outside_reach,
    miss_pressure: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.trimmed_by_pressure,
    miss_in_flight: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.read_in_flight,
    miss_budget: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.held_by_drain_budget,
    miss_stream: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.waiting_on_stream,
    miss_compose: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.awaiting_compose,
    miss_failed: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.failed,
    miss_device_limit: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.device_limited,
    miss_map_cap: |d: &ShStreamingLiveDiagnostics| d.miss_buckets.at_whole_map_cap,
});

/// One streaming pool at a window's close: the memory ledger's [`Pool`],
/// every figure in physical bytes, read after the frame's drain with the
/// high-water peeked, so the event moves no window baseline. Free room keeps
/// its summary and leaves out the run listing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct PoolGauges {
    pub(crate) pool: PoolId,
    pub(crate) rows: Vec<PoolRowGauges>,
    pub(crate) retiring_bytes: u64,
    pub(crate) footprint_high_water_bytes: u64,
    /// What the rows' `high_water_bytes` and the footprint peak count from:
    /// a peek cannot otherwise tell a peak since the level's load from one
    /// since the last playback memory window took it.
    pub(crate) high_water_since: HighWaterSince,
}

/// One [`PoolRow`], field for field, its free room summarized.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct PoolRowGauges {
    pub(crate) part: PoolPart,
    pub(crate) capacity_bytes: u64,
    pub(crate) live_bytes: u64,
    pub(crate) reserved_bytes: u64,
    pub(crate) mandatory: Amount,
    pub(crate) high_water_bytes: u64,
    pub(crate) room: RoomGauges,
}

/// A [`PoolRoom`] without its run listing.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
#[serde(rename_all = "snake_case", tag = "layout")]
pub(crate) enum RoomGauges {
    Runs {
        unit_bytes: u64,
        count: u64,
        largest_bytes: u64,
        total_bytes: u64,
        tail_bytes: u64,
    },
    Layers(LayerRoom),
    Spare,
    Unlisted {
        free_bytes: u64,
    },
}

impl From<&Pool> for PoolGauges {
    fn from(pool: &Pool) -> Self {
        Self {
            pool: pool.pool,
            rows: pool.rows.iter().map(PoolRowGauges::from).collect(),
            retiring_bytes: pool.retiring_bytes,
            footprint_high_water_bytes: pool.footprint_high_water_bytes,
            high_water_since: pool.high_water_since,
        }
    }
}

impl From<&PoolRow> for PoolRowGauges {
    fn from(row: &PoolRow) -> Self {
        Self {
            part: row.part,
            capacity_bytes: row.capacity_bytes,
            live_bytes: row.live_bytes,
            reserved_bytes: row.reserved_bytes,
            mandatory: row.mandatory.clone(),
            high_water_bytes: row.high_water_bytes,
            room: match &row.room {
                PoolRoom::Runs(runs) => RoomGauges::Runs {
                    unit_bytes: runs.unit_bytes,
                    count: runs.count,
                    largest_bytes: runs.largest_bytes,
                    total_bytes: runs.total_bytes,
                    tail_bytes: runs.tail_bytes,
                },
                PoolRoom::Layers(layers) => RoomGauges::Layers(*layers),
                PoolRoom::Spare => RoomGauges::Spare,
                PoolRoom::Unlisted { free_bytes } => RoomGauges::Unlisted {
                    free_bytes: *free_bytes,
                },
            },
        }
    }
}

/// The window's pool rows, or `None` when none were read: a session's
/// final partial closes outside a frame, with no renderer to read.
fn pool_gauges(pools: Option<&[Pool]>) -> Option<Vec<PoolGauges>> {
    pools.map(|pools| pools.iter().map(PoolGauges::from).collect())
}

/// One compose pass's frame gauges.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct ComposeGauges {
    pub(crate) rows: u64,
    pub(crate) dispatches: u64,
    pub(crate) lagged: u64,
    pub(crate) remaining: u64,
}

impl From<&postretro_renderer::ShComposePassDiagnostics> for ComposeGauges {
    fn from(pass: &postretro_renderer::ShComposePassDiagnostics) -> Self {
        Self {
            rows: pass.rows_composed,
            dispatches: pass.dispatches,
            lagged: pass.lagged_rows_composed,
            remaining: pass.resident_rows_still_lagging,
        }
    }
}

/// The line's `now:` and compose-frame gauges at the window's close.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct ShGauges {
    pub(crate) targets: u64,
    pub(crate) lead: u64,
    pub(crate) sampleable: u64,
    pub(crate) queued: u64,
    pub(crate) ready: u64,
    pub(crate) permits: u64,
    /// The SH pools' ledger rows: dense, each sparse family, and the mover
    /// probe channel's pooled tables (section id 57).
    /// Mandatory prices the controller's mandatory targets. `None` on a
    /// partial window, which closes with no renderer to read.
    pub(crate) pools: Option<Vec<PoolGauges>>,
    /// The session's read and decode latencies; `None` before its first
    /// read, never a zero.
    pub(crate) read_latency_p50_ms: Option<f32>,
    pub(crate) read_latency_p95_ms: Option<f32>,
    pub(crate) read_latency_max_ms: Option<f32>,
    pub(crate) decode_latency_max_ms: Option<f32>,
    pub(crate) largest_drain_decoded_bytes: u64,
    pub(crate) slowest_install_ms: f64,
    pub(crate) slowest_steady_install_ms: f64,
    pub(crate) indirect_compose: ComposeGauges,
    pub(crate) static_direct_compose: ComposeGauges,
    pub(crate) animated_direct_compose: ComposeGauges,
    pub(crate) compose_planning_ms: f64,
}

impl ShGauges {
    fn from_live(now: &ShStreamingLiveDiagnostics, pools: Option<&[Pool]>) -> Self {
        // The worker's histograms read 0 with no sample; a session that has
        // read nothing has no latency.
        let sampled = |value: f32| (now.reads_issued > 0).then_some(value);
        Self {
            targets: now.target_clusters,
            lead: now.lead_clusters,
            sampleable: now.sampleable_clusters,
            queued: now.queued_clusters,
            ready: now.ready_clusters,
            permits: now.permits_in_use,
            pools: pool_gauges(pools),
            read_latency_p50_ms: sampled(now.read_latency_p50_ms),
            read_latency_p95_ms: sampled(now.read_latency_p95_ms),
            read_latency_max_ms: sampled(now.read_latency_max_ms),
            decode_latency_max_ms: sampled(now.decode_latency_max_ms),
            largest_drain_decoded_bytes: now.max_drain_decoded_bytes,
            slowest_install_ms: now.install_cpu_max_drain_micros as f64 / 1000.0,
            slowest_steady_install_ms: now.install_cpu_max_steady_drain_micros as f64 / 1000.0,
            indirect_compose: (&now.indirect_compose).into(),
            static_direct_compose: (&now.static_direct_compose).into(),
            animated_direct_compose: (&now.animated_direct_compose).into(),
            compose_planning_ms: now.compose_planning_cpu_micros as f64 / 1000.0,
        }
    }
}

/// `sh_streaming_window`: one closed window, or a session's final partial.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct ShWindowEvent {
    pub(crate) session: u64,
    pub(crate) partial: bool,
    pub(crate) elapsed_s: f64,
    pub(crate) delta: ShCounters,
    /// Since the session started.
    pub(crate) total: ShCounters,
    pub(crate) now: ShGauges,
}

/// One window's close: its session, whether it is a session's final
/// partial, and its length.
#[derive(Debug, Clone, Copy)]
pub(crate) struct WindowClose {
    pub(crate) session: u64,
    pub(crate) partial: bool,
    pub(crate) elapsed_s: f64,
}

impl ShWindowEvent {
    pub(crate) fn new(
        close: WindowClose,
        before: &ShStreamingLiveDiagnostics,
        now: &ShStreamingLiveDiagnostics,
        pools: Option<&[Pool]>,
    ) -> Self {
        let total = ShCounters::from_live(now);
        Self {
            session: close.session,
            partial: close.partial,
            elapsed_s: close.elapsed_s,
            delta: total.minus(&ShCounters::from_live(before)),
            total,
            now: ShGauges::from_live(now, pools),
        }
    }
}

pub(crate) fn emit_sh_window(
    close: WindowClose,
    before: &ShStreamingLiveDiagnostics,
    now: &ShStreamingLiveDiagnostics,
    pools: Option<&[Pool]>,
) {
    postretro_telemetry::emit_with(Kind::ShStreamingWindow, || {
        ShWindowEvent::new(close, before, now, pools)
    });
}

counters!(LightmapCounters, LightmapStreamingLiveDiagnostics, {
    pairs_requested: |d: &LightmapStreamingLiveDiagnostics| d.reads_requested,
    reads: |d: &LightmapStreamingLiveDiagnostics| d.physical_reads,
    lightmap_bytes_read: |d: &LightmapStreamingLiveDiagnostics| d.lightmap_bytes_read,
    shadowmask_bytes_read: |d: &LightmapStreamingLiveDiagnostics| d.shadowmask_bytes_read,
    installs: |d: &LightmapStreamingLiveDiagnostics| d.installs,
    evictions: |d: &LightmapStreamingLiveDiagnostics| d.evictions,
    refusals: |d: &LightmapStreamingLiveDiagnostics| d.refusals,
    deferrals: |d: &LightmapStreamingLiveDiagnostics| d.deferrals,
    holds: |d: &LightmapStreamingLiveDiagnostics| d.holds,
    hold_deferrals: |d: &LightmapStreamingLiveDiagnostics| d.hold_deferrals,
    holds_past_ceiling: |d: &LightmapStreamingLiveDiagnostics| d.holds_past_ceiling,
    resize_holds_past_ceiling: |d: &LightmapStreamingLiveDiagnostics| d.resize_holds_past_ceiling,
    growth_waits: |d: &LightmapStreamingLiveDiagnostics| d.growth_waits,
    growth_waits_past_ceiling: |d: &LightmapStreamingLiveDiagnostics| d.growth_waits_past_ceiling,
    failed_installs: |d: &LightmapStreamingLiveDiagnostics| d.failed_installs,
    failed_reads: |d: &LightmapStreamingLiveDiagnostics| d.failed_reads,
    cancelled_reads: |d: &LightmapStreamingLiveDiagnostics| d.cancelled_reads,
    repacks: |d: &LightmapStreamingLiveDiagnostics| d.repacks.lightmap,
    mask_repacks: |d: &LightmapStreamingLiveDiagnostics| d.repacks.mask,
    compactions: |d: &LightmapStreamingLiveDiagnostics| d.compactions.lightmap,
    mask_compactions: |d: &LightmapStreamingLiveDiagnostics| d.compactions.mask,
    compaction_rollbacks: |d: &LightmapStreamingLiveDiagnostics| d.compaction_rollbacks.lightmap,
    mask_compaction_rollbacks: |d: &LightmapStreamingLiveDiagnostics| d.compaction_rollbacks.mask,
    growths: |d: &LightmapStreamingLiveDiagnostics| d.growths.lightmap,
    mask_growths: |d: &LightmapStreamingLiveDiagnostics| d.growths.mask,
    missed_outside_baked_set: |d: &LightmapStreamingLiveDiagnostics| d.drawn_outside_baked_set,
    missed_not_resident: |d: &LightmapStreamingLiveDiagnostics| d.drawn_not_resident,
    // Apart from it: only a planar mirror draws them, optionally.
    mirror_misses: |d: &LightmapStreamingLiveDiagnostics| d.mirror_misses,
    // `missed_not_resident` split by cause, in block-frames; the line's
    // `(reach …, failed …)` group. Names follow SH's where the cause is the same.
    miss_reach: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.outside_reach,
    miss_in_flight: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.read_in_flight,
    miss_permit: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.waiting_on_permit,
    miss_in_hand_cap: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.waiting_on_in_hand_cap,
    miss_budget: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.held_by_drain_budget,
    miss_renderer_drain: |d: &LightmapStreamingLiveDiagnostics| {
        d.miss_buckets.awaiting_renderer_drain
    },
    miss_deferred: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.deferred_by_pool,
    miss_hold: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.waiting_on_hold,
    miss_stream: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.waiting_on_stream,
    miss_frame_budget: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.cut_by_frame_budget,
    miss_refused: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.refused,
    miss_failed: |d: &LightmapStreamingLiveDiagnostics| d.miss_buckets.failed,
});

/// The lightmap line's `now:` gauges at the window's close.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct LightmapGauges {
    pub(crate) lead_metres: f32,
    pub(crate) max_lead_metres: f32,
    pub(crate) resident_blocks: u64,
    pub(crate) blocks: u64,
    /// Decoded upload bytes of the resident and mandatory blocks: source
    /// figures, never a pool's slack; the pools' own bytes are `pools`.
    pub(crate) resident_lightmap_decoded_bytes: u64,
    pub(crate) resident_shadowmask_decoded_bytes: u64,
    pub(crate) mandatory_blocks: u64,
    pub(crate) mandatory_lightmap_decoded_bytes: u64,
    pub(crate) mandatory_shadowmask_decoded_bytes: u64,
    /// The most usable layers each pool has held, a count.
    pub(crate) peak_pool_layers: u32,
    pub(crate) mask_peak_pool_layers: u32,
    /// The lightmap and mask pools' ledger rows: usable layers and spare
    /// apart, the retiring generation beside them. `None` on a partial
    /// window, which closes with no renderer to read.
    pub(crate) pools: Option<Vec<PoolGauges>>,
    pub(crate) install_last_ms: f64,
    pub(crate) install_max_ms: f64,
    /// The longest ended level hold so far, in frames from its request drain
    /// to the drain that ended it: a repack's last slice, or a growth's or a
    /// planned resize's swap.
    pub(crate) longest_hold_frames: u32,
    /// The longest a sized growth waited to begin, the level not held.
    pub(crate) longest_growth_wait_frames: u32,
}

impl LightmapGauges {
    fn from_live(now: &LightmapStreamingLiveDiagnostics, pools: Option<&[Pool]>) -> Self {
        Self {
            lead_metres: now.lead_metres,
            max_lead_metres: now.max_lead_metres,
            resident_blocks: now.resident_blocks,
            blocks: now.block_count,
            resident_lightmap_decoded_bytes: now.resident_lightmap_bytes,
            resident_shadowmask_decoded_bytes: now.resident_shadowmask_bytes,
            mandatory_blocks: now.mandatory_blocks,
            mandatory_lightmap_decoded_bytes: now.mandatory_lightmap_bytes,
            mandatory_shadowmask_decoded_bytes: now.mandatory_shadowmask_bytes,
            peak_pool_layers: now.peak_pool_layers.lightmap,
            mask_peak_pool_layers: now.peak_pool_layers.mask,
            pools: pool_gauges(pools),
            install_last_ms: now.last_drain_install_micros as f64 / 1000.0,
            install_max_ms: now.max_drain_install_micros as f64 / 1000.0,
            longest_hold_frames: now.longest_hold_frames,
            longest_growth_wait_frames: now.longest_growth_wait_frames,
        }
    }
}

/// `lightmap_streaming_window`: one closed window, or a session's partial.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[cfg_attr(test, derive(serde::Deserialize))]
pub(crate) struct LightmapWindowEvent {
    pub(crate) session: u64,
    pub(crate) partial: bool,
    pub(crate) elapsed_s: f64,
    pub(crate) delta: LightmapCounters,
    pub(crate) total: LightmapCounters,
    pub(crate) now: LightmapGauges,
}

impl LightmapWindowEvent {
    pub(crate) fn new(
        close: WindowClose,
        before: &LightmapStreamingLiveDiagnostics,
        now: &LightmapStreamingLiveDiagnostics,
        pools: Option<&[Pool]>,
    ) -> Self {
        let total = LightmapCounters::from_live(now);
        Self {
            session: close.session,
            partial: close.partial,
            elapsed_s: close.elapsed_s,
            delta: total.minus(&LightmapCounters::from_live(before)),
            total,
            now: LightmapGauges::from_live(now, pools),
        }
    }
}

pub(crate) fn emit_lightmap_window(
    close: WindowClose,
    before: &LightmapStreamingLiveDiagnostics,
    now: &LightmapStreamingLiveDiagnostics,
    pools: Option<&[Pool]>,
) {
    postretro_telemetry::emit_with(Kind::LightmapStreamingWindow, || {
        LightmapWindowEvent::new(close, before, now, pools)
    });
}

/// The pools' physical bytes for a log line, from the same rows the event
/// carries: live of capacity, same unit on both sides.
pub(crate) struct PoolBytes {
    pub(crate) live: u64,
    pub(crate) capacity: u64,
    pub(crate) retiring: u64,
}

impl PoolBytes {
    pub(crate) fn of<'a>(pools: impl IntoIterator<Item = &'a Pool>) -> Self {
        let mut bytes = Self {
            live: 0,
            capacity: 0,
            retiring: 0,
        };
        for pool in pools {
            bytes.live += pool.rows.iter().map(|row| row.live_bytes).sum::<u64>();
            bytes.capacity += pool.capacity_bytes();
            bytes.retiring += pool.retiring_bytes;
        }
        bytes
    }
}

/// Byte counts for the streaming log lines, in binary units.
pub(crate) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    let value = bytes as f64;
    if value >= MIB {
        format!("{:.1} MiB", value / MIB)
    } else if value >= KIB {
        format!("{:.1} KiB", value / KIB)
    } else {
        format!("{bytes} B")
    }
}
