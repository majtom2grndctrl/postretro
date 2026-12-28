use std::path::Path;

use postretro_level_format::cells::CellsSection;
use postretro_level_format::map_entity::MapEntityRecord;
use postretro_level_format::portal_graph::portal_graph_from_sections;
use postretro_level_format::portals::PortalsSection;
use postretro_level_format::{SectionId, read_container, section_data_from_bytes};

use super::*;
use crate::level_load::cell_row_test_fixture::cells_in_a_row;
use crate::startup::lifecycle::tests::level_world;

/// Five cells, the fourth of them solid: no path reaches the last.
fn row() -> LevelWorld {
    let mut world = level_world("arrival_cells", 1);
    cells_in_a_row(&mut world, &[0.0, 40.0, 50.0, 60.0, 70.0, 80.0], &[3]);
    world
}

fn held(cells: &ArrivalCells) -> Vec<u32> {
    (0..5).filter(|&cell| cells.hold(Some(cell))).collect()
}

/// Arrival in the cells `seam` of [`row`], a map entity at each of `stand`.
fn placing(stand: &[f32], seam: &[u32]) -> ArrivalCells {
    placing_in(row(), stand, seam)
}

fn placing_in(mut world: LevelWorld, stand: &[f32], seam: &[u32]) -> ArrivalCells {
    let standing_at = |&x: &f32| MapEntityRecord {
        origin: [x, 1.0, 0.0],
        ..Default::default()
    };
    world.map_entities = stand.iter().map(standing_at).collect();
    let window = SeamWindowCells {
        seam: seam.to_vec(),
        region: vec![0, 1, 2],
        window: vec![0, 1, 2, 4],
    };
    ArrivalCells::at_seam(&world, &window)
}

// The seam's own cells, not its region or window, and what is added to them.
#[test]
fn the_swap_frame_places_in_the_seams_cells_and_those_added() {
    let cells = placing(&[20.0, 55.0], &[2]);
    assert_eq!(held(&cells), [2]);
    assert!(!cells.hold(None), "in no cell");
    let cells = cells.also_placing(&[4, 0, 2]);
    assert_eq!(held(&cells), [0, 2, 4]);
    assert_eq!(cells.nearest_first(), [1, 0], "the order stays the seam's");
}

#[test]
fn distances_run_along_portals_from_the_seams_cells() {
    let meters: Vec<f64> = meters_by_cell(&row(), &[2])
        .into_iter()
        .map(|meters| (meters * 1000.0).round() / 1000.0)
        .collect();
    // Centre to portal to centre: the open three stand at 20, 45 and 55.
    assert_eq!(meters, [35.0, 10.0, 0.0, f64::INFINITY, f64::INFINITY]);
}

// What stands in solid or past it comes last, and map order breaks each tie.
#[test]
fn every_placement_has_its_cell_and_its_turn_before_the_swap() {
    let cells = placing(&[75.0, 45.0, 65.0, 20.0, 55.0, 52.0], &[2]);
    let stand: Vec<Option<u32>> = (0..6).map(|ordinal| cells.cell_of(ordinal)).collect();
    assert_eq!(stand, [Some(4), Some(1), None, Some(0), Some(2), Some(2)]);
    assert_eq!(cells.nearest_first(), [4, 5, 1, 3, 0, 2]);
}

// The compiler's windows are measured over its graph of the sections it packs.
#[test]
fn a_baked_level_loads_with_the_portal_graph_the_compiler_measured() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl");
    let baked = std::fs::read(&path).expect("the level is checked in");
    let meta = read_container(&mut baked.as_slice()).unwrap();
    let section = |id: SectionId| {
        let data = section_data_from_bytes(&baked, &meta, id as u32).unwrap();
        data.expect("the level has it")
    };
    let compiled = portal_graph_from_sections(
        &CellsSection::from_bytes(section(SectionId::Cells)).unwrap(),
        &PortalsSection::from_bytes(section(SectionId::Portals)).unwrap(),
    );
    assert!(!compiled.portals.is_empty());
    let world = postretro_level_loader::load_prl(path.to_str().unwrap()).unwrap();
    assert_eq!(portal_graph(&world), compiled);
}

// A region can supply a window whose seam brushes touch no cell.
#[test]
fn a_seam_in_no_cell_places_nothing_first_and_orders_nothing() {
    let cells = placing(&[75.0, 45.0, 55.0], &[]);
    assert_eq!(held(&cells), [0; 0]);
    assert_eq!(cells.nearest_first(), [0, 1, 2], "map order");
}

// What stands in the seam's cells still comes first.
#[test]
fn a_level_with_no_portals_orders_its_seams_cells_alone() {
    let mut world = row();
    world.portals.clear();
    world.has_portals = false;
    let cells = placing_in(world, &[20.0, 45.0, 55.0], &[2]);
    assert_eq!(held(&cells), [2]);
    assert_eq!(cells.nearest_first(), [2, 0, 1]);
}

// A seam's brushes can touch a cell nothing stands in.
#[test]
fn a_seam_that_names_a_solid_cell_places_and_orders_by_the_others() {
    let cells = placing(&[65.0, 20.0, 55.0], &[2, 3]);
    assert_eq!(cells.cell_of(0), None);
    assert!(!cells.hold(cells.cell_of(0)));
    assert_eq!(cells.nearest_first(), [2, 1, 0]);
}

#[test]
fn a_placement_stands_in_the_cell_it_is_drawn_from_or_none() {
    for (x, cell) in [
        (45.0, Some(1)),
        (50.0, Some(2)),
        (49.999, Some(1)),
        (65.0, None),
        (75.0, Some(4)),
    ] {
        assert_eq!(placing(&[x], &[]).cell_of(0), cell, "at {x}");
    }
}
