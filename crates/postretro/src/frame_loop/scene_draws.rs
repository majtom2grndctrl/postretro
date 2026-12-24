// The scene's draw collection: meshes, the viewmodel, ghosts, movers and fluid
// surfaces, each culled against the frame's visible cells.
// See: context/lib/rendering_pipeline.md §1

use postretro_entities::{EntityRegistry, ScriptCtx};
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;

use super::render_prep::FrameView;
use super::{mirror_content, net_view};
use crate::viewmodel::transform::viewmodel_world_transform;
use crate::{App, followed_player_pawn};

/// Collects every draw of the scene `view` sees at the render sub-tick
/// `alpha`. Runs after the streaming step, which needs no draw collection live.
pub(super) fn collect(app: &mut App, script_ctx: &ScriptCtx, view: FrameView<'_>, alpha: f32) {
    if app.level.is_some() {
        // Resolve pass: fill every pending animation entry
        // stamp from this frame's post-advance animation clock
        // before the collector samples poses. Runs with a
        // mutable registry, immediately before the (read-only)
        // collector, so same-tick switches have all landed and
        // the last target's stamp is concrete. See mesh.rs.
        {
            let mut registry = script_ctx.registry.borrow_mut();
            postretro_entities::components::mesh::resolve_pending_animation_stamps(
                &mut registry,
                app.anim_time,
            );
        }
        let registry = script_ctx.registry.borrow();
        collect_meshes(app, script_ctx, &registry, view, alpha);

        // Ghosts: each at its mapped pose, culled at its mapped cell, its
        // presented opacity and tint limited on its one flash window.
        let ghost_limiter = crate::scripting_systems::ghost_render::ghost_limiter_frame(
            &script_ctx.slot_table.borrow(),
            app.ghost_links.presented_elapsed(),
        );
        collect_ghosts(app, &registry, view, ghost_limiter);
        collect_movers(app, &registry, view, alpha);
        collect_mover_ghosts(app, &registry, view, ghost_limiter);
        collect_fluid_surfaces(app, script_ctx, view);
    } else {
        let renderer = app.renderer.as_mut().expect("render prep has a renderer");
        renderer.set_fluid_surface_draws(&[]);
    }
}

/// Mesh render — emits per-instance inputs (model handle +
/// interpolated transform + phase seed) for skinned-mesh
/// entities. Forward visibility comes from
/// `mesh_pass::mesh_visible_in_cell`, tested per view (main and
/// planar mirror); selected-static shadow casters can be
/// retained as non-forward instances. Like the particle
/// collector it never touches wgpu; the renderer consumes the
/// inputs via `set_mesh_draws`. Runs before
/// `render_frame_indirect`, while `visible_cells` is still live
/// (it is reclaimed into scratch after).
fn collect_meshes(
    app: &mut App,
    script_ctx: &ScriptCtx,
    registry: &EntityRegistry,
    view: FrameView<'_>,
    alpha: f32,
) {
    let visible_cells = &view.visible.visible_cells;
    let render_eye_position = view.eye.camera.eye_position;
    let Some(world) = app.level.as_ref() else {
        return;
    };
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    // Same frame alpha the player camera reads from
    // `frame_timing` — interpolate each mesh between its
    // previous- and current-tick transforms.
    session.mesh_render.collect_with_mirror(
        registry,
        world,
        visible_cells,
        mirror_content::mirror_cells(&app.planar_render),
        alpha,
        app.anim_time,
        &session.mesh_clip_tables,
        // Camera eye position — the same value that seeds
        // the portal flood-fill — drives the per-instance
        // animation time-slicing distance bucket.
        render_eye_position,
        &session.hit_zone_store,
    );

    // The first-person model is not an entity attachment. A connected
    // client resolves its local asset by inventory or replicated
    // archetype, but always takes effective placement from host tuning.
    let descriptors = script_ctx.data_registry.borrow();
    if let Some(local_pawn) = followed_player_pawn(registry) {
        let viewmodel = net_view::local_viewmodel(
            session.net_endpoint.as_ref(),
            registry,
            local_pawn,
            &descriptors,
        );
        if let Some(viewmodel) = viewmodel {
            session.mesh_render.collect_viewmodel(
                viewmodel.model,
                viewmodel_world_transform(
                    view.eye,
                    &viewmodel.placement,
                    app.viewmodel_motion.offset(),
                ),
                viewmodel.seed.to_raw(),
            );
        }
    }
    renderer.set_mesh_draws(session.mesh_render.instances());
}

fn collect_ghosts(
    app: &mut App,
    registry: &EntityRegistry,
    view: FrameView<'_>,
    ghost_limiter: LimiterFrameUniform,
) {
    let visible_cells = &view.visible.visible_cells;
    let render_eye_position = view.eye.camera.eye_position;
    let Some(world) = app.level.as_ref() else {
        return;
    };
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let session = app.session.as_mut().expect("running session installed");
    let ghost_links = &app.ghost_links;
    let hit_zones = &session.hit_zone_store;
    app.ghost_render.collect(
        registry,
        ghost_links.members(),
        &crate::scripting_systems::ghost_render::GhostDrawFrame {
            world,
            visible: visible_cells,
            anim_time: app.anim_time,
            camera_pos: render_eye_position,
            tables: &session.mesh_clip_tables,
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
    renderer.set_ghost_mesh_draws(app.ghost_render.instances());
}

fn collect_movers(app: &mut App, registry: &EntityRegistry, view: FrameView<'_>, alpha: f32) {
    let visible_cells = &view.visible.visible_cells;
    let Some(world) = app.level.as_ref() else {
        return;
    };
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    // Movers collect over main ∪ mirror cells, so a mirror-only
    // mover also records in the main mover pass: off screen, it
    // draws no pixel there (an accepted cost). Ghosts cull against
    // the main view's cells alone.
    app.kinematic_mover_render.collect_with_mirror(
        registry,
        world,
        visible_cells,
        app.planar_render.drawn_cells(visible_cells),
        alpha,
    );
    renderer.set_kinematic_mover_draws(
        app.kinematic_mover_render.instances(),
        app.kinematic_mover_render.shadow_instances(),
    );
}

/// Mover ghosts, after the real movers collect: each at its link's
/// mapped model, culled at its mapped bounds, one per link.
fn collect_mover_ghosts(
    app: &mut App,
    registry: &EntityRegistry,
    view: FrameView<'_>,
    ghost_limiter: LimiterFrameUniform,
) {
    let visible_cells = &view.visible.visible_cells;
    let Some(world) = app.level.as_ref() else {
        return;
    };
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let ghost_links = &app.ghost_links;
    app.mover_ghost_render.collect(
        registry,
        ghost_links.members(),
        &crate::scripting_systems::mover_ghost_render::MoverGhostFrame {
            world,
            visible: visible_cells,
            movers: &app.kinematic_mover_render,
            limiter: Some(ghost_limiter),
            transparency: renderer.ghost_transparency(),
        },
    );
    renderer.set_kinematic_ghost_draws(app.mover_ghost_render.instances());
    renderer.set_mover_occluder_aabbs(app.kinematic_mover_render.occluder_aabbs());
}

fn collect_fluid_surfaces(app: &mut App, script_ctx: &ScriptCtx, view: FrameView<'_>) {
    let visible_cells = &view.visible.visible_cells;
    let render_eye_position = view.eye.camera.eye_position;
    let Some(world) = app.level.as_ref() else {
        return;
    };
    let renderer = app.renderer.as_mut().expect("render prep has a renderer");
    let local = script_ctx.data_registry.borrow();
    renderer.set_fluid_surface_draws(crate::fluid_presentation::collect_fluid_surface_draws(
        &mut app.fluid_surface_render,
        world,
        visible_cells,
        render_eye_position,
        &app.environment_volumes,
        &app.environment_fluids,
        &local.fluids,
    ));
}
