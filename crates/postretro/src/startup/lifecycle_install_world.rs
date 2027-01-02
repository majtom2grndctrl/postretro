//! Level install's App-side world stages: the model sweep, and the passes that
//! bind and keep what the world stages built.
//! See: context/lib/boot_sequence.md §3

use super::lifecycle_commit_units::{EntityPass, StageProgress};
use super::lifecycle_model_sweep::{LevelModels, WindowedModelSweep};
use super::lifecycle_world_cpu::WorldInstallState;
use super::*;

/// Bind PRL member-light links only after the complete mover spawn result is
/// available. Its callers own both the map-light bridge and the mover spawn
/// result: the commit's stage and the headless driver. The world stages own no
/// bridge.
///
/// A failed all-or-nothing mover spawn leaves every member unbound. The next
/// level install builds a new bridge and registry, then calls this pass again;
/// raw entity ids never survive a reload.
pub(crate) fn resolve_carried_light_bindings_after_mover_spawn(
    geometry: &postretro_level_loader::KinematicGeometry,
    spawned_mover_entities: &[postretro_entities::EntityId],
    light_bridge: &crate::scripting_systems::light_bridge::LightBridge,
    registry: &mut postretro_entities::EntityRegistry,
) {
    use postretro_entities::components::light::{LightCarrier, LightComponent};

    // The spawner is all-or-nothing and returns ids order-aligned to mover
    // records. Never zip a partial result: that could bind a light to the
    // wrong mover after a load fault.
    let mover_entity_by_id = if spawned_mover_entities.len() == geometry.movers.len() {
        geometry
            .movers
            .iter()
            .zip(spawned_mover_entities.iter().copied())
            .map(|(mover, entity)| (mover.mover_id, entity))
            .collect::<std::collections::HashMap<_, _>>()
    } else {
        log::warn!(
            "[Loader] kinematic mover spawn count did not match level geometry; carried lights remain unbound"
        );
        std::collections::HashMap::new()
    };

    for mover in &geometry.movers {
        for member in &mover.carried_lights {
            let Some(&mover_entity) = mover_entity_by_id.get(&mover.mover_id) else {
                log::warn!(
                    "[Loader] carried AlphaLight {} could not bind: mover {} was not spawned",
                    member.alpha_light_index,
                    mover.mover_id,
                );
                continue;
            };
            let Some(light_entity) =
                light_bridge.entity_for_map_index(member.alpha_light_index as usize)
            else {
                log::warn!(
                    "[Loader] carried AlphaLight {} could not bind: map light entity is unavailable",
                    member.alpha_light_index,
                );
                continue;
            };
            let Ok(mut light) = registry
                .get_component::<LightComponent>(light_entity)
                .cloned()
            else {
                log::warn!(
                    "[Loader] carried AlphaLight {} could not bind: light component is unavailable",
                    member.alpha_light_index,
                );
                continue;
            };
            light.carrier = Some(LightCarrier {
                mover_entity,
                local_offset: member.local_offset,
            });
            if let Err(error) = registry.set_component(light_entity, light) {
                log::warn!(
                    "[Loader] carried AlphaLight {} could not bind: {error}",
                    member.alpha_light_index,
                );
            }
        }
    }
}

/// `world`'s ghost links over its spawned movers and entities, with their
/// styles bound. Runs after segment B, which spawns what the links bind.
pub(crate) fn install_level_ghost_links(
    world: &postretro_level_loader::LevelWorld,
    script_ctx: &postretro_entities::ScriptCtx,
) -> crate::ghost_links::GhostLinks {
    let mut links = crate::ghost_links::GhostLinks::install(world, &script_ctx.registry.borrow());
    let data_registry = script_ctx.data_registry.borrow();
    crate::ghost_links::warn_if_links_without_opt_ins(
        world.ghost_links.links.len(),
        links.ghosts_movers(),
        &data_registry,
    );
    links.bind_styles(world, &data_registry.ghost_styles);
    links
}

/// What a world stage borrows of `App`, for that stage alone: its handles, and
/// the renderer and log line C the model sweep also takes.
pub(super) struct WorldStageHost<'a> {
    pub(super) handles: WorldInstallHandles<'a>,
    pub(super) renderer: Option<&'a mut render::Renderer>,
    pub(super) timings: &'a mut StartupTimings,
}

/// What one install resolves once for all its world stages.
#[derive(Clone, Copy)]
pub(super) struct WorldInstallRole {
    /// A connected client: host-replicated placements and the boot pawn arrive
    /// from the host. `false` for single-player and a listen host.
    pub(super) suppress: bool,
    pub(super) trigger_pool_policy: TriggerPoolSeedPolicy,
}

impl App {
    pub(super) fn world_stage_host(&mut self, role: WorldInstallRole) -> WorldStageHost<'_> {
        let agent_params = self.level_agent_params();
        let played = !self.backdrop_installed && !role.suppress;
        let catalog_id = self.active_catalog_id().map(str::to_owned);
        let session = self
            .session
            .as_mut()
            .expect("session installed before level install");
        let scripting = &mut session.scripting;
        let run_memory = if played {
            let map = catalog_id.and_then(|id| session.saves.live_run().map(&id));
            Some(LevelMemory {
                touch_system: &mut session.touch_system,
                map,
                owner: session.saves.selected_character_id(),
            })
        } else {
            None
        };
        WorldStageHost {
            handles: WorldInstallHandles {
                npc_volumes: self.collision_world.npc_volumes(),
                world: self
                    .level
                    .as_ref()
                    .expect("the level is installed before its world stages"),
                script_ctx: &scripting.script_ctx,
                command_diagnostics: scripting.command_diagnostics.clone(),
                mover_auto_close_ms: scripting.mover_auto_close_ms,
                spawn_context: scripting.spawn_context.clone(),
                content_root: &self.content_root,
                active_level_tags: &self.active_level_tags,
                agent_params,
                light_bridge: &self.presentation.light_bridge,
                fog_volume_bridge: &mut self.presentation.fog_volume_bridge,
                emissive_volume_bridge: &mut self.presentation.emissive_volume_bridge,
                trigger_volume_bridge: &mut session.trigger_volume_bridge,
                classname_dispatch: &session.classname_dispatch,
                script_runtime: &scripting.script_runtime,
                sequence_registry: &scripting.sequence_registry,
                reaction_registry: &scripting.reaction_registry,
                system_registry: &scripting.system_registry,
                modal_stack: &mut session.modal_stack,
                progress_tracker: &mut session.progress_tracker,
                crossing_detector: &mut session.crossing_detector,
                slot_accumulator_bindings: &mut scripting.slot_accumulator_bindings,
                system_reaction_ir_bindings: &scripting.system_reaction_ir_bindings,
                impact_policy_runtime: &mut scripting.impact_policy_runtime,
                mesh_clip_tables: &mut session.mesh_clip_tables,
                hit_zone_store: &mut session.hit_zone_store,
                occupancy_families: &mut session.occupancy_families,
                trigger_pool_policy: role.trigger_pool_policy,
                suppress_host_replicated: role.suppress,
                suppress_boot_pawn: role.suppress,
                frontend_backdrop: self.backdrop_installed,
                seat_table: session.seat_table.as_mut(),
                spawn_checkpoint: session.saves.spawn_checkpoint(),
                spawn_checkpoint_seam: session.saves.spawn_checkpoint_is_seam(),
                run_memory,
            },
            renderer: self.renderer.as_mut(),
            timings: &mut self.level_timings,
        }
    }

    /// The model sweep over the level's models: a load's prepared products, or
    /// parsed and uploaded here on the oracle.
    pub(super) fn install_level_models(
        &mut self,
        role: WorldInstallRole,
        state: &WorldInstallState,
        prm_cache_root: &Path,
        source: &mut LevelModels,
    ) {
        let WorldStageHost {
            mut handles,
            renderer,
            timings,
        } = self.world_stage_host(role);
        super::lifecycle_world_models::install_sweep_models(
            &mut handles,
            state,
            timings,
            &mut WindowedModelSweep {
                renderer: renderer.expect("a level's models install with its renderer"),
                prm_cache_root,
                source,
            },
        );
    }

    /// After the first player's bind, so seat zero's respawn placement is the
    /// spawn its pawn actually took and respawn agrees with the join placement.
    /// The captured index also keeps the actual spawn when no seat records it.
    pub(super) fn publish_level_respawn_placements(&mut self, state: &WorldInstallState) {
        let session = self.level_session_mut();
        let script_ctx = &session.scripting.script_ctx;
        crate::respawn_placements::publish(
            script_ctx,
            &state.spawn_points,
            &script_ctx.data_registry.borrow().entities,
            session.seat_table.as_ref(),
            state.first_player.map(|spawned| spawned.placement),
        );
    }

    pub(super) fn bind_level_teleporters(&mut self) {
        let script_ctx = self.level_script_ctx();
        crate::runtime_teleporters::bind_loaded_teleporters(
            &mut self.collision_world.teleporters,
            &script_ctx.registry.borrow(),
        );
    }

    /// On a swap the tick loop has the mover table by now.
    pub(super) fn install_level_mover_navigation(&mut self, state: &mut WorldInstallState) {
        let script_ctx = self.level_script_ctx();
        let movers = if state.movers_kept {
            &mut self.kinematic_mover_tick_states
        } else {
            &mut state.mover_tick_states
        };
        if let Some(graph) = self.nav_graph.as_mut() {
            postretro_sim::nav::install_mover_records(graph, &script_ctx.registry.borrow(), movers);
        }
    }

    pub(super) fn install_level_ghost_links(&mut self) {
        let script_ctx = self.level_script_ctx();
        self.presentation.ghost_links = install_level_ghost_links(
            self.level
                .as_ref()
                .expect("level installed before ghost links bind"),
            &script_ctx,
        );
    }

    /// Lights are installed before movers. This synchronous pass is the only
    /// windowed binding funnel, so it runs before the first
    /// `LightBridge::update` on both initial loads and later reloads.
    pub(super) fn bind_level_carried_lights(&mut self, state: &WorldInstallState) {
        let (Some(level), Some(session)) = (self.level.as_ref(), self.session.as_ref()) else {
            return;
        };
        resolve_carried_light_bindings_after_mover_spawn(
            &level.kinematic_geometry,
            &state.spawned_mover_entities,
            &self.presentation.light_bridge,
            &mut session.scripting.script_ctx.registry.borrow_mut(),
        );
    }

    /// What the first tick reads of the world stages' results. The spawn points
    /// serve the host's runtime seat-accept path: each accepted client's
    /// descriptor pawn materializes from them later.
    pub(super) fn keep_level_install_state(&mut self, state: &mut WorldInstallState) {
        self.kinematic_mover_tick_states = std::mem::take(&mut state.mover_tick_states);
        state.movers_kept = true;
        self.host_spawn_points = std::mem::take(&mut state.spawn_points);
        self.level_spawn_points = std::mem::take(&mut state.level_spawn_points);
    }

    /// The tables the level's own triggers, teleporters and seams dispatch
    /// through: until the tick loop has them, none of its reactions fires.
    pub(super) fn keep_level_bindings(&mut self, state: &mut WorldInstallState) {
        self.trigger_bindings = std::mem::take(&mut state.trigger_bindings);
        self.teleporter_bindings = std::mem::take(&mut state.teleporter_bindings);
        self.seam_bindings = std::mem::take(&mut state.seam_bindings);
        self.item_points = std::mem::take(&mut state.item_points);
        self.trigger_pool_report = std::mem::take(&mut state.trigger_pool_report);
    }

    /// The boot pawn exists before the regular host snapshot cadence (and in
    /// single-player there is no `WeaponOwners` table at all), so establish its
    /// shadow-only third-person weapon prop at install time. The model sweep has
    /// built both CPU tables; resolve only this changed pawn through the standard
    /// socket-binding path.
    pub(super) fn attach_local_pawn_weapon(&mut self) {
        let session = self.level_session_mut();
        let script_ctx = &session.scripting.script_ctx;
        let mut registry = script_ctx.registry.borrow_mut();
        let Some(pawn) = registry.local_player_pawn() else {
            return;
        };
        crate::weapon_mount_sync::mount_held_weapons(
            &mut registry,
            &[pawn],
            &script_ctx.data_registry.borrow().entities,
            &session.mesh_clip_tables,
            &session.hit_zone_store,
        );
    }

    /// Register host-authoritative map entities, then PRL-loaded movers,
    /// teleporters and ghost links, for outbound replication. A no-op off a
    /// listen host. Each registers only what is not registered yet, so a second
    /// pass numbers new entities alone.
    pub(super) fn host_register_level(&mut self) {
        self.host_register_descriptor_entities_after_install();
        self.host_register_loaded_movers_after_install();
    }

    /// [`Self::host_register_level`] a unit at a time: the next descriptor
    /// entity, the movers and links with the last. `registered` counts them for
    /// the pass's log line.
    pub(super) fn host_register_level_unit(
        &mut self,
        pass: &mut EntityPass,
        registered: &mut usize,
    ) -> StageProgress {
        use crate::netcode;

        let script_ctx = self.level_script_ctx();
        let Some(netcode::NetEndpoint::Host {
            allocator,
            replicable,
            descriptor_entities,
            ..
        }) = self.level_session_mut().net_endpoint.as_mut()
        else {
            // No longer a host part-way: nothing is left to register.
            *pass = EntityPass::default();
            return StageProgress::Done;
        };
        let registry = script_ctx.registry.borrow();
        let (entity, progress) = pass.next(|| {
            netcode::host_forget_stale_descriptor_entities(
                &registry,
                allocator,
                replicable,
                descriptor_entities,
            );
            registry
                .iter_with_kind(postretro_entities::ComponentKind::DescriptorProvenance)
                .map(|(id, _)| id)
                .collect()
        });
        if let Some(entity) = entity
            && netcode::host_register_descriptor_entity(
                &registry,
                allocator,
                replicable,
                descriptor_entities,
                &mut script_ctx.presentation_overrides.borrow_mut(),
                entity,
            )
        {
            *registered += 1;
        }
        if progress == StageProgress::Done {
            netcode::log_registered_descriptor_entities(std::mem::take(registered));
            drop(registry);
            self.host_register_loaded_movers_after_install();
        }
        progress
    }

    /// Enroll descriptor lights and start install-time animations at the script
    /// clock of this frame, which draws them at their beginning: zero behind a
    /// loading screen, the running clock on a swap.
    pub(super) fn start_level_animations(&mut self) {
        let script_ctx = self.level_script_ctx();
        start_installed_presentation_animations(
            &script_ctx.registry.borrow(),
            script_ctx.presentation_script_time.get(),
            &mut self.presentation.light_bridge,
            &mut self.presentation.fog_volume_bridge,
            &mut self.presentation.emissive_volume_bridge,
        );
    }

    fn level_script_ctx(&mut self) -> postretro_entities::ScriptCtx {
        self.level_session_mut().scripting.script_ctx.clone()
    }
}
