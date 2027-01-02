//! Renderer-free CPU portion of level installation: its one entry point, over
//! the world stages of the commit's list, and the state they hand one another.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_stages::StageShare;
#[cfg(any(test, feature = "observability"))]
use super::lifecycle_commit_stages::{COMMIT_STAGES, StageBody};
use super::lifecycle_commit_units::EntityPass;
#[cfg(any(test, feature = "observability"))]
use super::lifecycle_commit_units::StageProgress;
#[cfg(any(test, feature = "observability"))]
use super::lifecycle_model_sweep::{ParsedModelSweep, ParsedSweepModel};
use super::lifecycle_script_view::ScriptView;
use super::lifecycle_spawners::SpawnerResolution;
use super::lifecycle_world_placements::LevelPlacements;
use super::*;
use crate::level_load::ArrivalCells;
use crate::startup::commit_edge::LevelEntry;
use postretro_scripting_core::state_crossings::SlotValues;
use std::collections::HashSet;

/// Region companions carry tags and keys for other stages; they are never
/// placements, whatever descriptor shares their classname. The model
/// prediction skips them by the same rule.
pub(crate) fn is_region_companion(classname: &str) -> bool {
    classname == "trigger_teleport"
        || classname == postretro_level_format::ghost_links::GHOST_LINK_CLASSNAME
        || classname == postretro_level_format::seams::SEAM_CLASSNAME
}

/// Finish windowed CPU presentation install after reactions and attachment setup.
/// `start` is the script clock of the frame that installs, zero on a commit
/// frame, which ticks nothing and advances no clock: that frame samples
/// install-time animations from their beginning, matching their captured wire
/// start. Again later, it starts what came since and leaves what already runs.
pub(crate) fn start_installed_presentation_animations(
    registry: &postretro_entities::EntityRegistry,
    start: f64,
    lights: &mut crate::scripting_systems::light_bridge::LightBridge,
    fog: &mut crate::scripting_systems::fog_volume_bridge::FogVolumeBridge,
    emissive: &mut crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge,
) {
    use postretro_entities::{ComponentKind, ComponentValue};

    lights.absorb_dynamic_lights(registry);
    for (id, component) in registry.iter_with_kind(ComponentKind::Light) {
        if matches!(component, ComponentValue::Light(light) if light.animation.as_ref().is_some_and(|animation|
            animation.play_count.is_some_and(|count| count > 0)
                && animation.start_active.unwrap_or(true)) && !lights.runs_animation(id, light))
        {
            lights.seed_replicated_state(registry, id, Some(start));
        }
    }
    for (id, component) in registry.iter_with_kind(ComponentKind::FogVolume) {
        if matches!(component, ComponentValue::FogVolume(volume)
            if volume.animation.is_some() && !fog.runs_animation(id, volume))
        {
            fog.seed_replicated_state(registry, id, Some(start));
        }
    }
    emissive.start_installed_animations(registry, start);
}

/// What the world stages hand one another and leave the tick loop. Owned, so it
/// outlives any one stage's borrow of the session; [`WorldInstallHandles`] holds
/// what they borrow.
#[derive(Default)]
pub(crate) struct WorldInstallState {
    /// The mover tick-state table the caller ticks from, holding each mover's
    /// spawn-state pose: what an arrival, a hint and a promotion test against
    /// until the first mover tick. Empty when the mover spawn failed.
    pub(crate) mover_tick_states: crate::kinematic_mover::MoverTickStateTable,
    /// Aligned with `KinematicGeometry::movers`; empty when the all-or-nothing
    /// mover spawn failed.
    pub(crate) spawned_mover_entities: Vec<postretro_entities::registry::EntityId>,
    /// Every `player_spawn`, keyed or not, for a later checkpoint's set.
    pub(crate) level_spawn_points: Vec<crate::scripting::map_entity::MapEntity>,
    /// Arrival, respawn and joiners choose within this set of them.
    pub(crate) spawn_points: Vec<crate::scripting::map_entity::MapEntity>,
    /// Every other placement, each with its reserved slot.
    pub(super) placements: LevelPlacements,
    /// How the players enter the level.
    pub(super) entry: LevelEntry,
    /// How much of the running stage its part of the commit takes.
    pub(super) share: StageShare,
    /// On a swap, what the local player goes on with.
    pub(super) carried: crate::seam_carry::SwapCarry,
    /// The VM the level's data script runs in, as far as it was built ahead.
    pub(super) script_vm: Option<postretro_scripting_core::runtime::LevelScriptVm>,
    /// What the level's data script may see, kept on a swap until it ran.
    pub(super) script_view: Option<ScriptView>,
    /// The mesh entities whose models a swap frame bound.
    pub(super) bound: HashSet<postretro_entities::EntityId>,
    /// The mover table is the tick loop's by now, not this state's.
    pub(super) movers_kept: bool,
    /// Where the running stage's pass over entities stands.
    pub(super) pass: EntityPass,
    /// What the spawner stage resolved so far.
    pub(super) spawners: SpawnerResolution,
    /// The same of its item points.
    pub(super) item_spawns: postretro_sim::item_spawner::ItemSpawnResolution,
    /// What the level's data script declared, until the level's set composes.
    pub(super) manifest: postretro_scripting_core::data_descriptors::LevelManifest,
    /// What every slot held as the swap frame's commit work ended, which the
    /// level's own crossings compare with when they arm.
    pub(super) slots_left: Option<SlotValues>,
    /// Trigger reactions partitioned from the final composed active set.
    pub(crate) trigger_bindings: TriggerBindingTable,
    pub(crate) teleporter_bindings: postretro_sim::teleporter_system::TeleporterBindingTable,
    pub(crate) seam_bindings: postretro_sim::seam_system::SeamBindingTable,
    pub(crate) item_points: postretro_sim::item_taken::ItemPointTable,
    /// The composed descriptors every placement stage reads, taken once.
    pub(super) descriptors: Vec<postretro_scripting_core::data_descriptors::EntityTypeDescriptor>,
    /// `None` when the map has no navmesh.
    pub(super) agent_params: Option<postretro_foundation::NavAgentParams>,
    /// Mesh models of host-authoritative placements a connected client suppresses.
    /// They never spawn a local `MeshComponent`, so the registry-driven model sweep
    /// cannot see them; unioned into the model sweep's list so a host-replicated
    /// remote entity is drawable. Empty off a connected client.
    pub(super) suppressed_host_replicated_models: Vec<String>,
    pub(super) movement_descriptor_models: Vec<String>,
    pub(super) weapon_presentation_models: Vec<String>,
    pub(super) projectile_presentation_models: Vec<String>,
    pub(super) touchable_wieldable_world_models: Vec<String>,
    pub(super) spawner_models: Vec<String>,
    /// Where a pawn stands at the first player's `player_spawn`, plus that
    /// spawn's engine-convention YXZ angles (x=pitch, y=yaw), for the windowed
    /// camera teleport. `None` when the map has no spawn.
    pub(crate) first_spawn: Option<(Vec3, Vec3)>,
    /// The boot pawn and the `player_spawn` it took.
    pub(crate) first_player: Option<crate::scripting::builtins::PlayerSpawned>,
    /// Host-only trigger-pool outcome. A connected client's is empty.
    pub(crate) trigger_pool_report: TriggerPoolInstallReport,
    /// Reactions whose progress threshold was met at capture.
    pub(super) progress_already_met: Vec<String>,
}

impl WorldInstallState {
    /// The level swaps in with its players in `cells`.
    pub(super) fn arrive_in(&mut self, cells: ArrivalCells) {
        self.entry = LevelEntry::SeamSwap;
        self.placements.arrive_in(cells);
        self.script_view = Some(ScriptView::default());
    }
}

/// Segment B of the CPU world install in one call: every world stage of the
/// commit's list ([`COMMIT_STAGES`]), in its order, with the list's log-line-C
/// marks. The stages a commit runs on `App` around them are the caller's.
///
/// `upload_mesh_models` stands in for the one renderer-coupled step. The sweep's
/// models are parsed here and the hit-zone store consumes the same parses after
/// it; it fills the clip tables and says who owns model-load diagnostics.
/// Collision, mover colliders included, is not built here: each caller builds it
/// with `LevelCollision::from_level` (fallible, before any install mutation) and
/// commits it before this call.
// The headless driver and tests install through this; a load's commit runs the
// same list one unit at a time.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn install_world_cpu(
    mut handles: WorldInstallHandles<'_>,
    timings: &mut StartupTimings,
    upload_mesh_models: impl FnMut(
        &[ParsedSweepModel],
        &mut crate::scripting_systems::mesh_anim::MeshClipTables,
    ) -> crate::scripting_systems::hit_zones::ModelLoadWarningOwner,
) -> WorldInstallState {
    let mut state = WorldInstallState::default();
    let mut model_sweep = ParsedModelSweep(upload_mesh_models);
    for stage in COMMIT_STAGES {
        match stage.body {
            StageBody::World(run) => run(&mut handles, &mut state),
            StageBody::WorldUnits(run) => {
                while run(&mut handles, &mut state) == StageProgress::More {}
            }
            StageBody::Models => super::lifecycle_world_models::install_sweep_models(
                &mut handles,
                &state,
                timings,
                &mut model_sweep,
            ),
            StageBody::App(_) | StageBody::AppUnits(_) => continue,
        }
        if let Some(mark) = stage.mark {
            timings.record(mark);
        }
    }
    state
}
