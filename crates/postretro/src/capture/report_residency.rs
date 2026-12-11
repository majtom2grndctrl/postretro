// Renderer-accounted residency in the capture measurement report: SH,
// lightmap-family and reflection probe rows, and lightmap block streaming.
// See: context/lib/rendering_pipeline.md §7.8

use postretro_renderer::LightmapStreamingLiveDiagnostics;
use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::lightmap::CaptureLightmapResidency;
use super::probes::CaptureProbeResidency;
use crate::render::{
    LightmapResidencyReport, ReflectionProbeResidencyReport, ResidencyAllocation,
    ResidencyAllocationShape, ResidencyAllocationState, ResidencySource, ShResidencyReport,
    ShStreamingLifecycleSummary,
};

#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ShResidencyReportJson {
    rows: Vec<ResidencyAllocationJson>,
    total_bytes: u64,
    /// Host memory beside the GPU rows, outside `total_bytes`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    host_rows: Vec<ShHostRowJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    streaming: Option<ShStreamingAllocationSummaryJson>,
    #[serde(skip_serializing_if = "Option::is_none")]
    streaming_lifecycle: Option<ShStreamingLifecycleSummaryJson>,
}

impl From<ShResidencyReport> for ShResidencyReportJson {
    fn from(report: ShResidencyReport) -> Self {
        let ShResidencyReport {
            allocations,
            total_bytes,
            host_rows,
            streaming,
            streaming_lifecycle,
        } = report;
        Self {
            rows: allocations
                .into_iter()
                .map(ResidencyAllocationJson::from)
                .collect(),
            total_bytes,
            host_rows: host_rows
                .into_iter()
                .map(|row| ShHostRowJson {
                    name: row.name.into(),
                    sources: row
                        .sources
                        .into_iter()
                        .map(ResidencySourceJson::from)
                        .collect(),
                    bytes: row.bytes,
                })
                .collect(),
            streaming: streaming.map(|summary| ShStreamingAllocationSummaryJson {
                fixed_metadata_bytes: summary.fixed_metadata_bytes,
                whole_resident_scatter_bytes: summary.whole_resident_scatter_bytes,
                active_capacity_bytes: summary.active_capacity_bytes,
                logical_occupancy_bytes: summary.logical_occupancy_bytes,
                retiring_capacity_bytes: summary.retiring_capacity_bytes,
                replacement_peak_bytes: summary.replacement_peak_bytes,
            }),
            streaming_lifecycle: streaming_lifecycle.map(ShStreamingLifecycleSummaryJson::from),
        }
    }
}

/// Lightmap-family rows, the same bytes the load log and dev panel print.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct LightmapResidencyReportJson {
    rows: Vec<ResidencyAllocationJson>,
    total_bytes: u64,
}

impl From<LightmapResidencyReport> for LightmapResidencyReportJson {
    fn from(report: LightmapResidencyReport) -> Self {
        Self {
            rows: report
                .allocations
                .into_iter()
                .map(ResidencyAllocationJson::from)
                .collect(),
            total_bytes: report.total_bytes,
        }
    }
}

/// Reflection probe rows, then the glossy overlay's and floor layer's target
/// rows while they exist, each pool's occupancy, and the level-id streams the
/// pools' readers resolve, which `total_bytes` leaves out because the fluid
/// and glossy meters count them. The install log prints the probe rows alone.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct ReflectionProbeResidencyReportJson {
    /// `stream` or `all-resident` (`POSTRETRO_REFLECTION_PROBE_STREAMING`),
    /// absent with no probes.
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<Cow<'static, str>>,
    rows: Vec<ResidencyAllocationJson>,
    total_bytes: u64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pools: Vec<ProbePoolJson>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    index_streams: Vec<ResidencyAllocationJson>,
    /// Bytes of `index_streams`, outside `total_bytes`.
    #[serde(default)]
    index_stream_bytes: u64,
    /// Drawn probes the streamed pools refused for capacity at the captured
    /// pose: they draw unbound. Absent where probes do not stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused_probes: Option<usize>,
    /// World probes in drawn cells the streamed pools never demanded because
    /// the captured pose has no camera cell (solid or exterior): an upper
    /// bound on those drawing unbound where all-resident draws them, since
    /// the reflection-distance test needs the cell's bounds. Stream/all-
    /// resident probe parity is exact only for poses inside a camera cell.
    /// Absent where probes do not stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    undemanded_without_cell: Option<usize>,
}

/// One class pool at the captured instant.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ProbePoolJson {
    class: Cow<'static, str>,
    slots: u32,
    resident: u32,
    bound: u32,
    /// The preload's refusals in this pool; absent where probes do not
    /// stream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refused: Option<usize>,
}

impl ReflectionProbeResidencyReportJson {
    pub(super) fn new(
        report: ReflectionProbeResidencyReport,
        preload: CaptureProbeResidency,
    ) -> Self {
        let index_stream_bytes = report.index_stream_bytes();
        Self {
            mode: report.mode.map(|mode| Cow::Borrowed(mode.as_str())),
            rows: report
                .allocations
                .into_iter()
                .map(ResidencyAllocationJson::from)
                .collect(),
            total_bytes: report.total_bytes,
            pools: report
                .pools
                .iter()
                .map(|pool| ProbePoolJson {
                    class: Cow::Owned(pool.class.to_string()),
                    slots: pool.slots,
                    resident: pool.resident,
                    bound: pool.bound,
                    refused: preload.streamed.map(|summary| summary.refused[pool.class]),
                })
                .collect(),
            index_streams: report
                .index_streams
                .into_iter()
                .map(ResidencyAllocationJson::from)
                .collect(),
            index_stream_bytes,
            refused_probes: preload.refused(),
            undemanded_without_cell: preload.undemanded_without_cell(),
        }
    }
}

/// Lightmap block residency at the captured instant: the mode, blocks
/// resident of the level's total, each streamed pool's layers, and
/// (streaming only) the residency counters.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct LightmapStreamingReportJson {
    mode: Cow<'static, str>,
    block_count: u32,
    resident_blocks: u32,
    forced_missing_blocks: u32,
    pool_layers: Option<u32>,
    mask_pool_layers: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    counters: Option<LightmapStreamingCountersJson>,
}

impl From<CaptureLightmapResidency> for LightmapStreamingReportJson {
    fn from(residency: CaptureLightmapResidency) -> Self {
        Self {
            mode: residency.mode.label().into(),
            block_count: residency.block_count,
            resident_blocks: residency.resident_blocks,
            forced_missing_blocks: residency.forced_missing_blocks,
            pool_layers: residency.pool_layers.map(|layers| layers.lightmap),
            mask_pool_layers: residency.pool_layers.map(|layers| layers.mask),
            counters: residency
                .counters
                .as_ref()
                .map(LightmapStreamingCountersJson::from),
        }
    }
}

/// Streamed lightmap counters after the capture's preload drain. Bytes are
/// per section: `lightmap` is id 22, `shadowmask` is id 42. Mandatory is the
/// view's camera cell's baked set within `lead_metres`, plus the pins.
/// Visible misses are the view's drawn blocks in two buckets, which may
/// overlap: outside the baked set, and not resident. The `miss_*` fields split
/// not resident by cause, in the unit `miss_unit` names, and sum to it.
/// Capture's forced-missing blocks (`force_missing_lightmap_blocks`) are never
/// read; capture has no read issuer, so they land in `miss_read_in_flight`,
/// and `forced_missing_blocks` counts them.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct LightmapStreamingCountersJson {
    lead_metres: f32,
    resident_lightmap_bytes: u64,
    resident_shadowmask_bytes: u64,
    mandatory_blocks: u64,
    mandatory_lightmap_bytes: u64,
    mandatory_shadowmask_bytes: u64,
    pool_bytes: u64,
    mask_pool_bytes: u64,
    peak_pool_layers: u32,
    mask_peak_pool_layers: u32,
    repacks: u64,
    mask_repacks: u64,
    /// Of the repacks, those that escalated to compaction.
    compactions: u64,
    mask_compactions: u64,
    /// Compactions that found no copy order: the layout stood, and the drain
    /// fell back to the downward pass, then growth.
    compaction_rollbacks: u64,
    mask_compaction_rollbacks: u64,
    growths: u64,
    mask_growths: u64,
    growth_transient_peak_bytes: u64,
    last_drain_install_micros: u64,
    max_drain_install_micros: u64,
    lightmap_bytes_read: u64,
    shadowmask_bytes_read: u64,
    visible_misses_outside_baked_set: u64,
    visible_misses_not_resident: u64,
    miss_unit: Cow<'static, str>,
    miss_outside_reach: u64,
    miss_read_in_flight: u64,
    miss_waiting_on_permit: u64,
    miss_waiting_on_in_hand_cap: u64,
    miss_held_by_drain_budget: u64,
    miss_awaiting_renderer_drain: u64,
    miss_deferred_by_pool: u64,
    miss_refused: u64,
    miss_failed: u64,
    failed_installs: u64,
    failed_reads: u64,
    refusals: u64,
    deferrals: u64,
}

impl From<&LightmapStreamingLiveDiagnostics> for LightmapStreamingCountersJson {
    fn from(live: &LightmapStreamingLiveDiagnostics) -> Self {
        Self {
            lead_metres: live.lead_metres,
            resident_lightmap_bytes: live.resident_lightmap_bytes,
            resident_shadowmask_bytes: live.resident_shadowmask_bytes,
            mandatory_blocks: live.mandatory_blocks,
            mandatory_lightmap_bytes: live.mandatory_lightmap_bytes,
            mandatory_shadowmask_bytes: live.mandatory_shadowmask_bytes,
            pool_bytes: live.pool_bytes.lightmap,
            mask_pool_bytes: live.pool_bytes.mask,
            peak_pool_layers: live.peak_pool_layers.lightmap,
            mask_peak_pool_layers: live.peak_pool_layers.mask,
            repacks: live.repacks.lightmap,
            mask_repacks: live.repacks.mask,
            compactions: live.compactions.lightmap,
            mask_compactions: live.compactions.mask,
            compaction_rollbacks: live.compaction_rollbacks.lightmap,
            mask_compaction_rollbacks: live.compaction_rollbacks.mask,
            growths: live.growths.lightmap,
            mask_growths: live.growths.mask,
            growth_transient_peak_bytes: live.growth_transient_peak_bytes,
            last_drain_install_micros: live.last_drain_install_micros,
            max_drain_install_micros: live.max_drain_install_micros,
            lightmap_bytes_read: live.lightmap_bytes_read,
            shadowmask_bytes_read: live.shadowmask_bytes_read,
            visible_misses_outside_baked_set: live.drawn_outside_baked_set,
            visible_misses_not_resident: live.drawn_not_resident,
            miss_unit: LIGHTMAP_MISS_UNIT.into(),
            miss_outside_reach: live.miss_buckets.outside_reach,
            miss_read_in_flight: live.miss_buckets.read_in_flight,
            miss_waiting_on_permit: live.miss_buckets.waiting_on_permit,
            miss_waiting_on_in_hand_cap: live.miss_buckets.waiting_on_in_hand_cap,
            miss_held_by_drain_budget: live.miss_buckets.held_by_drain_budget,
            miss_awaiting_renderer_drain: live.miss_buckets.awaiting_renderer_drain,
            miss_deferred_by_pool: live.miss_buckets.deferred_by_pool,
            miss_refused: live.miss_buckets.refused,
            miss_failed: live.miss_buckets.failed,
            failed_installs: live.failed_installs,
            failed_reads: live.failed_reads,
            refusals: live.refusals,
            deferrals: live.deferrals,
        }
    }
}

/// SH counts a visible miss once per continuous visible episode.
const SH_MISS_UNIT: &str = "episodes";
/// The lightmap counts a visible miss once per drawn block per frame.
const LIGHTMAP_MISS_UNIT: &str = "block-frames";

/// Streaming values remain outside descriptor rows because logical occupancy
/// and replacement peak are accounting views, not new wgpu allocations.
#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ShStreamingAllocationSummaryJson {
    fixed_metadata_bytes: u64,
    whole_resident_scatter_bytes: u64,
    active_capacity_bytes: u64,
    logical_occupancy_bytes: u64,
    retiring_capacity_bytes: u64,
    replacement_peak_bytes: u64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ShStreamingLifecycleSummaryJson {
    encoded_current_bytes: u64,
    encoded_high_water_upper_bound_bytes: u64,
    decoding_current_bytes: u64,
    decoding_high_water_upper_bound_bytes: u64,
    ready_current_bytes: u64,
    ready_high_water_upper_bound_bytes: u64,
    permits_in_use: u64,
    target_clusters: u64,
    absent_clusters: u64,
    queued_clusters: u64,
    ready_clusters: u64,
    installed_uncomposed_clusters: u64,
    sampleable_clusters: u64,
    failed_clusters: u64,
    misses: u64,
    /// The unit of `misses` and its buckets.
    miss_unit: Cow<'static, str>,
    /// `misses` by cause: outside reach, trimmed by pressure, read in flight,
    /// held by the drain budget, awaiting compose, failed, device limited.
    miss_outside_reach: u64,
    miss_trimmed_by_pressure: u64,
    miss_read_in_flight: u64,
    miss_held_by_drain_budget: u64,
    miss_awaiting_compose: u64,
    miss_device_limited: u64,
    miss_at_whole_map_cap: u64,
    miss_failed: u64,
    rereads: u64,
    installs: u64,
    evictions: u64,
    retries: u64,
    lead_clusters: u64,
    cancelled_requests: u64,
    discarded_reads: u64,
    discarded_read_bytes: u64,
    decoded_bytes_installed: u64,
    last_drain_decoded_bytes: u64,
    max_drain_decoded_bytes: u64,
    budget_limited_drains: u64,
    reads_issued: u64,
    coalesced_reads: u64,
    read_bytes: u64,
    gap_bytes: u64,
    read_latency_p50_ms: f32,
    read_latency_p95_ms: f32,
    read_latency_max_ms: f32,
    decode_latency_max_ms: f32,
    install_cpu_total_micros: u64,
    install_cpu_max_drain_micros: u64,
    install_cpu_last_drain_micros: u64,
    install_cpu_max_steady_drain_micros: u64,
    pool_growth_events: u64,
    pool_growth_bytes: u64,
    pool_growth_cpu_micros: u64,
    indirect_compose: ShComposePassDiagnosticsJson,
    static_direct_compose: ShComposePassDiagnosticsJson,
    animated_direct_compose: ShComposePassDiagnosticsJson,
    compose_planning_cpu_micros: u64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ShComposePassDiagnosticsJson {
    rows_composed: u64,
    entry_rows_composed: u64,
    dispatches: u64,
    lagged_rows_composed: u64,
    resident_rows_still_lagging: u64,
}

impl From<postretro_renderer::ShComposePassDiagnostics> for ShComposePassDiagnosticsJson {
    fn from(diagnostics: postretro_renderer::ShComposePassDiagnostics) -> Self {
        Self {
            rows_composed: diagnostics.rows_composed,
            entry_rows_composed: diagnostics.entry_rows_composed,
            dispatches: diagnostics.dispatches,
            lagged_rows_composed: diagnostics.lagged_rows_composed,
            resident_rows_still_lagging: diagnostics.resident_rows_still_lagging,
        }
    }
}

impl From<ShStreamingLifecycleSummary> for ShStreamingLifecycleSummaryJson {
    fn from(summary: ShStreamingLifecycleSummary) -> Self {
        Self {
            encoded_current_bytes: summary.encoded_current_bytes,
            encoded_high_water_upper_bound_bytes: summary.encoded_high_water_upper_bound_bytes,
            decoding_current_bytes: summary.decoding_current_bytes,
            decoding_high_water_upper_bound_bytes: summary.decoding_high_water_upper_bound_bytes,
            ready_current_bytes: summary.ready_current_bytes,
            ready_high_water_upper_bound_bytes: summary.ready_high_water_upper_bound_bytes,
            permits_in_use: summary.permits_in_use,
            target_clusters: summary.target_clusters,
            absent_clusters: summary.absent_clusters,
            queued_clusters: summary.queued_clusters,
            ready_clusters: summary.ready_clusters,
            installed_uncomposed_clusters: summary.installed_uncomposed_clusters,
            sampleable_clusters: summary.sampleable_clusters,
            failed_clusters: summary.failed_clusters,
            misses: summary.misses,
            miss_unit: SH_MISS_UNIT.into(),
            miss_outside_reach: summary.miss_buckets.outside_reach,
            miss_trimmed_by_pressure: summary.miss_buckets.trimmed_by_pressure,
            miss_read_in_flight: summary.miss_buckets.read_in_flight,
            miss_held_by_drain_budget: summary.miss_buckets.held_by_drain_budget,
            miss_awaiting_compose: summary.miss_buckets.awaiting_compose,
            miss_device_limited: summary.miss_buckets.device_limited,
            miss_at_whole_map_cap: summary.miss_buckets.at_whole_map_cap,
            miss_failed: summary.miss_buckets.failed,
            rereads: summary.rereads,
            installs: summary.installs,
            evictions: summary.evictions,
            retries: summary.retries,
            lead_clusters: summary.lead_clusters,
            cancelled_requests: summary.cancelled_requests,
            discarded_reads: summary.discarded_reads,
            discarded_read_bytes: summary.discarded_read_bytes,
            decoded_bytes_installed: summary.decoded_bytes_installed,
            last_drain_decoded_bytes: summary.last_drain_decoded_bytes,
            max_drain_decoded_bytes: summary.max_drain_decoded_bytes,
            budget_limited_drains: summary.budget_limited_drains,
            reads_issued: summary.reads_issued,
            coalesced_reads: summary.coalesced_reads,
            read_bytes: summary.read_bytes,
            gap_bytes: summary.gap_bytes,
            read_latency_p50_ms: summary.read_latency_p50_ms,
            read_latency_p95_ms: summary.read_latency_p95_ms,
            read_latency_max_ms: summary.read_latency_max_ms,
            decode_latency_max_ms: summary.decode_latency_max_ms,
            install_cpu_total_micros: summary.install_cpu_total_micros,
            install_cpu_max_drain_micros: summary.install_cpu_max_drain_micros,
            install_cpu_last_drain_micros: summary.install_cpu_last_drain_micros,
            install_cpu_max_steady_drain_micros: summary.install_cpu_max_steady_drain_micros,
            pool_growth_events: summary.pool_growth_events,
            pool_growth_bytes: summary.pool_growth_bytes,
            pool_growth_cpu_micros: summary.pool_growth_cpu_micros,
            indirect_compose: summary.indirect_compose.into(),
            static_direct_compose: summary.static_direct_compose.into(),
            animated_direct_compose: summary.animated_direct_compose.into(),
            compose_planning_cpu_micros: summary.compose_planning_cpu_micros,
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ShHostRowJson {
    name: Cow<'static, str>,
    sources: Vec<ResidencySourceJson>,
    bytes: u64,
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
struct ResidencyAllocationJson {
    name: Cow<'static, str>,
    sources: Vec<ResidencySourceJson>,
    bytes: u64,
    state: ResidencyStateJson,
    shape: ResidencyShapeJson,
}

impl From<ResidencyAllocation> for ResidencyAllocationJson {
    fn from(row: ResidencyAllocation) -> Self {
        Self {
            name: row.name.into(),
            sources: row
                .sources
                .into_iter()
                .map(ResidencySourceJson::from)
                .collect(),
            bytes: row.bytes,
            state: ResidencyStateJson::from(row.state),
            shape: ResidencyShapeJson::from(row.shape),
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ResidencySourceJson {
    Section { id: u16 },
    Derived,
}

impl From<ResidencySource> for ResidencySourceJson {
    fn from(source: ResidencySource) -> Self {
        match source {
            ResidencySource::Section(id) => Self::Section { id },
            ResidencySource::Derived => Self::Derived,
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum ResidencyStateJson {
    Data,
    Dummy,
    Fallback,
}

impl From<ResidencyAllocationState> for ResidencyStateJson {
    fn from(state: ResidencyAllocationState) -> Self {
        match state {
            ResidencyAllocationState::Data => Self::Data,
            ResidencyAllocationState::Dummy => Self::Dummy,
            ResidencyAllocationState::Fallback => Self::Fallback,
        }
    }
}

#[derive(Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum ResidencyShapeJson {
    Texture {
        format: Cow<'static, str>,
        dimension: Cow<'static, str>,
        extent: [u32; 3],
    },
    Buffer {
        binding_bytes: u64,
    },
}

impl From<ResidencyAllocationShape> for ResidencyShapeJson {
    fn from(shape: ResidencyAllocationShape) -> Self {
        match shape {
            ResidencyAllocationShape::Texture {
                format,
                dimension,
                extent,
            } => Self::Texture {
                format: format.into(),
                dimension: dimension.into(),
                extent,
            },
            ResidencyAllocationShape::Buffer { binding_bytes } => Self::Buffer { binding_bytes },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::lightmap_pool::PerPool;

    // A streamed capture records the residency counters under
    // `lightmap_streaming.counters`, field for field.
    #[test]
    fn lightmap_streaming_counters_serialize_every_measured_field() {
        let live = postretro_renderer::LightmapStreamingLiveDiagnostics {
            lead_metres: 16.0,
            resident_lightmap_bytes: 1,
            resident_shadowmask_bytes: 2,
            mandatory_blocks: 3,
            mandatory_lightmap_bytes: 4,
            mandatory_shadowmask_bytes: 5,
            pool_bytes: PerPool {
                lightmap: 6,
                mask: 21,
            },
            peak_pool_layers: PerPool {
                lightmap: 7,
                mask: 22,
            },
            repacks: PerPool {
                lightmap: 8,
                mask: 23,
            },
            compactions: PerPool {
                lightmap: 25,
                mask: 26,
            },
            compaction_rollbacks: PerPool {
                lightmap: 27,
                mask: 28,
            },
            growths: PerPool {
                lightmap: 9,
                mask: 24,
            },
            growth_transient_peak_bytes: 10,
            last_drain_install_micros: 11,
            max_drain_install_micros: 12,
            lightmap_bytes_read: 13,
            shadowmask_bytes_read: 14,
            drawn_outside_baked_set: 15,
            drawn_not_resident: 16,
            miss_buckets: postretro_renderer::LightmapMissBuckets {
                outside_reach: 31,
                read_in_flight: 32,
                waiting_on_permit: 33,
                waiting_on_in_hand_cap: 34,
                held_by_drain_budget: 35,
                awaiting_renderer_drain: 36,
                deferred_by_pool: 37,
                refused: 38,
                failed: 39,
            },
            failed_installs: 17,
            failed_reads: 18,
            refusals: 19,
            deferrals: 20,
            ..Default::default()
        };
        let json = serde_json::to_value(LightmapStreamingReportJson::from(
            CaptureLightmapResidency {
                mode: super::super::lightmap::CaptureLightmapMode::Stream,
                block_count: 198,
                resident_blocks: 41,
                forced_missing_blocks: 0,
                pool_layers: Some(PerPool {
                    lightmap: 7,
                    mask: 22,
                }),
                counters: Some(live),
            },
        ))
        .unwrap();
        let expected = serde_json::json!({
            "lead_metres": 16.0,
            "resident_lightmap_bytes": 1,
            "resident_shadowmask_bytes": 2,
            "mandatory_blocks": 3,
            "mandatory_lightmap_bytes": 4,
            "mandatory_shadowmask_bytes": 5,
            "pool_bytes": 6,
            "mask_pool_bytes": 21,
            "peak_pool_layers": 7,
            "mask_peak_pool_layers": 22,
            "repacks": 8,
            "mask_repacks": 23,
            "compactions": 25,
            "mask_compactions": 26,
            "compaction_rollbacks": 27,
            "mask_compaction_rollbacks": 28,
            "growths": 9,
            "mask_growths": 24,
            "growth_transient_peak_bytes": 10,
            "last_drain_install_micros": 11,
            "max_drain_install_micros": 12,
            "lightmap_bytes_read": 13,
            "shadowmask_bytes_read": 14,
            "visible_misses_outside_baked_set": 15,
            "visible_misses_not_resident": 16,
            "miss_unit": "block-frames",
            "miss_outside_reach": 31,
            "miss_read_in_flight": 32,
            "miss_waiting_on_permit": 33,
            "miss_waiting_on_in_hand_cap": 34,
            "miss_held_by_drain_budget": 35,
            "miss_awaiting_renderer_drain": 36,
            "miss_deferred_by_pool": 37,
            "miss_refused": 38,
            "miss_failed": 39,
            "failed_installs": 17,
            "failed_reads": 18,
            "refusals": 19,
            "deferrals": 20,
        });
        assert_eq!(json["counters"], expected);
        assert_eq!(json["mode"], "stream");
    }
}
