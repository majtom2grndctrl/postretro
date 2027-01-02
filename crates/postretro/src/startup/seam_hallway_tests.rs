//! A hallway with two bends and no doors, the whole of it one seam: from its
//! middle a player sees neither end, and only there does it swap.
//! See: context/lib/entity_model.md §7e (Seamless crossing)

use std::time::{Duration, Instant};

use postretro_level_format::environment_volumes::EnvironmentBrush;
use postretro_level_loader::{CellLocatorChild, CellLocatorNodeData, LevelWorld};
use postretro_visibility::Blind;

use super::seam_doorway_test_fixtures::*;
use super::seam_prefetch_test_fixtures::*;
use super::seam_test_fixtures::*;
use super::*;

const NEAR: u32 = 0;
const ENTRY: u32 = 1;
const BETWEEN_BENDS: u32 = 2;
const EXIT: u32 = 3;
const FAR: u32 = 4;
const HALLWAY: [u32; 3] = [ENTRY, BETWEEN_BENDS, EXIT];

/// Each cell's corners from the seam's landmark: a room, a leg in from it, the
/// long leg across, a leg out, a room. The bends are at the long leg's ends.
const CELLS: [(Vec3, Vec3); 5] = [
    (Vec3::new(-60.0, 0.0, -40.0), Vec3::new(-9.0, 4.0, 40.0)),
    (Vec3::new(-9.0, 0.0, -11.0), Vec3::new(-1.5, 4.0, -8.0)),
    (Vec3::new(-1.5, 0.0, -11.0), Vec3::new(1.5, 4.0, 11.0)),
    (Vec3::new(1.5, 0.0, 8.0), Vec3::new(9.0, 4.0, 11.0)),
    (Vec3::new(9.0, 0.0, -40.0), Vec3::new(60.0, 4.0, 40.0)),
];

/// `world` as that hallway about `landmark`, facing `yaw`, its first seam the
/// hallway's three legs.
fn bent_hallway(mut world: LevelWorld, landmark: Vec3, yaw: f32) -> LevelWorld {
    let turn = glam::Quat::from_rotation_y(yaw);
    let place = |point: Vec3| landmark + turn * point;
    let spans = |min: Vec3, max: Vec3| {
        let (a, b) = (place(min), place(max));
        (a.min(b), a.max(b))
    };
    let cells = CELLS.map(|(min, max)| spans(min, max));
    world.cells = cells.map(|(min, max)| open_room(min, max)).to_vec();
    // Portal `n` leads from cell `n` to the next.
    world.cell_portal_refs = vec![0, 0, 1, 1, 2, 2, 3, 3];
    let refs = [(0, 1), (1, 2), (3, 2), (5, 2), (7, 1)];
    for (cell, (start, count)) in world.cells.iter_mut().zip(refs) {
        (cell.portal_ref_start, cell.portal_ref_count) = (start, count);
    }
    let way_through = |front: u32| {
        let (narrow, x) = match front {
            NEAR | ENTRY => (CELLS[ENTRY as usize], CELLS[front as usize].1.x),
            _ => (CELLS[EXIT as usize], CELLS[front as usize].1.x),
        };
        let at = |corner: Vec3| Vec3::new(x, corner.y, corner.z);
        let mut portal = doorway(at(narrow.0), at(narrow.1), front, front + 1);
        portal
            .polygon
            .iter_mut()
            .for_each(|point| *point = place(*point));
        portal
    };
    world.portals = [NEAR, ENTRY, BETWEEN_BENDS, EXIT].map(way_through).to_vec();
    world.has_portals = true;
    world.kinematic_geometry.movers.clear();

    let normal = turn * Vec3::X;
    let split = |front: u32, back| CellLocatorNodeData {
        plane_normal: normal,
        plane_distance: normal.dot(place(Vec3::X * CELLS[front as usize].0.x)),
        front: CellLocatorChild::Cell(front as usize),
        back,
    };
    world.cell_locator_root = CellLocatorChild::Node(0);
    world.cell_locator_nodes = vec![
        split(FAR, CellLocatorChild::Node(1)),
        split(EXIT, CellLocatorChild::Node(2)),
        split(BETWEEN_BENDS, CellLocatorChild::Node(3)),
        split(ENTRY, CellLocatorChild::Cell(NEAR as usize)),
    ];

    let legs = HALLWAY.map(|cell| cells[cell as usize]);
    let legs: Vec<EnvironmentBrush> = legs.map(|(min, max)| box_brush(min, max)).to_vec();
    world.seams.seams[usize::from(DOOR_SEAM)].brushes = legs;
    world
}

/// The host in the near room, the next level loaded.
fn hallway() -> Doorway {
    let mut running = bent_hallway(two_seam_world(THIRD), SOURCE_LANDMARK, 0.0);
    running.seam_windows = windows(&[&HALLWAY, &[FAR]]);
    let mut app = seam_app();
    install(&mut app, SOURCE, running);
    frame(&mut app, ENTRY);
    frame(&mut app, ENTRY);
    let mut beyond = bent_hallway(beyond_the_door(), DESTINATION_LANDMARK, DESTINATION_YAW);
    beyond.seam_windows = windows(&[&HALLWAY]);
    deliver(&mut app, beyond, Some(&HALLWAY));
    let mut seam = Doorway { app, cell: ENTRY };
    seam.finish_frame();
    seam
}

/// Where a body stands on the hallway's floor, by its place from the landmark.
fn on_the_floor(x: f32, z: f32) -> Vec3 {
    SOURCE_LANDMARK + Vec3::new(x, INSIDE.y, z)
}

// Both levels build the hallway alike, one turned, so both answer alike.
#[test]
fn only_the_middle_of_a_bent_hallway_sees_neither_end() {
    let seam = hallway();
    let spots = [
        ("the leg in", -6.0, -9.5, Some(NEAR)),
        ("the first bend", 0.0, -9.5, Some(NEAR)),
        ("just past it", 0.0, -5.0, None),
        ("the middle", 0.0, 0.0, None),
        ("short of the second", 0.0, 5.0, None),
        ("the second bend", 0.0, 9.5, Some(FAR)),
        ("the leg out", 6.0, 9.5, Some(FAR)),
    ];
    for (spot, x, z, room) in spots {
        seam.stand_host(on_the_floor(x, z));
        let sight = seam.host_sight();
        let expected = room.map_or(Blind::Blind, |cell| Blind::Sees { cell });
        assert_eq!((sight.running, sight.held), (expected, expected), "{spot}");
    }
}

// From either end: the player walks on while the seam waits, and it swaps under
// them once the bend hides the room behind.
#[test]
fn a_bent_hallway_swaps_as_its_player_passes_the_bend() {
    for from in [-1.0, 1.0] {
        let mut seam = hallway();
        let mut now = Instant::now();
        let mut step = |seam: &mut Doorway, x: f32, z: f32| {
            seam.stand_host(on_the_floor(x, z));
            now += Duration::from_millis(50);
            seam.frame(now);
            seam.app.seam_transition.swap_queued()
        };
        for metres in 0..8 {
            let x = from * (8.0 - metres as f32);
            assert!(!step(&mut seam, x, from * 9.5), "it swaps on the leg in");
            assert!(seam.app.seam_transition.wait_open());
        }
        let short_of_the_middle = (0..=38).map(|quarter| 9.5 - quarter as f32 * 0.25);
        let hidden = short_of_the_middle
            .into_iter()
            .find(|&z| step(&mut seam, 0.0, from * z));
        // The far edge of the opening behind them leaves sight at 7.4 m.
        let hidden = hidden.expect("it swaps before the middle");
        assert!((6.0..7.4).contains(&hidden), "{hidden} m from the middle");

        seam.boundary();
        assert_eq!(seam.runs(), DESTINATION);
        assert_eq!(seam.app.boot_state, BootState::Running);
        assert!(seam.app.level_requests.is_empty());
        let host = transform(&seam.app, local_pawn(&seam.app)).position;
        let arrival = arrives_from(on_the_floor(0.0, from * hidden));
        assert!(host.distance(arrival) < 1e-3, "{host} for {arrival}");
    }
}
