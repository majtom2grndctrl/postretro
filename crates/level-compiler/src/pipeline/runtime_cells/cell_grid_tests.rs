// Cell-grid rows: the engine's cell ceiling, each front end's pitch under it,
// and the cap reading that pitch for its grid lines, least piece and width.
// See: context/lib/build_pipeline.md §Source-format neutrality, §Compiler pipeline

use super::grid_first_tests::{hall_fixture_of_length, within_the_cap};
use super::quake_pitch_m;
use super::test_fixtures::{
    Cells, MapText, P, a_grid_line_inside, interior_cell_bounds, key, on_grid,
};
use crate::format::quake_map::{cell_grid_pitch_m, largest_doubling_step_at_or_under};
use crate::map_format::MapFormat;
use crate::partition::{Aabb, CELL_CEILING_M, resolve_cell_pitch};

/// Widest horizontal extent of a cell, metres.
fn horizontal_width(bounds: &Aabb) -> f64 {
    let size = bounds.max - bounds.min;
    size.x.max(size.z)
}

/// Each runtime portal's plane coordinate, asserting it stands on a vertical
/// plane across engine z, as a hall along Quake x gives.
fn portal_planes_along_z(cells: &Cells) -> Vec<f64> {
    cells
        .runtime
        .portals
        .iter()
        .map(|portal| {
            let z = portal.polygon[0].z;
            assert!(
                portal.polygon.iter().all(|p| (p.z - z).abs() < 1e-9),
                "grid portals stand on vertical planes across the hall"
            );
            z
        })
        .collect()
}

/// A sealed hall `length_q` × `width_q` × `height_q` Quake units inside, its
/// length along Quake x, parsed with its cell-grid pitch replaced by `pitch`:
/// metres, or `None` for a front end that names no pitch.
fn hall_cells(length_q: f64, width_q: f64, height_q: f64, pitch: Option<f64>) -> Cells {
    let mut map = MapText::new();
    map.hall([length_q, width_q, height_q]);
    let mut map_data = map.parse();
    map_data.cell_grid_pitch_m = pitch;
    Cells::of_map_data(map_data)
}

#[test]
fn quake_maps_resolve_a_1024_unit_pitch() {
    let pitch = cell_grid_pitch_m(MapFormat::IdTech2).expect("Quake maps have a grid");
    assert_eq!(
        pitch.to_bits(),
        26.0096_f64.to_bits(),
        "1024 units at 0.0254 m is the cap every Quake map compiled to before the pitch"
    );
    let mut map = MapText::new();
    map.hall([256.0, 256.0, 128.0]);
    assert_eq!(
        map.parse().cell_grid_pitch_m.map(f64::to_bits),
        Some(pitch.to_bits()),
        "the Quake adapter hands that pitch to the shared stage"
    );
    assert_eq!(quake_pitch_m().to_bits(), pitch.to_bits());
}

#[test]
fn a_grid_step_exactly_at_the_ceiling_is_taken() {
    // 1/32 m doubled ten times is exactly 32 m.
    assert_eq!(
        largest_doubling_step_at_or_under(CELL_CEILING_M / 1024.0, CELL_CEILING_M),
        Some(CELL_CEILING_M)
    );
}

#[test]
fn a_grid_step_just_over_the_ceiling_gives_way_to_the_step_below() {
    let unit = CELL_CEILING_M / 1024.0 * (1.0 + 1e-9);
    let step = largest_doubling_step_at_or_under(unit, CELL_CEILING_M).expect("a step fits");
    let below = unit * 512.0;
    assert!(
        (step - below).abs() <= 1e-9 * below,
        "rounds down, never up: {step} against {below}"
    );
    assert!(step < CELL_CEILING_M);
}

#[test]
fn a_grid_whose_steps_fall_well_under_the_ceiling_takes_the_largest_under_it() {
    // Steps 1.5, 3, 6, 12, 24, 48: 24 is the largest at or under 32.
    assert_eq!(
        largest_doubling_step_at_or_under(1.5, CELL_CEILING_M),
        Some(24.0)
    );
    assert_eq!(
        largest_doubling_step_at_or_under(CELL_CEILING_M * 1.5, CELL_CEILING_M),
        None,
        "a unit wider than the ceiling has no step under it"
    );
}

#[test]
fn a_map_with_no_pitch_takes_the_ceiling_and_one_at_the_ceiling_compiles() {
    assert_eq!(resolve_cell_pitch(None).unwrap(), CELL_CEILING_M);
    assert_eq!(
        resolve_cell_pitch(Some(CELL_CEILING_M)).unwrap(),
        CELL_CEILING_M
    );
}

#[test]
fn a_pitch_over_the_ceiling_or_not_a_positive_number_fails_naming_the_pitch() {
    for (pitch, spelled) in [
        (CELL_CEILING_M + 0.5, "32.5"),
        (0.0, "0"),
        (-4.0, "-4"),
        (f64::NAN, "NaN"),
        (f64::INFINITY, "inf"),
    ] {
        let error = resolve_cell_pitch(Some(pitch))
            .expect_err("the build fails")
            .to_string();
        assert!(
            error.contains(&format!("cell-grid pitch {spelled} m")),
            "{error}"
        );
    }
}

#[test]
fn a_canonical_map_with_no_pitch_splits_on_whole_multiples_of_the_ceiling() {
    // Five ceilings long and a third of one more, under one wide.
    let ceiling_q = CELL_CEILING_M / MapFormat::IdTech2.units_to_meters();
    let cells = hall_cells(5.33 * ceiling_q, 0.75 * ceiling_q, 1.5 * ceiling_q, None);
    let planes = portal_planes_along_z(&cells);
    assert_eq!(planes.len(), 5, "a line at each whole ceiling: {planes:?}");
    for z in planes {
        assert!(
            on_grid(z, CELL_CEILING_M),
            "portal at {z} m is off the ceiling's grid"
        );
    }
    for bounds in interior_cell_bounds(&cells) {
        assert!(horizontal_width(&bounds) <= CELL_CEILING_M + 1e-6);
    }
}

#[test]
fn a_canonical_map_whose_pitch_equals_the_ceiling_compiles_as_one_with_no_pitch() {
    // G3: a pitch exactly at the ceiling is in range, so the partition
    // builds the cells it builds when the front end names no pitch.
    let ceiling_q = CELL_CEILING_M / MapFormat::IdTech2.units_to_meters();
    let (length_q, width_q, height_q) = (5.33 * ceiling_q, 0.75 * ceiling_q, 1.5 * ceiling_q);
    let at_ceiling = hall_cells(length_q, width_q, height_q, Some(CELL_CEILING_M));
    assert_eq!(
        at_ceiling.partition.pitch_m.to_bits(),
        CELL_CEILING_M.to_bits(),
        "the partition reads the pitch it was given"
    );
    assert_eq!(
        portal_planes_along_z(&at_ceiling).len(),
        5,
        "a line at each whole ceiling"
    );
    assert_eq!(
        key(&at_ceiling),
        key(&hall_cells(length_q, width_q, height_q, None)),
        "the same cells and portals as the map with no pitch"
    );
}

#[test]
fn a_hall_built_at_half_the_pitch_divides_at_half_the_spacing_and_cuts_off_its_end_piece() {
    // P11: four half pitches and a third of one more. At half the pitch the
    // end piece, a third of a half pitch, passes the least-piece guard's
    // quarter; read against the full pitch it would be a sixth and stay on.
    let half = quake_pitch_m() / 2.0;
    let half_q = 512.0;
    let length_q = 4.0 * half_q + half_q / 3.0;
    let cells = hall_cells(length_q, 0.75 * half_q, 3.0 * half_q, Some(half));

    let planes = portal_planes_along_z(&cells);
    assert_eq!(
        planes.len(),
        4,
        "a line at each whole half pitch: {planes:?}"
    );
    for z in &planes {
        assert!(
            on_grid(*z, half),
            "portal at {z} m is off the half-pitch grid"
        );
    }
    let interior = interior_cell_bounds(&cells);
    assert_eq!(interior.len(), 5, "four half-pitch cells and the end piece");
    let end_width = half / 3.0;
    assert!(
        interior
            .iter()
            .any(|bounds| (bounds.max.z - bounds.min.z - end_width).abs() < 1e-3),
        "the end piece is a cell of its own: {interior:#?}"
    );
    for bounds in &interior {
        assert!(
            horizontal_width(bounds) <= half + 1e-6,
            "no interior cell is wider than the pitch: {bounds:?}"
        );
    }

    // The grid-first hall fixture, lengthened the same third of a half pitch
    // along Quake x: grid first takes half-pitch lines inside it, the end
    // piece is still cut off, and every interior cell keeps to the cap. The
    // grid-line reads take the hall's floor plan; its height is not read.
    let hall_size = [4.0 * P + half_q / 3.0, 4.0 * P, 0.0];
    let mut map_data = hall_fixture_of_length(hall_size[0]).parse();
    map_data.cell_grid_pitch_m = Some(half);
    let cells = Cells::of_map_data(map_data);
    let half_line_inside =
        |normal, distance| a_grid_line_inside(normal, distance, half, [0.0; 3], hall_size);
    let root = &cells.full_tree().nodes[0];
    assert!(
        half_line_inside(root.plane_normal, root.plane_distance),
        "the root splits on a half-pitch grid line inside the hall: {:?} {}",
        root.plane_normal,
        root.plane_distance
    );
    assert!(
        cells.full_tree().nodes.iter().any(|node| {
            half_line_inside(node.plane_normal, node.plane_distance)
                && !on_grid(node.plane_distance, quake_pitch_m())
        }),
        "a line between the full pitch's lines: the grid is at half the spacing"
    );
    let interior = interior_cell_bounds(&cells);
    assert!(
        interior
            .iter()
            .any(|bounds| (bounds.max.z - bounds.min.z - end_width).abs() < 1e-3),
        "the end piece is a cell of its own: {interior:#?}"
    );
    for bounds in &interior {
        assert!(
            within_the_cap(bounds, half),
            "no interior cell is wider than half the pitch unless the cap's guards refuse \
             every grid line through it: {bounds:?}"
        );
    }
}
