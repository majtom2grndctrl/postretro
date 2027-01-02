//! Boot-state dispatch for each redraw and the runtime level-request queue.
//! See: context/lib/boot_sequence.md §1

#[cfg(feature = "dev-tools")]
use std::path::PathBuf;

use winit::event_loop::ActiveEventLoop;

use crate::App;
use crate::seam_transition::PrefetchEnd;
use crate::startup::commit_edge::LevelEntry;
use crate::startup::{BootState, LevelRequest, LevelSource};

#[cfg(feature = "dev-tools")]
const DEV_LEVEL_CYCLE_TARGET: &str = "content/dev/maps/combat-demo.prl";

impl App {
    pub(crate) fn initial_boot_state() -> BootState {
        BootState::Booting
    }

    pub(crate) fn enter_splash_state(&mut self) {
        self.boot_state = BootState::Splash;
    }

    pub(crate) fn reset_boot_state_after_suspend(&mut self) {
        // Read before the reset: the suspend harvested a played level's pawns,
        // and the resume enters the frontend (or reloads a CLI boot map).
        let played = self.played_level_present();
        // Reset the boot state so `resumed()` re-runs window + renderer
        // creation. Without this, the `Booting` guard in `resumed()` would
        // no-op and the engine would stay permanently renderer-less.
        self.boot_state = BootState::Booting;
        // The suspend drops the queued unload that would have cleared it.
        self.level_stopped_by_session_end = false;
        self.splash_frame = 0;
        self.os_wait_from = None;
        self.pending_level_log = false;
        self.level_load = None;
        self.active_level_tags.clear();
        self.active_level_source = None;
        self.active_level_host_named = false;
        self.boot_host_level_missing = false;
        self.level_requests.clear();
        self.boot_load = false;
        self.boot_destination = None;
        self.end_loading_screen();
        // A waiting host or join press waited on an unload or close this
        // reset no longer tracks: it ends, and the player presses again.
        self.cancel_pending_entry("a suspend");
        // The resume leaves the played level, which saves the character and
        // world it leaves and ends any run in play and its queued load, as
        // every frontend entry does. No session level stays for the verbs to
        // wait on; the suspend keeps the level's pawns bound, which the next
        // suspend's harvest gate skips.
        if self.session_role() != crate::session::role_state::SessionRole::Client
            && let Some(session) = self.session.as_mut()
        {
            crate::session::saves::save_on_frontend_entry(session, played);
            if played {
                session.session_players.end_level(
                    session.seat_table.as_mut(),
                    &mut session.scripting.script_ctx.slot_table.borrow_mut(),
                );
            }
        }
        // The renderer holding the UI images is gone; upload them again to the
        // resumed one.
        if let Some(session) = self.session.as_mut() {
            session.mod_ui_images.forget_uploads();
            session.glyph_art.forget_renderer();
        }
    }

    /// A suspend leaves an installed level where it stands, to be replaced on
    /// resume. One part-way through its swap has no frame left to finish it:
    /// it unloads as at a return to the frontend, which saves as one does, after
    /// what its crossing still owes.
    pub(crate) fn unload_swap_under_way_for_suspend(&mut self) {
        if self.swap_under_way().is_none() {
            return;
        }
        let played = self.played_level_present();
        self.abandon_level_swap("suspend");
        self.unload_level();
        self.save_on_frontend_entry(played);
    }

    pub(crate) fn drive_boot_state_for_redraw(
        &mut self,
        event_loop: &ActiveEventLoop,
        frame_dt: f32,
    ) -> bool {
        // A camera route that already ended stops every later frame before
        // its drain: a stray redraw after the record was written must not
        // unload the level or write saves under the run's exit.
        #[cfg(feature = "dev-tools")]
        if self.playback_take_exit(event_loop) {
            return false;
        }
        // A Loading drain runs before the Loading step, so a request already
        // queued cancels the load, one whose settle the previous frame decided
        // included: this frame would have committed it.
        if boot_state_drains_level_requests(&self.boot_state) {
            self.change_levels();
            // A route that ended stops the frame here.
            #[cfg(feature = "dev-tools")]
            if self.playback_take_exit(event_loop) {
                return false;
            }
        }

        // A commit frame still drops here: input pressed while the level was
        // held activates nothing on its first Running frame.
        if self.boot_state.drops_ui_input() {
            self.drop_ui_input_on_non_ui_frame();
        }

        match self.boot_state {
            BootState::Booting => {
                // A `RedrawRequested` queued before `resumed()` (or after
                // `suspended()` resets boot_state back to `Booting`) can
                // legally arrive here. Drop it silently — `resumed()` will
                // rebuild and request a fresh redraw.
                false
            }
            BootState::Splash => self.run_splash_frame(event_loop, frame_dt),
            BootState::Loading => self.run_loading_frame(event_loop, frame_dt),
            BootState::Frontend | BootState::FirstLaunchHold => {
                // No level is installed. Let the normal redraw handler render a
                // frontend-safe frame that skips gameplay/world work.
                true
            }
            BootState::Running => {
                // Steady state — fall through to the normal frame loop.
                true
            }
        }
    }

    /// The redraw boundary's level work, in its one order: the requests queued,
    /// then the swap the last frame queued, which any of them beats, then a
    /// frame of a swap already under way. A camera route that leaving its level
    /// ended stops it there.
    pub(crate) fn change_levels(&mut self) {
        let swap_under_way = self.swap_under_way();
        self.level_loads.frame_swaps = swap_under_way.is_some();
        // The last frame's, if it swapped levels: before a request can save again.
        self.step_owed_save();
        self.drain_level_requests();
        #[cfg(feature = "dev-tools")]
        if self.playback_ended() {
            return;
        }
        self.commit_queued_swap();
        self.level_loads.frame_swaps |= self.swap_under_way().is_some();
        #[cfg(feature = "dev-tools")]
        if self.playback_ended() {
            return;
        }
        // A waiting host or join press runs once the unload it waited for
        // has drained and any ended host's close is done. Splash and the
        // first-launch hold drain nothing, so nothing resumes there.
        self.resume_pending_entry();
        self.step_level_swap(swap_under_way);
    }

    /// A CLI boot load whose bundle is not ready: it refuses runtime requests
    /// and is not cancelled (pin P8). Once its level settles it takes them as
    /// any load does.
    fn boot_load_refuses_requests(&self) -> bool {
        self.boot_state == BootState::Loading
            && self.level_load_in_flight()
            && self.boot_load
            && self.level_loads.held_bundle().is_none()
    }

    /// Queue a runtime level request for the next drain. A CLI boot load
    /// refuses them while it is queued, parsing, preparing or uploading.
    pub(crate) fn enqueue_level_request(&mut self, request: LevelRequest) {
        if self.boot_load_refuses_requests() {
            log::warn!(
                "[Loader] ignoring runtime lifecycle request while boot map load is in flight"
            );
            return;
        }

        match &request {
            LevelRequest::Load(_) | LevelRequest::HostLevel { .. } | LevelRequest::Seam { .. } => {
                self.cancel_pending_entry("a level load");
                for queued in &self.level_requests {
                    if let LevelRequest::Seam { seam, .. } = queued
                        && let Some(seam) = self.seam_stage.index_by_name(seam)
                    {
                        self.seam_transition.request_gave_way(seam);
                    }
                }
                self.level_requests.retain(|queued| {
                    !matches!(
                        queued,
                        LevelRequest::Load(_)
                            | LevelRequest::HostLevel { .. }
                            | LevelRequest::Seam { .. }
                    )
                });
            }
            LevelRequest::Unload => {
                // Only a repeat of the queue's last request is redundant: an
                // earlier `Unload` followed by a `Load` still ends that load
                // in Frontend, so the unload is never dropped (pin P3).
                if matches!(self.level_requests.back(), Some(LevelRequest::Unload)) {
                    return;
                }
            }
        }
        self.level_requests.push_back(request);
    }

    /// Follow a server-selected catalog level through the ordinary runtime
    /// request path. A catalog mismatch is recoverable content divergence, not
    /// a transport failure: leave the connection alive for a later relevel.
    ///
    /// `level_life` names the host install. A repeat of the last life changes
    /// nothing, and a load already in flight or queued for the id serves any
    /// life, adopted as host-named; the latest relevel wins over requests
    /// queued behind it. An installed level of the id that no relevel loaded
    /// is the frontend's backdrop, the only catalog level a client installs
    /// of its own accord (its level verbs are refused): it reloads as the
    /// host's level. Any later life naming a host-named active map is a host
    /// reinstall: the client reloads, so `levelLoad` fires again and teardown
    /// clears the previous life's level state. What the client loads here is
    /// host-named (`LevelRequest::HostLevel`). An id the client lacks leaves
    /// a host-named level it was following. `through_seam` says which menus the
    /// change closes here.
    pub(crate) fn follow_relevel_catalog(
        &mut self,
        catalog_id: String,
        level_life: u64,
        through_seam: bool,
    ) {
        let catalog_has_id = self.session.as_ref().is_some_and(|session| {
            session
                .scripting
                .script_ctx
                .data_registry
                .borrow()
                .maps
                .iter()
                .any(|entry| entry.id == catalog_id)
        });
        if !catalog_has_id {
            log::warn!("[Net] relevel names unknown catalog id `{catalog_id}`");
            self.leave_stale_host_level();
            return;
        }

        let previous = self.last_relevel.replace((catalog_id.clone(), level_life));
        if previous.is_some_and(|(_, life)| life == level_life) {
            return;
        }
        let through_seam = self.follows_through_seam(through_seam);
        if !self.level_is_installed_state() {
            // The level it changes from is gone already, and its unload may
            // have kept what this change closes.
            self.close_menus_with_the_level(through_seam);
        }
        if self.adopt_selected_relevel_load(&catalog_id, through_seam) {
            return;
        }
        let active = matches!(
            &self.active_level_source,
            Some(LevelSource::Catalog(id)) if *id == catalog_id
        );
        // A backdrop carries only what the menu needs, so it never serves as
        // the host's level. Keyed on how the level was loaded, not on the
        // menu: a mod's `popTree` can pop the frontend root over a backdrop.
        let backdrop = active && !self.active_level_host_named;
        if backdrop {
            log::info!(
                "[Net] host named `{catalog_id}` (level life {level_life}), the installed frontend backdrop; reloading it as the host's level"
            );
        } else if active {
            log::info!(
                "[Net] host reinstalled `{catalog_id}` (level life {level_life}); reloading it"
            );
        }

        self.enqueue_level_request(LevelRequest::HostLevel {
            catalog_id,
            through_seam,
        });
    }

    #[cfg(feature = "dev-tools")]
    pub(crate) fn enqueue_dev_level_cycle(&mut self) {
        self.enqueue_dev_level_cycle_target(PathBuf::from(DEV_LEVEL_CYCLE_TARGET));
    }

    #[cfg(feature = "dev-tools")]
    pub(super) fn enqueue_dev_level_cycle_target(&mut self, target: PathBuf) {
        if self.boot_state == BootState::Loading
            && self.level_load_in_flight()
            && self.level_loads.held_bundle().is_none()
        {
            log::info!("[Loader] dev level lifecycle cycle ignored while level load is in flight");
            return;
        }

        if !target.is_file() {
            log::warn!(
                "[Loader] dev level lifecycle cycle ignored: target does not exist: {}",
                target.display()
            );
            return;
        }

        self.enqueue_level_request(LevelRequest::Unload);
        let target_display = target.display().to_string();
        self.enqueue_level_request(LevelRequest::Load(LevelSource::Path(target)));
        log::info!("[Loader] queued dev level lifecycle cycle: {target_display}");
    }

    /// Drain queued level requests at the redraw boundary.
    ///
    /// A runtime load in flight no longer holds requests back: a load
    /// request supersedes it (its stages are cancelled and retire; the
    /// loading screen keeps its tree and clock, pin P4), and an unload
    /// request cancels it and enters Frontend (pin P3). A CLI boot load
    /// drains nothing until its bundle is ready: its refusal happened at
    /// enqueue (pin P8). In the loading-screen order the installed level
    /// unloads before the new load starts, and the load only queues; its
    /// stages dispatch once nothing older still runs (pin P12). A seam's
    /// request that names the load beside the running level goes on with that
    /// one. Any other that resolves supersedes it: it is cancelled first, then
    /// the request takes its ordinary path. A host-named request that
    /// no longer resolves leaves the host level the client was following. Any
    /// that does not resolve leaves the level running, and a touch seam whose
    /// own request gave way to it, or was it, goes off again for whoever still
    /// stands in it.
    pub(crate) fn drain_level_requests(&mut self) {
        // A script level verb beats only the seams of the frame it ran in;
        // one from a frame that never reached the pick must not drop the
        // next level's activations.
        self.script_level_request_this_frame = false;
        if self.boot_load_refuses_requests() {
            return;
        }

        let mut gave_way = self.seam_transition.take_requests_that_gave_way();
        while let Some(request) = self.level_requests.pop_front() {
            // A request that resolves ends a playing camera route instead,
            // in its settle, the hold or the route: the record keeps every row
            // so far, marked aborted, the level stays, and the session exits
            // non-zero.
            #[cfg(feature = "dev-tools")]
            let playback_abort = self.playback_request_abort_reason(&request);
            // The level past the seam is on its way already: what its load has
            // done stands, and nothing is read again.
            if let LevelRequest::Seam {
                seam,
                held: Some(generation),
                ..
            } = &request
                && self.level_loads.runs_beside(*generation)
            {
                #[cfg(feature = "dev-tools")]
                if self.playback_abort(playback_abort) {
                    return;
                }
                #[cfg(feature = "dev-tools")]
                self.recording_level_ends();
                self.convert_held_prefetch(seam);
                return;
            }
            let through_seam = matches!(
                &request,
                LevelRequest::Seam { .. }
                    | LevelRequest::HostLevel {
                        through_seam: true,
                        ..
                    }
            );
            let (source, host_named, seam) = match request {
                LevelRequest::Load(source) => (Some(source), false, None),
                LevelRequest::HostLevel { catalog_id, .. } => {
                    (Some(LevelSource::Catalog(catalog_id)), true, None)
                }
                LevelRequest::Seam {
                    catalog_id, seam, ..
                } => (Some(LevelSource::Catalog(catalog_id)), false, Some(seam)),
                LevelRequest::Unload => (None, false, None),
            };
            match source {
                Some(source) => {
                    let Some(mut load) = self.resolve_level_source(source) else {
                        // The host's level is gone from the catalog since
                        // the relevel named it: a host-named level this
                        // client still follows is stale, as for an id it
                        // never had. Its unload drains in this loop.
                        if host_named {
                            self.leave_stale_host_level();
                        }
                        let own = seam.and_then(|seam| self.seam_stage.index_by_name(&seam));
                        gave_way.extend(own);
                        self.seam_stage.note_newly_armed(&gave_way);
                        continue;
                    };
                    load.host_named = host_named;
                    #[cfg(feature = "dev-tools")]
                    if self.playback_abort(playback_abort) {
                        return;
                    }
                    // A recording of the first gameplay level is written
                    // before that level unloads, and nothing after it records.
                    #[cfg(feature = "dev-tools")]
                    self.recording_level_ends();
                    self.end_prefetch(PrefetchEnd::LevelRequest);
                    if self.level_is_installed_state() {
                        self.release_level(
                            seam.as_deref(),
                            through_seam,
                            LevelEntry::LoadingScreen,
                        );
                    } else {
                        self.close_menus_with_the_level(through_seam);
                    }
                    self.save_on_level_start(&load, seam.as_deref());
                    self.begin_level_load(load);
                    return;
                }
                None => {
                    #[cfg(feature = "dev-tools")]
                    if self.playback_abort(playback_abort) {
                        return;
                    }
                    #[cfg(feature = "dev-tools")]
                    self.recording_level_ends();
                    let played = self.played_level_present();
                    self.end_prefetch(PrefetchEnd::LevelRequest);
                    self.abandon_level_load_for_frontend();
                    if self.level_is_installed_state() {
                        self.unload_level();
                    }
                    self.save_on_frontend_entry(played);
                }
            }
        }
    }

    /// A level a session plays is installed: not a frontend backdrop.
    pub(crate) fn played_level_present(&self) -> bool {
        self.level_is_installed_state()
            && self
                .session
                .as_ref()
                .is_some_and(|session| session.session_players.session_level())
    }

    /// The catalog id of the installed level. `None` for a path load.
    pub(crate) fn active_catalog_id(&self) -> Option<&str> {
        match self.active_level_source.as_ref()? {
            crate::startup::LevelSource::Catalog(id) => Some(id),
            crate::startup::LevelSource::Path(_) => None,
        }
    }

    /// The installed level holds all that the run remembers of it, so saves read
    /// it from here on.
    pub(in crate::startup) fn note_level_plays(&mut self) {
        let level = self.level_of_a_run();
        if let Some(session) = self.session.as_mut() {
            session.saves.live_run_mut().play(level);
        }
    }

    /// Players act in the installed level, and it is not whole yet.
    pub(super) fn note_players_arrive(&mut self) {
        let level = self.level_of_a_run();
        if let Some(session) = self.session.as_mut() {
            session.saves.live_run_mut().arrive(level);
        }
    }

    /// The installed level's catalog id, where a run remembers it: never a
    /// backdrop, nor a host's level on a client.
    fn level_of_a_run(&self) -> Option<String> {
        let of_a_run = !self.backdrop_installed
            && self.session_role() != crate::session::role_state::SessionRole::Client;
        let catalog_id = self.active_catalog_id().filter(|_| of_a_run);
        catalog_id.map(str::to_owned)
    }

    /// A level start on the host or in single player: a load beginning with
    /// the frontend menu cleared, so never a backdrop. Runs after the unload's
    /// harvest and life-state clear, before the next level installs.
    pub(super) fn save_on_level_start(
        &mut self,
        load: &crate::startup::InFlightLevelLoad,
        seam: Option<&str>,
    ) {
        let destination = load.entry.catalog_id.as_deref();
        self.start_level_saving(
            destination,
            seam,
            crate::session::saves::save_on_level_start,
        );
    }

    /// As [`Self::save_on_level_start`], for a swap through `seam`. What is saved
    /// is read now, before anything of the next level can change it. The files are
    /// written from the next frame's start on ([`Self::change_levels`]).
    pub(super) fn owe_save_on_seam_swap(&mut self, destination: Option<&str>, seam: &str) {
        let save = crate::session::saves::owe_save_on_level_start;
        self.start_level_saving(destination, Some(seam), save);
    }

    fn start_level_saving(
        &mut self,
        destination: Option<&str>,
        seam: Option<&str>,
        save: fn(
            &mut crate::session::Session,
            Option<&str>,
            Option<crate::session::saves::SeamLevelStart>,
        ),
    ) {
        if self.frontend_menu_is_present()
            || self.session_role() == crate::session::role_state::SessionRole::Client
        {
            return;
        }
        // The mark and pose come from the crossing the unload just harvested.
        let seam = seam.map(|name| crate::session::saves::SeamLevelStart {
            name: name.to_owned(),
            pose: self
                .seam_crossing
                .as_ref()
                .and_then(|crossing| crossing.arrivals.get(&postretro_foundation::Seat(0)))
                .map(
                    |arrival| postretro_sim::scripting::save_files::SeamPoseRecord {
                        offset: arrival.rest_offset.to_array(),
                        view_yaw: arrival.view_yaw,
                        view_pitch: arrival.view_pitch,
                    },
                ),
        });
        if let Some(session) = self.session.as_mut() {
            save(session, destination, seam);
            // Each guest's loadout, harvested by the unload, returns to it.
            crate::session::store_saves::send_character_loadouts(session);
        }
    }

    /// Read the level for a save point mid-level: the live pawns into their
    /// seats' carry, without unbinding them, and what lies in the level or is
    /// gone from it into what the run remembers. Only a
    /// played level on the host or in single player: a backdrop's pawn is never
    /// harvested, and a client's carry comes from its host.
    pub(crate) fn harvest_level_for_save(&mut self) {
        if !self.played_level_present()
            || self.session_role() == crate::session::role_state::SessionRole::Client
        {
            return;
        }
        self.hear_waiting_sales();
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let ctx = &session.scripting.script_ctx;
        let registry = ctx.registry.borrow();
        if let Some(seats) = session.seat_table.as_mut() {
            // Every bound seat, as a level unload harvests: a host's guests
            // then carry what they hold now too.
            seats.harvest_bound_pawns(&registry, &ctx.data_registry.borrow().life_state_names);
        }
        drop(registry);
        crate::session::saves::remember_level(session);
    }

    /// The frontend is entered: a played level that unloaded saves as its player
    /// quits, and the run in play ends. A connected client saves its character on
    /// its own path.
    fn save_on_frontend_entry(&mut self, played: bool) {
        if self.session_role() == crate::session::role_state::SessionRole::Client {
            return;
        }
        if let Some(session) = self.session.as_mut() {
            crate::session::saves::save_on_frontend_entry(session, played);
        }
    }

    /// A level is installed: a held bundle's is not, whatever it streams.
    pub(crate) fn level_is_installed_state(&self) -> bool {
        self.boot_state == BootState::Running
    }

    /// A level load is active: queued, staged or settling, not yet committed,
    /// failed or cancelled.
    pub(in crate::startup) fn level_load_in_flight(&self) -> bool {
        self.level_loads.active().is_some()
    }
}

/// The boot states whose redraw drains level requests. Splash (the OS
/// preference wait included) and the first-launch hold drain none, so a
/// request they queue starts no stage work until boot leaves them (pin P12).
pub(crate) fn boot_state_drains_level_requests(state: &BootState) -> bool {
    matches!(
        state,
        BootState::Loading | BootState::Frontend | BootState::Running
    )
}
