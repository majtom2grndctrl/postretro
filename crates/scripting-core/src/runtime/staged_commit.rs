// Validate and commit one completed staged manifest on the owning thread.
// See: context/lib/boot_sequence.md §6 (Hot reload)

#[cfg(debug_assertions)]
use postretro_foundation::asks::AskVocabulary;

use crate::ctx::ScriptCtx;
use crate::sequence::SequencedPrimitiveRegistry;
#[cfg(debug_assertions)]
use crate::slot_table::StoreDeclarationSet;
use crate::staged_manifest::StagedManifestBuildResult;
#[cfg(debug_assertions)]
use crate::staged_manifest::StagedManifestBuildStatus;
#[cfg(debug_assertions)]
use crate::ui::misplaced_asks::event_firings;

#[cfg(debug_assertions)]
use super::core::validate_live_faction_seed_compatibility;
#[cfg(debug_assertions)]
use super::data_script::follow_pawn_health_range_after_refresh;
#[cfg(debug_assertions)]
use super::types::ActiveModInitDependencies;
use super::types::{ScriptRuntime, StagedManifestCommitOutcome};
#[cfg(debug_assertions)]
use super::visual_deferral::defer_visual_asset_descriptor_refreshes;

impl ScriptRuntime {
    /// Commit a completed staged manifest result on the main thread.
    ///
    /// Latest successful results replace the descriptor registry snapshot,
    /// update the active dependency classifier, and apply the precomputed live
    /// refresh plan while the entity registry is mutably owned. Faction names
    /// and order stay fixed so live numeric indices never change identity;
    /// relationship overrides may still refresh. Stale, incompatible, or failed
    /// results preserve the previous committed snapshot.
    pub fn commit_staged_manifest_result(
        &mut self,
        result: &StagedManifestBuildResult,
        ctx: &ScriptCtx,
        sequence_registry: &SequencedPrimitiveRegistry,
    ) -> StagedManifestCommitOutcome {
        #[cfg(debug_assertions)]
        {
            let latest = self.latest_staged_manifest_generation();
            if latest != Some(result.generation) {
                log::info!(
                    "[Scripting] discarded stale staged mod-init generation {} (latest {:?})",
                    result.generation,
                    latest,
                );
                return StagedManifestCommitOutcome::DiscardedStale {
                    generation: result.generation,
                    latest_requested: latest,
                };
            }

            self.log_staged_manifest_diagnostics(result);

            let (
                mut next_descriptors,
                next_factions,
                next_entity_faction_names,
                next_maps,
                next_fluids,
                next_ghost_styles,
                next_default_weapon_placement,
                next_default_viewmodel_motion,
                next_default_npc_life_states,
                next_corpse_budget,
                next_global_npc_events,
                next_global_reactions,
                next_global_crossings,
                next_global_trigger_events,
                next_global_trigger_pools,
                next_global_player_events,
                next_store_declarations,
                next_dependencies,
                next_mod_identity,
                descriptor_label,
            ) = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => {
                    let dependencies = match ActiveModInitDependencies::from_dependencies(
                        &result.mod_root,
                        manifest.dependency_paths.iter(),
                    ) {
                        Ok(dependencies) => dependencies,
                        Err(err) => {
                            log::error!(
                                "[Scripting] staged mod-init generation {} rejected before commit: {err}",
                                result.generation,
                            );
                            return StagedManifestCommitOutcome::Rejected {
                                generation: result.generation,
                                reason: err,
                            };
                        }
                    };
                    (
                        manifest.entities.clone(),
                        manifest.factions.clone(),
                        manifest.entity_faction_names.clone(),
                        manifest.maps.clone(),
                        manifest.fluids.clone(),
                        manifest.ghost_styles.clone(),
                        manifest.default_weapon_placement.clone(),
                        manifest.default_viewmodel_motion,
                        manifest.default_npc_life_states.clone(),
                        manifest.corpse_budget,
                        manifest.npc_events.clone(),
                        manifest.reactions.clone(),
                        manifest.crossings.clone(),
                        manifest.trigger_events.clone(),
                        manifest.trigger_pools.clone(),
                        manifest.player_events.clone(),
                        manifest.store_declarations.clone(),
                        dependencies,
                        Some((manifest.id.clone(), manifest.version.clone())),
                        format!("mod `{}`", manifest.name),
                    )
                }
                StagedManifestBuildStatus::NoStartScript => {
                    let dependencies = match ActiveModInitDependencies::no_start_script(
                        &result.mod_root,
                    ) {
                        Ok(dependencies) => dependencies,
                        Err(err) => {
                            log::error!(
                                "[Scripting] staged mod-init generation {} rejected before commit: {err}",
                                result.generation,
                            );
                            return StagedManifestCommitOutcome::Rejected {
                                generation: result.generation,
                                reason: err,
                            };
                        }
                    };
                    (
                        Vec::new(),
                        crate::data_registry::FactionRegistry::default(),
                        Vec::new(),
                        Vec::new(),
                        crate::data_descriptors::FluidRegistry::default(),
                        crate::data_descriptors::GhostStyleRegistry::default(),
                        None,
                        None,
                        None,
                        None,
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        StoreDeclarationSet::default(),
                        dependencies,
                        None,
                        "debug no-start-script state".to_string(),
                    )
                }
                StagedManifestBuildStatus::Failed => {
                    log::error!(
                        "[Scripting] staged mod-init generation {} failed; keeping current descriptor registry",
                        result.generation,
                    );
                    return StagedManifestCommitOutcome::FailedBuild {
                        generation: result.generation,
                    };
                }
            };

            let faction_indices_stay_stable = {
                let data_registry = ctx.data_registry.borrow();
                data_registry.factions.descriptors() == next_factions.descriptors()
            };
            if !faction_indices_stay_stable {
                let reason = "staged faction registry change rejected: faction declarations must keep the committed names and order for the live session; restart the session to apply faction additions, removals, or reordering"
                    .to_string();
                log::error!(
                    "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                    result.generation,
                );
                return StagedManifestCommitOutcome::Rejected {
                    generation: result.generation,
                    reason,
                };
            }

            if let Err(reason) = super::types::resolve_entity_faction_indices(
                &next_factions,
                &mut next_descriptors,
                &next_entity_faction_names,
            ) {
                log::error!(
                    "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                    result.generation,
                );
                return StagedManifestCommitOutcome::Rejected {
                    generation: result.generation,
                    reason,
                };
            }

            // Dedup once up front (last-write-wins, matching startup's upsert)
            // so the warning fires a single time and both the refresh plan and
            // the registry replace observe the same deduped snapshot.
            let mut next_descriptors =
                crate::data_registry::DataRegistry::dedup_entity_type_snapshot(next_descriptors);
            // Intern before the refresh plan diffs the snapshot, so an
            // unchanged modal weapon compares equal and a refreshed one installs
            // its modes' numbers. Numbers only append, so a rejected reload
            // leaves at most an unused number.
            ctx.data_registry
                .borrow_mut()
                .stamp_attack_mode_numbers(&mut next_descriptors);
            let old_descriptors = ctx.data_registry.borrow().entities.clone();
            if let Err(reason) = validate_live_faction_seed_compatibility(
                &old_descriptors,
                &next_descriptors,
                &ctx.registry.borrow(),
            ) {
                log::error!(
                    "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                    result.generation,
                );
                return StagedManifestCommitOutcome::Rejected {
                    generation: result.generation,
                    reason,
                };
            }
            let next_global_reactions =
                crate::reaction_dispatch::validate_scoped_sequence_primitives(
                    next_global_reactions,
                    sequence_registry,
                );
            let store_plan = match ctx
                .slot_table
                .borrow()
                .plan_reconcile(&next_store_declarations)
            {
                Ok(plan) => plan,
                Err(error) => {
                    let reason = format!("state-store declarations rejected: {error}");
                    log::error!(
                        "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                        result.generation,
                    );
                    return StagedManifestCommitOutcome::Rejected {
                        generation: result.generation,
                        reason,
                    };
                }
            };
            let next_defense_for_validation = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.defense.clone(),
                _ => Default::default(),
            };
            let next_resources_for_validation = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.resources.clone(),
                _ => Default::default(),
            };
            let next_transactions = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.transactions.clone(),
                _ => Default::default(),
            };
            // Pair expressions read per-owner store values, which only meet the
            // descriptors here: bind them against the incoming schemas before
            // any registry or store change.
            if let Err(reason) = crate::ir_pair_validation::validate_assistable_expressions(
                &next_descriptors,
                &next_store_declarations,
                &ctx.slot_table.borrow(),
            )
            .and_then(|()| {
                crate::ir_layer_validation::validate_entity_scoped_expressions(
                    &next_descriptors,
                    &next_store_declarations,
                    &ctx.slot_table.borrow(),
                )
            })
            .and_then(|()| {
                crate::ir_layer_validation::validate_resource_and_give_expressions(
                    &next_resources_for_validation,
                    &next_transactions,
                    &next_defense_for_validation,
                    &next_descriptors,
                    next_default_npc_life_states.as_ref(),
                    &next_global_player_events,
                    &next_store_declarations,
                    &ctx.slot_table.borrow(),
                )
            }) {
                log::error!(
                    "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                    result.generation,
                );
                return StagedManifestCommitOutcome::Rejected {
                    generation: result.generation,
                    reason,
                };
            }
            let next_committed_store_slots =
                crate::store_identity::declaration_slot_names(&next_store_declarations);
            let next_committed_run_scoped_slots =
                crate::store_identity::run_scoped_slot_names(&next_store_declarations);
            // Keep identity in the same all-or-nothing commit gate as slot
            // reconciliation. In particular this runs before deferred mesh
            // snapshots, entity refresh, and every live registry mutation.
            let next_store_identity = if self.cfg.skip_identity_enforcement {
                None
            } else {
                match crate::store_identity::read_and_validate_attempt(
                    &result.mod_root,
                    &next_store_declarations,
                    &ctx.slot_table.borrow(),
                    self.store_identity.as_ref(),
                ) {
                    Ok(validated) => {
                        for warning in &validated.warnings {
                            log::warn!("[Scripting] {warning}");
                        }
                        Some(validated)
                    }
                    Err(error) => {
                        let reason = format!("state-store identity rejected: {error}");
                        log::error!(
                            "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                            result.generation,
                        );
                        return StagedManifestCommitOutcome::Rejected {
                            generation: result.generation,
                            reason,
                        };
                    }
                }
            };

            let incoming_descriptors = next_descriptors.clone();
            let deferred =
                defer_visual_asset_descriptor_refreshes(&old_descriptors, &mut next_descriptors);
            // Presentation retention can add removed descriptors. Before
            // changing deferred state, live components, or stores, judge the
            // next-level snapshot's life-state names and equipment declarations,
            // and the active union's life-state names and graph availability.
            if let Err(reason) = super::staged_preflight::validate_descriptor_snapshots(
                &old_descriptors,
                &incoming_descriptors,
                &next_descriptors,
            )
            .and_then(|()| {
                crate::data_descriptors::validate_life_state_name_limit(
                    &next_descriptors,
                    next_default_npc_life_states.as_ref(),
                )
                .map_err(|error| error.to_string())
            })
            .and_then(|()| {
                let StagedManifestBuildStatus::Built(manifest) = &result.status else {
                    return Ok(());
                };
                super::ask_checks::IncomingAsks {
                    registered: AskVocabulary {
                        transactions: &manifest.transactions,
                        requests: &manifest.player_requests,
                    },
                    trees: &manifest.ui_trees,
                    reactions: &manifest.reactions,
                    player_events: &manifest.player_events,
                }
                .check()?;
                let presses = crate::ui::press_rules::IncomingPresses {
                    trees: &manifest.ui_trees,
                    reactions: &manifest.reactions,
                    stores: &manifest.store_declarations,
                    firings: event_firings(
                        &manifest.trigger_events,
                        &manifest.player_events,
                        manifest.crossings.iter().map(|scoped| &scoped.crossing),
                        &manifest.npc_events,
                    ),
                };
                self.cfg
                    .press_faults
                    .judge(presses.fault(&ctx.data_registry.borrow(), &ctx.slot_table.borrow()))
            }) {
                log::error!(
                    "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                    result.generation,
                );
                return StagedManifestCommitOutcome::Rejected {
                    generation: result.generation,
                    reason,
                };
            }
            let mut refresh_plan = {
                let registry = ctx.registry.borrow();
                crate::refresh_plan::plan_descriptor_refresh(
                    &old_descriptors,
                    &next_descriptors,
                    &registry,
                )
            };
            if crate::group_resolution::group_commands_apply_here(ctx)
                && let Err(reason) = super::staged_preflight::plan_retained_crouch_support(
                    &next_descriptors,
                    &ctx.registry.borrow(),
                    &mut refresh_plan,
                )
            {
                log::error!(
                    "[Scripting] staged mod-init generation {} rejected before commit: {reason}",
                    result.generation,
                );
                return StagedManifestCommitOutcome::Rejected {
                    generation: result.generation,
                    reason,
                };
            }
            for diagnostic in &refresh_plan.diagnostics {
                log::debug!(
                    "[Scripting] descriptor refresh diagnostic for entity {} `{}`: {}",
                    diagnostic.entity,
                    diagnostic.descriptor,
                    diagnostic.message,
                );
            }

            let apply_summary = {
                let mut registry = ctx.registry.borrow_mut();
                match crate::refresh_plan::apply_descriptor_refresh_plan(
                    &refresh_plan,
                    &mut registry,
                ) {
                    Ok(summary) => summary,
                    Err(err) => {
                        let reason = err.to_string();
                        log::error!(
                            "[Scripting] staged mod-init generation {} refresh apply failed; keeping descriptor registry and dependency set active: {reason}",
                            result.generation,
                        );
                        return StagedManifestCommitOutcome::Rejected {
                            generation: result.generation,
                            reason,
                        };
                    }
                }
            };

            // Keep the authored next-level snapshot only after every preflight
            // and the live refresh have succeeded. A reverted reload
            // clears any older deferred snapshot. The next level install
            // judges its graphs as a load does and keeps the running
            // descriptors if they fail, so warn the author now.
            if deferred {
                let verdict = super::attack_availability::check_deferred_attack_availability(
                    &incoming_descriptors,
                );
                if let Err(reason) = verdict {
                    log::warn!(
                        "[Scripting] staged mod-init generation {} commits, but the next level load will keep the running descriptors instead of the deferred ones: {reason}",
                        result.generation,
                    );
                }
            }
            super::npc_reload_speed::warn_unused_reload_speeds(&incoming_descriptors);
            super::strike_attacks::warn_unread_strike_fields(&incoming_descriptors);
            self.deferred_mesh_descriptors = deferred.then_some(incoming_descriptors);
            ctx.slot_table.borrow_mut().apply_reconcile_plan(store_plan);
            if self.cfg.skip_identity_enforcement {
                self.store_identity = None;
            } else if let Some(validated) = next_store_identity {
                // A successful attempt that reads no ledger explicitly
                // discards the previous snapshot; persistence must not retain
                // an old durable mapping for live-but-undeclared slots.
                self.store_identity = validated.ledger;
            }
            self.committed_store_slots = next_committed_store_slots;
            self.committed_run_scoped_slots = next_committed_run_scoped_slots;

            // Hot-reload range-follow: if the refresh replaced the pawn's Health
            // component (e.g. an authored `max` edit), re-attach the
            // `player.health` slot range `[0, max]` from the now-applied
            // component. Idempotent — re-set unconditionally on any pawn-health
            // replace, no `max`-delta detection. The registry borrow_mut from
            // the apply step above has already dropped; this re-borrows the
            // registry (read) and the slot table (separate `RefCell`, write).
            follow_pawn_health_range_after_refresh(
                &refresh_plan,
                &next_descriptors,
                &ctx.registry.borrow(),
                &mut ctx.slot_table.borrow_mut(),
            );

            // Commit the defense vocabulary first: it replaces the layer slot
            // family and the registry copy whole, so a removed layer's slots go
            // with it before the descriptor snapshot below is applied.
            let next_defense = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.defense.clone(),
                _ => Default::default(),
            };
            crate::defense_vocabulary::commit_defense_vocabulary(ctx, next_defense);
            let next_attack_budgets = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.attack_budgets.clone(),
                _ => Default::default(),
            };
            crate::attack_budget_vocabulary::commit_attack_budgets(ctx, next_attack_budgets);
            let next_resources = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.resources.clone(),
                _ => Default::default(),
            };
            crate::resource_vocabulary::commit_resource_vocabulary(ctx, next_resources);
            let (next_particles, next_surfaces, next_impact_defaults) = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => (
                    manifest.particles.clone(),
                    manifest.surfaces.clone(),
                    manifest.impact_defaults.clone(),
                ),
                _ => Default::default(),
            };
            let (next_dropped_wieldables, next_item_spawns) = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => {
                    (manifest.dropped_wieldables, manifest.item_spawns)
                }
                _ => Default::default(),
            };
            let next_player_requests = match &result.status {
                StagedManifestBuildStatus::Built(manifest) => manifest.player_requests.clone(),
                _ => Default::default(),
            };
            let previous_life_state_names = ctx.data_registry.borrow().life_state_names.clone();
            // One mutable registry borrow commits the staged whole snapshot, so
            // a render frame cannot observe new descriptors without their
            // matching mod-global weapon-placement and motion defaults.
            {
                let mut data_registry = ctx.data_registry.borrow_mut();
                let mut faction_sentiment = ctx.faction_sentiment.borrow_mut();
                let mut friendly_fire = ctx.friendly_fire.borrow_mut();
                data_registry.default_npc_life_states = next_default_npc_life_states;
                data_registry.replace_entity_types(next_descriptors);
                data_registry.replace_factions(
                    next_factions,
                    &mut faction_sentiment,
                    &mut friendly_fire,
                );
                data_registry.replace_maps(next_maps);
                // Fluids may change freely across reloads; the binary
                // re-resolves the installed level's volumes against them.
                data_registry.replace_fluids(next_fluids);
                // Ghost styles likewise; the binary re-resolves the installed
                // level's ghost links against them.
                data_registry.replace_ghost_styles(next_ghost_styles);
                data_registry.replace_particles(next_particles);
                data_registry.replace_surfaces(next_surfaces);
                data_registry.replace_impact_defaults(next_impact_defaults);
                data_registry.set_default_weapon_placement(next_default_weapon_placement);
                data_registry.set_default_viewmodel_motion(next_default_viewmodel_motion);
                data_registry.corpse_budget = next_corpse_budget;
                data_registry.dropped_wieldables = next_dropped_wieldables;
                data_registry.item_spawns = next_item_spawns;
                data_registry.transactions = std::sync::Arc::new(next_transactions);
                data_registry.player_requests = std::sync::Arc::new(next_player_requests);
                data_registry.npc_events = next_global_npc_events;
                data_registry.replace_global_reactions(next_global_reactions);
                data_registry.replace_global_crossings(next_global_crossings);
                data_registry.replace_global_trigger_events(next_global_trigger_events);
                data_registry.replace_global_trigger_pools(next_global_trigger_pools);
                data_registry.replace_global_player_events(next_global_player_events);
            }
            crate::life_state_remap::remap_live_life_states(ctx, &previous_life_state_names);
            let dependency_count = next_dependencies.len();
            self.active_mod_init_dependencies = Some(next_dependencies);

            if let Some((id, version)) = next_mod_identity {
                // Manifest lanes normally atomically replace on a staged commit.
                // Identity joins `fonts` as the existing non-re-committed minority:
                // admission is terminal, so changing it would invalidate live
                // decisions with no recovery path. The compatibility digest is the
                // opposite case and must re-hash on each commit because parity can
                // demote and later re-promote a connection.
                match self.committed_mod_identity.as_ref() {
                    None => self.committed_mod_identity = Some((id, version)),
                    Some((committed_id, committed_version))
                        if committed_id != &id || committed_version != &version =>
                    {
                        log::warn!("[Scripting] mod identity is frozen");
                    }
                    Some(_) => {}
                }
            }
            log::info!(
                "[Scripting] committed staged mod-init generation {} for {descriptor_label}: {} descriptor(s), {} refresh action(s), {} dropped missing target(s), {} dependency candidate(s)",
                result.generation,
                ctx.data_registry.borrow().entities.len(),
                apply_summary.applied_actions,
                apply_summary.dropped_missing_targets,
                dependency_count,
            );
            self.committed_staged_generation = Some(result.generation);
            return StagedManifestCommitOutcome::Committed {
                generation: result.generation,
                descriptor_count: ctx.data_registry.borrow().entities.len(),
                applied_actions: apply_summary.applied_actions,
                dropped_missing_targets: apply_summary.dropped_missing_targets,
                changed_movement_entities: apply_summary.changed_movement_entities,
            };
        }
        #[cfg(not(debug_assertions))]
        {
            let _ = result;
            let _ = ctx;
            let _ = sequence_registry;
            StagedManifestCommitOutcome::ReleaseNoop
        }
    }
}
