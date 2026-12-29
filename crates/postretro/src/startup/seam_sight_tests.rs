//! What a player inside a seam sees past it, in the running level and in the
//! one held beyond, behind doors that stand, move, turn or set off by themselves.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §2 (Blind walk)

use postretro_entities::{
    ComponentKind, ComponentValue, EntityId, KinematicMoverComponent, MoverCommand,
};
use postretro_level_loader::{
    CellData, CellLocatorChild, CellLocatorNodeData, LevelWorld, LoadedKinematicMover, PortalData,
};
use postretro_physics::kinematic_mover::{apply_mover_command, mover_is_docked_closed};
use postretro_physics::movement::seam_arrival::LandmarkRelative;
use postretro_visibility::Blind;

use super::lifecycle_load_tests::TestExit;
use super::lifecycle_test_fixtures::script_ctx;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::frame_loop::offscreen_frame::OffscreenFrame;
use crate::frame_loop::tapped_triggers_tests::run_frame;
use crate::runtime_movers::spawn_state_tests::door;
use crate::seam_transition::{SeamSight, Viewer};

/// Where the player's body stands, inside the running level's seam.
const INSIDE: Vec3 = Vec3::new(21.0, 1.2, 1.0);
const OUTSIDE: Vec3 = Vec3::new(-10.0, 1.2, -10.0);

/// Three rooms in a row along x. The seam reaches into the middle one, and a
/// doorway leads out of it each way: portal 0 to the west, 1 to the east.
const WEST: u32 = 0;
const MIDDLE: u32 = 1;
const EAST: u32 = 2;

const SHUT: [bool; 2] = [true; 2];

/// `world` as the three rooms, `eye` in the middle of them, a door in each
/// doorway: shut until told to open, upward at 100 m/s.
fn three_rooms(mut world: LevelWorld, eye: Vec3) -> LevelWorld {
    const HALF: Vec3 = Vec3::new(6.0, 20.0, 20.0);
    const FAR: f32 = 200.0;
    let (min, max) = (eye - HALF, eye + HALF);
    let room = |from: f32, to: f32| CellData {
        bounds_min: Vec3::new(from, min.y, min.z),
        bounds_max: Vec3::new(to, max.y, max.z),
        face_start: 0,
        face_count: 1,
        portal_ref_start: 0,
        portal_ref_count: 0,
        is_solid: false,
        is_exterior: false,
        is_drawable: true,
    };
    world.cells = vec![
        room(min.x - FAR, min.x),
        room(min.x, max.x),
        room(max.x, max.x + FAR),
    ];
    // Each room's portals, in the rooms' order.
    world.cell_portal_refs = vec![0, 0, 1, 1];
    for (cell, (start, count)) in world.cells.iter_mut().zip([(0, 1), (1, 2), (3, 1)]) {
        (cell.portal_ref_start, cell.portal_ref_count) = (start, count);
    }
    let doorway = |x: f32, front_cell: u32, back_cell: u32| PortalData {
        polygon: vec![
            Vec3::new(x, min.y, min.z),
            Vec3::new(x, max.y, min.z),
            Vec3::new(x, max.y, max.z),
            Vec3::new(x, min.y, max.z),
        ],
        front_cell: front_cell as usize,
        back_cell: back_cell as usize,
    };
    world.portals = vec![doorway(min.x, WEST, MIDDLE), doorway(max.x, MIDDLE, EAST)];
    world.has_portals = true;
    let split = |at: f32, front, back| CellLocatorNodeData {
        plane_normal: Vec3::X,
        plane_distance: at,
        front,
        back,
    };
    let cell = |id: u32| CellLocatorChild::Cell(id as usize);
    world.cell_locator_root = CellLocatorChild::Node(0);
    world.cell_locator_nodes = vec![
        split(min.x, CellLocatorChild::Node(1), cell(WEST)),
        split(max.x, cell(EAST), cell(MIDDLE)),
    ];
    let doors = [min.x, max.x].into_iter().enumerate();
    world.kinematic_geometry.movers = doors
        .map(|(portal, x)| {
            let at = Vec3::new(x, eye.y, eye.z);
            let mut door = door(at, at + Vec3::Y * 8.0).movers.remove(0);
            door.mover_id = 7 + portal as u32;
            door.sealed_portal_ids = vec![portal as u32];
            door
        })
        .collect();
    world
}

/// The host inside the running level's door seam, and the level past it held:
/// each side three rooms about that player's eye there, edited.
struct Doorway {
    app: App,
}

impl Doorway {
    fn with(
        edit_running: impl FnOnce(&mut LevelWorld),
        edit_held: impl FnOnce(&mut LevelWorld),
    ) -> Self {
        let mut running = three_rooms(two_seam_world(THIRD), player_eye(INSIDE));
        running.seam_windows = windows(&[&[MIDDLE], &[EAST]]);
        edit_running(&mut running);
        let mut app = seam_app();
        install(&mut app, SOURCE, running);
        frame(&mut app, MIDDLE);
        frame(&mut app, MIDDLE);

        let arrives = destination_body(&LandmarkRelative::at_rest(
            INSIDE - SOURCE_LANDMARK,
            0.0,
            0.0,
        ));
        let mut beyond = three_rooms(beyond_the_door(), player_eye(arrives));
        beyond.seam_windows = windows(&[&[MIDDLE]]);
        edit_held(&mut beyond);
        deliver(&mut app, beyond, Some(&[MIDDLE]));
        Self { app }
    }

    fn shut() -> Self {
        Self::with(|_| (), |_| ())
    }

    /// Both sides' answers for the host, standing inside the seam: off it but
    /// for the asking, since a tick in there asks for the next level.
    fn sight(&self) -> SeamSight {
        let host = local_pawn(&self.app);
        place(&self.app, host, INSIDE, 0.0, Vec3::ZERO);
        let sight = self.host_sight();
        place(&self.app, host, OUTSIDE, 0.0, Vec3::ZERO);
        sight
    }

    fn host_sight(&self) -> SeamSight {
        let arrivals = self.app.mapped_arrivals(DOOR_SEAM).expect("a held level");
        assert!(arrivals[0].inside_seam);
        assert_eq!(arrivals[0].viewer, Viewer::Local);
        let mut doors = self.app.live_doors().expect("a running level");
        let sight = self.app.seam_sight(DOOR_SEAM, &arrivals[0], &mut doors);
        sight.expect("both sides have a window")
    }

    /// A tick, up to where a frame asks about its seams.
    fn tick(&mut self) {
        run_frame(&mut self.app, &[], 1);
    }

    /// The rest of that frame, and the doors it drew shut.
    fn draw(&mut self) -> Vec<bool> {
        OffscreenFrame::owing(&mut self.app, 0).play(&mut self.app, &TestExit::default());
        self.drawn().to_vec()
    }

    /// The doors the last frame drew shut.
    fn drawn(&self) -> &[bool] {
        &self.app.presentation.blocked_portals
    }

    /// The running level's east door as it stands.
    fn east(&self) -> (EntityId, KinematicMoverComponent) {
        let ctx = script_ctx(&self.app);
        let registry = ctx.registry.borrow();
        registry
            .iter_with_kind(ComponentKind::KinematicMover)
            .find_map(|(id, value)| match value {
                ComponentValue::KinematicMover(mover) if mover.mover_id == 8 => {
                    Some((id, mover.clone()))
                }
                _ => None,
            })
            .expect("the east door")
    }

    /// Tell that door `command`, as a script does.
    fn tell_east(&self, command: MoverCommand) {
        let (id, mut mover) = self.east();
        apply_mover_command(&mut mover, &command);
        let ctx = script_ctx(&self.app);
        ctx.registry.borrow_mut().set_component(id, mover).unwrap();
    }
}

fn east_door(world: &mut LevelWorld) -> &mut LoadedKinematicMover {
    &mut world.kinematic_geometry.movers[1]
}

const BLIND: SeamSight = SeamSight {
    running: Blind::Blind,
    held: Blind::Blind,
};
const SEES_EAST: Blind = Blind::Sees { cell: EAST };

#[test]
fn a_seam_is_blind_only_with_both_sides_blind() {
    let answers = [
        Blind::Blind,
        Blind::Sees { cell: 0 },
        Blind::Capped,
        Blind::NoReach,
        Blind::EyeNotInOpenCell,
    ];
    for running in answers {
        for held in answers {
            let both = running == Blind::Blind && held == Blind::Blind;
            assert_eq!(SeamSight { running, held }.is_blind(), both);
        }
    }
}

// The held level's doors stand where they spawn, whatever the running one's do.
#[test]
fn a_door_opens_the_seam_to_sight_until_it_has_shut_again() {
    let mut seam = Doorway::shut();
    assert_eq!(seam.sight(), BLIND);
    assert_eq!(seam.draw(), SHUT);

    // A script starts it once the frame's ticks are done: that frame draws it
    // shut yet, and the next tick moves it.
    seam.tell_east(MoverCommand::Start);
    assert_eq!(seam.sight(), BLIND);
    assert_eq!(seam.draw(), SHUT);

    let opened = SeamSight {
        running: SEES_EAST,
        held: Blind::Blind,
    };
    seam.tick();
    assert_eq!(seam.drawn(), SHUT, "the last frame's doors, a tick stale");
    assert_eq!(seam.sight(), opened, "part open");
    assert_eq!(seam.draw(), [true, false]);

    for _ in 0..10 {
        seam.tick();
        assert_eq!(seam.sight(), opened);
    }
    seam.tell_east(MoverCommand::Reverse);
    // 8 m at 100 m/s: home on its fifth tick, which the frame blends from open.
    for tick in 1..=5 {
        seam.tick();
        assert_eq!(seam.sight(), opened, "tick {tick} on its way home");
        assert_eq!(seam.draw(), [true, false], "tick {tick}");
    }
    seam.tick();
    assert_eq!(seam.drawn(), [true, false]);
    assert_eq!(seam.sight(), BLIND);
    assert_eq!(seam.draw(), SHUT);
}

// It turns at its shut end for as long as it waits there.
#[test]
fn a_door_that_turns_between_two_waypoints_hides_nothing_while_it_runs() {
    let mut seam = Doorway::with(
        |world| {
            let door = east_door(world);
            door.move_mode = 1;
            door.wait_ms = 200.0;
            door.spin_axis = Vec3::Y;
            door.spin_speed_deg_s = 90.0;
        },
        |_| (),
    );
    assert_eq!(seam.sight(), BLIND, "not started");
    seam.tell_east(MoverCommand::Start);
    let mut home = 0;
    for tick in 0..60 {
        seam.tick();
        assert_eq!(seam.sight().running, SEES_EAST, "tick {tick}");
        let (_, mut door) = seam.east();
        assert_ne!(door.spin_angle_rad, 0.0);
        door.was_active_this_tick = false;
        home += u32::from(mover_is_docked_closed(&door));
    }
    assert!(home > 5, "but for its running, it stood at its shut end");
}

#[test]
fn a_door_beyond_the_seam_counts_shut_only_if_it_waits_to_be_told() {
    type Edit = fn(&mut LoadedKinematicMover);
    let cases: [(&str, Edit, Blind); 4] = [
        ("waits to be told", |_| (), Blind::Blind),
        (
            "sets off by itself",
            |door| door.start_on_spawn = true,
            SEES_EAST,
        ),
        ("has one waypoint", |door| door.nodes.truncate(1), SEES_EAST),
        (
            "seals nothing",
            |door| door.sealed_portal_ids.clear(),
            SEES_EAST,
        ),
    ];
    for (label, edit, held) in cases {
        let seam = Doorway::with(|_| (), |world| edit(east_door(world)));
        let running = Blind::Blind;
        assert_eq!(seam.sight(), SeamSight { running, held }, "{label}");
    }
}

// What the first frame draws is another question: there a door that sets off by
// itself has not moved yet.
#[test]
fn a_door_that_sets_off_by_itself_is_drawn_shut_on_a_first_frame_and_hides_nothing() {
    let edit = |world: &mut LevelWorld| east_door(world).start_on_spawn = true;
    let seam = Doorway::with(|_| (), edit);
    let held = seam.app.held_seam().expect("a held level");
    assert_eq!(held.blocked_at_spawn, [true, false]);
    let mut drawn = Vec::new();
    let world = seam.app.held_level().unwrap().world;
    let movers = held.movers.components();
    crate::scene_presentation::seal_blocked_portals(&mut drawn, Some(world), movers);
    assert_eq!(drawn, SHUT);
}

#[test]
fn an_eye_that_would_arrive_outside_the_far_seam_is_not_blind_there() {
    let elsewhere = |world: &mut LevelWorld| world.seam_windows = windows(&[&[EAST]]);
    let sight = Doorway::with(|_| (), elsewhere).sight();
    assert_eq!(sight.running, Blind::Blind);
    assert_eq!(sight.held, Blind::Sees { cell: MIDDLE });
}

// The rooms, the doors and the seams' brushes stay as they are.
#[test]
fn each_sides_seam_is_the_cells_its_level_records() {
    let wider = |world: &mut LevelWorld| {
        world.seam_windows = windows(&[&[MIDDLE, EAST], &[EAST]]);
        east_door(world).sealed_portal_ids.clear();
    };
    let narrow = |world: &mut LevelWorld| east_door(world).sealed_portal_ids.clear();
    let sees = |running, held| SeamSight { running, held };
    assert_eq!(Doorway::with(wider, wider).sight(), BLIND);
    assert_eq!(
        Doorway::with(narrow, wider).sight(),
        sees(SEES_EAST, Blind::Blind)
    );
    assert_eq!(
        Doorway::with(wider, narrow).sight(),
        sees(Blind::Blind, SEES_EAST)
    );
}

#[test]
fn a_walk_that_cannot_tell_is_not_blind_on_either_side() {
    let solid = |world: &mut LevelWorld| world.cells[MIDDLE as usize].is_solid = true;
    let bare = |world: &mut LevelWorld| {
        world.has_portals = false;
        world.portals.clear();
        world.kinematic_geometry.movers.clear();
    };
    let sees = |running, held| SeamSight { running, held };
    // The running level turns so with its player already in there.
    let running = |edit: &dyn Fn(&mut LevelWorld)| {
        let mut seam = Doorway::shut();
        edit(seam.app.level.as_mut().unwrap());
        seam
    };
    let held = |edit: &dyn Fn(&mut LevelWorld)| Doorway::with(|_| (), edit);
    let cases = [
        (running(&solid), sees(Blind::EyeNotInOpenCell, Blind::Blind)),
        (held(&solid), sees(Blind::Blind, Blind::EyeNotInOpenCell)),
        (running(&bare), sees(Blind::NoReach, Blind::Blind)),
        (held(&bare), sees(Blind::Blind, Blind::NoReach)),
    ];
    for (seam, expected) in cases {
        assert_eq!(seam.sight(), expected);
    }
}

#[test]
fn a_seam_with_no_window_on_a_side_or_no_level_held_has_no_answer() {
    let bare = |world: &mut LevelWorld| world.seam_windows = None;
    let mut seam = Doorway::with(|_| (), bare);
    place(&seam.app, local_pawn(&seam.app), INSIDE, 0.0, Vec3::ZERO);
    let arrivals = seam.app.mapped_arrivals(DOOR_SEAM).unwrap();
    let mut doors = seam.app.live_doors().unwrap();
    let ask = |app: &App, doors: &mut _| app.seam_sight(DOOR_SEAM, &arrivals[0], doors);
    assert_eq!(ask(&seam.app, &mut doors), None);

    let mut whole = Doorway::shut();
    place(&whole.app, local_pawn(&whole.app), INSIDE, 0.0, Vec3::ZERO);
    assert_eq!(ask(&whole.app, &mut doors), Some(BLIND));
    whole.app.level.as_mut().unwrap().seam_windows = None;
    assert_eq!(ask(&whole.app, &mut doors), None);

    seam.app = loading_past_the_door();
    assert_eq!(ask(&seam.app, &mut doors), None);
}

// Each player is asked about alone, by their own pawn's eye.
#[test]
fn a_guest_in_another_room_sees_what_the_host_does_not() {
    let mut seam = Doorway::shut();
    place(&seam.app, local_pawn(&seam.app), INSIDE, 0.0, Vec3::ZERO);
    // Past the east doorway, and in the seam's volume for its width.
    let mut guest_at = INSIDE;
    guest_at.x = 24.2;
    let guest = seat_guest(&mut seam.app, guest_at, 0.0);
    let level = seam.app.level.as_mut().unwrap();
    let CellLocatorNodeData { plane_distance, .. } = &mut level.cell_locator_nodes[1];
    *plane_distance = 23.0;
    let arrivals = seam.app.mapped_arrivals(DOOR_SEAM).unwrap();
    let mut doors = seam.app.live_doors().unwrap();
    let sights: Vec<_> = arrivals
        .iter()
        .map(|arrival| {
            assert!(arrival.inside_seam);
            let sight = seam.app.seam_sight(DOOR_SEAM, arrival, &mut doors).unwrap();
            (arrival.viewer, sight.running)
        })
        .collect();
    assert_eq!(
        sights,
        [
            (Viewer::Local, Blind::Blind),
            (Viewer::Remote(guest), Blind::Sees { cell: EAST }),
        ]
    );
}

// The seams are asked about between the first two; the rest of the frame is what
// [`Doorway::draw`] plays.
#[test]
fn a_frame_reads_the_doors_it_draws_after_its_ticks_and_its_script_drain() {
    let frame = crate::frame_loop::source::redraw_in_execution_order();
    let at = |needle: &str| {
        frame
            .find(needle)
            .unwrap_or_else(|| panic!("no `{needle}`"))
    };
    let order = [
        "fixed_ticks::run(",
        "script_drain::drain_events(",
        "rebuild_blocked_portals(",
    ];
    assert!(order.map(at).is_sorted());
}

// Where a seam's cells come from is one list (`SeamWindowRecord::seam_cells`).
#[test]
fn the_sight_check_reads_the_recorded_seam_cells_and_no_brush() {
    let source = include_str!("../seam_transition/sight.rs");
    let code: String = source
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect();
    assert!(code.contains(".seam_cells"));
    assert!(!code.contains("brush"));
}
