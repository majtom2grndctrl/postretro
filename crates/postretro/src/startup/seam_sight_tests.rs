//! What a player inside a seam sees past it, in the running level and in the
//! one held beyond, behind doors that stand, move, turn or set off by themselves.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §2 (Blind walk)

use postretro_entities::MoverCommand;
use postretro_level_loader::{CellLocatorNodeData, LevelWorld, LoadedKinematicMover};
use postretro_physics::kinematic_mover::mover_is_docked_closed;
use postretro_visibility::Blind;

use super::seam_doorway_test_fixtures::*;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;
use crate::seam_transition::{SeamSight, Side, Viewer};

const BLIND: SeamSight = SeamSight {
    running: Blind::Blind,
    held: Blind::Blind,
};
const SEES_EAST: Blind = Blind::Sees { cell: EAST };

#[test]
fn an_eye_is_blind_on_a_side_only_where_its_walk_says_so() {
    let answers = [
        Blind::Blind,
        Blind::Sees { cell: 0 },
        Blind::Capped,
        Blind::NoReach,
        Blind::EyeNotInOpenCell,
    ];
    for running in answers {
        for held in answers {
            let sight = SeamSight { running, held };
            assert_eq!(sight.is_blind_in(Side::Running), running == Blind::Blind);
            assert_eq!(sight.is_blind_in(Side::Held), held == Blind::Blind);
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

// The rest of the frame after the seams are asked about is what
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
        ".evaluate_seams(",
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
