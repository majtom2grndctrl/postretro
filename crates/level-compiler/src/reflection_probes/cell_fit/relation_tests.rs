use super::super::test_fixtures::{Kind, fluid, open_strip, placed, strip};
use super::*;

#[test]
fn relation_lists_every_cell_a_probes_bound_faces_touch() {
    // Two faces per cell: cell 0 holds faces 0–1, cell 1 faces 2–3, cell 2
    // faces 4–5.
    let cells = open_strip(3, 2);
    // Fluid face 0 lies in cell 0; face 1 crosses from cell 1 into cell 2.
    let volumes = fluid(&[(1.0, 2.0), (5.0, 9.0)]);
    let probes = [
        // World faces in cells 0 and 1: both cells, once each.
        placed(&[], &[1, 2, 3]),
        // A fluid face across two cells.
        placed(&[1], &[]),
        // Water in cell 0 and a glossy face in cell 2.
        placed(&[0], &[5]),
    ];

    let relation = bake_relation(&probes, &cells, &volumes).unwrap();

    assert_eq!(relation.probe_count(), 3);
    assert_eq!(relation.cells_of(0), [0, 1]);
    assert_eq!(relation.cells_of(1), [1, 2]);
    assert_eq!(relation.cells_of(2), [0, 2]);
    assert_eq!(relation.entry_count(), 6);
}

#[test]
fn relation_moves_with_a_bound_face_across_a_cell_boundary() {
    let cells = open_strip(2, 1);
    let probes = [placed(&[0], &[])];
    let inside = bake_relation(&probes, &cells, &fluid(&[(1.0, 2.0)])).unwrap();
    let moved = bake_relation(&probes, &cells, &fluid(&[(5.0, 6.0)])).unwrap();
    assert_eq!(inside.cells_of(0), [0]);
    assert_eq!(moved.cells_of(0), [1]);
}

#[test]
fn fluid_faces_never_list_solid_or_exterior_cells() {
    // The face spans all three cells' bounds; only the open cell counts, as
    // no camera stands in the others and the runtime never draws them.
    let cells = strip(&[Kind::Solid, Kind::Open, Kind::Exterior], 1);
    let relation = bake_relation(&[placed(&[0], &[])], &cells, &fluid(&[(1.0, 11.0)])).unwrap();
    assert_eq!(relation.cells_of(0), [1]);
}

#[test]
fn a_world_face_no_cell_holds_fails_the_relation() {
    let cells = open_strip(2, 1);
    let error = bake_relation(&[placed(&[], &[2])], &cells, &fluid(&[])).unwrap_err();
    assert!(format!("{error}").contains("world face 2"), "{error}");
}

#[test]
fn inverted_relation_lists_each_cells_probes_ascending() {
    let cells = open_strip(3, 1);
    let probes = [placed(&[], &[2]), placed(&[], &[0, 2]), placed(&[], &[1])];
    let by_cell = bake_relation(&probes, &cells, &fluid(&[]))
        .unwrap()
        .probes_by_cell(3)
        .unwrap();
    assert_eq!(by_cell.probes_in(0), [1]);
    assert_eq!(by_cell.probes_in(1), [2]);
    assert_eq!(by_cell.probes_in(2), [0, 1]);
    assert!(by_cell.probes_in(3).is_empty());
}
