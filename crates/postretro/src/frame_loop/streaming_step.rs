// The Running frame's level streaming step: what the frame drew, handed to the
// session's step, and the step's CPU folded into the frame's timing.
// See: context/lib/rendering_pipeline.md §4

use std::sync::Arc;

use anyhow::Result;
use postretro_level_loader::{LevelWorld, ShDrainBatch, ShStreamManifest};
use postretro_visibility::{VisibilityStats, VisibleCells};

use crate::cpu_timing;
use crate::render::Renderer;
use crate::render_preparation::PlanarRenderPreparation;
use crate::session::Session;

pub(super) struct StreamingStepInputs<'a> {
    pub(super) session: &'a mut Session,
    pub(super) sh_manifest: Option<&'a Arc<ShStreamManifest>>,
    pub(super) level: Option<&'a LevelWorld>,
    pub(super) renderer: &'a mut Renderer,
    pub(super) planar: &'a PlanarRenderPreparation,
    /// The main view's cells.
    pub(super) visible_cells: &'a VisibleCells,
    /// The main view's camera walk.
    pub(super) stats: &'a VisibilityStats,
    pub(super) monotonic_seconds: f64,
    pub(super) cpu_timer: &'a mut cpu_timing::CpuFrameTimer,
    #[cfg(feature = "dev-tools")]
    pub(super) playback: &'a mut crate::playback::Playback,
}

/// Returns SH's prepared batch, for `Session::drain_sh_streaming` next.
pub(super) fn run_streaming_step(inputs: StreamingStepInputs<'_>) -> Result<ShDrainBatch> {
    let StreamingStepInputs {
        session,
        sh_manifest,
        level,
        renderer,
        planar,
        visible_cells,
        stats,
        monotonic_seconds,
        cpu_timer,
        #[cfg(feature = "dev-tools")]
        playback,
    } = inputs;
    let streaming_cpu =
        postretro_stage_timing::StageFrame::<cpu_timing::StreamingStage>::new(cpu_timer.gate());
    let streaming_step = session.run_level_streaming_step(
        sh_manifest,
        level,
        renderer,
        crate::session::level_streaming::StreamingFrame {
            visible_cells: planar.drawn_cells(visible_cells),
            // The main view's cells alone: the planar mirror's drawn
            // cells never feed probe demand.
            main_visible_cells: visible_cells,
            sh_visible_cells: planar.sh_visible_cells(visible_cells),
            camera_cell: level.map(|_| stats.camera_cell as usize),
            path: stats.path,
            monotonic_seconds,
            settling: false,
            cpu: &streaming_cpu,
        },
    )?;
    // A route frame that streamed and drained writes a row even when it
    // then presents nothing (a no-draw row), carrying what it admitted.
    #[cfg(feature = "dev-tools")]
    playback.note_streamed(streaming_step.admission);
    let sh_drain_batch = streaming_step.sh_batch;
    cpu_timer.nested_mut().extend_from(
        &streaming_cpu,
        Some(postretro_stage_timing::StageSet::label(
            cpu_timing::FrameStage::RenderPrep,
        )),
    );
    Ok(sh_drain_batch)
}
