// Mover ghost render collector: each mover ghost at its link's mapped model, its look
// through the per-ghost flash clamp once a frame, then culled at the mapped bounds per view.
// See: context/lib/rendering_pipeline.md §7.9, §7.8 · context/lib/entity_model.md §7d

use postretro_entities::{EntityRegistry, KinematicMoverComponent};
use postretro_level_loader::LevelWorld;
use postretro_render_cpu::flash_clamp::GhostLookClamp;
use postretro_render_cpu::flash_limiter::LimiterFrameUniform;
use postretro_render_cpu::ghost_instance::KinematicGhostInstance;
use postretro_render_cpu::ghost_transparency::GhostTransparency;
use postretro_visibility::VisibleCells;

use super::ghost_render::{GhostDrawKey, presented_look};
use crate::ghost_links::{GhostCategory, GhostMember};
use crate::runtime_movers::{KinematicMoverRenderCollector, transform_matrix};

/// What one view culls the judged mover ghosts against.
pub(crate) struct MoverGhostView<'a> {
    pub world: &'a LevelWorld,
    pub visible: &'a VisibleCells,
    /// This view's mover collector, already collected: its mover bounds and
    /// visible-cell bounds cull each ghost as the real mover culls.
    pub movers: &'a KinematicMoverRenderCollector,
}

/// One frame's read-only inputs beside the members and their looks.
pub(crate) struct MoverGhostJudgeFrame {
    /// This presented frame's limiter input, or `None` for a capture.
    pub limiter: Option<LimiterFrameUniform>,
    /// How ghosts draw translucent (`Renderer::ghost_transparency`).
    pub transparency: GhostTransparency,
}

/// Game-side mover ghost collection. Owns no wgpu: it hands the renderer
/// [`KinematicGhostInstance`]s through `set_kinematic_ghost_draws`.
///
/// Per mover ghost: the model is the link's mapping applied to the presented
/// pose membership holds (live, or the last in-volume pose while the ghost
/// fades after a disarm or a category change), so a ghost never draws at the
/// mapping of a pose outside the volume. Movers never despawn mid-level, so
/// the pose alone carries a frozen ghost; nothing is cached. One instance per
/// ghost, never deduplicated by mover id: a mover in two links draws twice.
/// Mover ghosts never reach shadow casters, occluder bounds or SH sample
/// regions; those stay the real mover's.
///
/// [`Self::judge`] settles every ghost once per presented frame or tick;
/// [`Self::collect`] culls them for each drawn view.
#[derive(Clone, Debug, Default)]
pub(crate) struct MoverGhostRenderCollector {
    instances: Vec<KinematicGhostInstance>,
    /// The last judged frame's presented ghosts, before any view culls them.
    judged: Vec<KinematicGhostInstance>,
    clamp: GhostLookClamp<GhostDrawKey>,
}

impl MoverGhostRenderCollector {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Drop the clamp's history and the judged ghosts: level unload.
    pub(crate) fn clear(&mut self) {
        *self = Self::new();
    }

    /// Settle what each mover ghost presents this frame. Reads no view. No
    /// allocation once the list has grown to the frame's ghost count.
    pub(crate) fn judge(
        &mut self,
        registry: &EntityRegistry,
        members: &[GhostMember],
        frame: &MoverGhostJudgeFrame,
    ) {
        self.judged.clear();
        self.clamp.set_transparency(frame.transparency);
        self.clamp.begin_frame(frame.limiter.as_ref());
        for member in members {
            if member.category != GhostCategory::Movers {
                continue;
            }
            let Ok(mover) = registry.get_component::<KinematicMoverComponent>(member.entity) else {
                continue;
            };
            let look = presented_look(&mut self.clamp, member);
            if look.opacity <= 0.0 {
                continue;
            }
            self.judged.push(KinematicGhostInstance {
                mover_id: mover.mover_id,
                transform: member.mapping.matrix() * transform_matrix(member.source),
                look,
            });
        }
        self.clamp.end_frame();
    }

    /// Collect the judged mover ghosts `view` sees. Steps no clamp and no fade.
    pub(crate) fn collect(&mut self, view: &MoverGhostView<'_>) {
        self.instances.clear();
        self.instances
            .extend(self.judged.iter().copied().filter(|ghost| {
                view.movers
                    .visible_at(view.world, view.visible, ghost.mover_id, ghost.transform)
            }));
    }

    /// The mover ghost instances to hand the renderer for the view last
    /// collected.
    pub(crate) fn instances(&self) -> &[KinematicGhostInstance] {
        &self.instances
    }

    /// Settle this frame's look clamp once the renderer knows whether the
    /// frame presented: one that presented nothing leaves the clamp as if it
    /// never ran and carries its time into the next frame.
    pub(crate) fn finish_presentation(&mut self, presented: bool) {
        self.clamp.finish_presentation(presented);
    }
}

#[cfg(test)]
#[path = "mover_ghost_render_tests.rs"]
mod tests;
