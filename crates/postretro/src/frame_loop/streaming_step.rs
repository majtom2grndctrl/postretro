// The Running frame's level streaming step: what the frame drew, handed to the
// session's step, and the step's CPU folded into the frame's timing.
// See: context/lib/rendering_pipeline.md §4

use anyhow::{Context, Result};
use postretro_level_loader::LevelWorld;
use postretro_stage_timing::{StageFrame, StageScope, StageSet};

use crate::cpu_timing::{self, FrameStage};
use crate::render::Renderer;
use crate::scene_presentation::BeforeDraws;
use crate::session::level_streaming::{
    LevelFrame, SessionStreaming, StreamingFrame, StreamingView,
};

pub(super) struct StreamingStepInputs<'a, 'stages> {
    pub(super) streaming: &'a mut SessionStreaming,
    pub(super) level: Option<&'a LevelWorld>,
    /// The part of a level held beside this one.
    pub(super) held: Option<LevelFrame<'a>>,
    /// The cells only the mirror shows are an optional demand
    /// (`SeamPools::at_window_size`).
    pub(super) mirror_is_optional: bool,
    pub(super) renderer: &'a mut Renderer,
    pub(super) scene: BeforeDraws<'a>,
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
        streaming,
        level,
        held,
        mirror_is_optional,
        renderer,
        scene,
        cpu_timer,
        cpu_stages,
        stage_scope,
        #[cfg(feature = "dev-tools")]
        playback,
    } = inputs;
    let streaming_cpu = StageFrame::new(cpu_timer.gate());
    let frame = StreamingFrame {
        scene_time: scene.script_time,
        cpu: &streaming_cpu,
    };
    let running = match level {
        Some(level) => Some(LevelFrame {
            set: renderer
                .active_level_set()
                .context("[Streaming] no level set holds the running level")?,
            level,
            view: StreamingView::of(scene.planar, scene.visible)
                .with_optional_mirror(mirror_is_optional),
            settling: false,
            movers: &[],
        }),
        None => None,
    };
    let both;
    let levels = match (&running, held) {
        (Some(running), Some(held)) => {
            both = [*running, held];
            &both[..]
        }
        (running, _) => running.as_slice(),
    };
    let step = streaming.run_level_streaming_step(renderer, frame, levels)?;
    // A route frame that streamed and drained writes a row even when it
    // then presents nothing (a no-draw row), carrying what it admitted.
    #[cfg(feature = "dev-tools")]
    playback.note_streamed(step.admission);
    drop(stage_scope.take());
    {
        let _render_scope = cpu_stages.scope(FrameStage::Render);
        streaming.drain_sh_streaming(renderer, step.sh)?;
    }
    *stage_scope = Some(cpu_stages.scope(FrameStage::RenderPrep));
    streaming.run_beside_streaming_step(renderer, frame, step.beside)?;
    cpu_timer.nested_mut().extend_from(
        &streaming_cpu,
        Some(StageSet::label(FrameStage::RenderPrep)),
    );
    Ok(())
}
