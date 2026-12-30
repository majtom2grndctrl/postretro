//! Network-parity and level-unload lifecycle operations.

use glam::Vec3;

use crate::App;
use crate::app::level_retirement::RetiredLevel;
use crate::camera::Camera;
use crate::frame_timing::InterpolableState;
use crate::session::level_streaming::LevelStreaming;
use crate::startup::commit_edge::LevelEntry;
use crate::startup::{BootState, LevelSource};
use crate::trigger_bindings::TriggerBindingTable;
use crate::trigger_pools::TriggerPoolInstallReport;

impl App {
    /// Install the immutable admission identity and current mod-parity digest on
    /// an already-constructed endpoint. This is deliberately a no-op for
    /// single-player, keeping hash work out of the ordinary boot path.
    pub(crate) fn install_network_mod_content(&mut self) {
        let Some(session) = self.session.as_ref() else {
            return;
        };
        if session.net_endpoint.is_none() {
            return;
        }
        let identity = session
            .scripting
            .script_runtime
            .committed_mod_identity()
            .map(|(id, version)| (id.to_owned(), version.to_owned()));
        let digest = {
            let registry = session.scripting.script_ctx.data_registry.borrow();
            crate::mod_digest::mod_compatibility_digest_from_registry(&registry)
        };
        if let Some(endpoint) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        {
            if let Some((id, version)) = identity {
                endpoint.set_mod_identity(id, version);
            }
            endpoint.set_mod_digest(digest);
        }
        self.refresh_host_tuning();
    }

    /// Re-resolve participating pawns after a committed manifest changes. The
    /// retained payload map makes this cheap on reloads that did not alter movement
    /// or live wieldable tuning.
    fn refresh_host_tuning(&mut self) {
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let (descriptors, default_weapon_placement, life_state_names, life_state_table_revision) = {
            let registry = session.scripting.script_ctx.data_registry.borrow();
            (
                registry.entities.clone(),
                registry.default_weapon_placement.clone(),
                registry.life_state_names.clone(),
                registry.life_state_table_revision,
            )
        };
        let environment = crate::netcode::host_environment_tuning(&session.scripting.script_ctx);
        let registry = session.scripting.script_ctx.registry.borrow();
        let Some(crate::netcode::NetEndpoint::Host {
            server,
            tick,
            slot_pawns,
            last_sent_tuning,
            ..
        }) = session.net_endpoint.as_mut()
        else {
            return;
        };
        crate::netcode::host_resend_changed_tuning(
            server,
            slot_pawns,
            last_sent_tuning,
            &registry,
            &descriptors,
            default_weapon_placement.as_ref(),
            &environment,
            &life_state_names,
            life_state_table_revision,
            *tick,
        );
    }

    pub(crate) fn clear_surface_lifetime_level_state(&mut self) {
        self.ai_runtime.cancel_weapon_activations();
        // Refreshing attack-turn counts and running attack pools name this
        // level's entities; none carries into the next install.
        self.ai_runtime.clear_level_state();
        // Fog-, emissive- and trigger-volume entities live in the script registry;
        // clearing their bridge id tables and trigger state prevents stale
        // slots or bindings if a future surface re-creation re-runs
        // `populate_from_level`. Model glows go too: the next install restarts
        // the animation clock, which would leave their start times in the
        // future. So do weapon clips, the poses they fade out of and what drew
        // them, which index this level's models. Install replaces
        // collision_world by assignment, so its reset here serves Frontend and
        // suspend: no collision persists without a level.
        // Particles name their collections as this level registered them, and
        // the renderer that holds the art goes with the surface.
        self.presentation.particle_render.reset_for_level();
        self.presentation.emitter_bridge.clear();
        self.presentation.particle_pool.clear();
        self.presentation.impact_particle_requests.clear();
        // Called both from `unload_level` (session installed) and the suspend
        // path (session may be absent if suspend arrives pre-install), so the
        // session-owned state clears are guarded — a no-op with no session yet.
        if let Some(session) = self.session.as_mut() {
            postretro_sim::weapon::execution::cancel_weapon_activations(
                &mut session.scripting.script_ctx.registry.borrow_mut(),
            );
            session.scripting.command_diagnostics.clear();
            session.scripting.auto_close_timers.clear();
            session.scripting.spawn_context.clear();
            session.scripting.slot_accumulator_bindings.clear();
            // Timed-reaction instances hold level-A `EntityId`s and a snapshot of a
            // body; a level change / suspend must not carry them into level B. This
            // is also the suspend path (session may be present), so a suspend
            // mid-wait drops parked instances with a `warn!` naming the count
            // (O38, O39).
            session.scripting.scheduler.clear();
            let clip_mark_skips = &session.scripting.script_ctx.clip_mark_skips;
            clip_mark_skips.borrow_mut().clear();
            session.scripting.impact_policy_runtime.clear_level_events();
            session.trigger_volume_bridge.clear();
            session.trigger_system.clear();
            session.touch_system.clear();
            // The selection holder shares the gameplay input latch's clear path.
            // Surface-level teardown includes level unload, so no cursor, dwell,
            // last-slot memory, or unconsumed declaration can reach the next level.
            session.gameplay_input_latch.clear();
            session
                .scripting
                .player_hud_state
                .set_pending_weapon_slot(None);
        }
        self.collision_world.clear();
        self.kinematic_mover_colliders.clear();
        self.kinematic_mover_tick_states.clear();
        self.mover_yaw_carry_ground = postretro_foundation::GroundRef::Airborne;
        self.presentation.fog_volume_bridge.clear();
        self.presentation.emissive_volume_bridge.clear();
        self.presentation.model_glow.clear();
        self.presentation.forget_fades();
        self.presentation.mesh_render.clear();
        self.presentation.weapon_actions.clear_level();
        self.presentation.kinematic_mover_render.clear();
        self.presentation.fluid_surface_render.clear();
        self.presentation.planar_render.clear();
        self.trigger_bindings = TriggerBindingTable::default();
        self.teleporter_bindings = Default::default();
        self.seam_stage = Default::default();
        self.eye_cells = Default::default();
        self.seam_transition = Default::default();
        self.seam_bindings = Default::default();
        self.presentation.ghost_links = Default::default();
        self.presentation.sky_controls = Default::default();
        self.presentation.surfaces = Default::default();
        #[cfg(all(debug_assertions, feature = "dev-tools"))]
        {
            self.sky_preview = None;
        }
        self.presentation.ghost_render.clear();
        self.presentation.mover_ghost_render.clear();
        self.presentation.billboard_ghost_render.clear();
        self.player_events = Default::default();
        self.trigger_pool_report = TriggerPoolInstallReport::default();
        self.client_fire_resolutions.clear();
        self.client_predicted_shots.clear();
        self.client_weapon.clear();
        self.active_slot_resync.reset();
        self.observer_weapon_cues.clear();
        self.client_reload_edges = Default::default();
        self.client_overheat_edges = Default::default();
    }

    /// Unload the active level without dropping renderer/window ownership.
    ///
    /// | Cleared on unload | Kept across unload |
    /// |---|---|
    /// | `self.level` (LevelWorld) | renderer device/queue, window |
    /// | per-level GPU resources (textures, geometry) | `script_ctx`, `ScriptRuntime` |
    /// | light bridge, fog bridge, sky controls, trigger-volume bridge, trigger system, trigger bindings, collision world | slot table (engine-global; unload only zeroes the session counts and rows and drops level-only `occupancy` families) |
    /// | level sounds (world-anchored voices fade out), sprite collections, `emitter_bridge`, `mesh_render`, `fade_poses`, `weapon_actions`, `model_glow`, `mesh_clip_tables`, `hit_zone_store`, seat pawn bindings | entity-type registry (`data_registry.entities`), mod map catalog (`data_registry.maps`), carried per-seat health and inventory |
    /// | `data_registry` reactions + crossings, accumulator bindings, presentation cells | persisted-state save path |
    /// | level-scope UI trees (`modal_stack` `ScopeTier::Level`) | |
    /// | session player counts and rows (read 0 / absent), the host's recorded seat statuses, the level's `occupancy` references (every remaining family reads 0) | the mod's `occupancy` references, and on a swap what they read |
    /// | progress tracker, death-event carryover, world presentation intake/pool/fact tracking, active wieldable, client weapon prediction state, camera pose | |
    /// | the level's streaming load: its SH, lightmap and probe sessions, routes and manifests | the streaming threads (read issuer, decode pool) and the play drain cap override; a load beside the level |
    /// | level parity, published level identity, this peer's reveal | |
    /// | the active loading screen, undispatched system commands | |
    /// | respawn requests and placements, carried life-state names (held seats too) | the bound assist pair table (built from the descriptor set, not level state; rebound at install) |
    /// | assist progress, latches, row-6 records, last-pass pair values, stored per-pawn life states | |
    pub(crate) fn unload_level(&mut self) {
        self.unload_level_crossing(None);
    }

    /// Unload, harvesting seam arrivals first when `seam` names the crossing
    /// a seam load carries (`boot_sequence.md` §4).
    pub(crate) fn unload_level_crossing(&mut self, seam: Option<&str>) {
        self.release_level(seam, LevelEntry::LoadingScreen);
    }

    /// The one unload. `next` is how the players enter what follows it: a swap
    /// keeps the clocks, and leaves what the level only held to be freed off
    /// its frame. All the level did stops here either way.
    pub(super) fn release_level(&mut self, seam: Option<&str>, next: LevelEntry) {
        let unload_started = std::time::Instant::now();
        // A frontend backdrop's pawn is never harvested: seat 0 carries the
        // selected character outside play, not the backdrop's pawn.
        let harvest = !std::mem::take(&mut self.backdrop_installed);
        // Before the net reset replaces the command queues and before any
        // pawn despawns: the crossing reads poses, motion and facing.
        self.harvest_seam_crossing(seam, harvest);
        if next == LevelEntry::LoadingScreen {
            self.leave_sky_controls_to_crossing();
        }
        // A level part-way through its swap goes as a whole one does.
        self.abandon_level_swap("unload");
        self.cpu_timer.level_changed();
        self.clear_net_level_parity();
        // `net_endpoint` and `audio` are session-owned; reset/release them through
        // the session borrow.
        if let Some(session) = self.session.as_mut() {
            if let Some(endpoint) = session.net_endpoint.as_mut() {
                endpoint.reset_level_scoped_client_state(
                    &mut session.scripting.script_ctx.registry.borrow_mut(),
                );
            }
            // No assist hold carries into the next level.
            self.client_assist.reset();
            if let Some(audio) = session.audio.as_mut() {
                // No world-anchored sound outlives its level or follows an
                // entity id into the next one (`audio.md` §5).
                audio.fade_out_positional();
                audio.release_level_sounds();
            }
        }

        let set = self
            .renderer
            .as_mut()
            .and_then(|renderer| renderer.take_level_resources());
        // The level's streaming load ends with it: its sessions, manifests and
        // retained file go now, not at the next install. A load beside it, and
        // the threads both read through, stay.
        if let Some(session) = self.session.as_mut()
            && let Some(set) = session.streaming.running().map(LevelStreaming::set)
        {
            session.streaming.release(set);
        }
        self.release_committing_set();
        if let Some(session) = self.session.as_mut() {
            crate::respawn_placements::clear_for_level_unload(&session.scripting.script_ctx);
            // Assist progress is level-scoped; the bound pair table survives
            // until the next install rebinds it.
            session.assist_state.clear_for_level_unload();
            session
                .scripting
                .script_ctx
                .pending_teleporter_mutations
                .borrow_mut()
                .clear();
            session
                .scripting
                .script_ctx
                .pending_ghost_link_commands
                .borrow_mut()
                .clear();
            session
                .scripting
                .script_ctx
                .pending_seam_mutations
                .borrow_mut()
                .clear();
        }

        let retired = RetiredLevel {
            set,
            world: self.level.take(),
            world_row: self.level_data_row.take(),
            collision: std::mem::take(&mut self.collision_world),
            mover_colliders: std::mem::take(&mut self.kinematic_mover_colliders),
            navigation: self.nav_graph.take(),
        };
        self.pending_teleport_sounds.clear();
        // `setGhostAudio` fields are level-scoped: the bus returns to the
        // manifest profile with the level.
        self.drop_script_ghost_audio();
        self.clear_surface_lifetime_level_state();
        self.npc_scheduler = None;
        // No volume of this level may resolve after it unloads; the next install
        // supplies its own set.
        self.environment_volumes = postretro_collision::EnvironmentVolumes::empty();
        // Nor may its surfaces' drift.
        self.fluid_surface_drift.clear();
        // Nor may its fluid tint or muffle.
        self.clear_fluid_eye_presentation();
        // The registry is cleared below, retiring the chase agent's entity slot;
        // drop the handle so a stale id is never re-targeted after unload.
        #[cfg(feature = "dev-tools")]
        {
            self.debug_chase_agent = None;
            self.blocking_volume_outlines.clear();
        }
        self.presentation.light_bridge.clear();

        if let Some(session) = self.session.as_mut() {
            session
                .scripting
                .script_ctx
                .presentation_overrides
                .borrow_mut()
                .clear();
            session.mesh_clip_tables.clear();
            session.hit_zone_store.clear();
            session.progress_tracker.clear();
            session.pending_death_events.clear();
            session.crossing_detector.clear();
            // Every role: no player counts survive their level.
            session.session_players.end_level(
                session.seat_table.as_mut(),
                &mut session.scripting.script_ctx.slot_table.borrow_mut(),
            );
            // The level's `occupancy` references go with it; the mod's stay
            // until the next install's first tick writes them, reading 0 or, on
            // a swap, what they read.
            {
                let slots = &mut session.scripting.script_ctx.slot_table.borrow_mut();
                match next {
                    LevelEntry::LoadingScreen => session.occupancy_families.unload_level(slots),
                    LevelEntry::SeamSwap => session.occupancy_families.swap_level_out(slots),
                }
            }
            session
                .scripting
                .script_ctx
                .data_registry
                .borrow_mut()
                .clear();
            {
                // Carries health and inventory. The state names it records are
                // discarded by the unload clear below; the next level enters
                // `initial`.
                let registry = session.scripting.script_ctx.registry.borrow();
                if harvest && let Some(seats) = session.seat_table.as_mut() {
                    seats.harvest_bound_pawns(
                        &registry,
                        &session
                            .scripting
                            .script_ctx
                            .data_registry
                            .borrow()
                            .life_state_names,
                    );
                }
            }
            {
                let mut registry = session.scripting.script_ctx.registry.borrow_mut();
                registry.clear_for_level_unload();
                if let Some(seats) = session.seat_table.as_mut() {
                    seats.clear_pawn_bindings_for_level_unload(&mut registry);
                }
            }
            // The clips that timed strikes went with the level's models.
            postretro_sim::sim::strike_timings::install_strike_timings(
                &session.scripting.script_ctx,
                None,
            );
            session.presentation_pool.clear_world_instances();
            session.client_overlay_facts.clear();
            session.host_overlay_fact_tracker.clear();
            session.presentation_cells.clear();
            session
                .modal_stack
                .clear_script_tree_tier(postretro_ui::modal_stack::ScopeTier::Level);
        }
        // Recorded spawn poses are level-scoped, like the placement
        // assignments the unload clear above dropped.
        self.spawn_poses.clear_for_level_unload();
        self.active_level_tags.clear();
        self.active_level_source = None;
        self.active_level_host_named = false;
        self.level_stopped_by_session_end = false;

        self.pending_level_log = false;
        self.end_loading_screen();
        self.discard_level_system_commands();
        self.camera = Camera::new(Vec3::ZERO, 0.0, 0.0);
        self.frame_timing
            .push_state(InterpolableState::new(Vec3::ZERO));
        if next.restarts_clocks() {
            self.restart_presentation_clocks();
        }
        self.boot_state = BootState::Frontend;
        match next {
            LevelEntry::LoadingScreen => drop(retired),
            LevelEntry::SeamSwap => self.stage_retirements.push_level(retired),
        }
        // Unload runs before `begin_level_load` resets `level_timings`, so
        // line C never carries it; this line and its `unload` event are its
        // only record.
        let unload_time = unload_started.elapsed();
        log::info!(
            "[Startup] unload_level={:.1}ms",
            unload_time.as_secs_f64() * 1000.0
        );
        crate::startup::timing_events::emit_unload(unload_time);
    }

    /// Forget the level named on a still-live endpoint. Unload and platform
    /// suspend reach this helper so neither leaves peers participating against
    /// a torn-down world, and a cancelled load so none can join on its level.
    pub(crate) fn clear_net_level_parity(&mut self) {
        self.published_level_identity = None;
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let Some(endpoint) = session.net_endpoint.as_mut() else {
            return;
        };
        endpoint.set_level_parity(None);
        endpoint.set_relevel_catalog_id(None);
        // Retract this peer's reveal with its parity: a host's own reveal is
        // cleared here at unload and at suspend (a resumed install runs no
        // unload), and a client sends `Revealed(None)`.
        endpoint.set_revealed_level(None);
        endpoint.reset_level_scoped_host_state();
    }

    /// Drop system commands the outgoing level queued and never dispatched.
    /// Install's `levelLoad` store writes (`setState`, `addSlot`, text edits)
    /// already landed at install; its queued commands (presentation, UI trees,
    /// level verbs, sentiment, the ghost bus) dispatch later on the commit
    /// frame. The queue is normally empty here, since the frame loop
    /// dispatches it every frame. That ordering is not checked: a command queued after
    /// the last dispatch is dropped with the rest, never replayed into the
    /// next level.
    pub(crate) fn discard_pending_system_commands(&mut self) {
        self.discard_level_slider_writes();
        if let Some(session) = self.session.as_ref() {
            session.scripting.script_ctx.system_commands.discard_all();
        }
    }

    /// [`Self::discard_pending_system_commands`] at a level unload, keeping
    /// any queued `hostSession` or `joinSession` while the frontend menu is
    /// up: a press made there belongs to the next session, not the level
    /// leaving. A session end that lands in the frame its reaction fired stops
    /// that frame before the drain, so the press meets this unload still
    /// queued. Without the menu, the unload leads to a played level, where the
    /// press would only be refused, so it goes with the rest.
    fn discard_level_system_commands(&mut self) {
        self.discard_level_slider_writes();
        let keep_presses = self.frontend_menu_is_present();
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let queue = &session.scripting.script_ctx.system_commands;
        for (_, command) in queue.take_ordered() {
            if keep_presses
                && matches!(
                    command,
                    postretro_entities::SystemReactionCommand::HostSession { .. }
                        | postretro_entities::SystemReactionCommand::JoinSession { .. }
                )
            {
                queue.push(command);
            }
        }
    }

    /// Drop slider writes a frame queued and never drained, or they would land in
    /// the store the next level starts from. The player's own `options.*` working
    /// copies are no level's, so those still apply.
    fn discard_level_slider_writes(&mut self) {
        if let Some(session) = self.session.as_mut() {
            session
                .pending_slider_writes
                .retain(|write| write.slot().starts_with("options."));
        }
    }

    /// The host level life of the installed level: the life of the last
    /// relevel naming it, when that relevel loaded it (a host-named install).
    /// `None` on an uncatalogued level, and on a level the client loaded of
    /// its own accord, such as its frontend backdrop, even when its id is the
    /// host's last-named level: a backdrop never serves as the host's level,
    /// so its reveal never promotes. With the published identity, it names
    /// the install a reveal declares and a spawn-pose hint must match.
    pub(crate) fn followed_level_life(&self) -> Option<u64> {
        self.relevel_life_of(
            self.active_level_host_named,
            self.active_level_source.as_ref(),
        )
    }

    /// [`Self::followed_level_life`] of any level: one loaded from `source`,
    /// `host_named` or not, installed or only loaded.
    pub(in crate::startup) fn relevel_life_of(
        &self,
        host_named: bool,
        source: Option<&LevelSource>,
    ) -> Option<u64> {
        if !host_named {
            return None;
        }
        match (source, &self.last_relevel) {
            (Some(LevelSource::Catalog(level)), Some((id, life))) if level == id => Some(*life),
            _ => None,
        }
    }

    /// The commit edge's net half: publish that this peer has revealed the
    /// installed level. A host records its own reveal, which may promote
    /// revealed, parity-matched clients; the world poll later this frame
    /// consumes that promotion and spawns their pawns. A client declares
    /// its reveal to the host, naming the host level life it followed when
    /// the host's relevel loaded the installed map. A timed-out settle
    /// publishes the same.
    pub(crate) fn publish_net_reveal(&mut self) {
        // The identity published as parity, so the two match by
        // construction.
        let Some(identity) = self.published_level_identity.clone() else {
            return;
        };
        let level_life = self.followed_level_life();
        let Some(endpoint) = self
            .session
            .as_mut()
            .and_then(|session| session.net_endpoint.as_mut())
        else {
            return;
        };
        endpoint.set_revealed_level(Some(postretro_net::wire::RevealedLevel::new(
            identity, level_life,
        )));
    }
}
