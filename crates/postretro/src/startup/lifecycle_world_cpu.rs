//! Renderer-free CPU portion of level installation: its entry points, the stage
//! list they run, and the state its stages hand one another.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_model_sweep::ModelSweep;
#[cfg(any(test, feature = "observability"))]
use super::lifecycle_model_sweep::{ParsedModelSweep, ParsedSweepModel};
use super::*;
use super::{
    lifecycle_world_archetypes as archetypes, lifecycle_world_data_script as data_script,
    lifecycle_world_entities as entities, lifecycle_world_level_load as level_load,
    lifecycle_world_models as models,
};

/// Region companions carry tags and keys for other stages; they are never
/// placements, whatever descriptor shares their classname. The model
/// prediction skips them by the same rule.
pub(crate) fn is_region_companion(classname: &str) -> bool {
    classname == "trigger_teleport"
        || classname == postretro_level_format::ghost_links::GHOST_LINK_CLASSNAME
        || classname == postretro_level_format::seams::SEAM_CLASSNAME
}

/// Finish windowed CPU presentation install after reactions and attachment setup.
/// Settling does not advance these clocks. The first running frame must sample
/// install-time animations from zero, matching their captured wire start.
pub(crate) fn start_installed_presentation_animations(
    registry: &postretro_entities::EntityRegistry,
    lights: &mut crate::scripting_systems::light_bridge::LightBridge,
    fog: &mut crate::scripting_systems::fog_volume_bridge::FogVolumeBridge,
    emissive: &mut crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge,
    emitters: &mut crate::scripting_systems::emitter_bridge::EmitterBridge,
) {
    use postretro_entities::{ComponentKind, ComponentValue};

    lights.absorb_dynamic_lights(registry);
    for (id, component) in registry.iter_with_kind(ComponentKind::Light) {
        if matches!(component, ComponentValue::Light(light) if light.animation.as_ref().is_some_and(|animation|
            animation.play_count.is_some_and(|count| count > 0)
                && animation.start_active.unwrap_or(true)))
        {
            lights.seed_replicated_state(registry, id, Some(0.0));
        }
    }
    for (id, component) in registry.iter_with_kind(ComponentKind::FogVolume) {
        if matches!(component, ComponentValue::FogVolume(fog) if fog.animation.is_some()) {
            fog.seed_replicated_state(registry, id, Some(0.0));
        }
    }
    emissive.start_installed_animations(registry);
    emitters.start_installed_animations(registry);
}

/// What the install's stages hand one another. Owned, so it outlives any one
/// stage's borrow of the session; [`WorldInstallHandles`] holds what they borrow.
#[derive(Default)]
pub(super) struct WorldInstallState {
    pub(super) mover_colliders: Vec<crate::collision::moving::MoverCollider>,
    pub(super) spawned_mover_entities: Vec<postretro_entities::registry::EntityId>,
    pub(super) level_spawn_points: Vec<crate::scripting::map_entity::MapEntity>,
    /// Arrival, respawn and joiners choose within this set of them.
    pub(super) spawn_points: Vec<crate::scripting::map_entity::MapEntity>,
    /// Every other placement, until the archetype sweep consumes them.
    pub(super) map_entities: Vec<crate::scripting::map_entity::MapEntity>,
    /// Classnames the built-in dispatch handled.
    pub(super) builtin_handled: std::collections::HashSet<String>,
    pub(super) trigger_bindings: TriggerBindingTable,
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
    pub(super) first_spawn: Option<(Vec3, Vec3)>,
    pub(super) first_player: Option<crate::scripting::builtins::PlayerSpawned>,
    pub(super) trigger_pool_report: TriggerPoolInstallReport,
    /// Reactions whose progress threshold was met at capture.
    pub(super) progress_already_met: Vec<String>,
}

/// Segment B of the CPU world install (renderer-free): fog- and emissive-volume entities,
/// kinematic movers, classname dispatch, the data script, the
/// data-archetype sweep (incl. player-pawn spawn), the mesh sweep's CPU half
/// (one glTF parse per model, hit-zone store build + clip-index resolve), the
/// kill-progress membership capture, and the `levelLoad` fire. The sole renderer-coupled step — the model sweep's
/// install of each model — is injected as `model_sweep`, called between the
/// archetype sweep and the clip-index resolve with the real sweep's handles. A
/// closure over parsed models is a sweep ([`ModelSweep`]): the models are
/// parsed here and the hit-zone store consumes the same parses after it; the
/// windowed caller uploads models and fills the clip tables and returns
/// renderer ownership of model-load diagnostics; the headless driver
/// fills the clip tables alone and returns game-side ownership, so load
/// warnings still show. A level load's commit passes its bundle's
/// prepared models instead, which parses nothing here. Stage durations record into
/// `timings`, matching the windowed log-line-C labels. The caller-owned
/// `before_level_load` hook runs after player-pawn materialization and before
/// the event fire, with the first player's pawn and the `player_spawn` it took,
/// so session state may bind a local pawn and its placement without making
/// this installer depend on the seat table. Static collision is not built here: each
/// caller builds it with `CollisionWorld::from_level` (fallible, before any
/// install mutation) and commits it before this call.
// The headless driver and tests install through closures; the windowed
// install and the commit pass their own sweep, so this compiles only for
// them.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn install_world_cpu(
    handles: WorldInstallHandles<'_>,
    timings: &mut StartupTimings,
    upload_mesh_models: impl FnMut(
        &[ParsedSweepModel],
        &mut crate::scripting_systems::mesh_anim::MeshClipTables,
    ) -> crate::scripting_systems::hit_zones::ModelLoadWarningOwner,
    before_level_load: impl FnMut(Option<crate::scripting::builtins::PlayerSpawned>),
) -> WorldInstallProducts {
    install_world_cpu_with_models(
        handles,
        timings,
        ParsedModelSweep(upload_mesh_models),
        before_level_load,
    )
}

/// [`install_world_cpu`] over any [`ModelSweep`]: the windowed install's,
/// whose models are parsed and uploaded here or come prepared from a load's
/// bundle.
/// This is the stage list: entity ids follow spawn order, so the order
/// is load-bearing.
pub(crate) fn install_world_cpu_with_models(
    mut handles: WorldInstallHandles<'_>,
    timings: &mut StartupTimings,
    mut model_sweep: impl ModelSweep,
    mut before_level_load: impl FnMut(Option<crate::scripting::builtins::PlayerSpawned>),
) -> WorldInstallProducts {
    let handles = &mut handles;
    let mut state = WorldInstallState::default();

    entities::reset_presentation_context(handles);
    entities::spawn_volumes_and_links(handles);
    entities::spawn_movers(handles, &mut state);
    timings.record("bridges_populated");

    entities::partition_placements(handles, &mut state);
    entities::dispatch_classnames(handles, &mut state);
    timings.record("classname_dispatch");

    data_script::run_level_data_script(handles);
    data_script::bind_level_triggers(handles, &mut state);
    timings.record("data_script");

    archetypes::read_descriptors(handles, &mut state);
    archetypes::sweep_archetypes(handles, &mut state);
    archetypes::spawn_boot_pawn(handles, &mut state);
    archetypes::resolve_spawners(handles, &state);
    archetypes::resolve_traps(handles, &state);
    archetypes::arm_trigger_pools(handles, &mut state);
    archetypes::collect_spawner_models(handles, &mut state);
    timings.record("archetype_sweep");

    // Runs AFTER both dispatch sweeps so it sees every mesh entity.
    models::reset_model_tables(handles, &state);
    models::install_sweep_models(handles, &state, timings, &mut model_sweep);
    models::bind_models(handles, &state);
    timings.record("model_bindings");

    // Bind caller-owned session state after the archetype sweep has created
    // player pawns but before `levelLoad` can address their owner association.
    before_level_load(state.first_player);

    level_load::capture_progress(handles, &mut state);
    // Line C's own mark for the capture, so `level_load_event` times the
    // `levelLoad` fire alone.
    timings.record("progress_membership");

    level_load::fire_level_load(handles);
    level_load::fire_progress_already_met(handles, &mut state);
    level_load::bind_level_load_spawned_models(handles);
    timings.record("level_load_event");

    let (teleporter_bindings, seam_bindings) = level_load::build_link_bindings(handles);
    WorldInstallProducts {
        teleporter_bindings,
        seam_bindings,
        mover_colliders: state.mover_colliders,
        spawned_mover_entities: state.spawned_mover_entities,
        trigger_bindings: state.trigger_bindings,
        trigger_pool_report: state.trigger_pool_report,
        mover_tick_states: crate::kinematic_mover::MoverTickStateTable::default(),
        first_spawn: state.first_spawn,
        spawn_points: state.spawn_points,
        level_spawn_points: state.level_spawn_points,
    }
}
