// One view's collection: its uniforms, its billboards, the host's streaming
// step, then every draw of the scene.
// See: context/lib/rendering_pipeline.md §1, §7.3a

use anyhow::Result;
use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_level_loader::LevelWorld;

use super::{FrameView, PresentationCpu, PresentationState, PresentationWorld, scene_draws};
use crate::cpu_timing::ParticleStage;
use crate::render::Renderer;
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::viewmodel::asset::DrawnViewmodel;

/// The view to collect, with the timing and lens the eye does not carry.
#[derive(Clone, Copy)]
pub(crate) struct CollectInputs<'a> {
    pub(crate) view: FrameView<'a>,
    /// Render sub-tick: 0 is the previous tick's state, 1 the latest.
    pub(crate) alpha: f32,
    /// The server tick a billboard's replicated timing presents against; zero
    /// without a net endpoint.
    pub(crate) presentation_tick: f64,
    /// The committed scene aspect the first-person model projects at.
    pub(crate) viewmodel_aspect: f32,
}

/// What the host's streaming step reads of the view, between the billboards
/// and the scene's draws.
#[derive(Clone, Copy)]
pub(crate) struct BeforeDraws<'a> {
    pub(crate) planar: &'a PlanarRenderPreparation,
    pub(crate) visible: &'a VisibleRenderPreparation,
    pub(crate) script_time: f64,
}

/// Collects what `view` draws and hands it to the renderer. Runs once per
/// drawn view, after [`super::advance`] and [`super::prepare_view`]. It moves
/// no clock, but the ghost collectors step their flash clamps on each call.
///
/// `before_draws` runs while no draw collection is live, so what it makes
/// resident is there for this view to sample; its error ends the collection,
/// and its answer comes back. `viewmodel` names the first-person model of the
/// followed pawn, or none. The renderer copies what it is handed; the
/// billboards alone stay in `particle_render` until the render call.
pub(crate) fn collect<T>(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    inputs: CollectInputs<'_>,
    cpu: &PresentationCpu,
    before_draws: impl FnOnce(&mut Renderer, BeforeDraws<'_>) -> Result<T>,
    viewmodel: impl for<'d> FnOnce(
        &EntityRegistry,
        EntityId,
        &'d DataRegistry,
    ) -> Option<DrawnViewmodel<'d>>,
) -> Result<T> {
    let CollectInputs {
        view,
        alpha,
        presentation_tick,
        viewmodel_aspect,
    } = inputs;
    update_view_uniforms(state, renderer, view, viewmodel_aspect);
    collect_billboards(state, renderer, world, view, presentation_tick, cpu);
    let answer = before_draws(
        renderer,
        BeforeDraws {
            planar: &state.planar_render,
            visible: view.visible,
            script_time: state.script_time,
        },
    )?;
    scene_draws::collect_scene(state, renderer, world, view, alpha, viewmodel);
    Ok(answer)
}

/// Uploads the view's camera, planar mirror and viewmodel projection uniforms.
fn update_view_uniforms(
    state: &PresentationState,
    renderer: &mut Renderer,
    view: FrameView<'_>,
    viewmodel_aspect: f32,
) {
    let render_camera = &view.eye.camera;
    renderer
        .set_planar_reflection_view(state.planar_render.camera(), state.planar_render.visible());
    renderer.set_planar_mirror_light_reach(state.planar_render.mirror_light_cell_aabbs());
    renderer.update_per_frame_uniforms(
        render_camera.view_projection,
        render_camera.eye_position,
        state.script_time as f32,
    );
    renderer.update_viewmodel_view_projection(viewmodel_aspect, render_camera.view_matrix);
}

/// Particle render — packs `SpriteInstance` bytes per
/// collection; the collector never touches wgpu directly. Collects the
/// billboards and billboard ghosts `view` draws.
fn collect_billboards(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    view: FrameView<'_>,
    presentation_tick: f64,
    cpu: &PresentationCpu,
) {
    let registry = world.script_ctx.registry.borrow();
    let _scope = cpu.particle.scope(ParticleStage::Collect);
    // Cull each billboard by its own position against this
    // frame's visible cells. Pool particles also receive a
    // conservative full-frustum pretest before the cell lookup.
    // The same pass collects the planar mirror's billboards
    // against its cells and cropped frustum on a frame it draws.
    // The visible cells remain live here and are reclaimed after
    // the frame.
    collect_particles(
        state,
        renderer,
        &registry,
        world.level,
        view,
        presentation_tick,
    );
    // Projectile billboard ghosts: each at its mapped position, culled
    // at its mapped cell, through the collections the billboards use.
    if let Some(level) = world.level {
        state.billboard_ghost_render.collect(
            &registry,
            state.ghost_links.members(),
            &mut state.particle_render,
            &crate::scripting_systems::billboard_ghost_render::BillboardGhostFrame {
                world: level,
                visible: &view.visible.visible_cells,
                presentation_tick,
                limiter: Some(crate::scripting_systems::ghost_render::ghost_limiter_frame(
                    &world.script_ctx.slot_table.borrow(),
                    state.ghost_links.presented_elapsed(),
                )),
            },
        );
        renderer.set_billboard_ghost_draws(
            state
                .billboard_ghost_render
                .iter_collections(&state.particle_render),
        );
    } else {
        renderer.set_billboard_ghost_draws(std::iter::empty());
    }
}

/// Collect the main view's billboards over its cells and frustum and, on a
/// frame the mirror draws, the mirror's over its cells and cropped cull
/// frustum, in one pass over the particles; then hand the mirror's to the
/// renderer's mirror sprite store. A frame with no mirror view hands none.
fn collect_particles(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    registry: &EntityRegistry,
    level: Option<&LevelWorld>,
    view: FrameView<'_>,
    presentation_tick: f64,
) {
    let planar = &state.planar_render;
    let camera = planar.camera();
    state.particle_render.collect_views_at_tick(
        registry,
        &state.particle_pool,
        level,
        &view.visible.visible_cells,
        presentation_tick,
        Some(&postretro_visibility::extract_frustum_planes(
            view.eye.camera.view_projection,
        )),
        camera.as_ref().map(|camera| (planar.visible(), camera)),
    );
    renderer.set_planar_particle_draws(state.particle_render.iter_mirror_collections());
}
