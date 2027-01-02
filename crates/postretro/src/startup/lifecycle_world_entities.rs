//! World-install stages that spawn what the level's own sections and built-in
//! classnames place: volumes, teleporters, seams, ghost links, movers and
//! map entities.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use crate::scripting::builtins::player_spawn::{active_spawn_set, warn_spawn_set_fallback};
use crate::scripting::builtins::{
    PLAYER_START_CLASSNAME, placed_item_as_point, suppressed_client_host_replicated_mesh_models,
};
use crate::scripting::map_entity::MapEntity;
use crate::startup::commit_edge::LevelEntry;
use postretro_level_format::assemblies::AssemblyTable;
use postretro_level_loader::LevelWorld;
use postretro_sim::item_spawner::ItemSpawnResolution;
use postretro_sim::level_memory::{EmptiedByKind, EmptiedPlaces};

pub(super) fn reset_presentation_context(handles: &WorldInstallHandles<'_>, entry: LevelEntry) {
    let script_ctx = handles.script_ctx;
    // Before anything is placed: the map's enemies are checked against these.
    handles
        .spawn_context
        .set_npc_volumes(handles.npc_volumes.clone());
    // Install has not reset App's old clock yet. No previous-level baseline
    // may reach levelLoad or already-met progress reactions, nor its timing
    // where the clock starts over.
    script_ctx.presentation_overrides.borrow_mut().clear();
    if entry.restarts_clocks() {
        script_ctx.presentation_script_time.set(0.0);
    }
    script_ctx
        .presentation_networked_predicate
        .set(Some(crate::netcode::is_host_replicated_descriptor_entity));
    script_ctx
        .presentation_override_validator
        .set(Some(crate::netcode::validate_presentation_override));
}

/// One entity per volume, teleporter, seam and ghost link. The order they spawn
/// in is their entity-id order.
pub(super) fn spawn_volumes_and_links(handles: &mut WorldInstallHandles<'_>) {
    let script_ctx = handles.script_ctx;
    let world = handles.world;
    // Fog volumes — one entity per record. Runs after the caller's light-bridge
    // populate so the first fog entity-id lands after the light entities.
    {
        let mut registry = script_ctx.registry.borrow_mut();
        handles
            .fog_volume_bridge
            .populate_from_level(&mut registry, &world.fog_volumes);
    }

    // Trigger volumes — one entity per record. Kept directly after fog so the
    // fog → trigger → mover entity-id order matches the pre-extraction windowed
    // install. The host-authoritative trigger system evaluates these each tick
    // (windowed / listen host); a headless run populates them but passes no
    // trigger context to `simulate_tick`, so they are inert there.
    {
        let mut registry = script_ctx.registry.borrow_mut();
        handles
            .trigger_volume_bridge
            .populate_from_level(&mut registry, &world.trigger_volumes);
    }

    crate::runtime_teleporters::spawn_loaded_teleporters(
        &mut script_ctx.registry.borrow_mut(),
        world,
    );
    crate::runtime_seams::spawn_loaded_seams(&mut script_ctx.registry.borrow_mut(), world);
    crate::ghost_links::spawn_loaded_ghost_links(&mut script_ctx.registry.borrow_mut(), world);

    // Emissive volumes — one entity per id-60 record, in record order; co-op
    // binds them by record index, as fog. Placed after the fog → trigger pair
    // so that pair stays adjacent.
    {
        let mut registry = script_ctx.registry.borrow_mut();
        // The flash limiter judges each volume by its brightest member
        // texture: strength × mean glow luminance.
        let flash_sources = postretro_render_cpu::emissive_flash::EmissiveFlashSource::for_volumes(
            &world.emissive,
            |face| {
                world
                    .face_meta
                    .get(face as usize)
                    .and_then(|meta| meta.texture_index)
            },
        );
        handles.emissive_volume_bridge.populate_from_level(
            &mut registry,
            &world.emissive.volumes,
            &flash_sources,
        );
    }
}

/// Spawn the level's movers and publish the pose each stands at, before any
/// pawn spawns. The caller commits the level's collision (built and validated
/// before any install mutation) ahead of this stage.
pub(super) fn spawn_movers(handles: &mut WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let world = handles.world;
    state.spawned_mover_entities = if !world.kinematic_geometry.movers.is_empty() {
        let mut registry = script_ctx.registry.borrow_mut();
        let geometry = &world.kinematic_geometry;
        let auto_close_ms = handles.mover_auto_close_ms;
        let spawned = crate::runtime_movers::SpawnStateMovers::resolve(geometry, auto_close_ms)
            .and_then(|movers| {
                let spawned = crate::runtime_movers::spawn_resolved_movers(
                    &mut registry,
                    geometry,
                    &movers,
                    auto_close_ms,
                )?;
                movers.publish(&spawned, &mut state.mover_tick_states);
                Ok(spawned)
            });
        match spawned {
            Ok(spawned) => {
                log::info!(
                    "[Loader] spawned {} kinematic mover entity/entities",
                    spawned.len()
                );
                spawned
            }
            Err(err) => {
                log::warn!("[Loader] failed to spawn kinematic movers: {err}");
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
}

/// Partition player-start placements out, retained for the caller, and choose
/// the active spawn set among them. Every other placement gets its slot here,
/// before the first of them spawns.
pub(super) fn partition_placements(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let level_spawn_points = level_spawn_points(handles.world);
    // Arrival, respawn and joiners choose within the active set: the
    // level-start spawns, or Continue's checkpoint's.
    let checkpoint = handles.spawn_checkpoint;
    warn_spawn_set_fallback(
        &level_spawn_points,
        checkpoint,
        handles.spawn_checkpoint_seam,
    );
    state.spawn_points = active_spawn_set(&level_spawn_points, checkpoint);
    state.level_spawn_points = level_spawn_points;
    let entities = placements(handles.world, |classname| {
        classname != PLAYER_START_CLASSNAME && !is_region_companion(classname)
    });
    let script_ctx = handles.script_ctx;
    crate::scripting::builtins::warn_unknown_effects(
        &entities,
        &script_ctx.data_registry.borrow().particles,
    );
    state.descriptors = script_ctx.data_registry.borrow().entities.clone();
    if handles.suppress_host_replicated {
        state.suppressed_host_replicated_models =
            suppressed_client_host_replicated_mesh_models(&entities, &state.descriptors);
    }
    let entities = entities
        .into_iter()
        .map(|entity| placed_item_as_point(entity, &state.descriptors))
        .collect();
    let mut registry = script_ctx.registry.borrow_mut();
    if let Some(view) = &mut state.script_view {
        view.admit_sections(&registry);
    }
    state.placements.lay_out(
        entities,
        handles.classname_dispatch,
        &state.descriptors,
        handles.suppress_host_replicated,
        &mut registry,
    );
    drop(registry);
    remember_emptied_places(handles, state);
}

/// Leave out what the run remembers as gone: the enemies now, for the sweep to
/// pass over, the item points' items as each point resolves.
fn remember_emptied_places(handles: &mut WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let Some(memory) = handles.run_memory.as_mut() else {
        return;
    };
    let Some(map) = memory.map else {
        return;
    };
    let data = handles.script_ctx.data_registry.borrow();
    let EmptiedByKind {
        mut enemies,
        points,
    } = EmptiedPlaces::of(map, memory.owner, &data);
    state.placements.leave_out(|entity| {
        let held = enemies.claims(&entity.classname, entity.origin);
        if held {
            let placed = memory.touch_system.placed_enemies_mut();
            placed.is_held(&entity.classname, entity.origin);
        }
        held
    });
    enemies.report_unplaced();
    state.item_spawns = ItemSpawnResolution::remembering(points);
}

/// Every `player_spawn` of `world`, in map order: what a pose resolves over
/// before anything of the level spawns, and what the install retains.
pub(crate) fn level_spawn_points(world: &LevelWorld) -> Vec<MapEntity> {
    placements(world, |classname| classname == PLAYER_START_CLASSNAME)
}

/// `world`'s placements whose classname `keeps` answers for, in map order, each
/// with its map ordinal.
fn placements(world: &LevelWorld, keeps: impl Fn(&str) -> bool) -> Vec<MapEntity> {
    world
        .map_entities
        .iter()
        .enumerate()
        .filter(|(_, record)| keeps(&record.classname))
        .map(|(index, record)| {
            let mut entity = MapEntity::from(record.clone());
            // Unreachable from level data: `map_entities` is exactly the
            // MapEntity section's entries, whose count the section stores as
            // a u32 (`MapEntitySection::from_bytes`), so every ordinal fits.
            entity.map_ordinal =
                Some(u32::try_from(index).expect("PRL map-entity ordinal fits u32"));
            entity
        })
        .collect()
}

/// Dispatch the next placement a built-in handler claims.
pub(super) fn dispatch_classnames(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) -> StageProgress {
    state.placements.dispatch_next(
        handles.classname_dispatch,
        state.share,
        state.script_view.as_mut(),
        &mut handles.script_ctx.registry.borrow_mut(),
    )
}

/// Hand the registry the level's map groups. Every member a script can ask for
/// has spawned by here.
pub(super) fn install_groups(handles: &WorldInstallHandles<'_>, state: &WorldInstallState) {
    crate::startup::map_groups_install::install_map_groups(
        &mut handles.script_ctx.registry.borrow_mut(),
        &handles.world.assemblies,
        |table, position| match table {
            AssemblyTable::Lights => handles.light_bridge.entity_for_map_index(position),
            AssemblyTable::MapEntities => None,
            AssemblyTable::FogVolumes => handles.fog_volume_bridge.entity_for_map_index(position),
            AssemblyTable::Movers => state.spawned_mover_entities.get(position).copied(),
            AssemblyTable::Triggers => handles.trigger_volume_bridge.entity_for_map_index(position),
            AssemblyTable::EmissiveVolumes => handles
                .emissive_volume_bridge
                .entity_for_map_index(position),
        },
        |entity| {
            let view = state.script_view.as_ref();
            view.is_none_or(|view| view.holds(entity))
        },
    );
}
