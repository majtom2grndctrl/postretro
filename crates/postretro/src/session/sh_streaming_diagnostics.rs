//! Live SH streaming diagnostics: one plain-data view assembled from the
//! controller, the worker threads, and the renderer, plus the periodic
//! `[SH streaming]` log line, whose pool figures are the memory ledger's
//! pool rows, read only when a line is due.
//! See: context/lib/rendering_pipeline.md §"Cluster SH residency", §12 (Memory Accounting).

use postretro_memory::Pool;
use postretro_renderer::{ShResidencySnapshot, ShStreamingLiveDiagnostics};

use super::sh_async_workers::ShWorkerStats;
use super::streaming_window_events::{PoolBytes, WindowClose, format_bytes};
use crate::sh_streaming::controller::{MAX_STREAM_PERMITS, ShResidencyControllerSnapshot};

/// Minimum monotonic render time between two periodic log lines.
pub(super) const DIAGNOSTICS_LOG_INTERVAL_SECONDS: f64 = 5.0;

/// Refreshes `live` in place. A `None` source leaves its fields as they were,
/// so worker and renderer values survive a frame that lacks them.
pub(super) fn assemble_live_diagnostics(
    live: &mut ShStreamingLiveDiagnostics,
    controller: &ShResidencyControllerSnapshot,
    worker: Option<&ShWorkerStats>,
    renderer: Option<&ShResidencySnapshot>,
) {
    let count = |value: usize| u64::try_from(value).unwrap_or(u64::MAX);
    live.target_clusters = count(controller.target_clusters);
    live.lead_clusters = count(controller.lead_clusters);
    live.sampleable_clusters = count(controller.sampleable_clusters);
    live.queued_clusters = count(controller.queued_clusters);
    live.ready_clusters = count(controller.ready_clusters);
    live.permits_in_use = count(controller.permits_in_use);
    let counters = &controller.counters;
    live.misses = counters.misses;
    live.miss_buckets = counters.miss_buckets;
    live.mirror_misses = counters.mirror_misses;
    live.rereads = counters.rereads;
    live.installs = counters.installs;
    live.evictions = counters.evictions;
    live.retries = counters.retries;
    live.cancelled_requests = counters.cancelled_requests;
    live.discarded_reads = counters.discarded_reads;
    live.discarded_read_bytes = counters.discarded_read_bytes;
    live.decoded_bytes_installed = counters.decoded_bytes_installed;
    live.last_drain_decoded_bytes = counters.last_drain_decoded_bytes;
    live.max_drain_decoded_bytes = counters.max_drain_decoded_bytes;
    live.budget_limited_drains = counters.budget_limited_drains;
    if let Some(worker) = worker {
        live.reads_issued = worker.reads_issued;
        live.coalesced_reads = worker.coalesced_reads;
        live.read_bytes = worker.read_bytes;
        live.gap_bytes = worker.gap_bytes;
        live.read_latency_p50_ms = worker.read_latency.quantile_ms(0.50);
        live.read_latency_p95_ms = worker.read_latency.quantile_ms(0.95);
        live.read_latency_max_ms = worker.read_latency.max_ms();
        live.decode_latency_max_ms = worker.decode_latency.max_ms();
    }
    // The renderer owns its sampleable count; it overrides the controller's.
    if let Some(renderer) = renderer {
        live.record_renderer_snapshot(renderer);
    }
}

/// Throttles the periodic log line. A line needs both a full interval since
/// the previous line and a cumulative counter that moved since then, so an
/// idle session stays silent. Each line is also a telemetry window; the
/// session's end closes a final partial one, which has no line.
#[derive(Debug)]
pub(super) struct ShStreamingLogWindow {
    session: u64,
    window_start: Option<f64>,
    baseline: ShStreamingLiveDiagnostics,
}

impl Default for ShStreamingLogWindow {
    fn default() -> Self {
        Self {
            session: super::streaming_window_events::next_streaming_session(),
            window_start: None,
            baseline: ShStreamingLiveDiagnostics::default(),
        }
    }
}

impl ShStreamingLogWindow {
    /// Opens the window of a load that commits at `now_seconds`. A load that
    /// streamed beside a running level opens it there, over what `live` already
    /// counts, and no line or event reports those counts. One with every frame
    /// to itself opens it at `alone_since`, its first drain, over nothing.
    pub(super) fn open(
        &mut self,
        now_seconds: f64,
        live: &ShStreamingLiveDiagnostics,
        alone_since: Option<f64>,
    ) {
        self.window_start = Some(alone_since.unwrap_or(now_seconds));
        self.baseline = match alone_since {
            Some(_) => ShStreamingLiveDiagnostics::default(),
            None => live.clone(),
        };
    }

    /// Offers this frame's snapshot. `pools` reads the SH pools' ledger rows
    /// after the frame's drain; it runs only when a line is due, so a frame
    /// that closes no window reads and allocates nothing. `None` from it, or
    /// a reader with no renderer, leaves the line's pool figures unread.
    pub(super) fn observe(
        &mut self,
        now_seconds: f64,
        live: &ShStreamingLiveDiagnostics,
        pools: impl FnOnce() -> Option<Vec<Pool>>,
    ) {
        if let Some(line) = self.line_if_due(now_seconds, live, pools) {
            log::info!("{line}");
        }
    }

    /// The session ends: a window that has counted something since its
    /// last line closes as a partial, with no line. An idle one emits
    /// nothing. It closes outside a frame, with no renderer to read, so its
    /// pool rows are absent.
    pub(super) fn finish(&mut self, now_seconds: f64, live: &ShStreamingLiveDiagnostics) {
        let Some(start) = self.window_start.take() else {
            return;
        };
        if cumulative_counters(live) == cumulative_counters(&self.baseline) {
            return;
        }
        super::streaming_window_events::emit_sh_window(
            WindowClose {
                session: self.session,
                partial: true,
                elapsed_s: now_seconds - start,
            },
            &self.baseline,
            live,
            None,
        );
    }

    fn line_if_due(
        &mut self,
        now_seconds: f64,
        live: &ShStreamingLiveDiagnostics,
        pools: impl FnOnce() -> Option<Vec<Pool>>,
    ) -> Option<String> {
        let start = *self.window_start.get_or_insert(now_seconds);
        let elapsed = now_seconds - start;
        if elapsed < DIAGNOSTICS_LOG_INTERVAL_SECONDS
            || (cumulative_counters(live) == cumulative_counters(&self.baseline)
                && !compose_gauges_changed_or_active(&self.baseline, live))
        {
            return None;
        }
        let pools = pools();
        let line = format_line(elapsed, &self.baseline, live, pools.as_deref());
        super::streaming_window_events::emit_sh_window(
            WindowClose {
                session: self.session,
                partial: false,
                elapsed_s: elapsed,
            },
            &self.baseline,
            live,
            pools.as_deref(),
        );
        self.baseline = live.clone();
        self.window_start = Some(now_seconds);
        Some(line)
    }
}

fn compose_gauges_changed_or_active(
    before: &ShStreamingLiveDiagnostics,
    now: &ShStreamingLiveDiagnostics,
) -> bool {
    now.indirect_compose != Default::default()
        || now.static_direct_compose != Default::default()
        || now.animated_direct_compose != Default::default()
        || now.indirect_compose != before.indirect_compose
        || now.static_direct_compose != before.static_direct_compose
        || now.animated_direct_compose != before.animated_direct_compose
}

fn cumulative_counters(d: &ShStreamingLiveDiagnostics) -> [u64; 20] {
    [
        d.misses,
        // An episode moving into the wait's bucket counts no new miss.
        d.miss_buckets.waiting_on_stream,
        d.mirror_misses,
        d.rereads,
        d.installs,
        d.evictions,
        d.retries,
        d.cancelled_requests,
        d.discarded_reads,
        d.discarded_read_bytes,
        d.decoded_bytes_installed,
        d.budget_limited_drains,
        d.reads_issued,
        d.coalesced_reads,
        d.read_bytes,
        d.gap_bytes,
        d.install_cpu_total_micros,
        d.pool_growth_events,
        d.pool_growth_bytes,
        d.pool_growth_cpu_micros,
    ]
}

/// The SH pools' physical bytes from their ledger rows: live of capacity
/// and the retiring generation, all in the pools' own bytes.
fn pool_phrase(pools: Option<&[Pool]>) -> String {
    let Some(pools) = pools else {
        return "pool rows unread".to_owned();
    };
    let bytes = PoolBytes::of(pools);
    format!(
        "pool {} of {} + {} retiring",
        format_bytes(bytes.live),
        format_bytes(bytes.capacity),
        format_bytes(bytes.retiring)
    )
}

/// Window deltas first, then current gauges and running maxima, on one line.
/// Pool figures come from `pools`, the ledger's rows; decoded figures say so.
fn format_line(
    elapsed_seconds: f64,
    before: &ShStreamingLiveDiagnostics,
    now: &ShStreamingLiveDiagnostics,
    pools: Option<&[Pool]>,
) -> String {
    let delta =
        |pick: fn(&ShStreamingLiveDiagnostics) -> u64| pick(now).saturating_sub(pick(before));
    // Episode buckets can fall: an episode an earlier window counted
    // elsewhere moves into the wait's bucket.
    let bucket = |pick: fn(&ShStreamingLiveDiagnostics) -> u64| {
        i128::from(pick(now)) - i128::from(pick(before))
    };
    format!(
        "[SH streaming] last {elapsed_seconds:.1} s: {reads} reads ({coalesced} coalesced) \
         {read_bytes} incl. {gap_bytes} gap, {installs} installs {installed_bytes} decoded, \
         {misses} miss episodes (reach {miss_reach}, pressure {miss_pressure}, in flight \
         {miss_in_flight}, budget {miss_budget}, stream {miss_stream}, compose {miss_compose}, \
         failed {miss_failed}, device limit {miss_device_limit}, map cap {miss_map_cap}), \
         {mirror_misses} an optional mirror's, \
         {rereads} re-reads, {evictions} evictions, {retries} retries, {cancelled} cancelled, \
         {discarded} discarded ({discarded_bytes}), {budget_limited} budget-limited drains, \
         {growths} pool growths (+{growth_bytes}), install CPU {install_ms:.2} ms \
         (growth {growth_ms:.2} ms) \
         | compose frame: indirect {ind_rows} rows/{ind_dispatches} dispatches \
         ({ind_lagged} lagged, {ind_remaining} remain), static-direct \
         {static_rows}/{static_dispatches} ({static_lagged} lagged, {static_remaining} remain), \
         animated-direct {animated_rows}/{animated_dispatches} ({animated_lagged} lagged, \
         {animated_remaining} remain), planning {planning_ms:.3} ms \
         | now: {targets} targets ({lead} lead), {sampleable} sampleable, {queued} queued, \
         {ready} ready, {permits}/{MAX_STREAM_PERMITS} permits, {pool}, \
         read latency p50 {p50:.1} / p95 {p95:.1} / max {read_max:.1} ms, \
         decode max {decode_max:.1} ms, largest drain {largest_drain} decoded, \
         slowest install {slowest_install_ms:.2} ms (steady {slowest_steady_ms:.2} ms)",
        reads = delta(|d| d.reads_issued),
        coalesced = delta(|d| d.coalesced_reads),
        read_bytes = format_bytes(delta(|d| d.read_bytes)),
        gap_bytes = format_bytes(delta(|d| d.gap_bytes)),
        installs = delta(|d| d.installs),
        installed_bytes = format_bytes(delta(|d| d.decoded_bytes_installed)),
        misses = delta(|d| d.misses),
        mirror_misses = delta(|d| d.mirror_misses),
        miss_reach = bucket(|d| d.miss_buckets.outside_reach),
        miss_pressure = bucket(|d| d.miss_buckets.trimmed_by_pressure),
        miss_in_flight = bucket(|d| d.miss_buckets.read_in_flight),
        miss_budget = bucket(|d| d.miss_buckets.held_by_drain_budget),
        miss_stream = bucket(|d| d.miss_buckets.waiting_on_stream),
        miss_compose = bucket(|d| d.miss_buckets.awaiting_compose),
        miss_failed = bucket(|d| d.miss_buckets.failed),
        miss_device_limit = bucket(|d| d.miss_buckets.device_limited),
        miss_map_cap = bucket(|d| d.miss_buckets.at_whole_map_cap),
        rereads = delta(|d| d.rereads),
        evictions = delta(|d| d.evictions),
        retries = delta(|d| d.retries),
        cancelled = delta(|d| d.cancelled_requests),
        discarded = delta(|d| d.discarded_reads),
        discarded_bytes = format_bytes(delta(|d| d.discarded_read_bytes)),
        budget_limited = delta(|d| d.budget_limited_drains),
        growths = delta(|d| d.pool_growth_events),
        growth_bytes = format_bytes(delta(|d| d.pool_growth_bytes)),
        install_ms = delta(|d| d.install_cpu_total_micros) as f64 / 1000.0,
        growth_ms = delta(|d| d.pool_growth_cpu_micros) as f64 / 1000.0,
        ind_rows = now.indirect_compose.rows_composed,
        ind_dispatches = now.indirect_compose.dispatches,
        ind_lagged = now.indirect_compose.lagged_rows_composed,
        ind_remaining = now.indirect_compose.resident_rows_still_lagging,
        static_rows = now.static_direct_compose.rows_composed,
        static_dispatches = now.static_direct_compose.dispatches,
        static_lagged = now.static_direct_compose.lagged_rows_composed,
        static_remaining = now.static_direct_compose.resident_rows_still_lagging,
        animated_rows = now.animated_direct_compose.rows_composed,
        animated_dispatches = now.animated_direct_compose.dispatches,
        animated_lagged = now.animated_direct_compose.lagged_rows_composed,
        animated_remaining = now.animated_direct_compose.resident_rows_still_lagging,
        planning_ms = now.compose_planning_cpu_micros as f64 / 1000.0,
        targets = now.target_clusters,
        lead = now.lead_clusters,
        sampleable = now.sampleable_clusters,
        queued = now.queued_clusters,
        ready = now.ready_clusters,
        permits = now.permits_in_use,
        pool = pool_phrase(pools),
        p50 = now.read_latency_p50_ms,
        p95 = now.read_latency_p95_ms,
        read_max = now.read_latency_max_ms,
        decode_max = now.decode_latency_max_ms,
        largest_drain = format_bytes(now.max_drain_decoded_bytes),
        slowest_install_ms = now.install_cpu_max_drain_micros as f64 / 1000.0,
        slowest_steady_ms = now.install_cpu_max_steady_drain_micros as f64 / 1000.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sh_streaming::controller::ShResidencyCounters;
    use postretro_test_log_capture::LogCapture;

    #[test]
    fn assembly_fills_controller_worker_and_renderer_fields() {
        let mut live = ShStreamingLiveDiagnostics::default();
        let controller = ShResidencyControllerSnapshot {
            target_clusters: 12,
            lead_clusters: 8,
            sampleable_clusters: 2,
            permits_in_use: 3,
            counters: ShResidencyCounters {
                misses: 4,
                mirror_misses: 13,
                miss_buckets: postretro_renderer::ShMissBuckets {
                    waiting_on_stream: 3,
                    ..Default::default()
                },
                cancelled_requests: 5,
                budget_limited_drains: 6,
                ..ShResidencyCounters::default()
            },
            ..ShResidencyControllerSnapshot::default()
        };
        let worker = ShWorkerStats {
            reads_issued: 7,
            coalesced_reads: 2,
            gap_bytes: 9,
            ..ShWorkerStats::default()
        };
        let renderer = ShResidencySnapshot {
            sampleable_clusters: 10,
            install_cpu_total_micros: 11,
            ..ShResidencySnapshot::default()
        };
        assemble_live_diagnostics(&mut live, &controller, Some(&worker), Some(&renderer));
        assert_eq!(live.target_clusters, 12);
        assert_eq!(live.lead_clusters, 8);
        assert_eq!(live.permits_in_use, 3);
        assert_eq!(live.misses, 4);
        assert_eq!(live.mirror_misses, 13);
        assert_eq!(live.cancelled_requests, 5);
        assert_eq!(live.budget_limited_drains, 6);
        assert_eq!(live.reads_issued, 7);
        assert_eq!(live.coalesced_reads, 2);
        assert_eq!(live.gap_bytes, 9);
        assert_eq!(live.sampleable_clusters, 10, "renderer owns sampleable");
        assert_eq!(
            live.miss_buckets.waiting_on_stream, 3,
            "the live view carries the wait's bucket (AC 35)"
        );
        assert_eq!(live.install_cpu_total_micros, 11);

        // Frames without worker or renderer input keep the last values.
        assemble_live_diagnostics(&mut live, &controller, None, None);
        assert_eq!(live.reads_issued, 7);
        assert_eq!(live.install_cpu_total_micros, 11);
    }

    #[test]
    fn log_line_separates_growth_cost_from_steady_install_cost() {
        let before = ShStreamingLiveDiagnostics::default();
        let now = ShStreamingLiveDiagnostics {
            install_cpu_total_micros: 12_000,
            pool_growth_cpu_micros: 7_500,
            install_cpu_max_drain_micros: 9_000,
            install_cpu_max_steady_drain_micros: 3_250,
            ..ShStreamingLiveDiagnostics::default()
        };
        let line = format_line(5.0, &before, &now, None);
        assert!(
            line.contains("install CPU 12.00 ms (growth 7.50 ms)"),
            "{line}"
        );
        assert!(
            line.contains("slowest install 9.00 ms (steady 3.25 ms)"),
            "{line}"
        );
    }

    #[test]
    fn log_line_fires_once_per_interval_while_counters_change_and_never_when_idle() {
        let capture = LogCapture::start();
        let mut window = ShStreamingLogWindow::default();
        let mut live = ShStreamingLiveDiagnostics::default();
        // 60 Hz for 20 s with a read every frame: one line per 5 s window.
        for frame in 0..=1200u64 {
            live.reads_issued = frame;
            window.observe(frame as f64 / 60.0, &live, || None);
        }
        let lines = |capture: &LogCapture| {
            capture
                .records()
                .iter()
                .filter(|record| record.message.starts_with("[SH streaming] last"))
                .count()
        };
        assert_eq!(lines(&capture), 4);

        // Another 20 s with frozen counters: silent.
        for frame in 1201..=2400u64 {
            window.observe(frame as f64 / 60.0, &live, || None);
        }
        assert_eq!(lines(&capture), 4);

        // Activity after the idle stretch logs at once: the interval since the
        // previous line has long passed.
        live.installs += 1;
        window.observe(2401.0 / 60.0, &live, || None);
        assert_eq!(lines(&capture), 5);
        capture.assert_logged(log::Level::Info, "1 installs");
    }

    // SH's miss buckets name their unit, episodes, beside the lightmap's
    // block-frames.
    #[test]
    fn log_line_names_miss_buckets_in_episodes() {
        let capture = LogCapture::start();
        let mut window = ShStreamingLogWindow::default();
        let mut live = ShStreamingLiveDiagnostics::default();
        window.observe(0.0, &live, || None);
        live.misses = 2;
        live.miss_buckets.read_in_flight = 1;
        live.miss_buckets.held_by_drain_budget = 1;
        window.observe(DIAGNOSTICS_LOG_INTERVAL_SECONDS, &live, || None);
        capture.assert_logged_once(
            log::Level::Info,
            "2 miss episodes (reach 0, pressure 0, in flight 1, budget 1, stream 0, compose 0",
        );
    }

    // A window whose only change is a miss of the mirror's still closes.
    #[test]
    fn log_line_names_an_optional_mirrors_misses_apart() {
        let capture = LogCapture::start();
        let mut window = ShStreamingLogWindow::default();
        let mut live = ShStreamingLiveDiagnostics::default();
        window.observe(0.0, &live, || None);
        live.mirror_misses = 3;
        window.observe(DIAGNOSTICS_LOG_INTERVAL_SECONDS, &live, || None);
        capture.assert_logged_once(log::Level::Info, "0 miss episodes");
        capture.assert_logged_once(log::Level::Info, "), 3 an optional mirror's, ");
    }

    // AC 35 (P69): the line names the wait's bucket beside the others. An
    // episode an earlier window counted read in flight that moved into the
    // wait's bucket shows as a fall there and a rise in `stream`, with no
    // new episode; and a window whose only change is that move still closes.
    #[test]
    fn log_line_names_the_wait_bucket_and_a_moved_episode() {
        let capture = LogCapture::start();
        let mut window = ShStreamingLogWindow::default();
        let mut live = ShStreamingLiveDiagnostics::default();
        window.observe(0.0, &live, || None);
        live.misses = 1;
        live.miss_buckets.read_in_flight = 1;
        window.observe(DIAGNOSTICS_LOG_INTERVAL_SECONDS, &live, || None);
        live.miss_buckets.read_in_flight = 0;
        live.miss_buckets.waiting_on_stream = 1;
        window.observe(2.0 * DIAGNOSTICS_LOG_INTERVAL_SECONDS, &live, || None);
        capture.assert_logged_once(
            log::Level::Info,
            "0 miss episodes (reach 0, pressure 0, in flight -1, budget 0, stream 1, compose 0",
        );
    }

    #[test]
    fn log_line_reports_window_deltas_and_current_gauges() {
        let before = ShStreamingLiveDiagnostics {
            reads_issued: 10,
            read_bytes: 1024 * 1024,
            ..ShStreamingLiveDiagnostics::default()
        };
        let now = ShStreamingLiveDiagnostics {
            reads_issued: 13,
            miss_buckets: postretro_renderer::ShMissBuckets {
                device_limited: 3,
                ..Default::default()
            },
            coalesced_reads: 1,
            read_bytes: 3 * 1024 * 1024,
            gap_bytes: 2048,
            target_clusters: 24,
            lead_clusters: 8,
            permits_in_use: 4,
            read_latency_p95_ms: 9.3,
            indirect_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 31,
                entry_rows_composed: 30,
                dispatches: 1,
                lagged_rows_composed: 7,
                resident_rows_still_lagging: 4,
            },
            static_direct_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 9,
                entry_rows_composed: 8,
                dispatches: 2,
                lagged_rows_composed: 3,
                resident_rows_still_lagging: 2,
            },
            animated_direct_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 11,
                entry_rows_composed: 10,
                dispatches: 1,
                lagged_rows_composed: 5,
                resident_rows_still_lagging: 6,
            },
            compose_planning_cpu_micros: 275,
            ..ShStreamingLiveDiagnostics::default()
        };
        let line = format_line(5.0, &before, &now, None);
        assert!(line.starts_with("[SH streaming] last 5.0 s: 3 reads (1 coalesced)"));
        assert!(line.contains("2.0 MiB incl. 2.0 KiB gap"), "{line}");
        assert!(line.contains("device limit 3"), "{line}");
        assert!(line.contains("24 targets (8 lead)"), "{line}");
        assert!(line.contains("4/8 permits"), "{line}");
        assert!(line.contains("p95 9.3"), "{line}");
        assert!(
            line.contains("indirect 31 rows/1 dispatches (7 lagged, 4 remain)"),
            "{line}"
        );
        assert!(
            line.contains("static-direct 9/2 (3 lagged, 2 remain)"),
            "{line}"
        );
        assert!(
            line.contains("animated-direct 11/1 (5 lagged, 6 remain)"),
            "{line}"
        );
        assert!(line.contains("planning 0.275 ms"), "{line}");
        assert!(!line.contains('\n'));
    }

    #[test]
    fn active_compose_gauges_keep_periodic_log_alive_without_cumulative_changes() {
        let mut window = ShStreamingLogWindow::default();
        let live = ShStreamingLiveDiagnostics {
            indirect_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 12,
                entry_rows_composed: 11,
                dispatches: 1,
                ..Default::default()
            },
            ..ShStreamingLiveDiagnostics::default()
        };
        assert!(window.line_if_due(0.0, &live, || None).is_none());
        assert!(window.line_if_due(5.0, &live, || None).is_some());
        assert!(window.line_if_due(10.0, &live, || None).is_some());

        let idle = ShStreamingLiveDiagnostics::default();
        assert!(window.line_if_due(15.0, &idle, || None).is_some());
        assert!(window.line_if_due(20.0, &idle, || None).is_none());
    }

    // Regression: per-frame planning time used to keep an otherwise idle log window alive.
    #[test]
    fn planning_time_is_reported_with_real_activity_but_does_not_activate_log_window() {
        let mut window = ShStreamingLogWindow::default();
        let planning_only = ShStreamingLiveDiagnostics {
            compose_planning_cpu_micros: 275,
            ..ShStreamingLiveDiagnostics::default()
        };
        assert!(window.line_if_due(0.0, &planning_only, || None).is_none());
        assert!(window.line_if_due(5.0, &planning_only, || None).is_none());
        assert!(window.line_if_due(10.0, &planning_only, || None).is_none());

        let active = ShStreamingLiveDiagnostics {
            compose_planning_cpu_micros: 275,
            indirect_compose: postretro_renderer::ShComposePassDiagnostics {
                rows_composed: 1,
                entry_rows_composed: 0,
                ..Default::default()
            },
            ..ShStreamingLiveDiagnostics::default()
        };
        let line = window
            .line_if_due(15.0, &active, || None)
            .expect("compose activity should activate the log window");
        assert!(line.contains("planning 0.275 ms"), "{line}");
    }

    fn telemetry() -> (
        std::sync::Arc<postretro_telemetry::Hub>,
        postretro_telemetry::scoped::ScopedHub,
    ) {
        let hub = std::sync::Arc::new(postretro_telemetry::Hub::start(
            postretro_telemetry::HubConfig {
                memory: true,
                ..postretro_telemetry::HubConfig::new(postretro_telemetry::Source::Engine, "t")
            },
        ));
        let scope = postretro_telemetry::scoped::install(std::sync::Arc::clone(&hub));
        (hub, scope)
    }

    fn windows(hub: &postretro_telemetry::Hub) -> Vec<serde_json::Value> {
        hub.lines()
            .iter()
            .map(|line| postretro_telemetry::Envelope::parse_line(line).unwrap())
            .filter(|event| event.kind == postretro_telemetry::Kind::ShStreamingWindow)
            .map(|event| event.payload)
            .collect()
    }

    fn counted(reads: u64, misses_reach: u64) -> ShStreamingLiveDiagnostics {
        let mut live = ShStreamingLiveDiagnostics {
            reads_issued: reads,
            misses: misses_reach,
            ..ShStreamingLiveDiagnostics::default()
        };
        live.miss_buckets.outside_reach = misses_reach;
        live
    }

    #[test]
    fn sh_window_event_and_line_agree_on_deltas_and_the_miss_bucket() {
        let (hub, _scope) = telemetry();
        let mut window = ShStreamingLogWindow::default();
        let capture = LogCapture::start();
        window.observe(0.0, &counted(2, 1), || None);
        window.observe(6.0, &counted(9, 4), || None);
        let line = capture
            .records()
            .into_iter()
            .find(|record| record.message.starts_with("[SH streaming]"))
            .expect("a line")
            .message;
        let events = windows(&hub);
        assert_eq!(events.len(), 1);
        let event = &events[0];
        assert_eq!(event["partial"], false);
        assert_eq!(event["delta"]["reads"], 9);
        assert_eq!(event["delta"]["miss_reach"], 4);
        assert_eq!(event["total"]["miss_reach"], 4);
        assert!(line.contains("9 reads"), "{line}");
        assert!(line.contains("4 miss episodes (reach 4,"), "{line}");
        assert!(line.starts_with("[SH streaming] last 6.0 s:"), "{line}");
        assert_eq!(event["elapsed_s"], 6.0);
        assert!(event["now"]["read_latency_p50_ms"].is_number());
    }

    #[test]
    fn a_window_with_no_reads_has_no_latency_rather_than_zero() {
        let (hub, _scope) = telemetry();
        let mut window = ShStreamingLogWindow::default();
        window.observe(0.0, &ShStreamingLiveDiagnostics::default(), || None);
        window.observe(6.0, &counted(0, 3), || None);
        let events = windows(&hub);
        assert!(events[0]["now"]["read_latency_p50_ms"].is_null());
        assert!(events[0]["now"]["decode_latency_max_ms"].is_null());
    }

    #[test]
    fn an_idle_sh_window_emits_no_line_and_no_event_even_at_session_end() {
        let (hub, _scope) = telemetry();
        let capture = LogCapture::start();
        let mut window = ShStreamingLogWindow::default();
        let idle = ShStreamingLiveDiagnostics::default();
        window.observe(0.0, &idle, || None);
        window.observe(10.0, &idle, || None);
        window.finish(10.0, &idle);
        capture.assert_not_logged(log::Level::Info, "[SH streaming]");
        assert!(windows(&hub).is_empty());
    }

    #[test]
    fn unloading_two_seconds_into_a_counted_window_emits_one_partial_and_no_line() {
        let (hub, _scope) = telemetry();
        let capture = LogCapture::start();
        let mut window = ShStreamingLogWindow::default();
        window.observe(10.0, &ShStreamingLiveDiagnostics::default(), || None);
        window.observe(12.0, &counted(3, 0), || None);
        window.finish(12.0, &counted(3, 0));
        window.finish(12.0, &counted(3, 0));
        capture.assert_not_logged(log::Level::Info, "[SH streaming]");
        let events = windows(&hub);
        assert_eq!(events.len(), 1, "one partial");
        assert_eq!(events[0]["partial"], true);
        assert_eq!(events[0]["elapsed_s"], 2.0);
        assert_eq!(events[0]["delta"]["reads"], 3);
    }

    // P9: a session replaced within a level closes its own partial; the next
    // session's totals restart under a new id.
    #[test]
    fn a_replaced_session_emits_one_partial_and_the_next_totals_restart() {
        let (hub, _scope) = telemetry();
        let mut first = ShStreamingLogWindow::default();
        first.observe(0.0, &counted(0, 0), || None);
        first.observe(6.0, &counted(5, 0), || None);
        first.observe(8.0, &counted(7, 0), || None);
        first.finish(8.0, &counted(7, 0));
        let mut second = ShStreamingLogWindow::default();
        second.observe(8.0, &counted(0, 0), || None);
        second.observe(14.0, &counted(2, 0), || None);
        let mut idle = ShStreamingLogWindow::default();
        idle.observe(14.0, &counted(0, 0), || None);
        idle.finish(15.0, &counted(0, 0));
        let events = windows(&hub);
        assert_eq!(events.len(), 3, "{events:?}");
        assert_eq!(events[0]["partial"], false);
        assert_eq!(events[1]["partial"], true);
        assert_eq!(events[1]["delta"]["reads"], 2);
        assert_eq!(events[1]["total"]["reads"], 7);
        assert_eq!(events[0]["session"], events[1]["session"]);
        assert_ne!(events[2]["session"], events[1]["session"]);
        assert_eq!(events[2]["total"]["reads"], 2, "totals restart");
    }

    // Telemetry: with a hub live, steady frames that close no window
    // allocate nothing.
    #[test]
    fn with_telemetry_on_steady_sh_window_frames_allocate_nothing() {
        let (_hub, _scope) = telemetry();
        let mut window = ShStreamingLogWindow::default();
        let live = counted(1, 0);
        window.observe(0.0, &live, || None);
        let probe = crate::alloc_probe::AllocSnapshot::arm();
        for frame in 0..64 {
            window.observe(f64::from(frame) / 60.0, &live, || None);
        }
        assert_eq!(probe.allocs_since(), 0);
    }
}
