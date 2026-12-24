// Render prep: the windowed host's presentation draws and level streaming
// around the shared scene presentation step.
// See: context/lib/rendering_pipeline.md §1

use postretro_entities::ScriptCtx;
use postretro_stage_timing::{StageFrame, StageScope, StageSet};

use super::fixed_ticks::TickOutcome;
use super::streaming_step::{self, StreamingStepInputs};
use super::{FrameTimes, net_view};
use crate::App;
use crate::cpu_timing::FrameStage;
use crate::model_glow::{FrameShots, FrameWeapons};
use crate::scene_presentation::{
    self, CollectInputs, FrameStep, FrameView, PresentationCpu, PresentationWorld,
};

/// Moves the frame's scene presentation on and collects what `view` draws, with
/// the level streaming step between its billboards and its scene draws.
/// The caller has checked that the renderer and session are installed.
/// `outcome` holds the shots the frame sounds, which weapon glows warm by.
/// `stage_scope` is the frame's open `render_prep` scope; open again on return.
pub(super) fn run<'stages>(
    app: &mut App,
    script_ctx: &ScriptCtx,
    view: FrameView<'_>,
    outcome: &TickOutcome,
    times: &FrameTimes,
    cpu_stages: &'stages StageFrame<FrameStage>,
    stage_scope: &mut Option<StageScope<'stages, FrameStage>>,
) -> anyhow::Result<()> {
    advance_presentation_pool(app, script_ctx, view, times);

    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let world = PresentationWorld {
        script_ctx,
        level: app.level.as_ref(),
        mesh_clip_tables: &session.mesh_clip_tables,
        hit_zone_store: &session.hit_zone_store,
        environment_volumes: &app.environment_volumes,
        environment_fluids: &app.environment_fluids,
        net_endpoint: session.net_endpoint.as_ref(),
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
            weapons: FrameWeapons {
                ai: &app.ai_runtime,
                suppressed: app.client_weapon.suppressed,
                shots: FrameShots {
                    weapon: &outcome.weapon_script_events,
                    ai: &outcome.ai_events,
                    observed: &app.observer_weapon_cues,
                },
            },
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
        poses_viewmodel: true,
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
            // One level-scope streaming step for SH, lightmap blocks and
            // reflection probes (one read issuer, one shared install budget),
            // run while no borrowed draw collection is live, so the frame
            // samples what it made resident.
            streaming_step::run_streaming_step(StreamingStepInputs {
                streaming: &mut session.streaming,
                level: world.level,
                renderer,
                scene,
                cpu_timer: &mut app.cpu_timer,
                cpu_stages,
                stage_scope,
                #[cfg(feature = "dev-tools")]
                playback: &mut app.playback,
            })
        },
    )
}

/// Advances the presentation pool and hands its draws to the renderer.
fn advance_presentation_pool(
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
