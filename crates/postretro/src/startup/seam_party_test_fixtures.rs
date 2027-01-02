//! A listen host at a door between two levels, and guests who play them with
//! it: real relay connections, a link that can delay and lose, whole host
//! frames, and an engine for each guest that follows what the host tells it.
//! No renderer.
//! See: context/lib/testing_guide.md §4 · context/lib/networking.md §Slot lifecycle

use postretro_entities::components::health::HealthComponent;
use postretro_entities::data_descriptors::HealthDescriptor;
use postretro_entities::{ComponentKind, EntityId, Transform};
use postretro_foundation::Seat;
use postretro_level_format::seams::SeamMode;
use postretro_level_loader::LevelWorld;
use postretro_net::wire::{CarriedLoadoutWire, ServerControlMessage, ServerOpenMenu};
use postretro_sim::scripting::map_entity::MapEntity;

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_swap::STEPPER_CPU_CAP;
use super::lifecycle_swap_test_fixtures::pace;
use super::lifecycle_test_fixtures::{drop_in_flight_load, script_ctx};
use super::seam_doorway_test_fixtures::{INSIDE, MIDDLE, OUTSIDE, arrives_from, three_rooms};
use super::seam_prefetch_test_fixtures::{deliver, seamless, windows};
use super::seam_test_fixtures::*;
use super::spawn_pose_handoff_fixtures::{Naming, Relay, player_spawn};
use super::spawn_pose_stand_in_fixtures::ClientView;
use super::*;
use std::time::Instant;

use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::netcode::presentation_commands::ingest_open_menus;
use crate::scripting_systems::reaction_scheduler::SchedulerRole;
use crate::session::saves::set_seat_zero_from_selection;
use crate::startup::level_loads::{ActivePhase, LoadOrder};
use crate::startup::settle_decision::SETTLE_TIMEOUT;
use crate::startup::settle_test_fixtures::{SETTLED, hold_level};

/// How many frames a guest's engine loads for.
const LOAD_FRAMES: u32 = 6;
/// Long enough for any exchange a test waits for.
const PATIENCE: usize = 400;
/// Everyone starts with this much of 100 health.
pub(super) const FULL: f32 = 100.0;

/// A floor under all of `world`, a little below `height`: a body placed as if
/// it stood there is clear of it, and lands on it.
pub(super) fn floored(mut world: LevelWorld, height: f32) -> LevelWorld {
    const REACH: f32 = 400.0;
    let base = world.vertices.len() as u32;
    let mut corner = world.vertices[0];
    for (x, z) in [(-1.0, -1.0), (-1.0, 1.0), (1.0, 1.0), (1.0, -1.0)] {
        corner.position = [x * REACH, height - 0.05, z * REACH];
        world.vertices.push(corner);
    }
    let quad = [0, 1, 2, 0, 2, 3].map(|index| base + index);
    world.indices.extend(quad);
    world
}

/// Starts in a row on a floor at `height`, clear of the level's seam.
fn starts(height: f32) -> Vec<MapEntity> {
    (0..5)
        .map(|index| {
            player_spawn(
                Vec3::new(-10.0, height, -10.0 + 4.0 * index as f32),
                0.0,
                0.0,
            )
        })
        .collect()
}

/// The catalog level `id` as every engine reads it: [`SOURCE`], or what lies
/// past its door. Each is three rooms with its doors shut.
pub(super) fn level(id: &str) -> LevelWorld {
    let (door, floor, eye) = match id {
        SOURCE => (source_door(), 0.0, player_eye(INSIDE)),
        _ => {
            let floor = DESTINATION_LANDMARK.y;
            let eye = player_eye(arrives_from(INSIDE));
            (destination_door(), floor, eye)
        }
    };
    let world = seam_world(vec![seamless(door)], &starts(floor));
    let mut world = three_rooms(floored(world, floor), eye);
    world.seam_windows = windows(&[&[MIDDLE]]);
    world
}

/// [`level`], a wall past the door where whoever stands at [`INSIDE`] arrives.
pub(super) fn walled(id: &str) -> LevelWorld {
    let world = level(id);
    if id == SOURCE {
        return world;
    }
    wall_at(world, arrives_from(INSIDE))
}

/// [`level`], its door a classic seam's.
pub(super) fn classic(id: &str) -> LevelWorld {
    let mut world = level(id);
    for seam in &mut world.seams.seams {
        seam.mode = SeamMode::Classic;
    }
    world
}

/// Every player class of `app`'s mod has [`FULL`] health.
pub(super) fn give_health(app: &App) {
    for descriptor in &mut script_ctx(app).data_registry.borrow_mut().entities {
        descriptor.health = Some(HealthDescriptor {
            max: FULL,
            ..Default::default()
        });
    }
}

/// How a level is read by its catalog id: the same on every engine.
pub(super) type Levels = fn(&str) -> LevelWorld;

/// A guest: its connection's id, and its own engine.
pub(super) struct Guest {
    pub(super) id: u64,
    pub(super) view: ClientView,
    /// The levels it began to load, in order.
    pub(super) loads: Vec<String>,
    loads_for: u32,
}

impl Guest {
    fn new(id: u64) -> Self {
        let view = ClientView::new(Vec::new());
        list_seam_levels(&view.app);
        Self::running(id, view)
    }

    pub(super) fn running(id: u64, view: ClientView) -> Self {
        Self {
            id,
            view,
            loads: Vec::new(),
            loads_for: 0,
        }
    }

    /// The end of a Running frame that read `menus`: its command drain.
    fn open_menus(&mut self, menus: Vec<ServerOpenMenu>) {
        let app = &mut self.view.app;
        ingest_open_menus(menus, &script_ctx(app).system_commands);
        app.dispatch_system_commands();
    }

    /// A frame of its loading screen, if it is behind one or was told to be.
    pub(super) fn load_what_it_was_told(&mut self, levels: Levels) {
        let app = &mut self.view.app;
        if !app.level_requests.is_empty() {
            app.drain_level_requests();
        }
        // A whole frame of the guest's may have asked for the load itself.
        let asked = app.level_load.clone();
        if let Some(load) = asked.filter(|_| app.held_level().is_none()) {
            let id = load.entry.catalog_id.clone().expect("a catalog level");
            drop_in_flight_load(app);
            hold_level(app, load, levels(&id), Instant::now());
            self.loads.push(id);
            self.loads_for = LOAD_FRAMES;
        } else if self.loads_for > 0 {
            self.loads_for -= 1;
            if self.loads_for == 0 {
                app.advance_settle(SETTLED, Instant::now());
                app.commit_held_level_without_renderer();
                assert_eq!(app.boot_state, BootState::Running);
            }
        }
    }

    /// The level its engine runs.
    pub(super) fn runs(&self) -> Option<String> {
        let app = &self.view.app;
        app.level_is_installed_state()
            .then(|| app.running_level_identity())
    }
}

/// The host and its guests.
pub(super) struct Party {
    pub(super) relay: Relay,
    pub(super) guests: Vec<Guest>,
    /// Whether the level past the door is read as soon as its load is asked for.
    pub(super) reads_ahead: bool,
    pub(super) levels: Levels,
    /// How long the host has stood behind its own loading screen.
    host_loads_for: u32,
    exit: TestExit,
}

impl Party {
    /// The host and `ids` in [`SOURCE`], each clear of the door.
    pub(super) fn of(ids: &[u64]) -> Self {
        Self::among(level, ids)
    }

    /// [`Self::of`], in `levels`.
    pub(super) fn among(levels: Levels, ids: &[u64]) -> Self {
        let app = seam_app();
        give_health(&app);
        let mut party = Self::hosted_by(app, levels);
        party.stand_host(OUTSIDE);
        party.gather(ids);
        party
    }

    /// `app` hosts [`SOURCE`] of `levels`, and nobody has joined.
    pub(super) fn hosted_by(app: App, levels: Levels) -> Self {
        let scheduler = &app.session.as_ref().unwrap().scripting.scheduler;
        scheduler.set_role(SchedulerRole::Host);
        let mut party = Self::around(Relay::host_on(app), levels);
        // As a host that starts does: seat 0 plays this machine's character.
        set_seat_zero_from_selection(party.app().session.as_mut().unwrap());
        install(&mut party.relay.app, SOURCE, levels(SOURCE));
        pace(party.app(), |_| STEPPER_CPU_CAP);
        party
    }

    /// `app`, which hosts from its frontend and has asked for a level of `levels`:
    /// the next frames load it. Nobody has joined.
    pub(super) fn hosted_from_the_menu(app: App, levels: Levels) -> Self {
        let mut party = Self::around(Relay::adopt(app), levels);
        pace(party.app(), |_| STEPPER_CPU_CAP);
        party
    }

    fn around(relay: Relay, levels: Levels) -> Self {
        Self {
            relay,
            guests: Vec::new(),
            reads_ahead: true,
            levels,
            host_loads_for: 0,
            exit: TestExit::default(),
        }
    }

    /// `ids` join, and play.
    pub(super) fn gather(&mut self, ids: &[u64]) {
        for &id in ids {
            self.join(id);
        }
        self.until("everyone plays", |party| {
            ids.iter().all(|&id| party.relay.pawn(id).is_some())
        });
    }

    /// `id` connects; no frame has run.
    pub(super) fn join(&mut self, id: u64) {
        self.join_as(id, id);
    }

    /// [`Self::join`] as the player `who` was.
    pub(super) fn join_as(&mut self, id: u64, who: u64) {
        self.relay.connect_as(id, who);
        self.guests.push(Guest::new(id));
    }

    /// `id`'s connection drops.
    pub(super) fn leave(&mut self, id: u64) {
        self.guests.retain(|guest| guest.id != id);
        self.relay.cut(id);
    }

    pub(super) fn app(&mut self) -> &mut App {
        &mut self.relay.app
    }

    pub(super) fn guest(&self, id: u64) -> &Guest {
        self.guests.iter().find(|guest| guest.id == id).unwrap()
    }

    /// The host stands at `position`, at rest.
    pub(super) fn stand_host(&self, position: Vec3) {
        let app = &self.relay.app;
        place(app, local_pawn(app), position, 0.0, Vec3::ZERO);
    }

    /// `id`'s pawn on the host stands at `position`, at rest.
    pub(super) fn stand(&mut self, id: u64, position: Vec3) {
        let pawn = self.relay.pawn(id).expect("a pawn to stand");
        place_client(&mut self.relay.app, pawn, position);
    }

    pub(super) fn position(&self, pawn: EntityId) -> Vec3 {
        let ctx = script_ctx(&self.relay.app);
        let registry = ctx.registry.borrow();
        registry.get_component::<Transform>(pawn).unwrap().position
    }

    /// Leave `pawn` with `health`; none left kills it.
    pub(super) fn wound(&self, pawn: EntityId, health: f32) {
        let ctx = script_ctx(&self.relay.app);
        let mut registry = ctx.registry.borrow_mut();
        let mut component = registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .clone();
        component.current = health;
        component.death_handled = health <= 0.0;
        registry.set_component(pawn, component).unwrap();
    }

    pub(super) fn health(&self, pawn: EntityId) -> f32 {
        let ctx = script_ctx(&self.relay.app);
        let registry = ctx.registry.borrow();
        registry
            .get_component::<HealthComponent>(pawn)
            .unwrap()
            .current
    }

    /// The host's frame, with one tick, and one of every guest's.
    pub(super) fn frame(&mut self) {
        self.relay.carry_to_host();
        let mut frame = OffscreenFrame::owing(&mut self.relay.app, 1);
        // What the level change said: the poll's own transport would drain it.
        self.relay.deliver_to_clients();
        let app = &mut self.relay.app;
        if app.boot_state == BootState::Running {
            self.host_loads_for = 0;
            app.dispatch_prefetch_target();
            app.poll_beside_level_load(&self.exit);
            let unread = app.level_loads.active().and_then(|load| match &load.order {
                LoadOrder::Beside(_) if matches!(load.phase, ActivePhase::Ready(_)) => None,
                LoadOrder::Beside(load) => load.entry.catalog_id.clone(),
                LoadOrder::LoadingScreen => None,
            });
            if let Some(id) = unread.filter(|_| self.reads_ahead) {
                let world = (self.levels)(&id);
                let windows = world.seam_windows.as_ref().expect("a seamless seam");
                let seam = windows.records[0].seam_cells.clone();
                deliver(app, world, Some(&seam));
            }
            frame.play(app, &self.exit);
            frame.size_pools(app);
            app.settle_held_prefetch();
        } else {
            self.load_as_host();
        }
        self.relay.deliver_to_clients();
        for guest in &mut self.guests {
            guest.view.drain(self.relay.forward(guest.id));
            if guest.view.app.boot_state == BootState::Running {
                guest.open_menus(self.relay.opened_menus(guest.id));
            }
            guest.load_what_it_was_told(self.levels);
            if let Some(revealed) = guest.view.declared_reveal() {
                let digest = guest.view.app.level.as_ref().map(|world| {
                    crate::runtime_movers::level_content_digest(&world.kinematic_geometry, world)
                });
                self.relay.declare(guest.id, digest.zip(Some(revealed)));
            }
        }
    }

    /// A frame of the host's loading screen, as long as a guest's.
    fn load_as_host(&mut self) {
        let app = &mut self.relay.app;
        let load = app.level_load.clone().expect("a level loads");
        let unread = app.held_level().is_none();
        if unread {
            let id = load.entry.catalog_id.clone().expect("a catalog level");
            drop_in_flight_load(app);
            hold_level(app, load, (self.levels)(&id), Instant::now());
        }
        let _ = app.poll_world_less_transport(0.025);
        self.host_loads_for += 1;
        if self.host_loads_for == LOAD_FRAMES {
            app.advance_settle(SETTLED, Instant::now());
            app.commit_held_level_without_renderer();
        }
    }

    pub(super) fn frames(&mut self, count: usize) {
        for _ in 0..count {
            self.frame();
        }
    }

    /// Frames until `done`.
    #[track_caller]
    pub(super) fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        for _ in 0..PATIENCE {
            if done(self) {
                return;
            }
            self.frame();
        }
        for guest in &self.guests {
            eprintln!(
                "{}: loads {:?}, runs {:?}, stands {:?}, told {:?}",
                guest.id,
                guest.loads,
                guest.runs(),
                self.relay.pawn(guest.id).map(|pawn| self.position(pawn)),
                self.relay.naming(guest.id),
            );
        }
        let app = &self.relay.app;
        panic!(
            "it never came to this: {what}; the host is {:?} in `{}`, {:?}",
            app.boot_state,
            app.running_level_identity(),
            app.seam_transition,
        );
    }

    /// The level past the door is held beside the running one.
    #[track_caller]
    pub(super) fn until_held(&mut self) {
        self.until("the level past the door is held", |party| {
            party.relay.app.level_loads.held_bundle().is_some()
        });
    }

    /// The host stands in the door, and beside them whoever is `inside`.
    pub(super) fn stand_in_the_door(&mut self, inside: &[u64]) {
        self.stand_host(INSIDE);
        for (index, &id) in inside.iter().enumerate() {
            self.stand(id, beside_the_host(index));
        }
    }

    /// The host walks into the door with whoever is `inside`: up to the swap
    /// frame. Each frame after it runs one unit of the commit.
    #[track_caller]
    pub(super) fn swap(&mut self, inside: &[u64]) {
        self.stand_in_the_door(inside);
        self.until("the swap frame", |party| {
            party.relay.app.swap_under_way().is_some()
        });
    }

    /// [`Self::swap`], up to the wait for a level that is not read yet.
    #[track_caller]
    pub(super) fn wait(&mut self, inside: &[u64]) {
        self.reads_ahead = false;
        self.stand_in_the_door(inside);
        self.until("a wait", |party| {
            party.relay.app.seam_transition.wait_open()
        });
    }

    /// The wait under way has lasted as long as one may.
    #[track_caller]
    pub(super) fn outlast_the_wait(&mut self) {
        let app = &mut self.relay.app;
        app.seam_transition.wait_has_lasted(SETTLE_TIMEOUT);
        let _ = app.evaluate_seams(Instant::now());
        self.frame();
        assert_eq!(self.relay.app.boot_state, BootState::Loading);
    }

    /// Frames until everyone who is connected plays the level the host does.
    #[track_caller]
    pub(super) fn until_all_play(&mut self) {
        self.until("everyone plays on", |party| {
            let host = party.relay.app.running_level_identity();
            party.relay.app.swap_under_way().is_none()
                && party.guests.iter().all(|guest| {
                    party.relay.pawn(guest.id).is_some() && guest.runs().as_ref() == Some(&host)
                })
        });
        // Whatever is late would come now.
        self.frames(24);
    }

    /// [`Self::until_all_play`], once the host runs `id`.
    #[track_caller]
    pub(super) fn until_all_play_at(&mut self, id: &str) {
        let to = identity(id);
        self.until("the next level", |party| {
            party.relay.app.running_level_identity() == to
        });
        self.until_all_play();
    }

    /// The running level's east room begins at `x`, still in the seam.
    pub(super) fn split_the_door_at(&mut self, x: f32) {
        let level = self.app().level.as_mut().expect("a running level");
        level.cell_locator_nodes[1].plane_distance = x;
    }

    /// Every loadout `id` was sent.
    pub(super) fn loadouts(&self, id: u64) -> Vec<CarriedLoadoutWire> {
        let received = self.relay.received(id).into_iter();
        received
            .filter_map(|message| match message {
                ServerControlMessage::CharacterLoadout { loadout } => Some(loadout),
                _ => None,
            })
            .collect()
    }

    pub(super) fn seat(&self, id: u64) -> Seat {
        self.relay.seat(id).expect("a seated guest")
    }

    /// Everyone plays the level past the door: each told of it once, loaded it
    /// once and has one pawn there, clear of every other.
    #[track_caller]
    pub(super) fn assert_together(&mut self, what: &str) {
        let life = self.relay.server().installed_level_life();
        let life = life.expect("the host named the level");
        assert_eq!(
            self.relay.app.running_level_identity(),
            identity(DESTINATION)
        );
        for guest in &self.guests {
            let named = self.relay.naming(guest.id);
            let named = named
                .iter()
                .filter(|&naming| *naming == Naming::Relevel(life));
            assert_eq!(named.count(), 1, "{what}: {} was told once", guest.id);
            let loads = guest.loads.iter().filter(|&load| load == DESTINATION);
            assert_eq!(loads.count(), 1, "{what}: {} {:?}", guest.id, guest.loads);
        }
        let ctx = script_ctx(&self.relay.app);
        let registry = ctx.registry.borrow();
        let pawns: Vec<Vec3> = registry
            .query_by_component_and_tag(ComponentKind::PlayerMovement, None)
            .map(|(pawn, _)| registry.get_component::<Transform>(pawn).unwrap().position)
            .collect();
        assert_eq!(pawns.len(), 1 + self.guests.len(), "{what}: a pawn each");
        for (index, pawn) in pawns.iter().enumerate() {
            for other in &pawns[..index] {
                assert!(pawn.distance(*other) > 0.8, "{what}: {pawns:?}");
            }
        }
    }

    /// `id`'s pawn came through the door from where it stood at `from`.
    #[track_caller]
    pub(super) fn assert_arrived(&self, id: u64, from: Vec3, what: &str) {
        let pawn = self.relay.pawn(id).expect("it plays");
        let (stands, arrival) = (self.position(pawn), arrives_from(from));
        assert!(
            stands.distance(arrival) < 0.1,
            "{what}: {id} stands at {stands:?}, not {arrival:?}"
        );
    }
}

/// Where in the door the guest who came in after `index` others stands.
pub(super) fn beside_the_host(index: usize) -> Vec3 {
    INSIDE + Vec3::Z * (1.5 + index as f32)
}

/// What a peer calls the catalog level `id`.
pub(super) fn identity(id: &str) -> String {
    load_entry(id).identity()
}
