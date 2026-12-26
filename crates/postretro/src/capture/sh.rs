// Capture's streamed-SH session and its synchronous preload of one view.
// See: context/lib/rendering_pipeline.md §4 (SH residency), §7.8

use std::sync::Arc;

use anyhow::{Context, Result, bail, ensure};
use postretro_level_loader::{LevelWorld, explicit_streaming_mode};

use super::frame::{CaptureFrameInputs, CaptureView, submit_without_readback};
use crate::render::Renderer;
use crate::session::sh_residency::{ShStreamingSession, require_sync_proof_mode};
use crate::sh_streaming::controller::SyncReadResult;
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::ClusterHints;

/// Refuse a residency mode capture cannot stream `world`'s SH in, before GPU
/// initialization can mask the named error. An unset variable is capture's
/// default, sync-proof; only a named mode can be refused.
pub(crate) fn require_capture_sh_mode(world: &LevelWorld) -> Result<()> {
    if world.sh_stream_manifest().is_some() {
        require_sync_proof_mode(explicit_streaming_mode()?)?;
    }
    Ok(())
}

/// The session a capture streams `world`'s SH through; `None` where its SH
/// does not stream. Its drains land what they ask. `hints` is the level's id
/// 49.
pub(crate) fn open_capture_sh(
    world: &LevelWorld,
    renderer: &mut Renderer,
    hints: Option<&Arc<ClusterHints>>,
) -> Result<Option<ShStreamingSession>> {
    world
        .sh_stream_manifest()
        .cloned()
        .map(|manifest| {
            let hints = hints
                .cloned()
                .context("[Capture] a streamed SH level carries no id 49")?;
            let set = renderer
                .active_level_set()
                .context("[Capture] no level set holds the SH pools")?;
            // Capture waits for every batch: a drain lands what it asks.
            renderer.land_sh_synchronously(set)?;
            ShStreamingSession::for_capture(manifest, renderer, set, hints)
        })
        .transpose()
}

/// Make `view`'s settle set sampleable before its frame is published or timed:
/// the same SH answer the settle chokepoint asks a level entry. Optional
/// targets (seam-warm, band) do not hold it. A view whose set is already
/// sampleable submits no frame. The frames it submits draw at `time_seconds`
/// and leave every promotion on its natural lifecycle. A session preloads again
/// for a later view, at a time no earlier than the last.
pub(crate) fn preload_capture_sh(
    world: &LevelWorld,
    renderer: &mut Renderer,
    streaming: &mut ShStreamingSession,
    view: CaptureView<'_>,
    time_seconds: f32,
) -> Result<()> {
    let main_cells = &view.visible.visible_cells;
    // Capture never sets L: its reach is a fresh stage's default.
    let reach = world.cell_residency_set.as_ref().map(|set| {
        CellDemand::new(set.max_lead).frame(
            set,
            view.visible.stats.camera_cell,
            view.visible.stats.path,
            view.planar.drawn_cells(main_cells),
        )
    });
    // Like a held level entry, the preload waits on its whole view and presents nothing:
    // full demand on any path, and no miss counted.
    streaming.set_full_demand(true);
    streaming.update_targets(
        view.planar.sh_visible_cells(main_cells),
        reach,
        f64::from(time_seconds),
    )?;
    for _ in 0..frame_limit(world) {
        if streaming.unsettled_targets() == Some(0) {
            renderer.reset_capture_measurement_timing();
            streaming.set_full_demand(false);
            return Ok(());
        }
        while let SyncReadResult::Prepared(_) = streaming.read_one_sync()? {}
        let inputs = CaptureFrameInputs {
            time_seconds,
            ..CaptureFrameInputs::default()
        };
        let _ = submit_without_readback(renderer, Some(&mut *streaming), view, inputs)?;
        let refused = streaming.settle_targets_past_device_limit();
        ensure!(
            refused == 0,
            "this device's buffer limits leave {refused} cluster(s) of baked indirect light out \
             of the view"
        );
    }
    bail!("SH capture preload did not make its settle set sampleable")
}

/// Four frames for each cluster of the level and two more: past that the settle
/// set is not landing.
fn frame_limit(world: &LevelWorld) -> usize {
    world
        .sh_stream_manifest()
        .map(|manifest| manifest.cluster_count() as usize)
        .unwrap_or(0)
        .saturating_mul(4)
        .saturating_add(2)
}
