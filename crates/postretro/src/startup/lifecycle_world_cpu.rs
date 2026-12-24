//! Renderer-free CPU portion of level installation.

use super::lifecycle_model_sweep::ModelSweep;
#[cfg(any(test, feature = "observability"))]
use super::lifecycle_model_sweep::{ParsedModelSweep, ParsedSweepModel};
use super::*;
use postretro_level_format::assemblies::AssemblyTable;
use postretro_scripting_core::occupancy_references::FamilyReferences;

use crate::scripting::builtins::data_archetype::projectile_presentation_assets;
use crate::scripting::builtins::player_spawn::{first_player_spawn_order, standing_position};
use crate::scripting::builtins::{
    PLAYER_START_CLASSNAME, apply_classname_dispatch, apply_data_archetype_dispatch,
    filter_out_client_host_replicated_placements, movement_descriptor_mesh_models,
    spawn_from_player_starts_with_carried_loadout, suppressed_client_host_replicated_mesh_models,
    touchable_wieldable_world_models, weapon_presentation_models,
};
use postretro_scripting_core::data_descriptors::LevelManifest;
use postretro_scripting_core::reaction_dispatch::{
    dispatch_deferred_named_events_with_sequences, fire_named_event_with_sequences,
};

/// Region companions carry tags and keys for installs above; they are never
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
pub(crate) fn install_world_cpu_with_models(
    handles: WorldInstallHandles<'_>,
    timings: &mut StartupTimings,
    mut model_sweep: impl ModelSweep,
    mut before_level_load: impl FnMut(Option<crate::scripting::builtins::PlayerSpawned>),
) -> WorldInstallProducts {
    let WorldInstallHandles {
        world,
        script_ctx,
        command_diagnostics,
        mover_auto_close_ms,
        spawn_context,
        content_root,
        active_level_tags,
        nav_graph,
        light_bridge,
        fog_volume_bridge,
        emissive_volume_bridge,
        trigger_volume_bridge,
        classname_dispatch,
        script_runtime,
        sequence_registry,
        reaction_registry,
        system_registry,
        modal_stack,
        progress_tracker,
        crossing_detector,
        slot_accumulator_bindings,
        system_reaction_ir_bindings,
        impact_policy_runtime,
        mesh_clip_tables,
        hit_zone_store,
        occupancy_families,
        trigger_pool_policy,
        suppress_host_replicated,
        suppress_boot_pawn,
        frontend_backdrop,
        local_carried_loadout,
        spawn_checkpoint,
        spawn_checkpoint_seam,
    } = handles;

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

    // Fog volumes — one entity per record. Runs after the caller's light-bridge
    // populate so the first fog entity-id lands after the light entities.
    {
        let mut registry = script_ctx.registry.borrow_mut();
        fog_volume_bridge.populate_from_level(&mut registry, &world.fog_volumes);
    }

    // Trigger volumes — one entity per record. Kept directly after fog so the
    // fog → trigger → mover entity-id order matches the pre-extraction windowed
    // install. The host-authoritative trigger system evaluates these each tick
    // (windowed / listen host); a headless run populates them but passes no
    // trigger context to `simulate_tick`, so they are inert there.
    {
        let mut registry = script_ctx.registry.borrow_mut();
        trigger_volume_bridge.populate_from_level(&mut registry, &world.trigger_volumes);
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
        emissive_volume_bridge.populate_from_level(
            &mut registry,
            &world.emissive.volumes,
            &flash_sources,
        );
    }

    // Kinematic movers. The caller commits the static collision world (built
    // and validated before any install mutation) ahead of this call.
    let mover_colliders = crate::runtime_movers::build_loaded_mover_colliders(world);
    let spawned_mover_entities = if !world.kinematic_geometry.movers.is_empty() {
        let mut registry = script_ctx.registry.borrow_mut();
        match crate::runtime_movers::spawn_loaded_kinematic_movers(
            &mut registry,
            world,
            mover_auto_close_ms,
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
    timings.record("bridges_populated");

    // Classname dispatch: partition player-start placements out (retained for the
    // caller), dispatch the remainder through built-in handlers. The handled set
    // feeds the data-archetype sweep below.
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
    let spawn_points = crate::scripting::builtins::player_spawn::spawn_set_for(
        &level_spawn_points,
        spawn_checkpoint.as_deref(),
        spawn_checkpoint_seam,
    );
    let builtin_handled = {
        let mut registry = script_ctx.registry.borrow_mut();
        let handled = apply_classname_dispatch(&map_entities, classname_dispatch, &mut registry);
        if !map_entities.is_empty() {
            log::info!(
                "[Loader] dispatched {total} map entities; {built_in} classname(s) handled by built-in handlers",
                built_in = handled.len(),
                total = map_entities.len(),
            );
        }
        handled
    };
    // Every member a script can ask for has spawned, and the script has not run.
    crate::startup::map_groups_install::install_map_groups(
        &mut script_ctx.registry.borrow_mut(),
        &world.assemblies,
        |table, position| match table {
            AssemblyTable::Lights => light_bridge.entity_for_map_index(position),
            AssemblyTable::MapEntities => None,
            AssemblyTable::FogVolumes => fog_volume_bridge.entity_for_map_index(position),
            AssemblyTable::Movers => spawned_mover_entities.get(position).copied(),
            AssemblyTable::Triggers => trigger_volume_bridge.entity_for_map_index(position),
            AssemblyTable::EmissiveVolumes => emissive_volume_bridge.entity_for_map_index(position),
        },
    );
    timings.record("classname_dispatch");

    // Data script runs once at level open. Errors surface as an empty manifest so
    // the level still loads; even levels without one compose against mod-global
    // reactions/crossings. Composed before progress/crossing subscriber rebuild;
    // progress membership itself is captured after the placement sweeps below.
    {
        let mut manifest = if let Some(data_script) = &world.data_script {
            script_runtime.run_data_script(data_script, content_root)
        } else {
            LevelManifest::default()
        };
        let mut level_references = FamilyReferences::default();
        if world.data_script.is_some() {
            manifest.reactions =
                validate_sequence_primitives(manifest.reactions, sequence_registry);
            for crossing in &manifest.crossings {
                level_references.note_crossing(crossing);
            }
            for reaction in &manifest.reactions {
                level_references.note_reaction(&reaction.descriptor);
            }
            for registered in &manifest.ui_trees {
                level_references.note_ui_tree(&registered.tree);
            }
        }
        // The level's `occupancy` references join the mod's before anything
        // binds them: the UI bind warning, crossings and accumulators below.
        // Every family reads 0 until the first authoritative tick writes it.
        occupancy_families.install_level(
            &level_references,
            &occupancy_volume_tags(&script_ctx.registry.borrow()),
            &mut script_ctx.slot_table.borrow_mut(),
        );
        if world.data_script.is_some() {
            // Register level-scope UI trees before the data-script VM context drops
            // and before the manifest is consumed by the data registry.
            postretro_scripting_core::ui::bind_diagnostics::warn_unknown_slot_binds(
                manifest.ui_trees.iter().map(|registered| &registered.tree),
                &script_ctx.slot_table.borrow(),
            );
            modal_stack.register_script_trees(
                std::mem::take(&mut manifest.ui_trees),
                postretro_ui::modal_stack::ScopeTier::Level,
            );
        }
        impact_policy_runtime
            .replace_level_events(std::mem::take(&mut manifest.events), active_level_tags);
        {
            let mut data_registry = script_ctx.data_registry.borrow_mut();
            // Retained before `populate_level_with_trigger_events` recomposes
            // the active set, so the level's player events join this
            // composition.
            data_registry.set_level_player_events(std::mem::take(&mut manifest.player_events));
            data_registry.level_npc_events = std::mem::take(&mut manifest.npc_events);
            data_registry.set_level_teleport_events(std::mem::take(&mut manifest.teleport_events));
            data_registry.set_level_seam_events(std::mem::take(&mut manifest.seam_events));
            data_registry.populate_level_with_trigger_events(
                manifest.reactions,
                manifest.crossings,
                manifest.trigger_events,
                manifest.trigger_pools,
                active_level_tags,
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
        crate::startup::reaction_validation::validate_reaction_bodies_pass_a(script_ctx);
        system_reaction_ir_bindings
            .borrow_mut()
            .rebuild(&script_ctx.data_registry.borrow(), script_ctx);
        crate::startup::reaction_validation::validate_trigger_coupled_pass_b(
            script_ctx,
            &system_reaction_ir_bindings.borrow(),
        );
        // CROSSING-CHANNEL INSTALL ORDER (E18): the detector must capture this
        // level's local slot defaults before any connected-client network baseline is
        // applied. A late join then observes the host's persistent state as one real
        // crossing instead of silently arming at the already-replicated value.
        // Network baseline application begins only after world install returns.
        // At install this drops the previous level's progress state only; see
        // `capture_progress_membership` before the `levelLoad` fire.
        rebuild_reaction_subscribers(
            progress_tracker,
            crossing_detector,
            script_ctx,
            SubscriberRebuild::LevelInstall,
        );
        slot_accumulator_bindings.rebuild(script_ctx);
    }
    // Bind after subscriber rebuild: `populate_level` has committed the final
    // composed reaction set, so tick dispatch never re-matches a name later.
    let mut trigger_bindings = build_trigger_bindings(
        script_ctx,
        command_diagnostics.clone(),
        spawn_context.clone(),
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
    timings.record("data_script");

    // Data-archetype sweep: materialize every matching map placement the built-in
    // dispatch did not handle, then spawn the boot pawn from the player starts.
    let descriptors = script_ctx.data_registry.borrow().entities.clone();
    // Read the baked navmesh agent params into an owned local BEFORE borrowing the
    // registry (dispatch borrows it mutably); `None` when the map has no navmesh —
    // the agent then falls back to an engine-default capsule and cannot path.
    let agent_params: Option<postretro_foundation::NavAgentParams> =
        nav_graph.map(|g| g.agent_params());
    // Mesh models of host-authoritative placements a connected client suppresses.
    // They never spawn a local `MeshComponent`, so the registry-driven model sweep
    // cannot see them; unioned into the mesh model list below so a host-replicated
    // remote entity is drawable. Empty off a connected client.
    let mut suppressed_host_replicated_models: Vec<String> = Vec::new();
    // Runtime net-slot materialization may select any movement descriptor on a
    // listen host, while a connected client receives the same set by snapshot.
    // Preload the whole category for every role; gameplay never uploads models.
    let movement_descriptor_models = movement_descriptor_mesh_models(&descriptors);
    // Replicated state schema must be role-invariant before the first snapshot is
    // validated. Resolve the authored player-health range from the shared map
    // placement + descriptor table, not from a role-specific materialized pawn: a
    // connected client intentionally suppresses its boot pawn.
    // Every spawn, not the active set: a client never knows the host's
    // checkpoint, and the replicated schema must match on both.
    crate::sim::install_descriptor_player_health_range(
        &mut script_ctx.slot_table.borrow_mut(),
        &level_spawn_points,
        &descriptors,
    );
    // Wieldable weapon instances have no MeshComponent of their own. Preload every
    // declared third- and first-person model so attachment/viewmodel changes never
    // trigger runtime model loads or leave a transient placeholder.
    let weapon_presentation_models = weapon_presentation_models(&descriptors);
    // Projectile meshes materialize only when a weapon fires, after the registry
    // sweep. Enroll every descriptor-owned body model in this install-time upload
    // so gameplay never reaches across the renderer boundary.
    let (projectile_presentation_models, _) = projectile_presentation_assets(&descriptors);
    // A loadout-only touchable wieldable loses its own MeshComponent when held,
    // but drop restores that descriptor mesh during gameplay. Preload the world
    // holder and attachments now; model upload remains renderer-owned.
    let touchable_wieldable_world_models = touchable_wieldable_world_models(&descriptors);
    let (first_spawn, first_player) = {
        let mut registry = script_ctx.registry.borrow_mut();
        let mut map_entities = map_entities;
        if suppress_host_replicated {
            // A connected client must not spawn local copies of host-authoritative
            // map entities. Filter before dispatch, while descriptor metadata is
            // available but live components do not exist yet.
            suppressed_host_replicated_models =
                suppressed_client_host_replicated_mesh_models(&map_entities, &descriptors);
            let kept = filter_out_client_host_replicated_placements(&map_entities, &descriptors);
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
            &descriptors,
            &builtin_handled,
            &mut registry,
            agent_params,
        );
        if !descriptor_handled.is_empty() {
            log::info!(
                "[Loader] dispatched {} map entities through descriptor archetypes",
                descriptor_handled.len(),
            );
        }

        // A connected client must NOT spawn a boot pawn (its authoritative pawn
        // arrives as a host-replicated baseline); single-player and the listen host
        // spawn exactly one, the first player's: a spawn point is a place, not a
        // pawn, and the host gives joiners the free ones.
        let first_player = if suppress_boot_pawn {
            log::info!("[Loader] connected client: deferring player spawn to host baseline");
            None
        } else if !spawn_points.is_empty() {
            spawn_from_player_starts_with_carried_loadout(
                &spawn_points,
                &descriptors,
                &mut registry,
                agent_params,
                local_carried_loadout.as_ref(),
            )
        } else {
            // A map with no spawn (often Quake's `info_player_start` written by
            // habit) would otherwise silently drop the player into the free-fly
            // camera, so it warns. A frontend backdrop is held at the menu pose and needs no
            // spawn, so it stays at info.
            if frontend_backdrop {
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
        let camera_spawn = first_player.map(|spawned| spawned.placement).or_else(|| {
            first_player_spawn_order(&spawn_points)
                .first()
                .map(|&(index, _)| index)
        });
        let first_spawn: Option<(Vec3, Vec3)> = camera_spawn.map(|index| {
            let spawn = &spawn_points[index];
            (
                standing_position(spawn, &descriptors, agent_params),
                spawn.angles,
            )
        });

        (first_spawn, first_player)
    };
    let spawner_diagnostics = {
        let mut registry = script_ctx.registry.borrow_mut();
        resolve_spawners_for_level(&mut registry, &descriptors, agent_params, &spawn_context)
    };
    if spawner_diagnostics.invalid_total() > 0 {
        log::warn!(
            "[Loader] {} entity_spawner placement(s) remain unresolved",
            spawner_diagnostics.invalid_total()
        );
    }
    // Trap weapons resolve once per install, against the same descriptors. A
    // host or single player also issues each `start_on_spawn` trap's start
    // here, before `levelLoad`, so it is the install's first trap request.
    {
        let mut registry = script_ctx.registry.borrow_mut();
        postretro_sim::traps::install::resolve_traps_for_level(
            &mut registry,
            &descriptors,
            !suppress_host_replicated,
        );
        // Every map placement now exists, so a trigger whose command reaches
        // no member carrying its tag can say so once.
        postretro_sim::trigger_direct_commands::warn_unaccepted_trigger_commands(&registry);
        // Attack pools arbitrate on the host only; a profile the mod does not
        // declare runs as `default` and says so once here.
        if !suppress_host_replicated {
            postretro_scripting_core::attack_budget_vocabulary::warn_undeclared_budget_profiles(
                &registry,
            );
        }
    }
    // Pool arming is host-only and occurs after every trigger/spawner binding
    // exists, but before `levelLoad` so level-load reactions can override it.
    // Connected clients retain their authored trigger state and an empty report.
    let trigger_pool_report = if suppress_host_replicated {
        TriggerPoolInstallReport::default()
    } else {
        let pools = script_ctx.data_registry.borrow().trigger_pools().to_vec();
        install_trigger_pools(
            &mut script_ctx.registry.borrow_mut(),
            &pools,
            trigger_pool_policy,
            &command_diagnostics,
            trigger_volume_bridge,
        )
    };
    // An `entity_spawner` itself has no mesh. Its resolved archetype can still
    // be the only reference to an enemy model in this level, on either the host
    // or a connected client (spawners survive the client AI-placement filter).
    // Feed those handles into the same install-time upload/clip-table sweep as
    // ordinary and client-suppressed placements; no runtime GPU upload exists.
    let spawner_models = {
        let registry = script_ctx.registry.borrow();
        resolved_spawner_mesh_models(&registry, &descriptors)
    };
    timings.record("archetype_sweep");

    // Mesh model sweep, CPU half. Runs AFTER both dispatch sweeps so it sees every
    // mesh entity. Reset the game-side tables, compute the distinct model list
    // (unioning models missing due to connected-client suppression), then the
    // injected sweep installs each one: the main-thread path parses each glTF
    // once and runs the renderer-coupled upload + clip-table build and the CPU
    // hit-zone build on those parses; a commit installs its bundle's prepared
    // products. Then the clip-index resolve and zone-multiplier cross-check,
    // still before `levelLoad`.
    mesh_clip_tables.clear();
    hit_zone_store.clear();
    // After the clear, so each table warning repeats once per level load and a
    // loadout weapon warned here stays quiet at its first wield.
    crate::scripting_systems::weapon_mounts::check_weapon_mount_tables(
        &descriptors,
        hit_zone_store,
    );
    let models = {
        let registry = script_ctx.registry.borrow();
        let mut models = crate::distinct_mesh_models(&registry);
        let mut seen: std::collections::HashSet<String> = models.iter().cloned().collect();
        for model in &suppressed_host_replicated_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &movement_descriptor_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &weapon_presentation_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &projectile_presentation_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &touchable_wieldable_world_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        for model in &spawner_models {
            if seen.insert(model.clone()) {
                models.push(model.clone());
            }
        }
        models
    };
    model_sweep.install_models(
        &models,
        content_root,
        mesh_clip_tables,
        hit_zone_store,
        timings,
    );
    // Against the loaded models only: the sweep above is what says which NPC
    // mount sockets, bakes and muzzles exist. Runs on a connected client too, so
    // both roles warn alike.
    postretro_sim::scripting::builtins::npc_mounts::check_npc_mount_models(
        &descriptors,
        hit_zone_store,
    );
    crate::resolve_mesh_entity_bindings(
        &mut script_ctx.registry.borrow_mut(),
        mesh_clip_tables,
        hit_zone_store,
    );
    crate::warn_unknown_zone_multipliers(
        &script_ctx.data_registry.borrow().entities,
        hit_zone_store,
    );
    timings.record("model_bindings");

    // Bind caller-owned session state after the archetype sweep has created
    // player pawns but before `levelLoad` can address their owner association.
    before_level_load(first_player);

    // PROGRESS MEMBERSHIP INSTALL ORDER: a `progress` counts the map-placed
    // entities carrying its tag at install. Descriptor NPCs materialize in the
    // archetype sweep above, after the data script composed the reaction set, so
    // the snapshot runs here — every placement exists, and nothing `levelLoad`
    // spawns can join. Reads only the entity and data registries; the crossing
    // detector already initialized above. `progress` is host-authoritative: a
    // connected client (host-replicated placements suppressed) captures nothing,
    // stays unsubscribed, and never warns.
    let progress_already_met = if suppress_host_replicated {
        Vec::new()
    } else {
        capture_progress_membership(progress_tracker, script_ctx)
    };
    // Line C's own mark for the capture, so `level_load_event` times the
    // `levelLoad` fire alone.
    timings.record("progress_membership");

    // Fire `levelLoad`. Headless fires it too so data-script reactions and
    // crossings compose identically; runs after the clip resolve so a
    // `setAnimationState` reaction sees concrete clip indices. This fire now
    // precedes the windowed light/sprite enrollment passes
    // (`absorb_dynamic_lights`, sprite-collection registration), which run after
    // this function returns — so a `levelLoad` reaction that spawns a dynamic
    // light or emitter is enrolled and renders (previously dropped). Intentional,
    // accepted improvement.
    // Capture the returned chained names (a `fire` step's target, or a fired
    // `Primitive`'s `on_complete`) and feed them into the deferred dispatcher —
    // previously discarded here, so a `fire` step in `levelLoad` dispatched
    // nothing. A `wait` step enrolls its tail and returns before this point.
    // Every machine fires `levelLoad` at its own install, for a level the host
    // started: its `wait` tails count on the host timeline. Its store writes
    // land here, at dispatch. On a connected client they meet the level's
    // local defaults: the network baseline applies after install returns.
    let level_load_chained = fire_named_event_with_sequences(
        "levelLoad",
        &script_ctx.data_registry.borrow(),
        sequence_registry,
        reaction_registry,
        system_registry,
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
            sequence_registry,
            reaction_registry,
            system_registry,
            script_ctx,
        );
    }
    // A threshold already met at capture (an `at` at or below zero) fires once,
    // after `levelLoad` — the install-time counterpart of a recompose's fire.
    if !progress_already_met.is_empty() {
        dispatch_deferred_named_events_with_sequences(
            progress_already_met.into_iter().map(|name| {
                (
                    name,
                    postretro_entities::FireOrigin::HostOnly(postretro_entities::FireSubject::None),
                )
            }),
            &script_ctx.data_registry.borrow(),
            sequence_registry,
            reaction_registry,
            system_registry,
            script_ctx,
        );
    }
    // `levelLoad` may itself fire a spawner reaction after the install sweep.
    // Its archetype's table already exists above; fill only the newly attached
    // meshes before the first render rather than rebuilding or uploading.
    let spawned_meshes = spawn_context.take_pending_mesh_clip_resolves();
    crate::resolve_mesh_entity_bindings_for_entities(
        &mut script_ctx.registry.borrow_mut(),
        mesh_clip_tables,
        hit_zone_store,
        spawned_meshes,
    );
    timings.record("level_load_event");

    let teleporter_bindings = postretro_sim::teleporter_system::TeleporterBindingTable::build(
        script_ctx,
        command_diagnostics.clone(),
        spawn_context.clone(),
    );
    let seam_bindings = postretro_sim::seam_system::SeamBindingTable::build(
        script_ctx,
        command_diagnostics.clone(),
        spawn_context.clone(),
    );
    WorldInstallProducts {
        teleporter_bindings,
        seam_bindings,
        mover_colliders,
        spawned_mover_entities,
        trigger_bindings,
        trigger_pool_report,
        mover_tick_states: crate::kinematic_mover::MoverTickStateTable::default(),
        first_spawn,
        spawn_points,
        level_spawn_points,
    }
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
