// Submitting the frame: the UI snapshot and limiter frame, then the render call,
// its outcomes and the present.
// See: context/lib/rendering_pipeline.md §1 · context/lib/ui.md §4

use std::time::Instant;

use postretro_entities::ScriptCtx;
use postretro_level_loader::ShDrainBatch;
use postretro_stage_timing::{StageFrame, StageScope};
use postretro_visibility::CameraCullVisibility;

use super::FrameTimes;
#[cfg(feature = "dev-tools")]
use super::dev_panels::DebugUiFrame;
use super::render_prep::FrameView;
use crate::render_preparation::VisibleRenderPreparation;
use crate::{App, cpu_timing, frontend_root_is_pushed, render};

/// What render prep hands the render call beyond renderer state.
pub(super) struct SubmitInputs<'a> {
    pub(super) view: FrameView<'a>,
    pub(super) sh_drain_batch: ShDrainBatch,
    #[cfg(feature = "dev-tools")]
    pub(super) debug_ui_frame: DebugUiFrame,
}

/// Hands the renderer this frame's UI snapshot, limiter time and fluid eye.
pub(super) fn publish_ui(app: &mut App, script_ctx: &ScriptCtx, times: &FrameTimes) {
    let FrameTimes {
        now,
        alpha,
        frame_script_delta,
        ..
    } = *times;
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    // Publish the once-per-frame read snapshot just before
    // the gameplay render call, mirroring the splash path so
    // the once-per-frame contract holds on both. Game logic and
    // audio have already run this frame, so the slot snapshot
    // freezes the settled store state (frame order: Input →
    // Game logic → Audio → Render). The renderer reads these
    // cloned values, never the live `SlotTable`.
    //
    // Modal stack compose stays behind one helper so normal
    // gameplay gets always-on HUD/base layers, while an active
    // frontend stack suppresses those layers and presents only
    // its root menu and pushed submenu over the optional backdrop.
    let frontend_menu_name = session
        .frontend
        .as_ref()
        .map(|frontend| frontend.menu_tree.as_str())
        .unwrap_or(postretro_ui::demo::FRONTEND_MENU_NAME);
    // Reuse the `session` borrow taken at the top; a second
    // `app.session.as_mut()` here would alias it.
    let frontend_menu_is_present =
        frontend_root_is_pushed(&session.modal_stack, frontend_menu_name);
    let assist_projection = crate::client_assist::ui_projection(&app.client_assist, session, alpha);
    let mut ui_snapshot = App::build_ui_read_snapshot(
        &session.modal_stack,
        &mut session.presentation_cells,
        &script_ctx.slot_table.borrow(),
        session.net_endpoint.as_ref(),
        app.script_time,
        session.ui_input_mode,
        app.ui_focused_id.clone(),
        frontend_menu_is_present,
        Some(crate::life_state_display::UiProjection {
            sample: crate::life_state_display::sample(
                script_ctx,
                session.net_endpoint.as_ref(),
                alpha,
            ),
            display: &mut app.life_state_display,
            frame_dt: std::time::Duration::from_secs_f32(frame_script_delta.max(0.0)),
        }),
        Some(assist_projection),
    );
    ui_snapshot.wheel = app.ui_wheel.take();
    crate::app::glyph_art::resolve_snapshot_glyphs(&mut ui_snapshot, session);
    renderer.set_ui_snapshot(ui_snapshot);
    let limiter_frame = App::next_limiter_frame(&mut app.last_resolve_at, now);
    renderer.set_limiter_frame(limiter_frame);
    // Rewritten every frame with the effect uniform it rides, so a
    // recreated renderer picks it up on its first frame. The fog weight
    // travels beside it for the same reason, from the same eye update.
    renderer.set_fluid_view_tint(app.fluid_eye.tint());
    renderer.set_fluid_fog_weight(app.fluid_eye.fog_weight());
}

/// Renders and presents the frame. `prep_scope` is the open render-prep stage,
/// closed here as the render stage opens.
pub(super) fn render_and_present(
    app: &mut App,
    inputs: SubmitInputs<'_>,
    cpu_stages: &StageFrame<cpu_timing::FrameStage>,
    prep_scope: StageScope<'_, cpu_timing::FrameStage>,
) -> anyhow::Result<()> {
    let SubmitInputs {
        view,
        sh_drain_batch,
        #[cfg(feature = "dev-tools")]
        debug_ui_frame,
    } = inputs;
    let VisibleRenderPreparation {
        visible_cells,
        fog_reachable,
        light_reachable_cell_mask,
        reachable_cell_aabbs,
        stats,
    } = view.visible;
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let particle_collections: Vec<(&str, &[u8])> =
        session.particle_render.iter_collections().collect();

    drop(prep_scope);
    let render_scope = cpu_stages.scope(cpu_timing::FrameStage::Render);
    let sh_frame_result = renderer.render_frame_indirect(
        &mut session.font_system,
        CameraCullVisibility {
            cells: visible_cells,
            path: stats.path,
        },
        light_reachable_cell_mask,
        reachable_cell_aabbs,
        fog_reachable,
        render::ShSampleRegionSets {
            visible_cells: app.planar_render.drawn_cells(visible_cells),
            fog_cells: app.planar_render.sample_fog_cells(fog_reachable),
            movers: app.kinematic_mover_render.sh_sample_regions(),
        },
        Some(stats.camera_cell),
        view.eye.camera.view_projection,
        &particle_collections,
        app.script_time,
        render::ClearColor {
            r: 0.05,
            g: 0.05,
            b: 0.08,
            a: 1.0,
        },
        render::FrameScene::World,
        sh_drain_batch,
    )?;
    // The surface request is where a vsync block lands: wait, not render.
    if let Some(acquire) = sh_frame_result.acquire_nanos {
        app.cpu_timer.add_wait_within(
            cpu_timing::FrameStage::Render,
            cpu_timing::WaitSource::Acquire,
            acquire,
        );
    }
    session.apply_sh_streaming_outcome(sh_frame_result.outcome, renderer)?;
    let present_handle = sh_frame_result.frame?;
    // A frame whose surface acquire failed never consumes its presented
    // time: the ghost look clamps and the emissive volume clamps, run
    // before rendering, return to where they began and carry its time
    // forward, as the resolve's limiter does.
    let presented = present_handle.is_some();
    #[cfg(feature = "dev-tools")]
    app.playback.note_presented(presented);
    app.ghost_render.finish_presentation(presented);
    app.mover_ghost_render.finish_presentation(presented);
    app.billboard_ghost_render.finish_presentation(presented);
    session
        .emissive_volume_bridge
        .finish_presentation(presented);
    // Read back the focus rect list the renderer just exported
    // for the top stack layer (the gameplay render above laid it
    // out). The focus engine consumes it next frame's game-logic
    // phase — the reverse N→N+1 the focus ring's one-frame trail
    // comes from. See: context/lib/ui.md §4.
    let exported_rects = renderer.export_ui_focus_rects();
    if let Some(session) = app.session.as_mut() {
        session.ui_focus_rects = Some(exported_rects);
    }
    if let Some(present_handle) = present_handle {
        #[cfg(feature = "dev-tools")]
        let mut present_handle = present_handle;

        #[cfg(feature = "dev-tools")]
        {
            if let Some((paint_jobs, scale)) = debug_ui_frame
                && let Some(debug_ui) = app.session.as_mut().and_then(|s| s.debug_ui.as_mut())
            {
                renderer.render_debug_ui(
                    &mut present_handle,
                    debug_ui.pending_textures.delta_mut(),
                    paint_jobs,
                    scale,
                )?;
            }
        }
        let present_start = app.cpu_timer.gate().is_enabled().then(Instant::now);
        renderer.present(present_handle);
        if let Some(start) = present_start {
            let nanos = u64::try_from(start.elapsed().as_nanos()).unwrap_or(u64::MAX);
            app.cpu_timer.add_wait_within(
                cpu_timing::FrameStage::Render,
                cpu_timing::WaitSource::Present,
                nanos,
            );
        }
        if app.pending_level_log {
            // Reveal frame just presented — close out
            // log line C with the present-cost of the frame
            // the user is about to see.
            app.level_timings.log_level_line();
            app.pending_level_log = false;
        }
    } else {
        // No surface this frame: nothing presented, nothing counted.
        app.cpu_timer.exclude_frame();
    }
    drop(render_scope);
    app.cpu_timer.nested_mut().extend_from(
        renderer.cpu_stages(),
        Some(postretro_stage_timing::StageSet::label(
            cpu_timing::FrameStage::Render,
        )),
    );
    Ok(())
}
