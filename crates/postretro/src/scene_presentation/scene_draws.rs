// The scene's draw collection: meshes, the viewmodel, ghosts, movers and fluid
// surfaces, each culled against the view's visible cells.
// See: context/lib/rendering_pipeline.md §1

use postretro_entities::{DataRegistry, EntityId, EntityRegistry};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;
use postretro_visibility::VisibleCells;

use super::{FrameView, PresentationState, PresentationWorld};
use crate::followed_player_pawn;
use crate::render::Renderer;
use crate::render_preparation::PlanarRenderPreparation;
use crate::viewmodel::asset::DrawnViewmodel;
use crate::viewmodel::transform::viewmodel_world_transform;

/// Collects every draw of the scene `view` sees at the render sub-tick
/// `alpha`. Runs after the streaming step, which needs no draw collection live.
pub(super) fn collect_scene(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    view: FrameView<'_>,
    alpha: f32,
    viewmodel: impl for<'d> FnOnce(
        &EntityRegistry,
        EntityId,
        &'d DataRegistry,
    ) -> Option<DrawnViewmodel<'d>>,
) {
    let Some(level) = world.level else {
        renderer.set_fluid_surface_draws(&[]);
        return;
    };
    // Resolve pass: fill every pending animation entry
    // stamp from this frame's post-advance animation clock
    // before the collector samples poses. Runs with a
    // mutable registry, immediately before the (read-only)
    // collector, so same-tick switches have all landed and
    // the last target's stamp is concrete. See mesh.rs.
    {
        let mut registry = world.script_ctx.registry.borrow_mut();
        postretro_entities::components::mesh::resolve_pending_animation_stamps(
            &mut registry,
            state.anim_time,
        );
    }
    let registry = world.script_ctx.registry.borrow();
    let scene = SceneInputs {
        world,
        level,
        registry: &registry,
        view,
        alpha,
    };
    collect_meshes(state, renderer, scene, viewmodel);

    // Ghosts: each at its mapped pose, culled at its mapped cell, its
    // presented opacity and tint limited on its one flash window.
    let ghost_limiter = crate::scripting_systems::ghost_render::ghost_limiter_frame(
        &world.script_ctx.slot_table.borrow(),
        state.ghost_links.presented_elapsed(),
    );
    collect_ghosts(state, renderer, scene, ghost_limiter);
    collect_movers(state, renderer, scene);
    collect_mover_ghosts(state, renderer, scene, ghost_limiter);
    collect_fluid_surfaces(state, renderer, scene);
}

/// What every collector of an installed level reads.
#[derive(Clone, Copy)]
struct SceneInputs<'a> {
    world: PresentationWorld<'a>,
    level: &'a LevelWorld,
    registry: &'a EntityRegistry,
    view: FrameView<'a>,
    alpha: f32,
}

/// Mesh render — emits per-instance inputs (model handle +
/// interpolated transform + phase seed) for skinned-mesh
/// entities. Forward visibility comes from
/// `mesh_pass::mesh_visible_in_cell`, tested per view (main and
/// planar mirror); selected-static shadow casters can be
/// retained as non-forward instances. Like the particle
/// collector it never touches wgpu; the renderer consumes the
/// inputs via `set_mesh_draws`. Runs before
/// `render_frame_indirect`, while the visible cells are still live
/// (they are reclaimed into scratch after).
fn collect_meshes(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    scene: SceneInputs<'_>,
    viewmodel: impl for<'d> FnOnce(
        &EntityRegistry,
        EntityId,
        &'d DataRegistry,
    ) -> Option<DrawnViewmodel<'d>>,
) {
    // Same frame alpha the player camera reads from
    // `frame_timing` — interpolate each mesh between its
    // previous- and current-tick transforms.
    state.mesh_render.collect_with_mirror(
        scene.registry,
        scene.level,
        &scene.view.visible.visible_cells,
        mirror_cells(&state.planar_render),
        scene.alpha,
        state.anim_time,
        scene.world.mesh_clip_tables,
        // Camera eye position — the same value that seeds
        // the portal flood-fill — drives the per-instance
        // animation time-slicing distance bucket.
        scene.view.eye.camera.eye_position,
        scene.world.hit_zone_store,
    );

    // The first-person model is not an entity attachment. A connected
    // client resolves its local asset by inventory or replicated
    // archetype, but always takes effective placement from host tuning.
    let descriptors = scene.world.script_ctx.data_registry.borrow();
    if let Some(local_pawn) = followed_player_pawn(scene.registry)
        && let Some(viewmodel) = viewmodel(scene.registry, local_pawn, &descriptors)
    {
        state.mesh_render.collect_viewmodel(
            viewmodel.model,
            viewmodel_world_transform(
                scene.view.eye,
                &viewmodel.placement,
                state.viewmodel_motion.offset(),
            ),
            viewmodel.seed.to_raw(),
        );
    }
    renderer.set_mesh_draws(state.mesh_render.instances());
}

/// The mirror's visible cells on a frame it draws, for the mesh collector's
/// mirror reach; `None` with no mirror view.
fn mirror_cells(planar: &PlanarRenderPreparation) -> Option<&VisibleCells> {
    planar.camera().map(|_| planar.visible())
}

fn collect_ghosts(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    scene: SceneInputs<'_>,
    ghost_limiter: LimiterFrameUniform,
) {
    let hit_zones = scene.world.hit_zone_store;
    state.ghost_render.collect(
        scene.registry,
        state.ghost_links.members(),
        &crate::scripting_systems::ghost_render::GhostDrawFrame {
            world: scene.level,
            visible: &scene.view.visible.visible_cells,
            anim_time: state.anim_time,
            camera_pos: scene.view.eye.camera.eye_position,
            tables: scene.world.mesh_clip_tables,
            socket_poses: &crate::scripting_systems::attachments::SocketPoseResolver::new(
                hit_zones,
            ),
            force_resample_model: &|handle| {
                hit_zones.has_precise_zones(handle) || hit_zones.has_pose_modifiers(handle)
            },
            limiter: Some(ghost_limiter),
            transparency: renderer.ghost_transparency(),
        },
    );
    renderer.set_ghost_mesh_draws(state.ghost_render.instances());
}

fn collect_movers(state: &mut PresentationState, renderer: &mut Renderer, scene: SceneInputs<'_>) {
    let visible_cells = &scene.view.visible.visible_cells;
    // Movers collect over main ∪ mirror cells, so a mirror-only
    // mover also records in the main mover pass: off screen, it
    // draws no pixel there (an accepted cost). Ghosts cull against
    // the main view's cells alone.
    state.kinematic_mover_render.collect_with_mirror(
        scene.registry,
        scene.level,
        visible_cells,
        state.planar_render.drawn_cells(visible_cells),
        scene.alpha,
    );
    renderer.set_kinematic_mover_draws(
        state.kinematic_mover_render.instances(),
        state.kinematic_mover_render.shadow_instances(),
    );
}

/// Mover ghosts, after the real movers collect: each at its link's
/// mapped model, culled at its mapped bounds, one per link.
fn collect_mover_ghosts(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    scene: SceneInputs<'_>,
    ghost_limiter: LimiterFrameUniform,
) {
    state.mover_ghost_render.collect(
        scene.registry,
        state.ghost_links.members(),
        &crate::scripting_systems::mover_ghost_render::MoverGhostFrame {
            world: scene.level,
            visible: &scene.view.visible.visible_cells,
            movers: &state.kinematic_mover_render,
            limiter: Some(ghost_limiter),
            transparency: renderer.ghost_transparency(),
        },
    );
    renderer.set_kinematic_ghost_draws(state.mover_ghost_render.instances());
    renderer.set_mover_occluder_aabbs(state.kinematic_mover_render.occluder_aabbs());
}

fn collect_fluid_surfaces(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    scene: SceneInputs<'_>,
) {
    let local = scene.world.script_ctx.data_registry.borrow();
    renderer.set_fluid_surface_draws(crate::fluid_presentation::collect_fluid_surface_draws(
        &mut state.fluid_surface_render,
        scene.level,
        &scene.view.visible.visible_cells,
        scene.view.eye.camera.eye_position,
        scene.world.environment_volumes,
        scene.world.environment_fluids,
        &local.fluids,
    ));
}
