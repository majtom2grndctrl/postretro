// The frame's particles: emitters and simulation, then the billboards and
// billboard ghosts the views draw.
// See: context/lib/rendering_pipeline.md §1 · context/lib/entity_model.md

use postretro_entities::ScriptCtx;
use postretro_stage_timing::StageFrame;

use super::render_prep::FrameView;
use super::{FrameTimes, mirror_content, net_view};
use crate::{App, cpu_timing, scripting_systems};

/// Spawns this frame's particles, then steps every particle once.
pub(super) fn emit_and_step(
    app: &mut App,
    script_ctx: &ScriptCtx,
    times: &FrameTimes,
    particle_cpu: &StageFrame<cpu_timing::ParticleStage>,
) {
    let FrameTimes {
        frame_dt,
        frame_script_delta,
        ..
    } = *times;
    let session = app.session.as_mut().expect("running session installed");
    // Emitter bridge — after script `tick` handler, before particle
    // sim. Spawns new particles; the sim advances them the same
    // frame so they don't appear stuck at origin.
    {
        let _scope = particle_cpu.scope(cpu_timing::ParticleStage::Emit);
        let mut registry = script_ctx.registry.borrow_mut();
        session.particle_pool.set_current_time(app.script_time);
        let impact_collection = session
            .particle_render
            .resolve_collection(crate::weapon::impact_collection_id())
            .unwrap_or(usize::MAX);
        session
            .particle_pool
            .configure_impact_collection(impact_collection);
        crate::weapon::drain_impact_particle_requests(
            &mut registry,
            &mut session.particle_pool,
            &mut session.impact_particle_requests,
        );
        session.emitter_bridge.update(
            &mut registry,
            frame_dt,
            frame_script_delta,
            app.script_time as f32,
            &mut session.particle_pool,
            &mut session.particle_render,
        );
        session.emitter_bridge.update_attached(
            &registry,
            &app.status_presentation,
            frame_dt,
            app.script_time as f32,
            &mut session.particle_pool,
            &mut session.particle_render,
        );
    }

    // Anonymous presentation steps once on frame time after all producers.
    {
        let _scope = particle_cpu.scope(cpu_timing::ParticleStage::Sim);
        let registry = script_ctx.registry.borrow();
        let environment_timer = postretro_collision::EnvironmentQueryTimer::new();
        let mut environment = postretro_collision::EnvironmentView::new(
            script_ctx.gravity.get(),
            &app.environment_volumes,
            &[],
        );
        if app.cpu_timer.gate().is_enabled() {
            environment = environment.timed(&environment_timer);
        }
        scripting_systems::particle_sim::tick_batched(
            &mut session.particle_pool,
            &registry,
            frame_dt,
            |positions, accelerations| {
                postretro_collision::resolve_particle_accelerations(
                    environment,
                    positions,
                    accelerations,
                )
            },
        );
        if let Some(nanos) = environment_timer.body_resolve_nanos() {
            particle_cpu.add_nanos(cpu_timing::ParticleStage::Environment, nanos);
        }
        particle_cpu.add_count(
            cpu_timing::ParticleStage::Live,
            session.particle_pool.len() as u64,
        );
    }
}

/// Collects the billboards and billboard ghosts `view` draws.
pub(super) fn collect_billboards(
    app: &mut App,
    script_ctx: &ScriptCtx,
    view: FrameView<'_>,
    particle_cpu: &StageFrame<cpu_timing::ParticleStage>,
) {
    let view_proj = view.eye.camera.view_projection;
    let visible_cells = &view.visible.visible_cells;
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let registry = script_ctx.registry.borrow();
    // Cull each billboard by its own position against this
    // frame's visible cells. Pool particles also receive a
    // conservative full-frustum pretest before the cell lookup.
    // The same pass collects the planar mirror's billboards
    // against its cells and cropped frustum on a frame it draws.
    // `visible_cells` remains live here and is reclaimed after
    // the frame.
    let presentation_tick = net_view::presentation_tick(session.net_endpoint.as_ref());
    let _scope = particle_cpu.scope(cpu_timing::ParticleStage::Collect);
    mirror_content::collect_particles(
        &app.planar_render,
        &mut session.particle_render,
        &registry,
        &session.particle_pool,
        app.level.as_ref(),
        visible_cells,
        presentation_tick,
        &postretro_visibility::extract_frustum_planes(view_proj),
        renderer,
    );
    // Projectile billboard ghosts: each at its mapped position, culled
    // at its mapped cell, through the collections the billboards use.
    if let Some(world) = app.level.as_ref() {
        let ghost_links = &app.ghost_links;
        app.billboard_ghost_render.collect(
            &registry,
            ghost_links.members(),
            &mut session.particle_render,
            &crate::scripting_systems::billboard_ghost_render::BillboardGhostFrame {
                world,
                visible: visible_cells,
                presentation_tick,
                limiter: Some(crate::scripting_systems::ghost_render::ghost_limiter_frame(
                    &script_ctx.slot_table.borrow(),
                    app.ghost_links.presented_elapsed(),
                )),
            },
        );
        renderer.set_billboard_ghost_draws(
            app.billboard_ghost_render
                .iter_collections(&session.particle_render),
        );
    } else {
        renderer.set_billboard_ghost_draws(std::iter::empty());
    }
}
