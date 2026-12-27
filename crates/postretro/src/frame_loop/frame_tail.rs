// The frame's tail: the settle summary, diagnostics log, window title and
// meters, then closing the frame's CPU timing.
// See: context/lib/rendering_pipeline.md §12

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use glam::Vec3;
use postretro_visibility::{VisibilityPath, VisibleCells};

use crate::App;
use crate::render_preparation::VisibleRenderPreparation;

/// Reports the drawn frame and returns its visible-cell buffer for reuse.
pub(super) fn report(
    app: &mut App,
    visible_render: VisibleRenderPreparation,
    render_eye_position: Vec3,
    commit_frame: bool,
    now: Instant,
) {
    let VisibleRenderPreparation {
        visible_cells,
        stats,
        ..
    } = visible_render;
    if commit_frame {
        // The frame's lightmap drain has counted its visible misses.
        app.log_settle_summary();
    }
    app.poll_staged_manifest_results();
    app.poll_sky_preview();

    if let VisibleCells::Culled(cells) = visible_cells {
        app.presentation.portal_walk_scratch.recycle_cells(cells);
    }

    let pos = render_eye_position;
    let region_label = "cell";
    let path_label = match stats.path {
        VisibilityPath::PrlPortal { .. } => "prl-portal",
        VisibilityPath::NoPortalsFallback => "no-portals",
        VisibilityPath::EmptyWorldFallback => "empty",
        VisibilityPath::SolidCellFallback => "solid-cell",
        VisibilityPath::ExteriorCellFallback => "exterior",
        VisibilityPath::PortalStepLimitFallback { .. } => "portal-step-limit",
    };
    let walk_reach_col = match stats.walk_reach() {
        Some(walk) => format!(" walk:{walk}"),
        None => String::new(),
    };
    log::debug!(
        "[Diagnostics] {region_label}:{} path:{path_label} | draw:{} all:{}{walk_reach_col} | pos: ({:.0}, {:.0}, {:.0})",
        stats.camera_cell,
        stats.drawn_faces,
        stats.total_faces,
        pos.x,
        pos.y,
        pos.z,
    );

    // `vsync:` label always present (not toggled) so it's grep-able
    // and the diagnostic toggle's effect is immediately visible.
    let vsync_label = app
        .renderer
        .as_ref()
        .map(|r| if r.vsync_enabled() { "on" } else { "off" });
    if let Some(ws) = app.window_state.as_ref()
        && app.last_title_update.elapsed() >= Duration::from_millis(250)
    {
        app.last_title_update = Instant::now();
        app.title_buffer.clear();
        let _ = write!(
            &mut app.title_buffer,
            "Postretro | {region_label}:{} path:{path_label} | draw:{} all:{}{walk_reach_col} | pos: ({:.0}, {:.0}, {:.0})",
            stats.camera_cell, stats.drawn_faces, stats.total_faces, pos.x, pos.y, pos.z,
        );
        if let Some(label) = vsync_label {
            let _ = write!(&mut app.title_buffer, " | vsync:{label}");
        }
        if let Some(ft) = app.frame_rate_meter.stats() {
            let _ = write!(
                &mut app.title_buffer,
                " frame: {:.1}/{:.1}/{:.1} ms",
                ft.min_ms, ft.avg_ms, ft.max_ms,
            );
        }
        ws.window.set_title(&app.title_buffer);
    }

    // Measure from `now` at handler entry so the sample spans all
    // CPU work. Wall-clock tick-to-tick is useless under vsync
    // (pinned to ~16.6ms); this shows actual load.
    let frame_cpu = Instant::now().duration_since(now);
    app.frame_rate_meter.record(frame_cpu);
}

/// Commits the frame's CPU timing once every stage scope has closed.
pub(super) fn close(app: &mut App) {
    app.cpu_timer.finish_frame(Instant::now());
    // Taken every frame, consumer or not, so a closed window never waits
    // to be emitted under a later level.
    if let Some(renderer) = app.renderer.as_mut() {
        crate::telemetry::emit_gpu_window(renderer);
    }
    postretro_stage_timing::mark_frame();
}
