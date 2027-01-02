//! World-install stages that materialize descriptor-backed placements: the
//! data-archetype sweep, the boot pawn, spawners, traps and trigger pools.
//! See: context/lib/boot_sequence.md §3

use postretro_entities::components::item_spawn::ItemSpawnComponent;
use postretro_entities::{EntityId, EntityRegistry, ScriptCtx};

use super::lifecycle_commit_stages::StageShare;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_spawners::map_spawners;
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use crate::scripting::builtins::data_archetype::projectile_presentation_assets;
use crate::scripting::builtins::player_spawn::{first_spawn_pose, warn_malformed_coop_only};
use crate::scripting::builtins::{
    movement_descriptor_mesh_models, spawn_from_player_starts_with_carried_loadout,
    touchable_wieldable_world_models, weapon_presentation_models,
};
use crate::startup::commit_edge::LevelEntry;
use postretro_sim::item_spawner::map_item_spawns;
use postretro_sim::level_memory::put_back_weapons;
use postretro_sim::traps::install::resolve_trap;
use postretro_sim::trigger_direct_commands::{triggers_to_check, warn_unaccepted_trigger_command};

/// Read the agent capsule, and what the composed descriptors say the level
/// needs beyond its placements: the player-health range and the models no
/// placement's mesh names.
pub(super) fn read_descriptors(handles: &WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let descriptors = state.descriptors.as_slice();
    // `None` when the map has no navmesh: the agent then falls back to an
    // engine-default capsule and cannot path.
    state.agent_params = handles.agent_params;
    // Runtime net-slot materialization may select any movement descriptor on a
    // listen host, while a connected client receives the same set by snapshot.
    // Preload the whole category for every role; gameplay never uploads models.
    state.movement_descriptor_models = movement_descriptor_mesh_models(descriptors);
    // Replicated state schema must be role-invariant before the first snapshot is
    // validated. Resolve the authored player-health range from the shared map
    // placement + descriptor table, not from a role-specific materialized pawn: a
    // connected client intentionally suppresses its boot pawn.
    // Every spawn, not the active set: a client never knows the host's
    // checkpoint, and the replicated schema must match on both.
    crate::sim::install_descriptor_player_health_range(
        &mut script_ctx.slot_table.borrow_mut(),
        &state.level_spawn_points,
        descriptors,
    );
    // Wieldable weapon instances have no MeshComponent of their own. Preload every
    // declared third- and first-person model so attachment/viewmodel changes never
    // trigger runtime model loads or leave a transient placeholder.
    state.weapon_presentation_models = weapon_presentation_models(descriptors);
    // Projectile meshes materialize only when a weapon fires, after the registry
    // sweep. Enroll every descriptor-owned body model in this install-time upload
    // so gameplay never reaches across the renderer boundary.
    state.projectile_presentation_models = projectile_presentation_assets(descriptors).models;
    // A loadout-only touchable wieldable loses its own MeshComponent when held,
    // but drop restores that descriptor mesh during gameplay. Preload the world
    // holder and attachments now; model upload remains renderer-owned.
    state.touchable_wieldable_world_models = touchable_wieldable_world_models(descriptors);
}

/// Materialize the next map placement a descriptor claims and the built-in
/// dispatch did not handle.
pub(super) fn sweep_archetypes(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) -> StageProgress {
    let script_ctx = handles.script_ctx;
    let entry = state.entry;
    let mut memory = handles.run_memory.as_mut();
    state.placements.sweep_next(
        state.share,
        &state.descriptors,
        state.agent_params,
        &handles.npc_volumes,
        &mut script_ctx.registry.borrow_mut(),
        |registry, entity, placed| {
            keep_as_placed(script_ctx, entry, registry, placed);
            if let Some(memory) = memory.as_mut() {
                let enemies = memory.touch_system.placed_enemies_mut();
                enemies.stands(registry, &entity.classname, entity.origin, placed);
            }
        },
    )
}

/// On a swap, frames draw `placed` before the host registers it, and a draw
/// writes a light's and an emitter's components: what a joining peer is sent of
/// them is kept here, as placed.
fn keep_as_placed(
    script_ctx: &ScriptCtx,
    entry: LevelEntry,
    registry: &EntityRegistry,
    placed: EntityId,
) {
    if entry == LevelEntry::SeamSwap {
        crate::netcode::keep_placement_overrides(
            registry,
            placed,
            &mut script_ctx.presentation_overrides.borrow_mut(),
        );
    }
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

/// Resolve the next map spawner, then, past the last, the next item point; the
/// last of all fills the session's spawn caches. A swap's frame fills the item
/// points in the cells it draws, and no more.
pub(super) fn resolve_spawners(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) -> StageProgress {
    let mut registry = handles.script_ctx.registry.borrow_mut();
    let (point, progress) = state.pass.next(|| {
        let mut points = match state.share {
            StageShare::SwapFrame => Vec::new(),
            StageShare::Whole | StageShare::Rest => map_spawners(&registry),
        };
        let mut items = map_item_spawns(&registry);
        items.retain(|&point| state.placements.fills(point, state.share));
        points.extend(items);
        points
    });
    if let Some(point) = point {
        // Each passes over an id that is not its own kind.
        state
            .spawners
            .resolve(&mut registry, &state.descriptors, point);
        state.item_spawns.resolve(
            &mut registry,
            &state.descriptors,
            state.agent_params,
            &handles.spawn_context,
            !handles.suppress_host_replicated,
            point,
        );
        let item = registry.get_component::<ItemSpawnComponent>(point);
        if let Some(item) = item.ok().and_then(|point| point.active_item) {
            keep_as_placed(handles.script_ctx, state.entry, &registry, item);
            state.placements.note_item(point, item, &mut registry);
        }
    }
    if progress == StageProgress::Done && state.share != StageShare::SwapFrame {
        let unresolved = std::mem::take(&mut state.spawners)
            .finish(
                &state.descriptors,
                state.agent_params,
                &handles.spawn_context,
            )
            .invalid_total();
        if unresolved > 0 {
            log::warn!("[Loader] {unresolved} entity_spawner placement(s) remain unresolved");
        }
        let unresolved = std::mem::take(&mut state.item_spawns)
            .finish(
                &state.descriptors,
                state.agent_params,
                &handles.spawn_context,
            )
            .invalid_total();
        if unresolved > 0 {
            log::warn!("[Loader] {unresolved} item_spawn placement(s) remain unresolved");
        }
    }
    progress
}

/// Put the run's dropped weapons back where they lay. One under an arriving
/// player counts as there before them.
pub(super) fn put_back_dropped_weapons(
    handles: &mut WorldInstallHandles<'_>,
    state: &WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    let Some(memory) = handles.run_memory.as_mut() else {
        return;
    };
    let Some(map) = memory.map else {
        return;
    };
    put_back_weapons(
        &mut script_ctx.registry.borrow_mut(),
        memory.touch_system,
        &script_ctx.data_registry.borrow(),
        &map.dropped_weapons,
        memory.owner,
        |registry, placed| keep_as_placed(script_ctx, state.entry, registry, placed),
    );
}

/// Resolve the next trap, then, past the last, check the next trigger's command.
///
/// Trap weapons resolve once per install, against the same descriptors. A host
/// or single player also issues each `start_on_spawn` trap's start here, before
/// `levelLoad`, so it is the install's first trap request. Every map placement
/// exists by now, so a trigger whose command reaches no member carrying its tag
/// can say so once.
pub(super) fn resolve_traps(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) -> StageProgress {
    let mut registry = handles.script_ctx.registry.borrow_mut();
    let authoritative = !handles.suppress_host_replicated;
    let (entity, progress) = state.pass.next(|| {
        let mut entities: Vec<_> = registry
            .iter_with_kind(postretro_entities::ComponentKind::ProjectileTrap)
            .map(|(id, _)| id)
            .collect();
        entities.extend(triggers_to_check(&registry));
        entities
    });
    if let Some(entity) = entity
        && resolve_trap(&mut registry, &state.descriptors, authoritative, entity).is_none()
    {
        warn_unaccepted_trigger_command(&registry, entity);
    }
    // Attack pools arbitrate on the host only; a profile the mod does not
    // declare runs as `default` and says so once here.
    if progress == StageProgress::Done && authoritative {
        postretro_scripting_core::attack_budget_vocabulary::warn_undeclared_budget_profiles(
            &registry,
        );
    }
    progress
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
