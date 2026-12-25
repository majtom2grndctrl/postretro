// One view's visibility: blocked portals, mover travel, the camera's portal
// walk and the planar mirror's.
// See: context/lib/rendering_pipeline.md §1, §7.3a

use postretro_entities::{
    ComponentKind, ComponentValue, EntityRegistry, KinematicMoverComponent, ScriptCtx,
};
use postretro_level_loader::LevelWorld;
use postretro_physics::kinematic_mover::mover_is_docked_closed;
use postretro_render_cpu::planar_reflection::PlanarPreset;
use postretro_stage_timing::TimingGate;

use super::PresentationState;
use crate::camera::RenderCamera;
use crate::render::Renderer;
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};

/// What `camera` sees, at the tier `renderer` draws with: the camera walk, then
/// the planar mirror, whose state stays in `planar_render` with the selection
/// history that carries from view to view. `capture_portal_walk` emits
/// per-portal traces for this walk.
///
/// Without a renderer the walk still runs and hands nothing over; without a
/// level it answers the empty world.
pub(crate) fn prepare_view(
    state: &mut PresentationState,
    mut renderer: Option<&mut Renderer>,
    script_ctx: &ScriptCtx,
    level: Option<&LevelWorld>,
    camera: &RenderCamera,
    capture_portal_walk: bool,
    gate: TimingGate,
) -> VisibleRenderPreparation {
    let preset = renderer
        .as_deref()
        .and_then(Renderer::planar_reflection_preset);
    {
        let registry = script_ctx.registry.borrow();
        rebuild_blocked_portals(&mut state.blocked_portals, level, &registry);
        // Mover travel reads the same final post-tick phase.
        state.kinematic_mover_render.hand_over_mover_travel(
            &registry,
            level,
            renderer.as_deref_mut(),
        );
    }
    // Portal walk → cell IDs → renderer inputs. This stays after
    // game and audio work; the shared preparation seam also feeds
    // VM-free capture without changing frame order.
    let Some(world) = level else {
        return VisibleRenderPreparation::empty_world();
    };
    let visible = VisibleRenderPreparation::for_level(
        world,
        camera.eye_position,
        camera.view_projection,
        &state.blocked_portals,
        capture_portal_walk,
        &mut state.portal_walk_scratch,
        gate,
    );
    prepare_planar_mirror(state, renderer.as_deref(), world, camera, &visible, preset);
    visible
}

/// The view's planar mirror step: the camera walk (`main`) has run, and no
/// consumer has read visibility yet, so the main view's sets are the same with
/// planar on and off. `preset` is the tier's, read once for the view; select,
/// seed from this view's camera reach, walk the mirror on its own scratch, and
/// tag its mirror-only light reach. The walk's time lands in `main`'s
/// visibility stages. At `None` (below very high) nothing runs.
///
/// It shares [`prepare_mirror`] with every held walk, so a held pose selects,
/// crops and walks exactly as the commit frame at that pose does, and the
/// settle set holds what the commit frame's mirror draws.
pub(crate) fn prepare_planar_mirror(
    state: &mut PresentationState,
    renderer: Option<&Renderer>,
    world: &LevelWorld,
    camera: &RenderCamera,
    main: &VisibleRenderPreparation,
    preset: Option<PlanarPreset>,
) {
    prepare_mirror(
        &mut state.planar_render,
        renderer,
        world,
        camera,
        main,
        preset,
        &state.blocked_portals,
    );
}

/// `world`'s mirror step into `planar`, whichever level's: the installed one's
/// each frame, or a held bundle's own.
pub(crate) fn prepare_mirror(
    planar: &mut PlanarRenderPreparation,
    renderer: Option<&Renderer>,
    world: &LevelWorld,
    camera: &RenderCamera,
    main: &VisibleRenderPreparation,
    preset: Option<PlanarPreset>,
    blocked_portals: &[bool],
) {
    // The diagnostics panel's crop switch; its planar-off switch already
    // reads as no preset.
    #[cfg(feature = "dev-tools")]
    if let Some(renderer) = renderer {
        planar.set_crop(renderer.planar_dev_crop());
    }
    #[cfg(not(feature = "dev-tools"))]
    let _ = renderer;
    planar.prepare(
        world,
        camera,
        main,
        preset,
        blocked_portals,
        &main.stats.cpu,
    );
}

/// Rebuild the render-only blocked-portal input from the final post-tick mover
/// phase.
pub(crate) fn rebuild_blocked_portals(
    blocked_portals: &mut Vec<bool>,
    world: Option<&LevelWorld>,
    registry: &EntityRegistry,
) {
    let movers = registry
        .iter_with_kind(ComponentKind::KinematicMover)
        .filter_map(|(_, value)| match value {
            ComponentValue::KinematicMover(mover) => Some(mover),
            _ => None,
        });
    seal_blocked_portals(blocked_portals, world, movers);
}

/// The portals `movers` seal, those docked closed. The mask is intentionally
/// cleared before every refill so a prior map or phase can never leave a portal
/// latched closed.
pub(crate) fn seal_blocked_portals<'a>(
    blocked_portals: &mut Vec<bool>,
    world: Option<&LevelWorld>,
    movers: impl Iterator<Item = &'a KinematicMoverComponent>,
) {
    blocked_portals.clear();
    let Some(world) = world else {
        return;
    };
    blocked_portals.resize(world.portals.len(), false);

    for mover in movers {
        if !mover_is_docked_closed(mover) {
            continue;
        }
        for &portal_id in &mover.sealed_portal_ids {
            if let Some(blocked) = blocked_portals.get_mut(portal_id as usize) {
                *blocked = true;
            }
        }
    }
}

#[cfg(test)]
#[path = "planar_tests.rs"]
mod tests;
