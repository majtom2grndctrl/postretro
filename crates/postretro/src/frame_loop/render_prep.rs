// Render prep: presentation draws, particles, lights, fog, emissive volumes,
// uniforms and the level streaming step, ahead of the scene's draw collection.
// See: context/lib/rendering_pipeline.md §1

use postretro_entities::ScriptCtx;
use postretro_level_loader::ShDrainBatch;

use super::{FrameTimes, particles};
use crate::frame_eye::FrameEye;
use crate::render_preparation::VisibleRenderPreparation;
use crate::{App, cpu_timing};

/// What the frame draws from: its eye and what that eye sees.
#[derive(Clone, Copy)]
pub(super) struct FrameView<'a> {
    pub(super) eye: &'a FrameEye,
    pub(super) visible: &'a VisibleRenderPreparation,
}

/// Runs the presentation bridges and collectors that precede the streaming
/// step. The caller has checked that the renderer and session are installed.
pub(super) fn run_bridges(
    app: &mut App,
    script_ctx: &ScriptCtx,
    view: FrameView<'_>,
    times: &FrameTimes,
) {
    collect_presentation_draws(app, script_ctx, view, times);
    // Particle CPU (emit, sim, render collect), folded under `render_prep`
    // after the collector below.
    let particle_cpu =
        postretro_stage_timing::StageFrame::<cpu_timing::ParticleStage>::new(app.cpu_timer.gate());
    particles::emit_and_step(app, script_ctx, times, &particle_cpu);
    update_lights(app, script_ctx, times.alpha);
    update_fog(app, script_ctx);
    update_emissive_volumes(app, script_ctx);
    update_view_uniforms(app, view.eye);
    // This gameplay block runs only in Running (the redraw
    // path reaches here solely when `boot_state == Running`,
    // set after full renderer init), so the renderer is always
    // full-ready; the mesh-collect + draw submission after it runs
    // unconditionally, like the `full_mut`-backed uploads above.
    // Particle render — packs `SpriteInstance` bytes per
    // collection; the collector never touches wgpu directly.
    particles::collect_billboards(app, script_ctx, view, &particle_cpu);
    app.cpu_timer.nested_mut().extend_from(
        &particle_cpu,
        Some(postretro_stage_timing::StageSet::label(
            cpu_timing::FrameStage::RenderPrep,
        )),
    );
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
    // The render-stage bridges + collectors live on `Session`;
    // borrow it once here (disjoint from the `renderer` borrow of
    // `app.renderer` and from the other `app` fields read below).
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

/// Light bridge — between Game Logic and Render. Uploads
/// mutated `LightComponent` data before `render_frame_indirect`
/// allocates slots, so scripted lights reflect their new state.
fn update_lights(app: &mut App, script_ctx: &ScriptCtx, alpha: f32) {
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let mut registry = script_ctx.registry.borrow_mut();
    if let Some(update) = session
        .light_bridge
        .update(&mut registry, app.script_time as f32, alpha)
    {
        let snapshot_committed = if update.has_dirty_data {
            renderer.upload_light_bridge_snapshot(
                update.lights_bytes,
                update.influence_bytes,
                update.descriptor_bytes,
                update.samples_bytes,
                update.effective_brightness,
                update.animated_window_brightness,
                update.compose_descriptor_writes,
            )
        } else {
            renderer.set_light_effective_brightness(update.effective_brightness);
            renderer.set_animated_light_window_brightness(update.animated_window_brightness);
            true
        };
        if !snapshot_committed {
            // Renderer retained its prior coherent GPU and
            // promotion-gate state. Retry the entire bridge
            // transaction next frame instead of advancing
            // only the CPU-side dirty generation.
            session.light_bridge.retry_snapshot_upload();
        }
    }
}

/// Fog volume bridge — alongside the light bridge. Volume
/// packing reads `FogVolumeComponent`; point-light packing
/// pre-culls dynamic point lights against fog AABBs. Upload
/// happens unconditionally so an empty list zeroes the GPU
/// volume count and skips the pass for the rest of the frame.
/// The light bridge tracks the full authored light list plus
/// script-spawned dynamic lights. The fog bridge filters that
/// snapshot to the dynamic point-light subset it consumes.
/// `collect_all_as_map_lights` pairs each light with its
/// brightness multiplier so the two cannot drift out of alignment
/// when a `LightComponent` lookup fails.
fn update_fog(app: &mut App, script_ctx: &ScriptCtx) {
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    {
        // Evaluate fog animation curves (density and saturation)
        // before `update_volumes` packs the GPU buffer — `tick`
        // writes sampled values into each `FogVolumeComponent`
        // so the existing pack path picks them up unchanged.
        let mut registry = script_ctx.registry.borrow_mut();
        session
            .fog_volume_bridge
            .tick(&mut registry, app.script_time);
    }
    let all_lights = {
        let registry = script_ctx.registry.borrow();
        if let Some((bytes, planes, live_mask)) =
            session.fog_volume_bridge.update_volumes(&registry)
        {
            renderer.upload_fog_volumes(bytes, planes, live_mask);
        } else {
            renderer.upload_fog_volumes(&[], &[], 0);
        }
        renderer.set_fog_aabbs(session.fog_volume_bridge.active_aabbs());
        session
            .light_bridge
            .collect_all_as_map_lights(&registry, app.script_time as f32)
    };
    let point_bytes = session.fog_volume_bridge.update_points(&all_lights);
    renderer.upload_fog_points(point_bytes);
}

/// Emissive volume bridge — after the script drain, before render, so
/// a brightness or colour written this frame presents this frame. It
/// samples brightness animations on the freeze-aware script clock and
/// limits each volume through the photosensitivity limiter on
/// presented-frame time, the same limiter input the ghost clamps take.
/// Only entries that changed are sent; a static frame sends nothing. A
/// renderer with no level keeps them pending for the next frame. Its
/// CPU folds under `render_prep` as `emissive_update`, with the entries
/// sent as `emissive_uploaded`.
fn update_emissive_volumes(app: &mut App, script_ctx: &ScriptCtx) {
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let emissive_cpu =
        postretro_stage_timing::StageFrame::<cpu_timing::EmissiveStage>::new(app.cpu_timer.gate());
    let mut uploaded_entries = 0u64;
    {
        let _scope = emissive_cpu.scope(cpu_timing::EmissiveStage::Update);
        let limiter = crate::scripting_systems::ghost_render::ghost_limiter_frame(
            &script_ctx.slot_table.borrow(),
            app.ghost_links.presented_elapsed(),
        );
        let mut registry = script_ctx.registry.borrow_mut();
        let bridge = &mut session.emissive_volume_bridge;
        bridge.update(&mut registry, app.script_time, Some(&limiter));
        let upload = bridge.pending_upload();
        let entries: u64 = upload
            .runs
            .iter()
            .map(|run| u64::from(run.end - run.start))
            .sum();
        if !upload.runs.is_empty() && renderer.upload_emissive_volume_table(upload) {
            bridge.mark_uploaded();
            uploaded_entries = entries;
        }
    }
    emissive_cpu.add_count(cpu_timing::EmissiveStage::Uploaded, uploaded_entries);
    app.cpu_timer.nested_mut().extend_from(
        &emissive_cpu,
        Some(postretro_stage_timing::StageSet::label(
            cpu_timing::FrameStage::RenderPrep,
        )),
    );
}

/// Uploads the frame's camera, planar mirror and viewmodel projection uniforms.
fn update_view_uniforms(app: &mut App, eye: &FrameEye) {
    let render_camera = &eye.camera;
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    renderer.set_planar_reflection_view(app.planar_render.camera(), app.planar_render.visible());
    renderer.set_planar_mirror_light_reach(app.planar_render.mirror_light_cell_aabbs());
    renderer.update_per_frame_uniforms(
        render_camera.view_projection,
        render_camera.eye_position,
        app.script_time as f32,
    );
    renderer.update_viewmodel_view_projection(app.camera.aspect(), render_camera.view_matrix);
}

/// One level-scope streaming step for SH, lightmap blocks and
/// reflection probes (one read issuer, one shared install budget), run
/// while no borrowed draw collection is live: it prepares SH's batch,
/// which drains as the first step inside `render_frame_indirect`, and
/// drains the lightmap and probes now, so the frame samples what they
/// made resident. Its CPU folds under
/// `render_prep`.
pub(super) fn stream_level(
    app: &mut App,
    visible: &VisibleRenderPreparation,
) -> anyhow::Result<ShDrainBatch> {
    let visible_cells = &visible.visible_cells;
    let stats = &visible.stats;
    // A streamed map retains only its validated manifest. Keep the
    // application-side controller keyed to this exact load before
    // the renderer records the frame; legacy storage is `None` and
    // bypasses the developer mode gate entirely.
    let sh_stream_manifest = app
        .level
        .as_ref()
        .and_then(|world| world.sh_stream_manifest())
        .cloned();
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let streaming_cpu =
        postretro_stage_timing::StageFrame::<cpu_timing::StreamingStage>::new(app.cpu_timer.gate());
    let streaming_step = session.run_level_streaming_step(
        sh_stream_manifest.as_ref(),
        app.level.as_ref(),
        renderer,
        crate::session::level_streaming::StreamingFrame {
            visible_cells: app.planar_render.drawn_cells(visible_cells),
            // The main view's cells alone: the planar mirror's drawn
            // cells never feed probe demand.
            main_visible_cells: visible_cells,
            sh_visible_cells: app.planar_render.sh_visible_cells(visible_cells),
            camera_cell: app.level.as_ref().map(|_| stats.camera_cell as usize),
            path: stats.path,
            monotonic_seconds: app.script_time,
            settling: false,
            cpu: &streaming_cpu,
        },
    )?;
    // A route frame that streamed and drained writes a row even when it
    // then presents nothing (a no-draw row), carrying what it admitted.
    #[cfg(feature = "dev-tools")]
    app.playback.note_streamed(streaming_step.admission);
    let sh_drain_batch = streaming_step.sh_batch;
    app.cpu_timer.nested_mut().extend_from(
        &streaming_cpu,
        Some(postretro_stage_timing::StageSet::label(
            cpu_timing::FrameStage::RenderPrep,
        )),
    );
    Ok(sh_drain_batch)
}
