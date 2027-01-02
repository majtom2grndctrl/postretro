//! World-install stages of the model sweep's CPU half: table resets and mount
//! checks, the distinct model list, each mesh entity's clip and zone bindings, and
//! the strikes the models' clips time.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_stages::StageShare;
use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_model_sweep::ModelSweep;
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;

pub(super) fn reset_model_tables(handles: &mut WorldInstallHandles<'_>, state: &WorldInstallState) {
    handles.mesh_clip_tables.clear();
    handles.hit_zone_store.clear();
    // After the clear, so each table warning repeats once per level load and a
    // loadout weapon warned here stays quiet at its first wield.
    crate::scripting_systems::weapon_mounts::check_weapon_mount_tables(
        &state.descriptors,
        handles.hit_zone_store,
    );
}

/// Compute the distinct model list (unioning models missing due to
/// connected-client suppression), then the injected sweep installs each one: the
/// main-thread path parses each glTF once and runs the renderer-coupled upload +
/// clip-table build and the CPU hit-zone build on those parses; a commit
/// installs its bundle's prepared products.
///
/// A swap frame sweeps the models it draws; the stepper sweeps the whole list
/// again, past what is installed.
pub(super) fn install_sweep_models(
    handles: &mut WorldInstallHandles<'_>,
    state: &WorldInstallState,
    timings: &mut StartupTimings,
    model_sweep: &mut impl ModelSweep,
) {
    let script_ctx = handles.script_ctx;
    let models = {
        let registry = script_ctx.registry.borrow();
        let mut models = crate::distinct_mesh_models(&registry);
        let mut seen: std::collections::HashSet<String> = models.iter().cloned().collect();
        for model in &state.suppressed_host_replicated_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &state.movement_descriptor_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &state.weapon_presentation_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &state.projectile_presentation_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &state.touchable_wieldable_world_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &state.spawner_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        models
    };
    model_sweep.install_models(
        &models,
        handles.content_root,
        handles.mesh_clip_tables,
        handles.hit_zone_store,
        timings,
        state.share,
    );
}

/// Resolve the next mesh entity's clips and attachments, still before
/// `levelLoad`, and show the entity if it was hidden for them. The mount check
/// comes before the first and the zone-multiplier cross-check after the last,
/// each over every model of the level: a swap frame's share does neither, and
/// the rest leaves what it bound alone.
pub(super) fn bind_models(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) -> StageProgress {
    let script_ctx = handles.script_ctx;
    let mut registry = script_ctx.registry.borrow_mut();
    let on_swap_frame = state.share == StageShare::SwapFrame;
    let (mesh_entity, progress) = state.pass.next(|| {
        if on_swap_frame {
            return postretro_sim::sim::mesh_entities_to_bind(&registry);
        }
        // Against the loaded models only: the model sweep is what says which NPC
        // mount sockets, bakes and muzzles exist. Runs on a connected client
        // too, so both roles warn alike.
        postretro_sim::scripting::builtins::npc_mounts::check_npc_mount_models(
            &state.descriptors,
            handles.hit_zone_store,
        );
        let mut left = postretro_sim::sim::mesh_entities_to_bind(&registry);
        left.retain(|id| !state.bound.contains(id));
        left
    });
    if on_swap_frame {
        state.bound.extend(mesh_entity);
    }
    crate::resolve_mesh_entity_bindings_for_entities(
        &mut registry,
        handles.mesh_clip_tables,
        handles.hit_zone_store,
        mesh_entity,
    );
    if let Some(bound) = mesh_entity {
        state.placements.show_bound(bound, &mut registry);
    }
    if progress == StageProgress::Done && !on_swap_frame {
        crate::warn_unknown_zone_multipliers(
            &script_ctx.data_registry.borrow().entities,
            handles.hit_zone_store,
        );
    }
    progress
}

/// Time every strike by the clips just installed. Whatever ran since the last
/// level was timed without any.
pub(super) fn time_strikes(handles: &WorldInstallHandles<'_>) {
    postretro_sim::sim::strike_timings::install_strike_timings(
        handles.script_ctx,
        Some(handles.hit_zone_store),
    );
}
