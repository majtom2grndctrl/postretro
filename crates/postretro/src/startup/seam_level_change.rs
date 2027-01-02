//! Level seam level changes: the frame-end pick of an activated seam, and the
//! arrival harvest at the top of unload.
//! See: context/lib/entity_model.md §7e · context/lib/boot_sequence.md §4

use glam::Vec3;
use postretro_foundation::Seat;
use postretro_level_format::seams::SeamMode;

use crate::App;
use crate::seam_crossing::harvest_crossing;
use crate::session::Session;
use crate::startup::{LevelRequest, LevelSource};

impl Session {
    /// On a host, what each client's pawn faces, yaw and pitch, by its last
    /// resolved command, given its seat and its teleport-frame yaw.
    pub(crate) fn client_facing(&self) -> impl FnMut(Seat, f32) -> Option<(f32, f32)> + '_ {
        let queues = match self.net_endpoint.as_ref() {
            Some(crate::netcode::NetEndpoint::Host { command_queues, .. }) => Some(command_queues),
            _ => None,
        };
        move |seat, accumulated_yaw| {
            let client = self.seat_table.as_ref()?.client_for_seat(seat)?;
            queues?.resolved_facing(client, accumulated_yaw)
        }
    }
}

impl App {
    /// A level request ran this frame: a script verb (`loadLevel`,
    /// `restartLevel`) or any return to the frontend. It beats every seam
    /// activated this frame.
    pub(crate) fn note_script_level_request(&mut self) {
        self.script_level_request_this_frame = true;
    }

    /// Frame end, after the frame's last system-command drain: pick one seam
    /// request from the classic seams this frame activated; the evaluation after
    /// its ticks answered the seamless ones. A script level request this
    /// frame drops them all. Otherwise the first activated seam in map order
    /// whose target the catalog knows requests a classic level change carrying
    /// its name; an unknown target warns once and requests nothing. Picking
    /// here, not in the tick, keeps a later seam's request from replacing an
    /// earlier one's: the request queue keeps only the last load.
    pub(crate) fn pick_seam_level_request(&mut self) {
        let script_request = std::mem::take(&mut self.script_level_request_this_frame);
        let mut activated = self.seam_stage.take_activations(SeamMode::Classic);
        if activated.is_empty() || script_request || self.seam_stage.is_inert() {
            return;
        }
        // The host places every pawn and names every level; a client never
        // evaluates seams.
        if self.session_role() == crate::session::role_state::SessionRole::Client {
            return;
        }
        activated.sort_unstable();
        let picked = activated
            .into_iter()
            .find(|&index| self.seam_leads_somewhere(index));
        if let Some(index) = picked {
            self.request_seam_change(index, None);
        }
    }

    /// Whether the catalog knows the level past seam `index`. An unknown one
    /// warns once a level.
    pub(crate) fn seam_leads_somewhere(&mut self, index: u16) -> bool {
        let Some(record) = self.seam_stage.record(index) else {
            return false;
        };
        let (seam, target) = (record.name.clone(), record.target.clone());
        let known = self.session.as_ref().is_some_and(|session| {
            let data_registry = session.scripting.script_ctx.data_registry.borrow();
            data_registry.maps.iter().any(|entry| entry.id == target)
        });
        if !known && self.seam_stage.warn_unknown_target_once(index) {
            log::warn!("[Loader] seam `{seam}` targets unknown map id `{target}`; no level change");
        }
        known
    }

    /// Ask for the level past seam `index` behind a loading screen, going on with
    /// the load ahead of it of generation `held` if there is one. Unlike
    /// `loadLevel`, a seam clears no pushed tree.
    pub(crate) fn request_seam_change(&mut self, index: u16, held: Option<u64>) {
        let Some(record) = self.seam_stage.record(index) else {
            return;
        };
        self.enqueue_level_request(LevelRequest::Seam {
            catalog_id: record.target.clone(),
            seam: record.name.clone(),
            held,
        });
    }

    /// A seamless seam the compiled level holds no window for can only cross
    /// behind a loading screen: say so as it does. Every level baked before
    /// windows lacks the whole section, which a rebuild adds. Whether it warned.
    pub(crate) fn warn_without_seam_window(&self, index: u16) -> bool {
        let (Some(record), Some(world)) = (self.seam_stage.record(index), self.level.as_ref())
        else {
            return false;
        };
        let name = &record.name;
        match &world.seam_windows {
            None => log::warn!(
                "[Loader] seamless seam `{name}` crosses behind a loading screen: this level \
                 has no seam windows; rebuild its map with prl-build"
            ),
            Some(windows) if windows.record_for(usize::from(index)).is_none() => log::warn!(
                "[Loader] seamless seam `{name}` crosses behind a loading screen: its window \
                 holds no cell a player can stand in"
            ),
            Some(_) => return false,
        }
        true
    }

    /// The top of unload, before its first teardown step: drop any arrival a
    /// previous crossing left unconsumed, then, for a seam load leaving a
    /// played level, read every seat inside the seam into its arrival. The
    /// command queues, the registry and the camera are all intact here.
    pub(super) fn harvest_seam_crossing(&mut self, seam: Option<&str>, harvest: bool) {
        self.seam_crossing = None;
        let (Some(seam), true) = (seam, harvest) else {
            return;
        };
        // Between frames a host's guests stand where they were last drawn, a
        // few ticks late: short of a seam one has just stepped into.
        self.host_restore_client_pawn_authoritative_poses();
        // On a deck that turns its riders the view is drawn part-way through a
        // tick's turn, which the camera takes whole at the next tick.
        let view = self.presented_aim_pose(self.frame_timing.alpha_before_ticks());
        let Some(session) = self.session.as_ref() else {
            return;
        };
        let registry = session.scripting.script_ctx.registry.borrow();
        let seats = session
            .seat_table
            .as_ref()
            .map(crate::netcode::SeatTable::seats)
            .unwrap_or_default();
        let crossing = harvest_crossing(
            seam,
            &self.seam_stage,
            &registry,
            &seats,
            (view.yaw, view.pitch),
            session.client_facing(),
        );
        log::info!(
            "[Loader] seam `{seam}` crossing: {} seat(s) arrive landmark-relative",
            crossing.arrivals.len()
        );
        drop(registry);
        self.seam_crossing = Some(crossing);
        self.note_player_down();
    }

    /// A seam load that ends without committing, suspend, and a superseding
    /// load each clear every arrival.
    pub(crate) fn clear_seam_crossing(&mut self) {
        self.seam_crossing = None;
    }

    /// The crossing the next install's first spawns take, if any.
    #[cfg(test)]
    pub(crate) fn seam_crossing(&self) -> Option<&crate::seam_crossing::SeamCrossing> {
        self.seam_crossing.as_ref()
    }
}

impl App {
    /// After the host's pawn spawns and before any hint or camera reads its
    /// pose: install the seam stage, move seat 0's pawn to its arrival (a
    /// crossing's, or Continue's saved pose at rest), latch every pawn the
    /// install spawned, and hand remote seats' arrivals to the resolver.
    /// Returns the camera's first spawn when seat 0 arrived, else `None`: it
    /// stands at its player start.
    pub(super) fn install_level_seams(&mut self) -> Option<(Vec3, Vec3)> {
        let crossing = self.seam_crossing.take();
        let backdrop = self.backdrop_installed;
        let client = self.is_connected_client();
        let catalog_id = match &self.active_level_source {
            Some(LevelSource::Catalog(id)) => Some(id.clone()),
            _ => None,
        };
        let (Some(world), Some(session)) = (self.level.as_ref(), self.session.as_mut()) else {
            return None;
        };
        let continue_pose = session.saves.take_continue_seam_pose(catalog_id.as_deref());
        let mut registry = session.scripting.script_ctx.registry.borrow_mut();
        self.seam_stage = crate::runtime_seams::install_seam_stage(&registry, world, backdrop);
        self.spawn_poses.set_seam_offers(Default::default());
        if client || backdrop {
            return None;
        }
        let combined = crate::collision::moving::CombinedCollisionWorld::new(
            &self.collision_world,
            &self.kinematic_mover_colliders,
            &self.kinematic_mover_tick_states,
            crate::collision::MovingBody::Player,
        );
        let local = registry.local_player_pawn();
        let local_seat = local
            .and_then(|pawn| registry.seat_for_pawn(pawn))
            .unwrap_or(postretro_foundation::Seat(0));
        // A crossing's arrival, else Continue's saved pose: seat 0 takes at
        // most one, and its first spawn consumes it either way.
        let arrival = crate::seam_crossing::local_arrival(
            crossing.as_ref(),
            local_seat,
            continue_pose.as_ref(),
        );
        let mut crossing = crossing;
        if let Some(crossing) = crossing.as_mut() {
            crossing.arrivals.remove(&local_seat);
        }
        let mut arrived_at = None;
        if let (Some(pawn), Some((seam, motion))) = (local, arrival) {
            match crate::seam_crossing::arrive_pawn(
                &mut registry,
                &combined,
                &self.seam_stage,
                &seam,
                pawn,
                &motion,
            ) {
                Ok((index, pose)) => {
                    arrived_at = Some((pose.body, Vec3::new(pose.view_pitch, pose.view_yaw, 0.0)));
                    self.seam_stage.queue_arrival(index, pawn);
                    // An arrival holds no player start: the one this pawn
                    // spawned on is free for joiners.
                    if let Some(seats) = session.seat_table.as_mut() {
                        seats.release_placement(local_seat);
                        seats.release_level_spawn_placement(pawn);
                    }
                }
                Err(fallback) => crate::seam_crossing::warn_fallback(&seam, fallback, "the host"),
            }
        }
        // Every pawn this install spawned latches against the seams it
        // overlaps, before any trigger tick sees it.
        let pawns: Vec<_> = registry
            .query_by_component_and_tag(postretro_entities::ComponentKind::PlayerMovement, None)
            .map(|(pawn, _)| pawn)
            .collect();
        for pawn in pawns {
            self.seam_stage.latch_spawned_in(&registry, pawn);
        }
        drop(registry);
        // Every other seat's arrival waits for its client's participation
        // entry through the host's spawn-pose resolver.
        let offers = crossing.map_or_else(Default::default, |crossing| {
            crossing.offers(&self.seam_stage, |seat| {
                crate::seam_crossing::warn_fallback(
                    &crossing.seam,
                    crate::seam_crossing::ArrivalFallback::MissingSeam,
                    &format!("seat {}", seat.0),
                );
            })
        });
        self.spawn_poses.set_seam_offers(offers);
        if arrived_at.is_some() {
            // Respawn's reservations no longer name seat 0's start.
            self.refresh_respawn_placements();
        }
        arrived_at
    }
}
