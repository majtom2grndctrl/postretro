//! World-install stages that spawn what the level's own sections and built-in
//! classnames place: volumes, teleporters, seams, ghost links, movers and
//! map entities.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use crate::scripting::builtins::{PLAYER_START_CLASSNAME, apply_classname_dispatch};

pub(super) fn reset_presentation_context(handles: &WorldInstallHandles<'_>) {
    let script_ctx = handles.script_ctx;
    // Install has not reset App's old clock yet. No previous-level baseline
    // or timing may reach levelLoad or already-met progress reactions.
    script_ctx.presentation_overrides.borrow_mut().clear();
    script_ctx.presentation_script_time.set(0.0);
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

/// The caller commits the static collision world (built and validated before
/// any install mutation) ahead of this stage.
pub(super) fn spawn_movers(handles: &mut WorldInstallHandles<'_>, state: &mut WorldInstallState) {
    let script_ctx = handles.script_ctx;
    let world = handles.world;
    state.mover_colliders = crate::runtime_movers::build_loaded_mover_colliders(world);
    state.spawned_mover_entities = if !world.kinematic_geometry.movers.is_empty() {
        let mut registry = script_ctx.registry.borrow_mut();
        match crate::runtime_movers::spawn_loaded_kinematic_movers(
            &mut registry,
            world,
            handles.mover_auto_close_ms,
        ) {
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
/// the active spawn set among them.
pub(super) fn partition_placements(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let world = handles.world;
    let all_entities: Vec<crate::scripting::map_entity::MapEntity> = world
        .map_entities
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, record)| {
            let mut entity = crate::scripting::map_entity::MapEntity::from(record);
            // Unreachable from level data: `map_entities` is exactly the
            // MapEntity section's entries, whose count the section stores as
            // a u32 (`MapEntitySection::from_bytes`), so every ordinal fits.
            entity.map_ordinal =
                Some(u32::try_from(index).expect("PRL map-entity ordinal fits u32"));
            entity
        })
        .collect();
    let (level_spawn_points, map_entities): (Vec<_>, Vec<_>) = all_entities
        .into_iter()
        .filter(|entity| !is_region_companion(&entity.classname))
        .partition(|e| e.classname == PLAYER_START_CLASSNAME);
    // Arrival, respawn and joiners choose within the active set: the
    // level-start spawns, or Continue's checkpoint's.
    state.spawn_points = crate::scripting::builtins::player_spawn::spawn_set_for(
        &level_spawn_points,
        handles.spawn_checkpoint.as_deref(),
        handles.spawn_checkpoint_seam,
    );
    state.level_spawn_points = level_spawn_points;
    state.map_entities = map_entities;
}

/// Dispatch the remaining placements through built-in handlers. The handled set
/// feeds the data-archetype sweep.
pub(super) fn dispatch_classnames(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    let map_entities = &state.map_entities;
    state.builtin_handled = {
        let mut registry = script_ctx.registry.borrow_mut();
        let handled =
            apply_classname_dispatch(map_entities, handles.classname_dispatch, &mut registry);
        if !map_entities.is_empty() {
            log::info!(
                "[Loader] dispatched {total} map entities; {built_in} classname(s) handled by built-in handlers",
                built_in = handled.len(),
                total = map_entities.len(),
            );
        }
        handled
    };
}
