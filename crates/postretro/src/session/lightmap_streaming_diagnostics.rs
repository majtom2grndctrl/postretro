//! Live lightmap streaming diagnostics: one plain-data view assembled from the
//! controller, the read route, the level's file-read counters, and the
//! renderer's pool, plus the periodic `[Lightmap streaming]` log line, whose
//! pool figures are the memory ledger's pool rows, read only when a line is
//! due.
//! See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency), §12 (Memory Accounting)

use postretro_level_format::SectionId;
use postretro_level_loader::PrlReadCounters;
use postretro_memory::{Pool, PoolId, PoolPart, PoolRoom};
use postretro_renderer::{LightmapStreamCounters, LightmapStreamingLiveDiagnostics};

use super::sh_streaming_diagnostics::DIAGNOSTICS_LOG_INTERVAL_SECONDS;
use super::streaming_window_events::{WindowClose, format_bytes};
use crate::lightmap_streaming::controller::LightmapResidencyController;
use crate::lightmap_streaming::route::LightmapRouteLedger;

/// Bytes read per PRL section. The level's [`PrlReadCounters`] in the game
/// and capture; tests substitute fixed values.
pub(crate) trait SectionReadBytes {
    fn section_bytes(&self, section_id: u32) -> u64;
}

impl SectionReadBytes for PrlReadCounters {
    fn section_bytes(&self, section_id: u32) -> u64 {
        PrlReadCounters::section_bytes(self, section_id)
    }
}

/// Refreshes `live` in place from every source. Field writes only: a steady
/// frame allocates nothing. A `None` renderer or read source leaves those
/// fields as they were.
pub(crate) fn assemble_live_diagnostics(
    live: &mut LightmapStreamingLiveDiagnostics,
    controller: &LightmapResidencyController,
    ledger: &LightmapRouteLedger,
    renderer: Option<&LightmapStreamCounters>,
    reads: Option<&dyn SectionReadBytes>,
) {
    live.lead_metres = controller.lead_metres();
    live.max_lead_metres = controller.max_lead_metres();

    let residency = controller.residency_bytes();
    live.block_count = controller.block_count() as u64;
    live.resident_blocks = u64::from(residency.resident_blocks);
    live.resident_lightmap_bytes = residency.resident_lightmap_bytes;
    live.resident_shadowmask_bytes = residency.resident_shadowmask_bytes;
    live.mandatory_blocks = u64::from(residency.mandatory_blocks);
    live.mandatory_lightmap_bytes = residency.mandatory_lightmap_bytes;
    live.mandatory_shadowmask_bytes = residency.mandatory_shadowmask_bytes;
    let report = controller.pool_report();
    live.band_headroom_texels = report.map(|pool| pool.band_headroom_texels);
    live.in_flight_read_bytes = ledger.in_memory_bytes();
    live.physical_reads = ledger.physical_reads();

    let counters = controller.counters();
    live.reads_requested = counters.reads_requested;
    live.installs = counters.installs;
    live.evictions = counters.evictions;
    live.refusals = counters.refusals;
    live.deferrals = counters.deferrals;
    live.holds = counters.holds;
    live.hold_deferrals = counters.hold_deferrals;
    live.longest_hold_frames = counters.longest_hold_frames;
    live.holds_past_ceiling = counters.holds_past_ceiling;
    live.resize_holds_past_ceiling = counters.resize_holds_past_ceiling;
    live.growth_waits = counters.growth_waits;
    live.longest_growth_wait_frames = counters.longest_growth_wait_frames;
    live.growth_waits_past_ceiling = counters.growth_waits_past_ceiling;
    live.failed_reads = counters.failed_reads;
    live.failed_installs = counters.failed_installs;
    live.cancelled_reads = counters.cancelled_reads;
    live.drawn_outside_baked_set = counters.drawn_outside_baked_set;
    live.drawn_not_resident = counters.drawn_not_resident;
    live.mirror_misses = counters.mirror_misses;
    live.last_frame_drawn_outside_baked_set = counters.last_frame_drawn_outside_baked_set;
    live.last_frame_drawn_not_resident = counters.last_frame_drawn_not_resident;
    live.miss_buckets = counters.miss_buckets;

    if let Some(reads) = reads {
        live.lightmap_bytes_read = reads.section_bytes(SectionId::Lightmap as u32);
        live.shadowmask_bytes_read = reads.section_bytes(SectionId::ShadowmaskAtlas as u32);
    }
    if let Some(renderer) = renderer {
        live.record_renderer_counters(renderer);
    }
}

/// Throttles the periodic log line, on [`ShStreamingLogWindow`]'s cadence: a
/// line needs a full interval since the previous one and a change since then,
/// so an idle level stays silent. The last-frame miss gauges alone are not a
/// change; the cumulative miss counts behind them are.
///
/// [`ShStreamingLogWindow`]: super::sh_streaming_diagnostics::ShStreamingLogWindow
///
/// Each line is also a telemetry window; the session's end closes a final
/// partial one, which has no line.
#[derive(Debug)]
pub(crate) struct LightmapStreamingLogWindow {
    session: u64,
    window_start: Option<f64>,
    /// The latest observed time and snapshot, which a session's end closes
    /// its partial window at. Plain copies: observing allocates nothing.
    last_seconds: f64,
    last_live: LightmapStreamingLiveDiagnostics,
    baseline: LightmapStreamingLiveDiagnostics,
}

impl Default for LightmapStreamingLogWindow {
    fn default() -> Self {
        Self {
            session: super::streaming_window_events::next_streaming_session(),
            window_start: None,
            last_seconds: 0.0,
            last_live: LightmapStreamingLiveDiagnostics::default(),
            baseline: LightmapStreamingLiveDiagnostics::default(),
        }
    }
}

impl Drop for LightmapStreamingLogWindow {
    fn drop(&mut self) {
        self.finish();
    }
}

impl LightmapStreamingLogWindow {
    /// Opens the window of a load that commits at `now_seconds`. A load that
    /// streamed beside a running level opens it there, over what `live` already
    /// counts, and no line or event reports those counts. One with every frame
    /// to itself opens it at `alone_since`, its first drain, over nothing.
    pub(crate) fn open(
        &mut self,
        now_seconds: f64,
        live: &LightmapStreamingLiveDiagnostics,
        alone_since: Option<f64>,
    ) {
        self.window_start = Some(alone_since.unwrap_or(now_seconds));
        self.baseline = match alone_since {
            Some(_) => LightmapStreamingLiveDiagnostics::default(),
            None => *live,
        };
        self.last_seconds = now_seconds;
        self.last_live = *live;
    }

    /// Offers this frame's snapshot. `pools` reads the lightmap and mask
    /// pools' ledger rows after the frame's drain; it runs only when a line
    /// is due, so a frame that closes no window reads and allocates nothing.
    /// `None` from it leaves the line's pool figures unread.
    pub(crate) fn observe(
        &mut self,
        now_seconds: f64,
        live: &LightmapStreamingLiveDiagnostics,
        pools: impl FnOnce() -> Option<Vec<Pool>>,
    ) {
        self.last_seconds = now_seconds;
        self.last_live = *live;
        if let Some(line) = self.line_if_due(now_seconds, live, pools) {
            log::info!("{line}");
        }
    }

    /// The session ends (it drops with the window): a window that has
    /// counted something since its last line closes as a partial, with no
    /// line. An idle one emits nothing. It closes outside a frame, with no
    /// renderer to read, so its pool rows are absent.
    pub(crate) fn finish(&mut self) {
        let Some(start) = self.window_start.take() else {
            return;
        };
        if without_frame_gauges(&self.last_live) == without_frame_gauges(&self.baseline) {
            return;
        }
        super::streaming_window_events::emit_lightmap_window(
            WindowClose {
                session: self.session,
                partial: true,
                elapsed_s: self.last_seconds - start,
            },
            &self.baseline,
            &self.last_live,
            None,
        );
    }

    fn line_if_due(
        &mut self,
        now_seconds: f64,
        live: &LightmapStreamingLiveDiagnostics,
        pools: impl FnOnce() -> Option<Vec<Pool>>,
    ) -> Option<String> {
        let start = *self.window_start.get_or_insert(now_seconds);
        let elapsed = now_seconds - start;
        if elapsed < DIAGNOSTICS_LOG_INTERVAL_SECONDS
            || without_frame_gauges(live) == without_frame_gauges(&self.baseline)
        {
            return None;
        }
        let pools = pools();
        let line = format_line(elapsed, &self.baseline, live, pools.as_deref());
        super::streaming_window_events::emit_lightmap_window(
            WindowClose {
                session: self.session,
                partial: false,
                elapsed_s: elapsed,
            },
            &self.baseline,
            live,
            pools.as_deref(),
        );
        self.baseline = *live;
        self.window_start = Some(now_seconds);
        Some(line)
    }
}

fn without_frame_gauges(
    live: &LightmapStreamingLiveDiagnostics,
) -> LightmapStreamingLiveDiagnostics {
    LightmapStreamingLiveDiagnostics {
        last_frame_drawn_outside_baked_set: 0,
        last_frame_drawn_not_resident: 0,
        ..*live
    }
}

/// One layered pool's physical bytes from its ledger rows: usable layers'
/// live of capacity, the spare and the retiring generation apart, band
/// headroom, and the footprint peak; `peak_layers` is the session's count.
fn layered_pool_phrase(pools: Option<&[Pool]>, id: PoolId, peak_layers: u32) -> String {
    let Some(pools) = pools else {
        return "rows unread".to_owned();
    };
    let Some(pool) = pools.iter().find(|pool| pool.pool == id) else {
        return "none".to_owned();
    };
    let part = |part| pool.rows.iter().find(|row| row.part == part);
    let usable = part(PoolPart::Layers);
    let (layers, headroom) = match usable.map(|row| &row.room) {
        Some(PoolRoom::Layers(room)) => (room.layers, room.band_headroom_bytes),
        _ => (0, 0),
    };
    format!(
        "{layers} layers (peak {peak_layers}) {live} of {capacity} + {spare} spare + \
         {retiring} retiring, headroom {headroom}, footprint peak {footprint}",
        live = format_bytes(usable.map_or(0, |row| row.live_bytes)),
        capacity = format_bytes(usable.map_or(0, |row| row.capacity_bytes)),
        // No spare row means the pool could not tell which layer is spare,
        // not that it holds none.
        spare = part(PoolPart::Spare).map_or_else(
            || "unknown".to_owned(),
            |row| format_bytes(row.capacity_bytes)
        ),
        retiring = format_bytes(pool.retiring_bytes),
        headroom = format_bytes(headroom),
        footprint = format_bytes(pool.footprint_high_water_bytes),
    )
}

/// Window deltas first, then current gauges and running maxima, on one line.
/// Pool figures come from `pools`, the ledger's rows; decoded figures say so.
fn format_line(
    elapsed_seconds: f64,
    before: &LightmapStreamingLiveDiagnostics,
    now: &LightmapStreamingLiveDiagnostics,
    pools: Option<&[Pool]>,
) -> String {
    let delta =
        |pick: fn(&LightmapStreamingLiveDiagnostics) -> u64| pick(now).saturating_sub(pick(before));
    format!(
        "[Lightmap streaming] last {elapsed_seconds:.1} s: {requested} pairs requested \
         ({reads} reads, id 22 {read_22}, id 42 {read_42}), {installs} installs, \
         {evictions} evictions, {refusals} refusals, {deferrals} deferrals, {holds} holds \
         ({hold_deferrals} pairs waited, {holds_past_ceiling} past ceiling, \
         {resize_holds_past_ceiling} resizes past it), {growth_waits} growths made to wait \
         ({growth_waits_past_ceiling} past ceiling), \
         {failed_installs} failed installs, {failed_reads} failed reads, {repacks} repacks \
         ({mask_repacks} mask), {compactions} compactions ({mask_compactions} mask), \
         {rollbacks} compaction rollbacks ({mask_rollbacks} mask), {growths} growths \
         ({mask_growths} mask), visible misses in block-frames (may overlap) {outside} \
         outside baked set, {not_resident} not resident (reach {miss_reach}, in flight \
         {miss_in_flight}, permit {miss_permit}, in-hand cap {miss_in_hand}, budget \
         {miss_budget}, renderer drain {miss_renderer}, deferred {miss_deferred}, hold \
         {miss_hold}, stream {miss_stream}, frame budget {miss_frame_budget}, refused \
         {miss_refused}, failed {miss_failed}), {mirror_misses} an optional mirror's \
         | now: lead {lead:.1} of {max_lead:.1} m, resident {resident_blocks} of {blocks} \
         blocks {resident} decoded (id 22 {resident_22}, id 42 {resident_42}), mandatory \
         {mandatory_blocks} blocks {mandatory} decoded (id 22 {mandatory_22}, id 42 \
         {mandatory_42}), pool {pool}, mask pool {mask_pool}, install last \
         {install_last_ms:.2} ms / max {install_max_ms:.2} ms",
        requested = delta(|d| d.reads_requested),
        reads = delta(|d| d.physical_reads),
        read_22 = format_bytes(delta(|d| d.lightmap_bytes_read)),
        read_42 = format_bytes(delta(|d| d.shadowmask_bytes_read)),
        installs = delta(|d| d.installs),
        evictions = delta(|d| d.evictions),
        refusals = delta(|d| d.refusals),
        deferrals = delta(|d| d.deferrals),
        holds = delta(|d| d.holds),
        hold_deferrals = delta(|d| d.hold_deferrals),
        holds_past_ceiling = delta(|d| d.holds_past_ceiling),
        resize_holds_past_ceiling = delta(|d| d.resize_holds_past_ceiling),
        growth_waits = delta(|d| d.growth_waits),
        growth_waits_past_ceiling = delta(|d| d.growth_waits_past_ceiling),
        failed_installs = delta(|d| d.failed_installs),
        failed_reads = delta(|d| d.failed_reads),
        repacks = delta(|d| d.repacks.lightmap),
        mask_repacks = delta(|d| d.repacks.mask),
        compactions = delta(|d| d.compactions.lightmap),
        mask_compactions = delta(|d| d.compactions.mask),
        rollbacks = delta(|d| d.compaction_rollbacks.lightmap),
        mask_rollbacks = delta(|d| d.compaction_rollbacks.mask),
        growths = delta(|d| d.growths.lightmap),
        mask_growths = delta(|d| d.growths.mask),
        outside = delta(|d| d.drawn_outside_baked_set),
        not_resident = delta(|d| d.drawn_not_resident),
        mirror_misses = delta(|d| d.mirror_misses),
        miss_reach = delta(|d| d.miss_buckets.outside_reach),
        miss_in_flight = delta(|d| d.miss_buckets.read_in_flight),
        miss_permit = delta(|d| d.miss_buckets.waiting_on_permit),
        miss_in_hand = delta(|d| d.miss_buckets.waiting_on_in_hand_cap),
        miss_budget = delta(|d| d.miss_buckets.held_by_drain_budget),
        miss_renderer = delta(|d| d.miss_buckets.awaiting_renderer_drain),
        miss_deferred = delta(|d| d.miss_buckets.deferred_by_pool),
        miss_hold = delta(|d| d.miss_buckets.waiting_on_hold),
        miss_stream = delta(|d| d.miss_buckets.waiting_on_stream),
        miss_frame_budget = delta(|d| d.miss_buckets.cut_by_frame_budget),
        miss_refused = delta(|d| d.miss_buckets.refused),
        miss_failed = delta(|d| d.miss_buckets.failed),
        lead = now.lead_metres,
        max_lead = now.max_lead_metres,
        resident_blocks = now.resident_blocks,
        blocks = now.block_count,
        resident = format_bytes(now.resident_bytes()),
        resident_22 = format_bytes(now.resident_lightmap_bytes),
        resident_42 = format_bytes(now.resident_shadowmask_bytes),
        mandatory_blocks = now.mandatory_blocks,
        mandatory = format_bytes(now.mandatory_bytes()),
        mandatory_22 = format_bytes(now.mandatory_lightmap_bytes),
        mandatory_42 = format_bytes(now.mandatory_shadowmask_bytes),
        pool = layered_pool_phrase(pools, PoolId::Lightmap, now.peak_pool_layers.lightmap),
        mask_pool = layered_pool_phrase(pools, PoolId::LightmapMask, now.peak_pool_layers.mask),
        install_last_ms = now.last_drain_install_micros as f64 / 1000.0,
        install_max_ms = now.max_drain_install_micros as f64 / 1000.0,
    )
}

#[cfg(test)]
#[path = "lightmap_streaming_diagnostics_tests.rs"]
mod tests;
