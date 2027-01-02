//! The CPU world install's boundary: segment A, segment B's handles, and the
//! first player's seat binding.
//! See: context/lib/boot_sequence.md §3

use super::*;

/// World gravity and the map's corpse budget, before anything of the level can
/// read either.
pub(super) fn install_world_gravity(
    world: &postretro_level_loader::LevelWorld,
    script_ctx: &postretro_entities::ScriptCtx,
) {
    script_ctx
        .gravity
        .set(world.environment_volumes.level_gravity);
    script_ctx
        .registry
        .borrow_mut()
        .set_map_corpse_budget(world.environment_volumes.corpse_budget);
}

/// Segment A of the CPU world install (renderer-free): seed world gravity and
/// the map's corpse budget, then build the runtime navigation graph from the
/// baked navmesh section (`None` when the map has no navmesh bake). A commit
/// runs the two halves as stages of their own. Split from
/// segment B ([`install_world_cpu`]) so a caller can populate the light bridge
/// BETWEEN the two, and the windowed path its renderer texture/UV/geometry
/// upload: light entities must take registry ids before the fog entities segment
/// B creates (both bridges key dirty tracking on `EntityId`). Headless populates
/// its lights there too, so its entity ids are play's.
#[cfg(any(test, feature = "observability"))]
pub(crate) fn install_world_gravity_and_nav(
    world: &postretro_level_loader::LevelWorld,
    script_ctx: &postretro_entities::ScriptCtx,
) -> Option<crate::nav::NavGraph> {
    install_world_gravity(world, script_ctx);
    world
        .navmesh
        .as_ref()
        .map(crate::nav::NavGraph::from_section)
}

/// Bind the installed first player to the host's seat (seat 0) and record the
/// `player_spawn` it took, so joiners are assigned the spawns left free.
pub(crate) fn bind_installed_first_player(
    seats: &mut crate::netcode::SeatTable,
    registry: &mut postretro_entities::EntityRegistry,
    first_player: Option<crate::scripting::builtins::PlayerSpawned>,
) {
    if let Some(spawned) = first_player {
        seats.bind_level_spawn_placement(spawned.pawn, spawned.placement);
    }
    if let Some(pawn) = registry.local_player_pawn() {
        seats.bind_pawn(registry, postretro_foundation::Seat(0), pawn);
    }
}

/// Borrowed handles the world stages read or mutate. Bundled so the windowed
/// install and the headless driver pass one context rather than a long run of
/// positional args; a commit's run holds one for a single stage,
/// [`install_world_cpu`] for its whole call. The registry, data registry, and
/// slot table are reached through `script_ctx`'s `RefCell`s at runtime, so
/// borrowing them never conflicts with the session field borrows below.
pub(crate) struct WorldInstallHandles<'a> {
    pub(crate) world: &'a postretro_level_loader::LevelWorld,
    pub(crate) script_ctx: &'a postretro_entities::ScriptCtx,
    pub(crate) command_diagnostics: crate::mover_commands::MoverCommandDiagnostics,
    /// Current mod-wide auto-close default. Static level-install input only.
    pub(crate) mover_auto_close_ms: f32,
    /// Session-owned VM-free resolved descriptor cache for entity spawners.
    pub(crate) spawn_context: crate::spawner::SpawnContext,
    /// The volumes that stop NPCs in this level's collision world, which an
    /// enemy placed or spawned inside one is reported against.
    pub(crate) npc_volumes: crate::collision::NpcVolumes,
    pub(crate) content_root: &'a std::path::Path,
    pub(crate) active_level_tags: &'a [String],
    /// The agent the level's navmesh was baked for, whose capsule descriptor
    /// spawns take. `None` on maps without a navmesh bake.
    pub(crate) agent_params: Option<postretro_foundation::NavAgentParams>,
    /// Already holds the level's map lights, which spawn before segment B.
    pub(crate) light_bridge: &'a crate::scripting_systems::light_bridge::LightBridge,
    pub(crate) fog_volume_bridge:
        &'a mut crate::scripting_systems::fog_volume_bridge::FogVolumeBridge,
    pub(crate) emissive_volume_bridge:
        &'a mut crate::scripting_systems::emissive_volume_bridge::EmissiveVolumeBridge,
    pub(crate) trigger_volume_bridge:
        &'a mut crate::scripting_systems::trigger_volume_bridge::TriggerVolumeBridge,
    pub(crate) classname_dispatch: &'a crate::scripting::builtins::ClassnameDispatch,
    pub(crate) script_runtime: &'a postretro_scripting_core::runtime::ScriptRuntime,
    pub(crate) sequence_registry:
        &'a postretro_scripting_core::sequence::SequencedPrimitiveRegistry,
    pub(crate) reaction_registry:
        &'a crate::scripting::reactions::registry::ReactionPrimitiveRegistry,
    pub(crate) system_registry:
        &'a crate::scripting::reactions::system_commands::SystemReactionRegistry,
    pub(crate) modal_stack: &'a mut postretro_ui::modal_stack::ModalStack,
    pub(crate) progress_tracker:
        &'a mut postretro_scripting_core::reaction_dispatch::ProgressTracker,
    pub(crate) crossing_detector:
        &'a mut postretro_scripting_core::state_crossings::CrossingDetector,
    pub(crate) slot_accumulator_bindings:
        &'a mut crate::scripting_systems::slot_accumulators::SlotAccumulatorBindings,
    /// The session's bound `setState` IR, rebuilt before `levelLoad` fires so
    /// its store writes evaluate at dispatch.
    pub(crate) system_reaction_ir_bindings: &'a std::rc::Rc<
        std::cell::RefCell<crate::scripting_systems::system_reactions::SystemReactionIrBindings>,
    >,
    /// Runtime-owned impact policy registry. Level descriptors are installed
    /// after the data script returns its manifest.
    pub(crate) impact_policy_runtime: &'a mut crate::impact_policy::ImpactPolicyRuntime,
    pub(crate) mesh_clip_tables: &'a mut crate::scripting_systems::mesh_anim::MeshClipTables,
    pub(crate) hit_zone_store: &'a mut crate::scripting_systems::hit_zones::HitZoneStore,
    /// Which `occupancy` families exist; level references join at install.
    pub(crate) occupancy_families: &'a mut crate::session::occupancy_families::OccupancyFamilies,
    /// Resolved separately for each install. A pinned seed repeats exactly;
    /// arm-all is the deterministic unpinned headless default.
    pub(crate) trigger_pool_policy: TriggerPoolSeedPolicy,
    /// Connected-client setup flag: skip host-authoritative map-placement
    /// materialization and boot-pawn spawn. Both `false` off a connected client
    /// (single-player, listen host, headless).
    pub(crate) suppress_host_replicated: bool,
    pub(crate) suppress_boot_pawn: bool,
    /// The frontend menu is on the stack: this install is a menu backdrop,
    /// held at the menu camera pose, so a map without a `player_spawn` is
    /// expected rather than warned.
    pub(crate) frontend_backdrop: bool,
    /// The session's seats: seat 0's carried record equips the boot pawn, which
    /// then binds to that seat. `None` binds and carries nothing.
    pub(crate) seat_table: Option<&'a mut crate::netcode::SeatTable>,
    /// The checkpoint whose arrival set the level starts from: Continue's own
    /// arrival at a saved checkpoint; `None` is the level-start set.
    pub(crate) spawn_checkpoint: Option<&'a str>,
    /// `spawn_checkpoint` is a level seam's: no keyed set falls back silently.
    pub(crate) spawn_checkpoint_seam: bool,
    /// The level as the run left it. `None` where no run plays it: behind a
    /// menu, on a connected client, and headless.
    pub(crate) run_memory: Option<LevelMemory<'a>>,
}

/// What a level's stages put back of the run's last visit, and where they note
/// what the next save reads.
pub(crate) struct LevelMemory<'a> {
    pub(crate) touch_system: &'a mut crate::sim::touch::TouchSystem,
    /// `None` when the run remembers nothing of the level.
    pub(crate) map: Option<&'a postretro_sim::scripting::save_files::MapRecord>,
    /// The selected character.
    pub(crate) owner: Option<[u8; 16]>,
}
