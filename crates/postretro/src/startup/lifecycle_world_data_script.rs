//! World-install stages that run the level's data script, compose its set with
//! the mod's, and bind its triggers. On a swap the mod's set comes first, alone.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_world_cpu::WorldInstallState;
use super::*;
use crate::startup::commit_edge::LevelEntry;
use postretro_scripting_core::data_descriptors::LevelManifest;
use postretro_scripting_core::late_steps::steps_a_quit_can_lose;
use postretro_scripting_core::occupancy_references::FamilyReferences;
use postretro_scripting_core::runtime::LevelScriptVm;
use std::collections::BTreeSet;

/// Run the level's data script over the entities a loading-screen install holds
/// by now. A swap has spawned more, which the frames between draw.
pub(super) fn run_level_data_script(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    let (entry, vm) = (state.entry, state.script_vm.take());
    state.manifest = match state.script_view.take() {
        Some(mut view) => view.show(&script_ctx.registry, || {
            read_level_script(handles, entry, vm)
        }),
        None => read_level_script(handles, entry, vm),
    };
    if state.entry == LevelEntry::SeamSwap {
        warn_of_other_trees(handles, &state.carried.level_trees);
    }
}

/// A level's own UI trees go with it, on the frame a player crosses. Two levels
/// that share them show a gap until the second registers its own; two that do not
/// change what is on screen, which gives the crossing away.
fn warn_of_other_trees(handles: &WorldInstallHandles<'_>, left: &BTreeSet<String>) {
    let names = handles
        .modal_stack
        .tree_names(postretro_ui::modal_stack::ScopeTier::Level);
    let names: BTreeSet<_> = names.map(str::to_owned).collect();
    if names != *left {
        log::warn!(
            "[UI] this level's UI trees are not those of the level before the seam ({left:?} \
             there, {names:?} here): they change in view as a player crosses; register what \
             both show in `defineMod`"
        );
    }
}

/// Data script runs once at level open, in `vm` if its load began one. Errors surface as an empty manifest so
/// the level still loads. The families it reads and the trees it draws join the
/// session's here; its reactions wait in the manifest for [`compose_level_set`].
fn read_level_script(
    handles: &mut WorldInstallHandles<'_>,
    entry: LevelEntry,
    vm: Option<LevelScriptVm>,
) -> LevelManifest {
    let script_ctx = handles.script_ctx;
    let world = handles.world;
    let mut manifest = if let Some(data_script) = &world.data_script {
        handles
            .script_runtime
            .run_data_script_in(vm, data_script, handles.content_root)
    } else {
        LevelManifest::default()
    };
    let mut level_references = FamilyReferences::default();
    if world.data_script.is_some() {
        manifest.reactions =
            validate_sequence_primitives(manifest.reactions, handles.sequence_registry);
        for crossing in &manifest.crossings {
            level_references.note_crossing(crossing);
        }
        for reaction in &manifest.reactions {
            level_references.note_reaction(&reaction.descriptor);
        }
        for event in &manifest.player_events {
            level_references.note_player_event(event);
        }
        for registered in &manifest.ui_trees {
            level_references.note_ui_tree(&registered.tree);
        }
    }
    // The level's `occupancy` references join the mod's before anything
    // binds them: the UI bind warning, crossings and accumulators below.
    // The first authoritative tick writes them; what they read until then is
    // the entry's.
    {
        let tags = occupancy_volume_tags(&script_ctx.registry.borrow());
        let slots = &mut script_ctx.slot_table.borrow_mut();
        let families = &mut *handles.occupancy_families;
        match entry {
            LevelEntry::LoadingScreen => families.install_level(&level_references, &tags, slots),
            LevelEntry::SeamSwap => families.swap_level_in(&level_references, &tags, slots),
        }
    }
    if world.data_script.is_some() {
        // Register level-scope UI trees before the data-script VM context drops
        // and before the manifest is consumed by the data registry.
        postretro_scripting_core::ui::bind_diagnostics::warn_unknown_slot_binds(
            manifest.ui_trees.iter().map(|registered| &registered.tree),
            &script_ctx.slot_table.borrow(),
        );
        let ui_trees =
            postretro_scripting_core::ui::expressions::retain_trees_with_bound_expressions(
                std::mem::take(&mut manifest.ui_trees),
                script_ctx,
            );
        handles
            .modal_stack
            .register_script_trees(ui_trees, postretro_ui::modal_stack::ScopeTier::Level);
    }
    manifest
}

/// On a swap, compose the mod's own reactions with none of the level's, so that
/// they go on from the swap frame's first tick. What they already observed stays
/// observed.
pub(super) fn compose_mod_set(handles: &mut WorldInstallHandles<'_>, state: &WorldInstallState) {
    if state.entry == LevelEntry::SeamSwap {
        let data_registry = &handles.script_ctx.data_registry;
        data_registry.borrow_mut().awaits_level_set = true;
        compose_set(
            handles,
            LevelManifest::default(),
            SubscriberRebuild::Swap(None),
        );
    }
}

/// Compose the level's reactions with the mod's. Even a level with no script
/// has the mod's. Runs before what binds or subscribes to the set.
pub(super) fn compose_level_set(
    handles: &mut WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let manifest = std::mem::take(&mut state.manifest);
    let rebuild = match state.entry {
        LevelEntry::LoadingScreen => SubscriberRebuild::LevelInstall,
        LevelEntry::SeamSwap => SubscriberRebuild::Swap(state.slots_left.as_ref()),
    };
    let data_registry = &handles.script_ctx.data_registry;
    data_registry.borrow_mut().awaits_level_set = false;
    compose_set(handles, manifest, rebuild);
    crate::startup::press_validation::report_level_press_faults(
        handles.script_ctx,
        handles.modal_stack,
        handles.frontend_backdrop,
    );
    let lost = steps_a_quit_can_lose(
        &handles.script_ctx.data_registry.borrow(),
        &handles.script_ctx.registry.borrow(),
        &handles.script_ctx.slot_table.borrow(),
    );
    for message in lost {
        log::warn!("[Items] {message}");
    }
}

fn compose_set(
    handles: &mut WorldInstallHandles<'_>,
    mut manifest: LevelManifest,
    rebuild: SubscriberRebuild<'_>,
) {
    let script_ctx = handles.script_ctx;
    handles.impact_policy_runtime.replace_level_events(
        std::mem::take(&mut manifest.events),
        handles.active_level_tags,
    );
    {
        let mut data_registry = script_ctx.data_registry.borrow_mut();
        // Retained before `populate_level_with_trigger_events` recomposes
        // the active set, so the level's player events join this
        // composition.
        data_registry.set_level_player_events(std::mem::take(&mut manifest.player_events));
        data_registry.level_npc_events = std::mem::take(&mut manifest.npc_events);
        data_registry.set_level_teleport_events(std::mem::take(&mut manifest.teleport_events));
        data_registry.set_level_seam_events(std::mem::take(&mut manifest.seam_events));
        data_registry.set_level_item_events(std::mem::take(&mut manifest.item_events));
        data_registry.populate_level_with_trigger_events(
            manifest.reactions,
            manifest.crossings,
            manifest.trigger_events,
            manifest.trigger_pools,
            handles.active_level_tags,
        );
    }
    // E18 validation — Pass A (V1, V4a, V6), then Pass B's rejection rows
    // (V2, V3, V4b). Both run BEFORE every consumer of the composed
    // reaction set: the subscriber/accumulator rebuilds below and
    // `build_trigger_bindings` all read the post-validation `DataRegistry`,
    // so a rejected reaction is an inert `Sequence(vec![])` before anything
    // binds or subscribes to it. Dropping after the binder would be a no-op
    // for trigger-bound content — the binder copies bodies into owned
    // commands/steps the drain never re-reads. Matches the staged-commit
    // order in `poll_staged_manifest_results`, so install and hot reload
    // agree on what the subscriber rebuild observes for a dropped body.
    // V4b reads sentinel-scoped targets directly from the composed
    // descriptors and runtime-IR inputs from the session's
    // `SystemReactionIrBindings`, rebuilt here, before `levelLoad` fires:
    // its store writes apply at dispatch and must meet this install's
    // table, not the previous one.
    postretro_sim::npc_lifecycle::warn_unknown_event_states(script_ctx);
    crate::startup::transaction_validation::validate_sold_transactions(
        &mut script_ctx.data_registry.borrow_mut(),
    );
    crate::startup::reaction_validation::validate_reaction_bodies_pass_a(script_ctx);
    handles
        .system_reaction_ir_bindings
        .borrow_mut()
        .rebuild(&script_ctx.data_registry.borrow(), script_ctx);
    crate::startup::reaction_validation::validate_trigger_coupled_pass_b(
        script_ctx,
        &handles.system_reaction_ir_bindings.borrow(),
    );
    // CROSSING-CHANNEL INSTALL ORDER (E18): the detector must capture this
    // level's local slot defaults before any connected-client network baseline is
    // applied. A late join then observes the host's persistent state as one real
    // crossing instead of silently arming at the already-replicated value.
    // Network baseline application begins only after world install returns.
    // Progress membership is captured and subscribed after this; see
    // `capture_progress`.
    rebuild_reaction_subscribers(
        handles.progress_tracker,
        handles.crossing_detector,
        script_ctx,
        rebuild,
    );
    handles.slot_accumulator_bindings.rebuild(script_ctx);
}

/// Bind after the subscriber rebuild: `populate_level` has committed the final
/// composed reaction set, so tick dispatch never re-matches a name later.
pub(super) fn bind_level_triggers(
    handles: &WorldInstallHandles<'_>,
    state: &mut WorldInstallState,
) {
    let script_ctx = handles.script_ctx;
    let mut trigger_bindings = build_trigger_bindings(
        script_ctx,
        handles.command_diagnostics.clone(),
        handles.spawn_context.clone(),
    );
    {
        let registry = script_ctx.registry.borrow();
        let data_registry = script_ctx.data_registry.borrow();
        trigger_bindings.install_manifest_events(&registry, &data_registry, script_ctx);
    }
    // E18 V5 — derive the paired Exit edge for every surviving
    // interruptible-wait reaction. Runs AFTER `install_manifest_events` so a
    // manifest-bound Enter binding derives its edge too and the insert lands in
    // the final table (O36). The rejection rows already ran before the binder,
    // so a dropped body derives nothing here.
    crate::startup::reaction_validation::derive_interruptible_wait_exit_edges(
        script_ctx,
        &mut trigger_bindings,
    );
    state.trigger_bindings = trigger_bindings;
}

/// Every tag an occupancy volume in the installed level carries: trigger
/// volumes (a `switch` is one at the component layer) and level seams, which
/// count by their own inside test.
fn occupancy_volume_tags(
    registry: &postretro_entities::EntityRegistry,
) -> std::collections::BTreeSet<String> {
    [
        postretro_entities::ComponentKind::TriggerVolume,
        postretro_entities::ComponentKind::Seam,
    ]
    .into_iter()
    .flat_map(|kind| registry.iter_with_kind(kind).map(|(id, _)| id))
    .filter_map(|id| registry.get_tags(id).ok())
    .flatten()
    .cloned()
    .collect()
}
