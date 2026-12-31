//! Where players would stand in a level held past a seam, and the cells it
//! settles on for them.
//! See: context/lib/entity_model.md §7e · context/lib/rendering_pipeline.md §4 (Seam windows)

use postretro_foundation::Seat;
use postretro_level_format::cell_residency_set::{
    CellResidencySetSection, DEFAULT_LEAD, ResidencyEntry,
};
use postretro_level_loader::{CellData, CellLocatorChild, LevelWorld};
use postretro_physics::movement::seam_arrival::LandmarkRelative;
use postretro_visibility::VisibleCells;

use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::spawn_pose_handoff_fixtures::standing_on;
use super::*;
use crate::seam_transition::{SettleKey, Viewer};

const INSIDE: Vec3 = Vec3::new(21.0, 1.2, 1.0);
const OUTSIDE: Vec3 = Vec3::new(-10.0, 1.2, -10.0);
const YAW: f32 = 0.3;

/// The level past the door held, the host at `host` and a guest at `guest`,
/// both facing [`YAW`].
fn held_with(host: Vec3, guest: Vec3) -> (App, Viewer) {
    let mut app = loading_past_the_door();
    deliver(&mut app, beyond_the_door(), Some(&[0]));
    let pawn = local_pawn(&app);
    place(&app, pawn, host, YAW, Vec3::ZERO);
    app.camera.yaw = YAW;
    let guest = seat_guest(&mut app, guest, YAW);
    (app, Viewer::Remote(guest))
}

fn beyond_landmark(position: Vec3) -> Vec3 {
    destination_body(&LandmarkRelative::at_rest(
        position - SOURCE_LANDMARK,
        YAW,
        0.0,
    ))
}

#[test]
fn each_player_maps_by_the_landmark_inside_the_seam_and_to_a_start_outside_it() {
    let points = spawn_points(2);
    let start = |index| Some((index, standing_on(&points, index as usize)));
    let beside = INSIDE + Vec3::Z;
    let cases = [
        ((INSIDE, None), (beside, None)),
        ((INSIDE, None), (OUTSIDE, start(0))),
        ((OUTSIDE, start(0)), (INSIDE, None)),
        ((OUTSIDE, start(0)), (OUTSIDE + Vec3::Z, start(1))),
    ];
    for (host, guest) in cases {
        let (app, remote) = held_with(host.0, guest.0);
        let arrivals = app.mapped_arrivals(DOOR_SEAM).expect("a held level");
        let viewers: Vec<Viewer> = arrivals.iter().map(|arrival| arrival.viewer).collect();
        assert_eq!(viewers, [Viewer::Local, remote]);
        for (arrival, (stands, starts)) in arrivals.iter().zip([host, guest]) {
            let who = arrival.viewer;
            assert_eq!(arrival.inside_seam, starts.is_none(), "{who:?}");
            assert_eq!(arrival.start, starts.map(|(index, _)| index), "{who:?}");
            let body = starts.map_or_else(|| beyond_landmark(stands), |(_, body)| body);
            assert!(arrival.body.distance(body) < 1e-3, "{who:?}: {arrival:?}");
            assert!(arrival.eye.distance(player_eye(body)) < 1e-3, "{who:?}");
            if starts.is_none() {
                assert!((arrival.yaw - (YAW + DESTINATION_YAW)).abs() < 1e-4);
            }
        }
    }
}

#[test]
fn a_level_not_held_yet_maps_nobody() {
    let app = loading_past_the_door();
    assert_eq!(app.mapped_arrivals(DOOR_SEAM), None);
}

#[test]
fn a_settle_names_a_start_only_for_the_local_player_and_only_once_someone_crosses() {
    let cases = [
        ("both walk up", OUTSIDE, OUTSIDE, false, None),
        ("both arrive", INSIDE, INSIDE, false, None),
        ("the guest stays out", INSIDE, OUTSIDE, false, None),
        ("the host stays out", OUTSIDE, INSIDE, false, Some(0)),
        ("a wait is open", OUTSIDE, OUTSIDE, true, Some(0)),
    ];
    for (label, host, guest, wait_open, start) in cases {
        let (mut app, _) = held_with(host, guest);
        if wait_open {
            app.seam_transition.stand_wait_at(DOOR_SEAM);
        }
        let arrivals = app.mapped_arrivals(DOOR_SEAM).unwrap();
        let (_, generation) = app.seam_transition.prefetch().unwrap();
        let named = SettleKey {
            generation,
            seam: DOOR_SEAM,
            start,
        };
        assert_eq!(app.settle_key(DOOR_SEAM, &arrivals), named, "{label}");
        // As the frame's own step finds it, whatever it leaves out.
        app.settle_held_prefetch();
        assert!(app.held_settled(&named), "{label}");
    }
}

const NEAR: u32 = DEFAULT_LEAD;
const FAR: u32 = DEFAULT_LEAD + 1;
/// The first player starts in this cell of [`demanding_world`].
const START: u32 = 4;
const BEHIND: u32 = 6;
const ABOVE: u32 = 7;

/// The level past the door with it in cells 0 and 1, each cell's baked demand
/// told, and round the first start a cell behind and one above.
fn demanding_world() -> LevelWorld {
    let demands: [&[(u32, u32)]; 9] = [
        &[(0, 0), (2, NEAR), (8, FAR)],
        &[(1, 0), (3, NEAR)],
        &[(2, 0), (8, 0)],
        &[(3, 0)],
        &[(START, 0), (5, NEAR), (8, FAR)],
        &[(5, 0)],
        &[(BEHIND, 0)],
        &[(ABOVE, 0)],
        &[(8, 0)],
    ];
    let mut world = with_cells(beyond_the_door(), demands.len());
    world.seam_windows = windows(&[&[0, 1]]);
    world.cell_locator_root = CellLocatorChild::Cell(START as usize);
    let mut offsets = vec![0];
    let mut entries = Vec::new();
    for demand in demands {
        entries.extend(
            demand
                .iter()
                .map(|&(cell_id, lead)| ResidencyEntry { lead, cell_id }),
        );
        offsets.push(entries.len() as u32);
    }
    world.cell_residency_set = Some(CellResidencySetSection {
        max_lead: FAR,
        offsets,
        entries,
    });
    // The first start stands at the origin, facing -z.
    let mut stand = |cell: u32, centre: Vec3| {
        let cell = &mut world.cells[cell as usize];
        cell.bounds_min = centre - Vec3::ONE;
        cell.bounds_max = centre + Vec3::ONE;
        cell.is_drawable = true;
        cell.face_count = 1;
    };
    stand(BEHIND, Vec3::new(0.0, 1.0, 12.0));
    stand(ABOVE, Vec3::new(0.0, 14.0, 0.0));
    world
}

fn settles_on(app: &App) -> (u32, Vec<u32>) {
    let held = app.level_loads.held().expect("a held level");
    let target = held.settle_target.as_ref().expect("a frame drove it");
    let VisibleCells::Culled(cells) = &target.cells else {
        panic!("it names its cells");
    };
    (target.camera_cell, cells.clone())
}

#[test]
fn a_held_level_settles_on_what_its_seams_cells_demand_and_on_a_starts_every_view() {
    let mut app = loading_past_the_door();
    deliver(&mut app, demanding_world(), Some(&[0, 1]));
    let pawn = local_pawn(&app);
    place(&app, pawn, INSIDE, YAW, Vec3::ZERO);
    frame(&mut app, DOOR_REGION);
    assert_eq!(settles_on(&app), (0, vec![0, 1, 2, 3]), "at the play lead");

    // The host steps out as a guest stands in: the start they would take.
    place(&app, pawn, OUTSIDE, YAW, Vec3::ZERO);
    seat_guest(&mut app, INSIDE, YAW);
    frame(&mut app, DOOR_REGION);
    let every = vec![0, 1, 2, 3, START, 5, BEHIND, ABOVE];
    assert_eq!(settles_on(&app), (0, every));

    place(&app, pawn, INSIDE, YAW, Vec3::ZERO);
    frame(&mut app, DOOR_REGION);
    assert_eq!(settles_on(&app), (0, vec![0, 1, 2, 3]), "and not once back");
}

#[test]
fn a_seam_in_no_cell_settles_on_one_cell_of_its_region() {
    let mut app = loading_past_the_door();
    let mut world = demanding_world();
    let record = &mut world.seam_windows.as_mut().unwrap().records[0];
    record.seam_cells.clear();
    record.region_cells = vec![1, 2];
    deliver(&mut app, world, Some(&[]));
    let pawn = local_pawn(&app);
    place(&app, pawn, INSIDE, YAW, Vec3::ZERO);
    frame(&mut app, DOOR_REGION);
    assert_eq!(settles_on(&app), (1, vec![1, 3]));
}

#[test]
fn a_settle_answers_only_for_the_key_last_driven() {
    let mut app = loading_past_the_door();
    let key = |app: &App, start| SettleKey {
        generation: app.seam_transition.prefetch().unwrap().1,
        seam: DOOR_SEAM,
        start,
    };
    let seam = key(&app, None);
    assert!(!app.held_settled(&seam), "nothing is held");
    deliver(&mut app, beyond_the_door(), Some(&[0]));
    assert!(!app.held_settled(&seam), "nothing drove it");
    let start = key(&app, Some(0));
    let stale = SettleKey {
        generation: seam.generation - 1,
        ..seam
    };
    // With no set to stream into, all a driven key asks for is there.
    for driven in [&seam, &start, &seam] {
        app.drive_held_level(driven);
        app.drive_held_level(&stale);
        for asked in [&seam, &start, &stale] {
            assert_eq!(app.held_settled(asked), asked == driven, "{asked:?}");
        }
    }
}

#[test]
fn an_eye_in_a_solid_or_an_exterior_cell_counts_as_where_it_was() {
    let mut app = two_seam_app();
    let closed: [fn(&mut CellData); 2] =
        [|cell| cell.is_solid = true, |cell| cell.is_exterior = true];
    for close in closed {
        app.step_seams(DOOR_REGION);
        let level = app.level.as_mut().unwrap();
        let open = level.cells[0].clone();
        close(&mut level.cells[0]);
        app.step_seams(0);
        assert_eq!(app.eye_cells.of(Viewer::Local), Some(DOOR_REGION));
        app.level.as_mut().unwrap().cells[0] = open;
        app.step_seams(0);
        assert_eq!(app.eye_cells.of(Viewer::Local), Some(0));
    }
}

#[test]
fn a_joined_player_is_followed_by_the_cell_of_their_own_eye() {
    let mut app = two_seam_app();
    let guest = Viewer::Remote(seat_guest(&mut app, OUTSIDE, 0.0));
    app.step_seams(DOOR_REGION);
    assert_ne!(guest, Viewer::Remote(Seat(0)));
    assert_eq!(app.eye_cells.of(Viewer::Local), Some(DOOR_REGION));
    assert_eq!(app.eye_cells.of(guest), Some(0));

    super::lifecycle_test_fixtures::connect_test_app_as_client(&mut app);
    app.session.as_mut().unwrap().seat_table = None;
    app.step_seams(DOOR_REGION);
    assert_eq!(app.eye_cells.of(Viewer::Local), Some(DOOR_REGION));
    assert_eq!(
        app.eye_cells.of(guest),
        None,
        "a client follows its own alone"
    );
}
