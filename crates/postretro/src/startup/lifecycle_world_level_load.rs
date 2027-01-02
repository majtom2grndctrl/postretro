//! World-install stages around the `levelLoad` fire: progress membership, the
//! fire and what it chains, and the binding tables built after it.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_units::StageProgress;
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use postretro_scripting_core::reaction_dispatch::{
    dispatch_deferred_named_events_with_sequences, fire_named_event_with_sequences,
};

/// PROGRESS MEMBERSHIP INSTALL ORDER: a `progress` counts the map-placed
/// entities carrying its tag at install. Descriptor NPCs materialize in the
/// archetype sweep, after the data script composed the reaction set, so
/// the snapshot runs here — every placement exists, and nothing `levelLoad`
/// spawns can join. Reads only the entity and data registries; the crossing
/// detector is already initialized. `progress` is host-authoritative: a
/// connected client (host-replicated placements suppressed) captures nothing,
/// stays unsubscribed, and never warns.
///
/// Each call captures the next member.
pub(super) fn capture_progress(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) -> StageProgress {
    if handles.suppress_host_replicated {
        return StageProgress::Done;
    }
    let script_ctx = handles.script_ctx;
    let registry = script_ctx.registry.borrow();
    let tracker = &mut *handles.progress_tracker;
    let (member, progress) = state.pass.next(|| tracker.begin_capture(&registry));
    if let Some(member) = member {
        tracker.capture_member(&registry, member);
    }
    progress
}

/// Subscribe the level's `progress` reactions over the members captured, once
/// its set is composed.
pub(super) fn subscribe_progress(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    if !handles.suppress_host_replicated {
        let data_registry = handles.script_ctx.data_registry.borrow();
        state.progress_already_met = handles.progress_tracker.finish_capture(&data_registry);
    }
}

/// Every placement spawned: the slots reserved for one that did not come back,
/// and spawns stand in slot order from here on.
pub(super) fn free_slots(handles: &WorldInstallHandles<'_>) {
    let mut registry = handles.script_ctx.registry.borrow_mut();
    registry.free_slots_in_order();
}

/// Fire `levelLoad`. Headless fires it too so data-script reactions and
/// crossings compose identically; runs after the clip resolve so a
/// `setAnimationState` reaction sees concrete clip indices. A windowed install
/// has registered every placement for replication and its sprite collection by
/// now, and covers what this fire spawns, dynamic lights included, after it.
/// Capture the returned chained names (a `fire` step's target, or a fired
/// `Primitive`'s `on_complete`) and feed them into the deferred dispatcher —
/// previously discarded here, so a `fire` step in `levelLoad` dispatched
/// nothing. A `wait` step enrolls its tail and returns before this point.
/// Every machine fires `levelLoad` at its own install, for a level the host
/// started: its `wait` tails count on the host timeline. Its store writes
/// land here, at dispatch. On a connected client they meet the level's
/// local defaults: the network baseline applies after install returns.
pub(super) fn fire_level_load(handles: &WorldInstallHandles<'_>) {
    let script_ctx = handles.script_ctx;
    let level_load_chained = fire_named_event_with_sequences(
        "levelLoad",
        &script_ctx.data_registry.borrow(),
        handles.sequence_registry,
        handles.reaction_registry,
        handles.system_registry,
        script_ctx,
        Some(
            postretro_scripting_core::reaction_dispatch::NamedEventDispatchContext {
                origin: postretro_entities::FireOrigin::EveryMachine(
                    postretro_entities::MachineSource::HostTimeline,
                ),
                source: "named:levelLoad".to_string(),
                values: &[],
                emitter: None,
            },
        ),
    );
    if !level_load_chained.is_empty() {
        dispatch_deferred_named_events_with_sequences(
            level_load_chained,
            &script_ctx.data_registry.borrow(),
            handles.sequence_registry,
            handles.reaction_registry,
            handles.system_registry,
            script_ctx,
        );
    }
}

/// A threshold already met at capture (an `at` at or below zero) fires once,
/// after `levelLoad` — the install-time counterpart of a recompose's fire.
pub(super) fn fire_progress_already_met(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    let progress_already_met = std::mem::take(&mut state.progress_already_met);
    if !progress_already_met.is_empty() {
        dispatch_deferred_named_events_with_sequences(
            progress_already_met.into_iter().map(|name| {
                (
                    name,
                    postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
                )
            }),
            &script_ctx.data_registry.borrow(),
            handles.sequence_registry,
            handles.reaction_registry,
            handles.system_registry,
            script_ctx,
        );
    }
}

/// Run what was addressed to the level while it was held, in the order it was
/// issued, over what each command's target names now.
pub(super) fn run_commands_that_waited(handles: &WorldInstallHandles<'_>) {
    let commands = handles.script_ctx.held_commands.take();
    postretro_scripting_core::reaction_dispatch::run_held_commands(
        commands,
        &handles.script_ctx.data_registry.borrow(),
        handles.sequence_registry,
        handles.reaction_registry,
        handles.system_registry,
        handles.script_ctx,
    );
}

/// `levelLoad` may itself fire a spawner reaction after the install sweep. Its
/// archetype's table already exists; fill only the newly attached meshes before
/// the first render rather than rebuilding or uploading.
pub(super) fn bind_level_load_spawned_models(handles: &mut WorldInstallHandles<'_>) {
    let script_ctx = handles.script_ctx;
    let spawned_meshes = handles.spawn_context.take_pending_mesh_clip_resolves();
    crate::resolve_mesh_entity_bindings_for_entities(
        &mut script_ctx.registry.borrow_mut(),
        handles.mesh_clip_tables,
        handles.hit_zone_store,
        spawned_meshes,
    );
}

/// The tables teleporters and seams dispatch through, built over the final
/// composed set.
pub(super) fn build_link_bindings(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    state.teleporter_bindings = postretro_sim::teleporter_system::TeleporterBindingTable::build(
        script_ctx,
        handles.command_diagnostics.clone(),
        handles.spawn_context.clone(),
    );
    state.seam_bindings = postretro_sim::seam_system::SeamBindingTable::build(
        script_ctx,
        handles.command_diagnostics.clone(),
        handles.spawn_context.clone(),
    );
    state.item_points = postretro_sim::item_taken::ItemPointTable::build(
        script_ctx,
        handles.command_diagnostics.clone(),
        handles.spawn_context.clone(),
    );
}
