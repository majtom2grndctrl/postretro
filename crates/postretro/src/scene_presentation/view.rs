// One view's visibility: blocked portals, mover travel, the camera's portal
// walk and the planar mirror's.
// See: context/lib/rendering_pipeline.md §1, §7.3a

use postretro_entities::{ComponentKind, ComponentValue, EntityRegistry, ScriptCtx};
use postretro_level_loader::LevelWorld;
use postretro_physics::kinematic_mover::mover_is_docked_closed;
use postretro_render_cpu::planar_reflection::PlanarPreset;
use postretro_stage_timing::TimingGate;

use super::PresentationState;
use crate::camera::RenderCamera;
use crate::render::Renderer;
use crate::render_preparation::VisibleRenderPreparation;

/// How one view walks.
#[derive(Clone, Copy)]
pub(crate) struct ViewWalk {
    /// The planar preset of the tier the renderer draws this view with; `None`
    /// below very high.
    pub(crate) preset: Option<PlanarPreset>,
    /// Emit per-portal traces for this walk.
    pub(crate) capture_portal_walk: bool,
    pub(crate) gate: TimingGate,
}

/// What `camera` sees, at the tier `renderer` draws with. See
/// [`prepare_view_at`].
pub(crate) fn prepare_view(
    state: &mut PresentationState,
    renderer: Option<&mut Renderer>,
    script_ctx: &ScriptCtx,
    level: Option<&LevelWorld>,
    camera: &RenderCamera,
    capture_portal_walk: bool,
    gate: TimingGate,
) -> VisibleRenderPreparation {
    let preset = renderer
        .as_deref()
        .and_then(|renderer| renderer.planar_reflection_preset());
    let walk = ViewWalk {
        preset,
        capture_portal_walk,
        gate,
    };
    prepare_view_at(state, renderer, script_ctx, level, camera, walk)
}

/// What `camera` sees at `walk`'s tier: the camera walk, then the planar
/// mirror. The play frame and Settling's held frame both run it, so a held
/// pose selects, crops and walks exactly as the reveal frame at that pose
/// does, and the settle set holds what the reveal frame's mirror draws. The
/// mirror's state stays in `planar_render`, whose selection history carries
/// from view to view.
///
/// Without a renderer the walk still runs and hands nothing over; without a
/// level it answers the empty world.
pub(crate) fn prepare_view_at(
    state: &mut PresentationState,
    renderer: Option<&mut Renderer>,
    script_ctx: &ScriptCtx,
    level: Option<&LevelWorld>,
    camera: &RenderCamera,
    walk: ViewWalk,
) -> VisibleRenderPreparation {
    // The diagnostics panel's crop switch; its planar-off switch already
    // reads as no preset.
    #[cfg(feature = "dev-tools")]
    let crop = renderer
        .as_deref()
        .map(|renderer| renderer.planar_dev_crop());
    {
        let registry = script_ctx.registry.borrow();
        rebuild_blocked_portals(&mut state.blocked_portals, level, &registry);
        // Mover travel reads the same final post-tick phase, so a held level
        // composes its seeded state before reveal.
        state
            .kinematic_mover_render
            .hand_over_mover_travel(&registry, level, renderer);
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
        walk.capture_portal_walk,
        &mut state.portal_walk_scratch,
        walk.gate,
    );
    #[cfg(feature = "dev-tools")]
    if let Some(crop) = crop {
        state.planar_render.set_crop(crop);
    }
    prepare_planar_mirror(state, world, camera, &visible, walk.preset);
    visible
}

/// The view's planar mirror step: the camera walk (`main`) has run, and no
/// consumer has read visibility yet, so the main view's sets are the same with
/// planar on and off. `preset` is the tier's, read once for the view; select,
/// seed from this view's camera reach, walk the mirror on its own scratch, and
/// tag its mirror-only light reach. The walk's time lands in `main`'s
/// visibility stages. At `None` (below very high) nothing runs.
pub(crate) fn prepare_planar_mirror(
    state: &mut PresentationState,
    world: &LevelWorld,
    camera: &RenderCamera,
    main: &VisibleRenderPreparation,
    preset: Option<PlanarPreset>,
) {
    state.planar_render.prepare(
        world,
        camera,
        main,
        preset,
        &state.blocked_portals,
        &main.stats.cpu,
    );
}

/// Rebuild the render-only blocked-portal input from the final post-tick mover
/// phase. It is intentionally cleared before every refill so a prior map or
/// phase can never leave a portal latched closed.
pub(crate) fn rebuild_blocked_portals(
    blocked_portals: &mut Vec<bool>,
    world: Option<&LevelWorld>,
    registry: &EntityRegistry,
) {
    blocked_portals.clear();
    let Some(world) = world else {
        return;
    };
    blocked_portals.resize(world.portals.len(), false);

    for (_, value) in registry.iter_with_kind(ComponentKind::KinematicMover) {
        let ComponentValue::KinematicMover(mover) = value else {
            continue;
        };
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
