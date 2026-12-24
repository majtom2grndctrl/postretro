// Render prep: the windowed host's presentation draws and level streaming
// around the shared scene presentation step.
// See: context/lib/rendering_pipeline.md §1

use postretro_entities::ScriptCtx;
use postretro_level_loader::{LevelWorld, ShDrainBatch};
use postretro_stage_timing::{StageFrame, StageSet};

use super::{FrameTimes, net_view};
use crate::App;
use crate::cpu_timing::{FrameStage, StreamingStage};
use crate::render::Renderer;
use crate::scene_presentation::{
    self, BeforeDraws, CollectInputs, FrameStep, FrameView, PresentationCpu, PresentationWorld,
};
use crate::session::level_streaming::{LevelStreaming, LevelStreamingStep, StreamingFrame};
use crate::session::sh_residency::ShStreamingSession;

/// Moves the frame's scene presentation on and collects what `view` draws, with
/// the level streaming step between its billboards and its scene draws. Returns
/// SH's batch for the render call. The caller has checked that the renderer and
/// session are installed.
pub(super) fn run(
    app: &mut App,
    script_ctx: &ScriptCtx,
    view: FrameView<'_>,
    times: &FrameTimes,
) -> anyhow::Result<ShDrainBatch> {
    collect_presentation_draws(app, script_ctx, view, times);

    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let world = PresentationWorld {
        script_ctx,
        level: app.level.as_ref(),
        mesh_clip_tables: &session.mesh_clip_tables,
        hit_zone_store: &session.hit_zone_store,
        environment_volumes: &app.environment_volumes,
        environment_fluids: &app.environment_fluids,
    };
    let cpu = PresentationCpu::new(app.cpu_timer.gate());
    let presentation_tick = net_view::presentation_tick(session.net_endpoint.as_ref());
    scene_presentation::advance(
        &mut app.presentation,
        renderer,
        world,
        FrameStep {
            frame_dt: times.frame_dt,
            script_delta: times.frame_script_delta,
            alpha: times.alpha,
            presentation_tick,
        },
        &cpu,
    );
    app.cpu_timer
        .nested_mut()
        .extend_from(&cpu.emissive, Some(StageSet::label(FrameStage::RenderPrep)));

    let inputs = CollectInputs {
        view,
        alpha: times.alpha,
        presentation_tick,
        viewmodel_aspect: app.camera.aspect(),
    };
    scene_presentation::collect(
        &mut app.presentation,
        renderer,
        world,
        inputs,
        &cpu,
        |renderer, scene| {
            // The particle stages close with the billboards, just collected.
            app.cpu_timer
                .nested_mut()
                .extend_from(&cpu.particle, Some(StageSet::label(FrameStage::RenderPrep)));
            let streaming_cpu = StageFrame::<StreamingStage>::new(app.cpu_timer.gate());
            let streaming_step = stream_level(
                &mut session.level_streaming,
                &mut session.sh_streaming,
                world.level,
                renderer,
                StreamingView {
                    scene,
                    settling: false,
                    cpu: &streaming_cpu,
                },
            )?;
            // A route frame that streamed and drained writes a row even when it
            // then presents nothing (a no-draw row), carrying what it admitted.
            #[cfg(feature = "dev-tools")]
            app.playback.note_streamed(streaming_step.admission);
            app.cpu_timer.nested_mut().extend_from(
                &streaming_cpu,
                Some(StageSet::label(FrameStage::RenderPrep)),
            );
            Ok(streaming_step.sh_batch)
        },
        |registry, local_pawn, descriptors| {
            net_view::local_viewmodel(
                session.net_endpoint.as_ref(),
                registry,
                local_pawn,
                descriptors,
            )
        },
    )
}

/// Advances the presentation pool and hands its draws to the renderer.
fn collect_presentation_draws(
    app: &mut App,
    script_ctx: &ScriptCtx,
    view: FrameView<'_>,
    times: &FrameTimes,
) {
    let frame_dt = times.frame_dt;
    let view_proj = view.eye.camera.view_projection;
    // World anchors project into the span the upscaled scene
    // covers (scene × divisor, anchored top-left), so each lands on
    // the scene pixel it marks even when the surface does not
    // divide evenly. Committed this frame, so never a 0×0 minimize.
    let presentation_viewport = app
        .renderer
        .as_ref()
        .map(|renderer| renderer.render_extents().upscaled_scene())
        .map(|span| [span.width, span.height])
        .unwrap_or([0, 0]);

    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    // The player's reduce-motion switch reaches presentation
    // here, at the frame-time call site; simulation never reads it.
    let motion = if session
        .options_bridge
        .resolved()
        .is_some_and(|resolved| resolved.reduce_motion)
    {
        crate::presentation_pool::MotionPreference::Reduced
    } else {
        crate::presentation_pool::MotionPreference::Full
    };
    let presentation_inputs = {
        let mut registry = script_ctx.registry.borrow_mut();
        session.presentation_pool.advance_and_collect_inputs(
            &mut registry,
            frame_dt,
            view_proj,
            presentation_viewport,
            motion,
        )
    };
    let recycled_inputs = renderer.set_presentation_draw_inputs(presentation_inputs);
    session
        .presentation_pool
        .recycle_draw_inputs(recycled_inputs);
}

/// The view one streaming step brings in.
#[derive(Clone, Copy)]
pub(crate) struct StreamingView<'a> {
    pub(crate) scene: BeforeDraws<'a>,
    /// See [`StreamingFrame::settling`].
    pub(crate) settling: bool,
    pub(crate) cpu: &'a StageFrame<StreamingStage>,
}

/// One level-scope streaming step for SH, lightmap blocks and
/// reflection probes (one read issuer, one shared install budget), run
/// while no borrowed draw collection is live: it prepares SH's batch,
/// which drains as the first step inside `render_frame_indirect`, and
/// drains the lightmap and probes now, so the frame samples what they
/// made resident. Every host that holds a level runs it: a play frame, a
/// Settling frame, and a capture run that streams as play does.
pub(crate) fn stream_level(
    level_streaming: &mut LevelStreaming,
    sh_streaming: &mut Option<ShStreamingSession>,
    level: Option<&LevelWorld>,
    renderer: &mut Renderer,
    view: StreamingView<'_>,
) -> anyhow::Result<LevelStreamingStep> {
    let StreamingView {
        scene,
        settling,
        cpu,
    } = view;
    let visible_cells = &scene.visible.visible_cells;
    let stats = &scene.visible.stats;
    level_streaming.run_step(
        sh_streaming,
        // A streamed map retains only its validated manifest. Keep the
        // application-side controller keyed to this exact load before
        // the renderer records the frame; legacy storage is `None` and
        // bypasses the developer mode gate entirely.
        level.and_then(|world| world.sh_stream_manifest()),
        level,
        renderer,
        StreamingFrame {
            visible_cells: scene.planar.drawn_cells(visible_cells),
            // The main view's cells alone: the planar mirror's drawn
            // cells never feed probe demand.
            main_visible_cells: visible_cells,
            sh_visible_cells: scene.planar.sh_visible_cells(visible_cells),
            camera_cell: level.map(|_| stats.camera_cell as usize),
            path: stats.path,
            monotonic_seconds: scene.script_time,
            settling,
            cpu,
        },
    )
}
