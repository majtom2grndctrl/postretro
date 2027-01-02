// The scene's draw collection: meshes, the viewmodel, ghosts, movers and fluid
// surfaces, each culled against the view's visible cells.
// See: context/lib/rendering_pipeline.md §1

use postretro_entities::EntityRegistry;
use postretro_level_loader::LevelWorld;
use postretro_visibility::VisibleCells;

use super::{FrameView, PresentationState, PresentationWorld};
use crate::followed_player_pawn;
use crate::render::Renderer;
use crate::render_preparation::PlanarRenderPreparation;
use crate::scripting_systems::viewmodel_render::ViewmodelDraw;
use crate::viewmodel::asset::drawn_viewmodels;
use crate::viewmodel::transform::viewmodel_world_transform;

/// Collects every draw of the scene `view` sees at the render sub-tick
/// `alpha`. Runs after the streaming step, which needs no draw collection live.
pub(super) fn collect_scene(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    world: PresentationWorld<'_>,
    view: FrameView<'_>,
    alpha: f32,
    poses_viewmodel: bool,
) {
    let Some(level) = world.level else {
        renderer.set_fluid_surface_draws(&[]);
        return;
    };
    let registry = world.script_ctx.registry.borrow();
    let scene = SceneInputs {
        world,
        level,
        registry: &registry,
        view,
        alpha,
        poses_viewmodel,
    };
    collect_meshes(state, renderer, scene);

    collect_ghosts(state, renderer, scene);
    collect_movers(state, renderer, scene);
    collect_mover_ghosts(state, renderer, scene);
    collect_fluid_surfaces(state, renderer, scene);
}

/// What every collector of an installed level reads.
#[derive(Clone, Copy)]
pub(crate) struct SceneInputs<'a> {
    pub(crate) world: PresentationWorld<'a>,
    pub(crate) level: &'a LevelWorld,
    pub(crate) registry: &'a EntityRegistry,
    pub(crate) view: FrameView<'a>,
    pub(crate) alpha: f32,
    pub(crate) poses_viewmodel: bool,
}

/// Mesh render — emits per-instance inputs (model handle +
/// interpolated transform + phase seed) for skinned-mesh
/// entities. Forward visibility comes from
/// `mesh_pass::mesh_visible_in_views`, asked for the main view and
/// the planar mirror; selected-static shadow casters can be
/// retained as non-forward instances. Like the particle
/// collector it never touches wgpu; the renderer consumes the
/// inputs via `set_mesh_draws`. Runs before
/// `render_frame_indirect`, while the visible cells are still live
/// (they are reclaimed into scratch after).
fn collect_meshes(state: &mut PresentationState, renderer: &mut Renderer, scene: SceneInputs<'_>) {
    collect_mesh_instances(state, scene);
    renderer.set_mesh_draws(state.mesh_render.instances());
}

/// Fills the mesh collector with every body `scene` draws, the first-person weapon and
/// its arms among them.
pub(crate) fn collect_mesh_instances(state: &mut PresentationState, scene: SceneInputs<'_>) {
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
        &mut state.fade_poses,
        &state.model_glow,
    );

    // A first-person model is not an entity attachment. A connected
    // client resolves its local asset by inventory or replicated
    // archetype, but always takes effective placement from host tuning.
    let descriptors = scene.world.script_ctx.data_registry.borrow();
    if scene.poses_viewmodel
        && let Some(local_pawn) = followed_player_pawn(scene.registry)
    {
        let motion = &state.viewmodel_motion;
        let quick = state.weapon_actions.swing_in_view().quick;
        let drawn = drawn_viewmodels(
            scene.registry,
            local_pawn,
            &descriptors,
            scene.world.net_endpoint,
            quick.map(|quick| quick.weapon),
        );
        let drawn = drawn
            .into_iter()
            .zip([motion.offset(), motion.quick_offset()]);
        for (viewmodel, offset) in drawn.filter_map(|(drawn, offset)| Some((drawn?, offset))) {
            state.mesh_render.collect_viewmodel(
                ViewmodelDraw {
                    model: viewmodel.model,
                    transform: viewmodel_world_transform(
                        scene.view.eye,
                        &viewmodel.placement,
                        offset,
                    ),
                    seed: viewmodel.seed.to_raw(),
                    action: state.weapon_actions.view_layer(viewmodel.seed),
                    glow: state.model_glow.first_person(viewmodel.seed),
                    arms: state.weapon_actions.arms(
                        scene.registry,
                        &descriptors,
                        local_pawn,
                        &viewmodel.placement,
                    ),
                },
                scene.world.hit_zone_store,
                &mut state.fade_poses,
            );
        }
    }
}

/// The mirror's visible cells on a frame it draws, for the mesh collector's
/// mirror reach; `None` with no mirror view.
fn mirror_cells(planar: &PlanarRenderPreparation) -> Option<&VisibleCells> {
    planar.camera().map(|_| planar.visible())
}

/// Ghosts, as `advance` judged them, each culled at its mapped pose.
fn collect_ghosts(state: &mut PresentationState, renderer: &mut Renderer, scene: SceneInputs<'_>) {
    state
        .ghost_render
        .collect(&crate::scripting_systems::ghost_render::GhostView {
            world: scene.level,
            visible: &scene.view.visible.visible_cells,
            camera_pos: scene.view.eye.camera.eye_position,
        });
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

/// Mover ghosts, as `advance` judged them and after the real movers collect:
/// each at its link's mapped model, culled at its mapped bounds, one per link.
fn collect_mover_ghosts(
    state: &mut PresentationState,
    renderer: &mut Renderer,
    scene: SceneInputs<'_>,
) {
    state.mover_ghost_render.collect(
        &crate::scripting_systems::mover_ghost_render::MoverGhostView {
            world: scene.level,
            visible: &scene.view.visible.visible_cells,
            movers: &state.kinematic_mover_render,
        },
    );
    renderer.set_kinematic_ghost_draws(state.mover_ghost_render.instances());
    renderer.set_mover_aabbs(state.kinematic_mover_render.occluder_aabbs());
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
