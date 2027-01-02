//! A level's net half: the parity identity and digest, the relevel naming it
//! and the spawn-pose hints that follow. A host behind its loading screen names
//! a level when its bundle is ready, so its clients load while it settles;
//! every other level is named at its commit. The world half is the commit's.
//! See: context/lib/networking.md §Slot lifecycle · context/lib/boot_sequence.md §3

use std::path::Path;

use postretro_foundation::Seat;
use postretro_net::transport::NetServer;

use super::*;
use crate::level_load::BundleLevel;
use crate::netcode::{NetEndpoint, SeatTable};
use crate::spawn_pose::{NamedLevel, SpawnPlacements, send_spawn_pose_hint};
use crate::startup::commit_edge::LevelEntry;

/// What the parity gate and the relevel call a level.
struct LevelName {
    source: LevelSource,
    identity: String,
    digest: [u8; 32],
}

impl LevelName {
    fn of(source: LevelSource, content_root: &Path, digest: [u8; 32]) -> Self {
        Self {
            identity: level_identity(&source, content_root),
            digest,
            source,
        }
    }
}

/// Every client-bound seat, in seat order, so lower seats take lower starts
/// whatever the transport's client order.
pub(in crate::startup) fn client_seats(server: &NetServer, seats: &SeatTable) -> Vec<(Seat, u64)> {
    let mut bound: Vec<(Seat, u64)> = server
        .connected_clients()
        .into_iter()
        .filter_map(|client_id| Some((seats.seat_for_client(client_id)?, client_id)))
        .collect();
    bound.sort_unstable_by_key(|(seat, _)| *seat);
    bound
}

impl App {
    /// `bundle` passed its checks behind the loading screen: a host names the
    /// level to its clients, each its Relevel then its seat's hint, and returns
    /// true. Its commit then names it to no one again. Until that commit
    /// publishes this host's reveal, no slot participates in it.
    ///
    /// False, having sent nothing, off a host and for a frontend backdrop.
    pub(super) fn name_ready_level(&mut self, bundle: BundleLevel<'_>) -> bool {
        if !self.is_host() || self.bundle_is_backdrop(bundle) {
            return false;
        }
        let load = bundle.load;
        let name = LevelName::of(
            level_source_for_load_entry(&load.entry),
            &load.content_root,
            bundle.collision.content_digest,
        );
        // Its crossing waits for the players this load spawns.
        let through_seam = self.seam_crossing.is_some();
        self.publish_level_name(name, through_seam);
        self.send_ready_spawn_pose_hints(bundle);
        true
    }

    /// The commit's net half, for a level [`Self::name_ready_level`] did not
    /// name: a client's join seed and parity declaration, or a host's whole
    /// naming beside a running level. `digest` is its collision's; `entry` is how
    /// its players come in.
    pub(super) fn name_installing_level(&mut self, digest: [u8; 32], entry: LevelEntry) {
        // A host's frontend backdrop names no level to its clients: no parity,
        // no Relevel and so no reveal, and no spawn-pose hint. Joiners wait at
        // their own menu until the host starts a level.
        if self.is_host() && self.frontend_menu_is_present() {
            self.published_level_identity = None;
            if let Some(endpoint) = self.level_session_mut().net_endpoint.as_mut() {
                endpoint.set_level_parity(None);
                endpoint.set_relevel_catalog_id(None);
            }
            return;
        }
        let session = self.level_session_mut();
        if session.net_endpoint.is_none() {
            return;
        }
        let join_seed = crate::scripting::state_persistence::join_seed_from_persisted_state(
            session.persisted_state.as_ref(),
            session.character_claim().0,
        );
        let join_loadout = crate::session::store_saves::join_seed_loadout(session);
        if let Some(endpoint) = session.net_endpoint.as_mut() {
            endpoint.set_join_seed(join_seed, join_loadout);
        }
        let source = self
            .active_level_source
            .clone()
            .expect("active level source retained before parity installation");
        let name = LevelName::of(source, &self.content_root, digest);
        let through_seam = entry == LevelEntry::SeamSwap || self.seam_crossing.is_some();
        self.publish_level_name(name, through_seam);
    }

    /// Parity first, then the relevel: a host's mints the install's one level
    /// life and sends it, with whether the host left the last level by a seam.
    fn publish_level_name(&mut self, name: LevelName, through_seam: bool) {
        self.published_level_identity = Some(name.identity.clone());
        if let Some(endpoint) = self.level_session_mut().net_endpoint.as_mut() {
            endpoint.set_level_parity(Some((name.identity, name.digest)));
            match name.source {
                LevelSource::Catalog(id) if through_seam => endpoint.set_relevel_through_seam(id),
                LevelSource::Catalog(id) => endpoint.set_relevel_catalog_id(Some(id)),
                LevelSource::Path(_) => endpoint.set_relevel_catalog_id(None),
            }
        }
    }

    /// A load was cancelled after its level was named: no peer can match it, no
    /// admission sends it, and the starts its hints reserved are free. A client
    /// already loading it follows the next Relevel.
    pub(super) fn withdraw_level_name(&mut self) {
        self.clear_net_level_parity();
        self.spawn_poses.clear_for_level_unload();
        if let Some(seats) = self
            .session
            .as_mut()
            .and_then(|session| session.seat_table.as_mut())
        {
            seats.clear_placements();
        }
    }

    /// Reserve every client-bound seat's spawn over `bundle` and hint it. The
    /// commit resolves each again and hints only a pose that moved.
    fn send_ready_spawn_pose_hints(&mut self, bundle: BundleLevel<'_>) {
        let reserved = self.reserve_bundle_spawn_poses(bundle);
        let (Some(level_identity), Some(session)) = (
            self.published_level_identity.as_deref(),
            self.session.as_mut(),
        ) else {
            return;
        };
        let (Some(NetEndpoint::Host { server, .. }), Some(seats)) =
            (session.net_endpoint.as_mut(), session.seat_table.as_ref())
        else {
            return;
        };
        for (seat, spawn) in reserved {
            let Some(client_id) = seats.client_for_seat(seat) else {
                continue;
            };
            send_spawn_pose_hint(server, client_id, level_identity, &spawn);
            self.spawn_poses.hinted_ready(client_id, spawn.pose());
        }
    }

    /// Host install, after the host's pawn binds its start and the spawn points
    /// are retained: resolve every client-bound seat against this install and
    /// send each its hint on Control, after the level's Relevel. A client whose
    /// bundle-ready hint already names that very pose is sent nothing. A level
    /// with no `player_spawn`, and a host frontend backdrop (which names no
    /// level), send none.
    ///
    /// Past a swap the host plays on while its clients load, so a pawn that
    /// stands where one of them arrives takes nothing from them yet: their
    /// promotion tests that again.
    pub(crate) fn send_install_spawn_pose_hints(&mut self, entry: LevelEntry) {
        let hinted = self.spawn_poses.take_hinted_ready();
        let agent_params = self.level_agent_params();
        let Some(level_identity) = self.published_level_identity.as_deref() else {
            return;
        };
        let Some(session) = self.session.as_mut() else {
            return;
        };
        let (Some(NetEndpoint::Host { server, .. }), Some(seats)) =
            (session.net_endpoint.as_mut(), session.seat_table.as_mut())
        else {
            return;
        };
        let ctx = &session.scripting.script_ctx;
        let data_registry = ctx.data_registry.borrow();
        let registry = ctx.registry.borrow();
        let Some(placements) = SpawnPlacements::of_level(
            &self.host_spawn_points,
            &data_registry.entities,
            agent_params,
        ) else {
            return;
        };
        let placements = placements.with_arrival_world(
            postretro_physics::collision::moving::CombinedCollisionWorld::new(
                &self.collision_world,
                &self.kinematic_mover_colliders,
                &self.kinematic_mover_tick_states,
                postretro_physics::collision::MovingBody::Player,
            ),
        );
        let placements = match entry {
            LevelEntry::LoadingScreen => placements,
            LevelEntry::SeamSwap => placements.whose_pawns_move_on(),
        };
        let level = NamedLevel {
            placements: &placements,
            level_identity,
            script_ctx: ctx,
        };
        for (seat, client_id) in client_seats(server, seats) {
            let spawn = self
                .spawn_poses
                .resolve(seat, seats, &registry, &placements);
            level.publish_reservations(seats);
            if let Some(spawn) = spawn
                && !hinted
                    .get(&client_id)
                    .is_some_and(|hinted| hinted.same_bits(&spawn.pose()))
            {
                level.send_hint(server, client_id, &spawn);
            }
        }
    }

    fn is_host(&self) -> bool {
        matches!(
            self.session
                .as_ref()
                .and_then(|session| session.net_endpoint.as_ref()),
            Some(NetEndpoint::Host { .. })
        )
    }
}

#[cfg(test)]
#[path = "lifecycle_level_name_tests.rs"]
mod tests;
