//! World-install stages that materialize descriptor-backed placements: the
//! data-archetype sweep, the boot pawn, spawners, traps and trigger pools.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use crate::scripting::builtins::data_archetype::projectile_presentation_assets;
use crate::scripting::builtins::player_spawn::{first_spawn_pose, warn_malformed_coop_only};
use crate::scripting::builtins::{
    apply_data_archetype_dispatch, filter_out_client_host_replicated_placements,
    movement_descriptor_mesh_models, spawn_from_player_starts_with_carried_loadout,
    suppressed_client_host_replicated_mesh_models, touchable_wieldable_world_models,
    weapon_presentation_models,
};

/// Read the composed descriptors the later placement stages spawn from, the
/// agent capsule, and the models no placement's mesh names.
pub(super) fn read_descriptors(handles: &WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let descriptors = script_ctx.data_registry.borrow().entities.clone();
    // Read the baked navmesh agent params into an owned local BEFORE borrowing the
    // registry (dispatch borrows it mutably); `None` when the map has no navmesh —
    // the agent then falls back to an engine-default capsule and cannot path.
    state.agent_params = handles.nav_graph.map(|g| g.agent_params());
    // Runtime net-slot materialization may select any movement descriptor on a
    // listen host, while a connected client receives the same set by snapshot.
    // Preload the whole category for every role; gameplay never uploads models.
    state.movement_descriptor_models = movement_descriptor_mesh_models(&descriptors);
    // Replicated state schema must be role-invariant before the first snapshot is
    // validated. Resolve the authored player-health range from the shared map
    // placement + descriptor table, not from a role-specific materialized pawn: a
    // connected client intentionally suppresses its boot pawn.
    // Every spawn, not the active set: a client never knows the host's
    // checkpoint, and the replicated schema must match on both.
    crate::sim::install_descriptor_player_health_range(
        &mut script_ctx.slot_table.borrow_mut(),
        &state.level_spawn_points,
        &descriptors,
    );
    // Wieldable weapon instances have no MeshComponent of their own. Preload every
    // declared third- and first-person model so attachment/viewmodel changes never
    // trigger runtime model loads or leave a transient placeholder.
    state.weapon_presentation_models = weapon_presentation_models(&descriptors);
    // Projectile meshes materialize only when a weapon fires, after the registry
    // sweep. Enroll every descriptor-owned body model in this install-time upload
    // so gameplay never reaches across the renderer boundary.
    state.projectile_presentation_models = projectile_presentation_assets(&descriptors).models;
    // A loadout-only touchable wieldable loses its own MeshComponent when held,
    // but drop restores that descriptor mesh during gameplay. Preload the world
    // holder and attachments now; model upload remains renderer-owned.
    state.touchable_wieldable_world_models = touchable_wieldable_world_models(&descriptors);
    state.descriptors = descriptors;
}

/// Materialize every matching map placement the built-in dispatch did not
/// handle.
pub(super) fn sweep_archetypes(handles: &WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let mut registry = script_ctx.registry.borrow_mut();
    let mut map_entities = std::mem::take(&mut state.map_entities);
    if handles.suppress_host_replicated {
        // A connected client must not spawn local copies of host-authoritative
        // map entities. Filter before dispatch, while descriptor metadata is
        // available but live components do not exist yet.
        state.suppressed_host_replicated_models =
            suppressed_client_host_replicated_mesh_models(&map_entities, &state.descriptors);
        let kept = filter_out_client_host_replicated_placements(&map_entities, &state.descriptors);
        let dropped = map_entities.len() - kept.len();
        if dropped > 0 {
            log::info!(
                "[Loader] connected client: suppressing {dropped} host-replicated map \
                 placement(s); they arrive via host snapshots"
            );
        }
        map_entities = kept;
    }
    let descriptor_handled = apply_data_archetype_dispatch(
        &map_entities,
        &state.descriptors,
        &state.builtin_handled,
        &mut registry,
        state.agent_params,
    );
    if !descriptor_handled.is_empty() {
        log::info!(
            "[Loader] dispatched {} map entities through descriptor archetypes",
            descriptor_handled.len(),
        );
    }
    postretro_sim::blocked_placement::warn_map_placements(&handles.npc_volumes, &registry);
}

/// Spawn the boot pawn from the active spawn set, then seed the camera at the
/// first player's spawn.
pub(super) fn spawn_boot_pawn(handles: &WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let mut registry = script_ctx.registry.borrow_mut();
    let spawn_points = &state.spawn_points;
    let descriptors = &state.descriptors;
    let agent_params = state.agent_params;

    // A connected client must NOT spawn a boot pawn (its authoritative pawn
    // arrives as a host-replicated baseline); single-player and the listen host
    // spawn exactly one, the first player's: a spawn point is a place, not a
    // pawn, and the host gives joiners the free ones.
    let first_player = if handles.suppress_boot_pawn {
        log::info!("[Loader] connected client: deferring player spawn to host baseline");
        warn_malformed_coop_only(spawn_points);
        None
    } else if !spawn_points.is_empty() {
        spawn_from_player_starts_with_carried_loadout(
            spawn_points,
            descriptors,
            &mut registry,
            agent_params,
            handles
                .seat_table
                .as_deref()
                .and_then(|seats| seats.carried_state(postretro_foundation::Seat(0))),
        )
    } else {
        // A map with no spawn (often Quake's `info_player_start` written by
        // habit) would otherwise silently drop the player into the free-fly
        // camera, so it warns. A frontend backdrop is held at the menu pose and needs no
        // spawn, so it stays at info.
        if handles.frontend_backdrop {
            log::info!("[Loader] no player_spawn in frontend backdrop; skipping player spawn");
        } else {
            log::warn!(
                "[Loader] no player_spawn in map; skipping player spawn, so the player \
                 starts in the free-fly camera"
            );
        }
        None
    };

    // Camera pose: where a pawn stands at the first player's spawn, seeded
    // regardless of spawn success (a connected client holds it until the
    // net baseline arms its pawn).
    let first_spawn = first_spawn_pose(
        spawn_points,
        first_player.map(|spawned| spawned.placement),
        descriptors,
        agent_params,
    );

    state.first_player = first_player;
    state.first_spawn = first_spawn;
}

/// Bind the boot pawn to seat 0 once every placement exists, before `levelLoad`
/// can address its owner.
pub(super) fn bind_first_player(handles: &mut WorldInstallHandles<'_>, state: &WorldInstallState) {
    if let Some(seats) = handles.seat_table.as_deref_mut() {
        bind_installed_first_player(
            seats,
            &mut handles.script_ctx.registry.borrow_mut(),
            state.first_player,
        );
    }
}

pub(super) fn resolve_spawners(handles: &WorldInstallHandles<'_>, state: &WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let (spawner_diagnostics, item_spawn_diagnostics) = {
        let mut registry = script_ctx.registry.borrow_mut();
        let spawners = resolve_spawners_for_level(
            &mut registry,
            &state.descriptors,
            state.agent_params,
            &handles.spawn_context,
        );
        let item_spawns = postretro_sim::item_spawner::resolve_item_spawns_for_level(
            &mut registry,
            &state.descriptors,
            state.agent_params,
            &handles.spawn_context,
            !handles.suppress_host_replicated,
        );
        (spawners, item_spawns)
    };
    if spawner_diagnostics.invalid_total() > 0 {
        log::warn!(
            "[Loader] {} entity_spawner placement(s) remain unresolved",
            spawner_diagnostics.invalid_total()
        );
    }
    if item_spawn_diagnostics.invalid_total() > 0 {
        log::warn!(
            "[Loader] {} item_spawn placement(s) remain unresolved",
            item_spawn_diagnostics.invalid_total()
        );
    }
}

/// Trap weapons resolve once per install, against the same descriptors. A host
/// or single player also issues each `start_on_spawn` trap's start here, before
/// `levelLoad`, so it is the install's first trap request.
pub(super) fn resolve_traps(handles: &WorldInstallHandles<'_>, state: &WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let mut registry = script_ctx.registry.borrow_mut();
    postretro_sim::traps::install::resolve_traps_for_level(
        &mut registry,
        &state.descriptors,
        !handles.suppress_host_replicated,
    );
    // Every map placement now exists, so a trigger whose command reaches
    // no member carrying its tag can say so once.
    postretro_sim::trigger_direct_commands::warn_unaccepted_trigger_commands(&registry);
    // Attack pools arbitrate on the host only; a profile the mod does not
    // declare runs as `default` and says so once here.
    if !handles.suppress_host_replicated {
        postretro_scripting_core::attack_budget_vocabulary::warn_undeclared_budget_profiles(
            &registry,
        );
    }
}

/// Pool arming is host-only and occurs after every trigger/spawner binding
/// exists, but before `levelLoad` so level-load reactions can override it.
/// Connected clients retain their authored trigger state and an empty report.
pub(super) fn arm_trigger_pools(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    state.trigger_pool_report = if handles.suppress_host_replicated {
        TriggerPoolInstallReport::default()
    } else {
        let pools = script_ctx.data_registry.borrow().trigger_pools().to_vec();
        install_trigger_pools(
            &mut script_ctx.registry.borrow_mut(),
            &pools,
            handles.trigger_pool_policy,
            &handles.command_diagnostics,
            handles.trigger_volume_bridge,
        )
    };
}

/// An `entity_spawner` itself has no mesh. Its resolved archetype can still be
/// the only reference to an enemy model in this level, on either the host or a
/// connected client (spawners survive the client AI-placement filter). Feed
/// those handles into the same install-time upload/clip-table sweep as ordinary
/// and client-suppressed placements; no runtime GPU upload exists.
pub(super) fn collect_spawner_models(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    state.spawner_models = {
        let registry = script_ctx.registry.borrow();
        let mut models = resolved_spawner_mesh_models(&registry, &state.descriptors);
        for model in postretro_sim::item_spawner::resolved_item_spawn_mesh_models(
            &registry,
            &state.descriptors,
        ) {
            if !models.contains(&model) {
                models.push(model);
            }
        }
        models
    };
}
