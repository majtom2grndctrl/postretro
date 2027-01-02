//! Network-parity and level-unload lifecycle operations.

use crate::App;
use crate::app::level_retirement::RetiredLevel;
use crate::startup::commit_edge::LevelEntry;
use crate::startup::unload_table::Leaving;
use crate::startup::{BootState, LevelSource};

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

    /// Unload the active level without dropping renderer/window ownership. What
    /// goes is [the unload table](super::super::unload_table)'s to say. What it
    /// leaves is the engine's or the mod's: the renderer's device and window, the
    /// script runtime, entity types and the map catalog, the slot table with its
    /// saved state, and what each seat carries.
    pub(crate) fn unload_level(&mut self) {
        self.unload_level_crossing(None);
    }

    /// Unload, harvesting seam arrivals first when `seam` names the crossing
    /// a seam load carries (`boot_sequence.md` §4).
    pub(crate) fn unload_level_crossing(&mut self, seam: Option<&str>) {
        self.release_level(seam, seam.is_some(), LevelEntry::LoadingScreen);
    }

    /// The one unload. `seam` names the crossing whose players this machine
    /// carries; a client has none when its host goes `through_seam`. `next` is
    /// how the players enter what follows it: a swap keeps what its table says,
    /// and leaves what the level only held to be freed off its frame. All the
    /// level did stops here either way.
    pub(super) fn release_level(
        &mut self,
        seam: Option<&str>,
        through_seam: bool,
        next: LevelEntry,
    ) {
        let unload_started = std::time::Instant::now();
        // A frontend backdrop's pawn is never harvested: seat 0 carries the
        // selected character outside play, not the backdrop's pawn.
        let harvest = !std::mem::take(&mut self.backdrop_installed);
        // Before the net reset replaces the command queues and before any
        // pawn despawns: the crossing reads poses, motion and facing.
        self.harvest_seam_crossing(seam, harvest);
        let mut leaving = Leaving {
            seam,
            through_seam,
            next,
            harvest,
            retired: RetiredLevel::default(),
        };
        self.clear_what_ends_with_the_level(&mut leaving);
        self.boot_state = BootState::Frontend;
        match next {
            LevelEntry::LoadingScreen => drop(leaving.retired),
            LevelEntry::SeamSwap => self.stage_retirements.push_level(leaving.retired),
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
    pub(in crate::startup) fn discard_level_system_commands(&mut self) {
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
