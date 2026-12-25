// The Running frame's level streaming step: what the frame drew, handed to the
// session's step, and the step's CPU folded into the frame's timing.
// See: context/lib/rendering_pipeline.md §4

use anyhow::{Context, Result};
use postretro_level_loader::LevelWorld;
use postretro_stage_timing::{StageFrame, StageScope, StageSet};
use postretro_visibility::{VisibilityStats, VisibleCells};

use crate::cpu_timing::{self, FrameStage};
use crate::render::Renderer;
use crate::render_preparation::PlanarRenderPreparation;
use crate::session::Session;
use crate::session::level_streaming::{LevelFrame, StreamingFrame, StreamingView};

pub(super) struct StreamingStepInputs<'a, 'stages> {
    pub(super) session: &'a mut Session,
    pub(super) level: Option<&'a LevelWorld>,
    pub(super) renderer: &'a mut Renderer,
    pub(super) planar: &'a PlanarRenderPreparation,
    /// The main view's cells.
    pub(super) visible_cells: &'a VisibleCells,
    /// The main view's camera walk.
    pub(super) stats: &'a VisibilityStats,
    pub(super) scene_time: f64,
    pub(super) cpu_timer: &'a mut cpu_timing::CpuFrameTimer,
    pub(super) cpu_stages: &'stages StageFrame<FrameStage>,
    /// The frame's open `render_prep` scope; open again on return.
    pub(super) stage_scope: &'a mut Option<StageScope<'stages, FrameStage>>,
    #[cfg(feature = "dev-tools")]
    pub(super) playback: &'a mut crate::playback::Playback,
}

/// The running level's lightmap and probe drains, its SH drain, then the drains
/// of a load beside it. The SH drain's CPU is the frame's `render`, all the
/// rest its `render_prep`.
pub(super) fn run_streaming_step(inputs: StreamingStepInputs<'_, '_>) -> Result<()> {
    let StreamingStepInputs {
        session,
        level,
        renderer,
        planar,
        visible_cells,
        stats,
        scene_time,
        cpu_timer,
        cpu_stages,
        stage_scope,
        #[cfg(feature = "dev-tools")]
        playback,
    } = inputs;
    let streaming_cpu = StageFrame::new(cpu_timer.gate());
    let frame = StreamingFrame {
        scene_time,
        cpu: &streaming_cpu,
    };
    let running = match level {
        Some(level) => Some(LevelFrame {
            set: renderer
                .active_level_set()
                .context("[Streaming] no level set holds the running level")?,
            level,
            view: StreamingView {
                visible_cells: planar.drawn_cells(visible_cells),
                // The main view's cells alone: the planar mirror's drawn
                // cells never feed probe demand.
                main_visible_cells: visible_cells,
                sh_visible_cells: planar.sh_visible_cells(visible_cells),
                camera_cell: Some(stats.camera_cell as usize),
                path: stats.path,
            },
            settling: false,
        }),
        None => None,
    };
    let step = session.run_level_streaming_step(renderer, frame, running.as_slice())?;
    // A route frame that streamed and drained writes a row even when it
    // then presents nothing (a no-draw row), carrying what it admitted.
    #[cfg(feature = "dev-tools")]
    playback.note_streamed(step.admission);
    drop(stage_scope.take());
    {
        let _render_scope = cpu_stages.scope(FrameStage::Render);
        session.drain_sh_streaming(renderer, step.sh)?;
    }
    *stage_scope = Some(cpu_stages.scope(FrameStage::RenderPrep));
    session.run_beside_streaming_step(renderer, frame, step.beside)?;
    cpu_timer.nested_mut().extend_from(
        &streaming_cpu,
        Some(StageSet::label(FrameStage::RenderPrep)),
    );
    Ok(())
}
