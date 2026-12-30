use glam::Vec3;
use postretro_level_loader::{CellLocatorChild, LevelWorld};

use super::{Blind, blind, cells_in_all_directions};
use crate::region_walk::PortalWalkScratch;
use crate::region_walk::test_fixtures::{
    axis_node, axis_rect, boxes_world, open_lattice, portal, stacked_slab_shaft,
};

/// Three 4 m rooms in a row along X, 3 m high, joined by full doorways: portal
/// 0 between rooms 0 and 1, portal 1 between rooms 1 and 2.
fn three_rooms() -> LevelWorld {
    let room = |i: f32| {
        (
            Vec3::new(4.0 * i, 0.0, 0.0),
            Vec3::new(4.0 * i + 4.0, 3.0, 4.0),
        )
    };
    let door = |x: f32| axis_rect(0, x, [0.0, 0.0], [3.0, 4.0]);
    let cell = CellLocatorChild::Cell;
    boxes_world(
        &[room(0.0), room(1.0), room(2.0)],
        vec![portal(door(4.0), 0, 1), portal(door(8.0), 1, 2)],
        (
            CellLocatorChild::Node(0),
            vec![
                axis_node(0, 4.0, CellLocatorChild::Node(1), cell(0)),
                axis_node(0, 8.0, cell(2), cell(1)),
            ],
        ),
    )
}

const MIDDLE: Vec3 = Vec3::new(6.0, 1.6, 2.0);

fn look(eye: Vec3, cells: &[u32], world: &LevelWorld, blocked: &[bool]) -> Blind {
    blind(eye, cells, world, blocked, &mut PortalWalkScratch::new())
}

#[test]
fn an_eye_is_blind_only_with_every_doorway_out_sealed() {
    let world = three_rooms();
    assert_eq!(look(MIDDLE, &[1], &world, &[true, true]), Blind::Blind);
    assert_eq!(
        look(MIDDLE, &[1], &world, &[false, true]),
        Blind::Sees { cell: 0 }
    );
    assert_eq!(
        look(MIDDLE, &[1], &world, &[true, false]),
        Blind::Sees { cell: 2 }
    );
    assert_eq!(look(MIDDLE, &[1], &world, &[]), Blind::Sees { cell: 2 });
    // An open doorway between two cells of the set is not a way out.
    assert_eq!(look(MIDDLE, &[1, 2], &world, &[true, false]), Blind::Blind);
}

#[test]
fn an_eye_whose_own_cell_is_outside_the_set_sees_out() {
    let world = three_rooms();
    assert_eq!(
        look(MIDDLE, &[0], &world, &[true, true]),
        Blind::Sees { cell: 1 }
    );
}

#[test]
fn an_eye_in_a_doorway_sees_both_sides_of_it() {
    let world = three_rooms();
    let doorway = Vec3::new(4.0, 1.6, 2.0);
    let seen = cells_in_all_directions(doorway, &world, &[], &mut PortalWalkScratch::new());
    assert_eq!(seen, Ok(vec![0, 1, 2]));
}

#[test]
fn an_eye_in_the_middle_of_a_lattice_sees_every_way() {
    let grid = open_lattice(5);
    let centre = grid.cell_at(2, 2, 2);
    let eye = grid.centre(centre) + Vec3::new(0.013, 0.021, -0.017);
    let seen = cells_in_all_directions(eye, &grid.world, &[], &mut PortalWalkScratch::new())
        .expect("the walks finish");
    // One step along each axis, both ways: a face of the cube left out would
    // lose one.
    for (i, j, k) in [
        (1, 2, 2),
        (3, 2, 2),
        (2, 1, 2),
        (2, 3, 2),
        (2, 2, 1),
        (2, 2, 3),
    ] {
        assert!(
            seen.contains(&(grid.cell_at(i, j, k) as u32)),
            "{i} {j} {k}"
        );
    }
}

#[test]
fn an_eye_in_a_solid_or_exterior_cell_is_not_blind() {
    let mut world = three_rooms();
    world.cells[1].is_solid = true;
    assert_eq!(
        look(MIDDLE, &[1], &world, &[true, true]),
        Blind::EyeNotInOpenCell
    );
    world.cells[1].is_solid = false;
    world.cells[1].is_exterior = true;
    assert_eq!(
        look(MIDDLE, &[1], &world, &[true, true]),
        Blind::EyeNotInOpenCell
    );
}

#[test]
fn a_world_with_no_portals_is_not_blind() {
    let world = boxes_world(
        &[(Vec3::ZERO, Vec3::splat(4.0))],
        Vec::new(),
        (CellLocatorChild::Cell(0), Vec::new()),
    );
    assert_eq!(look(Vec3::splat(2.0), &[0], &world, &[]), Blind::NoReach);
}

// The locator puts the eye in a cell whose box ends short of it, so a face that looks
// on past the box starts from nothing.
#[test]
fn a_face_that_reaches_no_cell_is_not_blind() {
    let mut world = three_rooms();
    world.cells[1].bounds_max.x = 5.0;
    assert_eq!(look(MIDDLE, &[1], &world, &[true, true]), Blind::NoReach);
}

#[test]
fn a_capped_walk_is_not_blind_even_with_every_cell_in_the_set() {
    let grid = stacked_slab_shaft(40, 60);
    let every: Vec<u32> = (0..grid.world.cells.len() as u32).collect();
    let eye = grid.centre(grid.cell_at(20, 30, 0)) + Vec3::splat(0.01);
    assert_eq!(look(eye, &every, &grid.world, &[]), Blind::Capped);
    // Its own cell answers ahead of any walk.
    let own = grid.cell_at(20, 30, 0) as u32;
    let others: Vec<u32> = every.into_iter().filter(|&cell| cell != own).collect();
    let sees = Blind::Sees { cell: own };
    assert_eq!(look(eye, &others, &grid.world, &[]), sees);
}
