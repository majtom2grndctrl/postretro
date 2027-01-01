//! A ready bundle's presented pose and its joiners' reservations, before its
//! commit: what the install will read off its entities, resolved from the
//! bundle's level data and the mod's registered descriptors through the
//! functions the install uses. Nothing here spends a one-shot, and nothing
//! touches a level running beside the bundle.
//! See: context/lib/boot_sequence.md §1 (Presented pose) · context/lib/networking.md §Slot lifecycle

use glam::Vec3;
use postretro_combat_model::CarriedState;
use postretro_entities::{EntityId, EntityRegistry, EntityTypeDescriptor, Transform};
use postretro_foundation::{CapsuleParams, NavAgentParams, PlayerMovementComponent, Seat};
use postretro_sim::sim::player_life::SpawnedBody;

use super::entry_pose::{EntryPose, FollowedBody};
use super::lifecycle::{client_seats, level_identity, level_source_for_load_entry};
use super::presented_pose::PresentedPose;
use crate::App;
use crate::level_load::{BundleLevel, next_install_descriptors};
use crate::scripting::builtins::player_spawn::{
    active_spawn_set, first_player_spawn, first_spawn_pose, joinable_spawns, spawn_descriptor,
};
use crate::scripting::map_entity::MapEntity;
use crate::seam_crossing::{SeamCrossing, SeamSpawnArrival, local_arrival};
use crate::spawn_pose::{ResolvedSpawn, SpawnPlacements};
use crate::startup::level_loads::SetBuild;

/// A player at the start it would take in a held level.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct BundleStart {
    /// Among the starts the commit chooses within. `None` for a level with none.
    pub(crate) index: Option<u32>,
    pub(crate) body: Vec3,
    /// What it sees from.
    pub(crate) pose: PresentedPose,
}

/// The first player as the commit will place it, before `--start-pose`.
#[derive(Default)]
struct BundleFirstPlayer {
    /// Its body and angles; a level's first start on a client, whose pawn the
    /// host spawns.
    first_spawn: Option<(Vec3, Vec3)>,
    /// `None` for a class with no `movement`, too.
    body: Option<FollowedBody>,
    /// The start its pawn holds; a seam arrival holds none.
    start: Option<usize>,
}

impl App {
    /// The pose `bundle`'s commit will present, as the App stands now. Any
    /// frame may ask again: an unchanged App answers the same pose.
    pub(crate) fn bundle_presented_pose(&self, bundle: BundleLevel<'_>) -> PresentedPose {
        self.bundle_entry_pose(bundle).resolve()
    }

    fn bundle_entry_pose(&self, bundle: BundleLevel<'_>) -> EntryPose {
        let backdrop = self.bundle_is_backdrop(bundle);
        // A running level's unload resets the camera before the commit.
        let (yaw, pitch) = if self.has_installed_level() {
            (0.0, 0.0)
        } else {
            (self.camera.yaw, self.camera.pitch)
        };
        let source = level_source_for_load_entry(&bundle.load.entry);
        let life = self.relevel_life_of(bundle.load.host_named, Some(&source));
        let identity = level_identity(&source, &bundle.load.content_root);
        let first_player = self.bundle_first_player(bundle);
        EntryPose {
            hint: self.spawn_pose_hint_naming(&identity, life),
            first_spawn: first_player.first_spawn,
            no_start: PresentedPose {
                position: bundle.world.spawn_position(),
                yaw,
                pitch,
            },
            start_pose: self.session_boot_config.start_pose().filter(|_| !backdrop),
            pawn: first_player.body,
            menu: self.frontend_menu_camera().filter(|_| backdrop),
        }
    }

    /// The bundle's install will sit under the frontend menu: one a host
    /// named clears every menu layer first.
    pub(crate) fn bundle_is_backdrop(&self, bundle: BundleLevel<'_>) -> bool {
        self.frontend_menu_is_present() && !bundle.load.host_named
    }

    /// The crossing the commit's first spawns take. A running level's is
    /// harvested by its own unload, at the commit.
    fn bundle_crossing(&self) -> Option<&SeamCrossing> {
        self.seam_crossing
            .as_ref()
            .filter(|_| !self.has_installed_level())
    }

    /// The set the commit's spawns, respawns and joiners will choose within.
    /// A load through a seam ends at the seam's own set, whatever checkpoint is
    /// active in the level still running.
    fn bundle_spawn_points(&self, bundle: BundleLevel<'_>) -> Vec<MapEntity> {
        let checkpoint = match self.level_loads.active().map(|active| &active.set_build) {
            Some(SetBuild::ThroughSeam(seam)) => Some(&**seam),
            _ => self
                .session
                .as_ref()
                .and_then(|session| session.saves.spawn_checkpoint()),
        };
        active_spawn_set(&bundle.entry.spawn_points, checkpoint)
    }

    fn bundle_first_player(&self, bundle: BundleLevel<'_>) -> BundleFirstPlayer {
        let started = self.bundle_started_player(bundle);
        if self.is_connected_client() || self.bundle_is_backdrop(bundle) {
            return started;
        }
        self.bundle_arrival(bundle, &started).unwrap_or(started)
    }

    /// The first player where no seam moves it.
    fn bundle_started_player(&self, bundle: BundleLevel<'_>) -> BundleFirstPlayer {
        let spawn_points = self.bundle_spawn_points(bundle);
        let Some(session) = self.session.as_ref() else {
            return BundleFirstPlayer::default();
        };
        let data_registry = session.scripting.script_ctx.data_registry.borrow();
        let descriptors =
            next_install_descriptors(&session.scripting.script_runtime, &data_registry);
        let client = self.is_connected_client();
        let start = first_player_spawn(&spawn_points, descriptors)
            .filter(|_| !client)
            .map(|(index, _)| index);
        // The unload of a running level drops every carried life state.
        let carried = session
            .seat_table
            .as_ref()
            .filter(|_| !self.has_installed_level())
            .and_then(|seats| seats.carried_state(Seat(0)));
        BundleFirstPlayer::at_start(
            &spawn_points,
            start,
            descriptors,
            bundle.entry.agent_params,
            carried,
        )
    }

    /// Where a swap to the held level starts the first player, were it outside
    /// the seam.
    pub(crate) fn bundle_first_start(&self, bundle: BundleLevel<'_>) -> BundleStart {
        self.bundle_started_player(bundle).start_in(bundle)
    }

    /// The standing capsule the held level spawns its first player with; `None`
    /// where none spawns, or its class has no body.
    pub(crate) fn bundle_first_capsule(&self, bundle: BundleLevel<'_>) -> Option<CapsuleParams> {
        let body = self.bundle_started_player(bundle).body;
        body.map(|body| body.capsule)
    }

    /// Where a swap to the held level starts a player who joined this one's:
    /// the lowest start not `taken`, else the lowest.
    pub(crate) fn bundle_joiner_start(
        &self,
        bundle: BundleLevel<'_>,
        taken: &[u32],
    ) -> BundleStart {
        let spawn_points = self.bundle_spawn_points(bundle);
        let Some(session) = self.session.as_ref() else {
            return BundleFirstPlayer::default().start_in(bundle);
        };
        let data_registry = session.scripting.script_ctx.data_registry.borrow();
        let descriptors =
            next_install_descriptors(&session.scripting.script_runtime, &data_registry);
        let joinable = joinable_spawns(&spawn_points, descriptors);
        let free = joinable
            .iter()
            .find(|&&index| !taken.iter().any(|&taken| taken as usize == index));
        let start = free.or(joinable.first()).copied();
        let agent = bundle.entry.agent_params;
        BundleFirstPlayer::at_start(&spawn_points, start, descriptors, agent, None).start_in(bundle)
    }

    /// The first player moved to its seam arrival, or `None` where it keeps
    /// its start: no arrival, no such seam, or one the level blocks.
    fn bundle_arrival(
        &self,
        bundle: BundleLevel<'_>,
        started: &BundleFirstPlayer,
    ) -> Option<BundleFirstPlayer> {
        let spawned = &started.body.as_ref()?.capsule;
        let continue_pose = self
            .session
            .as_ref()?
            .saves
            .continue_seam_pose(bundle.load.entry.catalog_id.as_deref());
        let (seam, motion) = local_arrival(self.bundle_crossing(), Seat(0), continue_pose)?;
        let arrival = SeamSpawnArrival::resolve(&bundle.entry.seams, &seam, motion)?;
        if !arrival.fits_level(&bundle.collision.at_spawn_state(), spawned) {
            return None;
        }
        let centre = arrival.body_point();
        Some(BundleFirstPlayer {
            first_spawn: Some((
                centre,
                Vec3::new(arrival.motion.view_pitch, arrival.view_yaw(), 0.0),
            )),
            body: Some(FollowedBody {
                centre,
                capsule: arrival.capsule(spawned).clone(),
            }),
            start: None,
        })
    }

    /// Host only, once a loading-screen load's bundle is ready: resolve every
    /// client-bound seat's spawn over it and reserve it, so the poses named to
    /// clients now are the ones the commit's own resolution keeps. The first
    /// player stands where the commit will put it, so its start is taken unless
    /// it arrives through a seam. Seam offers and blocked-arrival warnings stay
    /// the commit's; a seat that must share a start warns here, once per level.
    ///
    /// Empty off a host or with no client seated, under a frontend menu, on a
    /// level with no `player_spawn`, and beside a running level, whose own
    /// seats these are until its unload drops their assignments.
    pub(crate) fn reserve_bundle_spawn_poses(
        &mut self,
        bundle: BundleLevel<'_>,
    ) -> Vec<(Seat, ResolvedSpawn)> {
        if self.has_installed_level() || self.bundle_is_backdrop(bundle) {
            return Vec::new();
        }
        let bound = self.client_bound_seats();
        if bound.is_empty() {
            return Vec::new();
        }
        let first_player = self.bundle_first_player(bundle);
        let spawn_points = self.bundle_spawn_points(bundle);
        let offers = self
            .bundle_crossing()
            .map(|crossing| {
                let mut offers = crossing.offers(&bundle.entry.seams, |_| {});
                offers.remove(&Seat(0));
                offers
            })
            .unwrap_or_default();
        let Some(session) = self.session.as_mut() else {
            return Vec::new();
        };
        let Some(seats) = session.seat_table.as_mut() else {
            return Vec::new();
        };
        let data_registry = session.scripting.script_ctx.data_registry.borrow();
        let descriptors =
            next_install_descriptors(&session.scripting.script_runtime, &data_registry);
        let Some(placements) =
            SpawnPlacements::of_level(&spawn_points, descriptors, bundle.entry.agent_params)
        else {
            return Vec::new();
        };
        let placements = placements.with_arrival_world(bundle.collision.at_spawn_state());
        // The first player's pawn, for the occupancy tests alone: the commit's
        // own takes over the start this one holds.
        let mut registry = EntityRegistry::new();
        let pawn = first_player.stand_in(&mut registry, &spawn_points, descriptors);
        if let Some(start) = first_player.start {
            seats.bind_level_spawn_placement(pawn, start);
        }
        let reserved = self
            .spawn_poses
            .reserve(offers, &bound, seats, &registry, &placements);
        seats.release_level_spawn_placement(pawn);
        reserved
    }

    /// Every seat a client holds, in seat order; none off a host.
    fn client_bound_seats(&self) -> Vec<Seat> {
        let Some(session) = self.session.as_ref() else {
            return Vec::new();
        };
        let (Some(crate::netcode::NetEndpoint::Host { server, .. }), Some(seats)) =
            (session.net_endpoint.as_ref(), session.seat_table.as_ref())
        else {
            return Vec::new();
        };
        client_seats(server, seats)
            .into_iter()
            .map(|(seat, _)| seat)
            .collect()
    }
}

impl BundleFirstPlayer {
    /// At `start` of `spawn_points`; with none, posed as the first player of a
    /// level whose pawn spawned nothing.
    fn at_start(
        spawn_points: &[MapEntity],
        start: Option<usize>,
        descriptors: &[EntityTypeDescriptor],
        agent_params: Option<NavAgentParams>,
        carried: Option<&CarriedState>,
    ) -> Self {
        let first_spawn = first_spawn_pose(spawn_points, start, descriptors, agent_params);
        let body = start.zip(first_spawn).and_then(|(index, (standing, _))| {
            let body = SpawnedBody::of(
                spawn_descriptor(&spawn_points[index], descriptors)?,
                carried,
            )?;
            Some(FollowedBody {
                centre: body.centre(standing),
                capsule: body.capsule,
            })
        });
        Self {
            first_spawn,
            body,
            start,
        }
    }

    fn start_in(self, bundle: BundleLevel<'_>) -> BundleStart {
        let pose = EntryPose {
            hint: None,
            first_spawn: self.first_spawn,
            no_start: PresentedPose {
                position: bundle.world.spawn_position(),
                yaw: 0.0,
                pitch: 0.0,
            },
            start_pose: None,
            pawn: self.body.clone(),
            menu: None,
        }
        .resolve();
        BundleStart {
            index: self.start.and_then(|index| u32::try_from(index).ok()),
            body: self.body.map_or(pose.position, |body| body.centre),
            pose,
        }
    }

    /// Spawn the first player in `registry` with its body, if its class has one,
    /// and nothing else of it.
    fn stand_in(
        &self,
        registry: &mut EntityRegistry,
        spawn_points: &[MapEntity],
        descriptors: &[EntityTypeDescriptor],
    ) -> EntityId {
        let movement = first_player_spawn(spawn_points, descriptors)
            .and_then(|(index, _)| spawn_descriptor(&spawn_points[index], descriptors))
            .and_then(|descriptor| descriptor.movement.as_ref());
        let Some((body, movement)) = self.body.as_ref().zip(movement) else {
            return registry.spawn(Transform::default());
        };
        let mut movement = PlayerMovementComponent::from_descriptor(movement);
        movement.capsule = body.capsule.clone();
        let pawn = registry.spawn(Transform {
            position: body.centre,
            ..Transform::default()
        });
        let _ = registry.set_component(pawn, movement);
        pawn
    }
}
