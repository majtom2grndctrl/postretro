use postretro_level_format::map_entity::MapEntityRecord;

use super::*;
use crate::level_load::cell_row_test_fixture::cells_in_a_row;
use crate::startup::lifecycle::tests::level_world;

/// Five cells, the fourth of them solid: no path reaches the last.
fn row() -> LevelWorld {
    let mut world = level_world("arrival_cells", 1);
    cells_in_a_row(&mut world, &[0.0, 40.0, 50.0, 60.0, 70.0, 80.0], &[3]);
    world
}

fn arriving_in(seam: &[u32]) -> ArrivalCells {
    let window = SeamWindowCells {
        seam: seam.to_vec(),
        region: vec![0, 1, 2],
        window: vec![0, 1, 2, 4],
    };
    ArrivalCells::at_seam(&row(), &window)
}

fn held(cells: &ArrivalCells) -> Vec<u32> {
    (0..5).filter(|&cell| cells.hold(Some(cell))).collect()
}

fn standing_at(x: f32) -> MapEntity {
    MapEntity::from(MapEntityRecord {
        origin: [x, 1.0, 0.0],
        ..Default::default()
    })
}

// The seam's own cells, not its region or window, and what is added to them.
#[test]
fn the_swap_frame_places_in_the_seams_cells_and_those_added() {
    let cells = arriving_in(&[2]);
    assert_eq!(held(&cells), [2]);
    assert!(!cells.hold(None), "in no cell");
    let order = cells.clone();
    let cells = cells.also_placing(&[4, 0, 2]);
    assert_eq!(held(&cells), [0, 2, 4]);
    for cell in 0..5 {
        assert_eq!(cells.meters_to(Some(cell)), order.meters_to(Some(cell)));
    }
}

#[test]
fn distances_run_along_portals_from_the_seams_cells() {
    let cells = arriving_in(&[2]);
    let meters: Vec<f64> = (0..5)
        .map(|cell| (cells.meters_to(Some(cell)) * 1000.0).round() / 1000.0)
        .collect();
    // Centre to portal to centre: the open three stand at 20, 45 and 55.
    assert_eq!(meters, [35.0, 10.0, 0.0, f64::INFINITY, f64::INFINITY]);
    assert_eq!(cells.meters_to(None), f64::INFINITY);
    assert_eq!(cells.meters_to(Some(99)), f64::INFINITY);
}

// A region can supply a window whose seam brushes touch no cell.
#[test]
fn a_seam_in_no_cell_places_nothing_first_and_orders_nothing() {
    let cells = arriving_in(&[]);
    assert_eq!(held(&cells), [0; 0]);
    assert!((0..5).all(|cell| cells.meters_to(Some(cell)) == f64::INFINITY));
}

#[test]
fn a_placement_stands_in_the_cell_it_is_drawn_from_or_none() {
    let world = row();
    for (x, cell) in [
        (45.0, Some(1)),
        (50.0, Some(2)),
        (49.999, Some(1)),
        (65.0, None),
        (75.0, Some(4)),
    ] {
        assert_eq!(placement_cell(&world, &standing_at(x)), cell, "at {x}");
    }
}
