// Scene presentation: the one step that turns a simulated world into what the
// renderer draws. A host lends its world; nothing here knows the host's kind.
// See: context/lib/rendering_pipeline.md §1 · context/lib/development_guide.md §4.3

//! A host calls [`advance`] once per presented frame or tick, after its final
//! game-side writes. For each view it draws, it calls [`prepare_view`] and then
//! [`collect`], then [`end_collection`] after the last of them; after presenting, it
//! calls [`finish_presentation`]. The host sets the state's clocks before the first of
//! them.

mod advance;
#[cfg(all(feature = "capture", feature = "observability"))]
mod between_ticks;
mod collect;
mod judge_ghosts;
mod scene_draws;
#[cfg(test)]
mod source_gate_tests;
mod state;
mod view;

use postretro_collision::EnvironmentVolumes;
use postretro_combat_model::FluidMovementTable;
use postretro_entities::ScriptCtx;
use postretro_level_loader::LevelWorld;
use postretro_stage_timing::{StageFrame, TimingGate};

pub(crate) use advance::{FrameStep, GlowInputs, StepSpan, advance};
#[cfg(all(feature = "capture", feature = "observability"))]
pub(crate) use between_ticks::{KeptTick, NextTick};
pub(crate) use collect::{BeforeDraws, CollectInputs, collect};
#[cfg(all(test, feature = "capture", feature = "observability"))]
pub(crate) use scene_draws::{SceneInputs, collect_mesh_instances};
pub(crate) use state::PresentationState;
#[cfg(test)]
pub(crate) use view::prepare_planar_mirror;
pub(crate) use view::{
    prepare_mirror, prepare_view, rebuild_blocked_portals, seal_blocked_portals,
};

use crate::collision::CollisionWorld;
use crate::collision::moving::MoverCollider;
use crate::cpu_timing::{EmissiveStage, ParticleStage};
use crate::frame_eye::FrameEye;
use crate::netcode::NetEndpoint;
use crate::render_preparation::VisibleRenderPreparation;
use crate::scripting_systems::hit_zones::HitZoneStore;
use crate::scripting_systems::mesh_anim::MeshClipTables;

/// What the host lends of its world. The simulation owns all of it.
#[derive(Clone, Copy)]
pub(crate) struct PresentationWorld<'a> {
    pub(crate) script_ctx: &'a ScriptCtx,
    pub(crate) level: Option<&'a LevelWorld>,
    /// The level's static geometry, which debris lands on.
    pub(crate) collision: &'a CollisionWorld,
    /// Its movers, which end the debris that meets them.
    pub(crate) movers: &'a [MoverCollider],
    pub(crate) mesh_clip_tables: &'a MeshClipTables,
    pub(crate) hit_zone_store: &'a HitZoneStore,
    pub(crate) environment_volumes: &'a EnvironmentVolumes,
    pub(crate) environment_fluids: &'a FluidMovementTable,
    /// Where a session's weapons and their tuning come from; `None` without a
    /// session of more than one machine.
    pub(crate) net_endpoint: Option<&'a NetEndpoint>,
}

/// One view the frame draws from: its eye and what that eye sees.
#[derive(Clone, Copy)]
pub(crate) struct FrameView<'a> {
    pub(crate) eye: &'a FrameEye,
    pub(crate) visible: &'a VisibleRenderPreparation,
}

/// The step's CPU stages. The host folds them where its frame accounts for
/// them; a host that times nothing passes a gate that is off.
pub(crate) struct PresentationCpu {
    /// Emit, simulation and the billboard ghosts' judging from [`advance`],
    /// render collect from [`collect`].
    pub(crate) particle: StageFrame<ParticleStage>,
    pub(crate) emissive: StageFrame<EmissiveStage>,
}

impl PresentationCpu {
    pub(crate) fn new(gate: TimingGate) -> Self {
        Self {
            particle: StageFrame::new(gate),
            emissive: StageFrame::new(gate),
        }
    }
}

/// Drops the captured poses that nothing faded out of since the last call: no ghost
/// [`advance`] judged, and no body a view saw. Once a frame or tick however many views
/// draw it, so a body one of them misses keeps its pose.
pub(crate) fn end_collection(state: &mut PresentationState) {
    state.fade_poses.end_collection();
    state.mesh_render.end_collection();
}

/// Tells the flash clamps [`advance`] stepped whether the frame was shown. A frame
/// whose surface acquire failed never consumes its presented time: the ghost
/// look, emissive volume, model glow and sky control clamps, run before
/// rendering, return to where they began and carry its time forward, as the
/// resolve's limiter does.
pub(crate) fn finish_presentation(state: &mut PresentationState, presented: bool) {
    state.ghost_render.finish_presentation(presented);
    state.mover_ghost_render.finish_presentation(presented);
    state.billboard_ghost_render.finish_presentation(presented);
    state.emissive_volume_bridge.finish_presentation(presented);
    state.model_glow.finish_presentation(presented);
    state.sky_controls.finish_presentation(presented);
}
