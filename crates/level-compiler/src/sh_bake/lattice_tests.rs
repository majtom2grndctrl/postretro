// Tests for the world probe lattice: bounds growth moves no probe or affinity cell; identity order; validity diff.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::*;
use crate::affinity_grid::{
    AffinityReachInputs, AffinityReachPolicy, decompose_affinity_for_lights,
};
use crate::geometry::GeometryResult;
use crate::map_data::FalloffModel;
use crate::sh_bake::ProbeGridLayout;
use crate::sh_bake::grid::probe_grid_layout_of;
use crate::sh_bake::test_fixtures::{
    multi_triangle_geometry, point_light_with_falloff, tree_all_empty,
};

/// Not a power of two, so a position that drifted by one rounding would show.
const SPACING: f32 = 0.3;

/// The room every growth case starts from: two triangles spanning
/// `[1.13, 0.2, -0.7]`..`[5.9, 3.1, 2.2]`, off every snap boundary.
const ROOM: [[[f32; 3]; 3]; 2] = [
    [[1.13, 0.2, -0.7], [5.9, 0.2, -0.7], [5.9, 3.1, 2.2]],
    [[1.13, 0.2, -0.7], [5.9, 3.1, 2.2], [1.13, 3.1, 2.2]],
];

fn room_plus(extra: &[[[f32; 3]; 3]]) -> GeometryResult {
    let mut triangles = ROOM.to_vec();
    triangles.extend_from_slice(extra);
    multi_triangle_geometry(&triangles)
}

fn layout(geometry: &GeometryResult) -> ProbeGridLayout {
    probe_grid_layout_of(geometry, &tree_all_empty(), &HashSet::new(), SPACING)
}

/// A brush corner outside the room on one side: a thin triangle at `p`.
fn sliver(p: [f32; 3]) -> [[f32; 3]; 3] {
    [p, [p[0] + 0.01, p[1], p[2]], [p[0], p[1] + 0.01, p[2]]]
}

fn bits(p: DVec3) -> [u64; 3] {
    p.to_array().map(f64::to_bits)
}

/// Every probe of `before` sits in `after` at its own lattice coordinate, at
/// the same position bit for bit and with the same validity. The bake reads
/// positions exactly, so the contract is bit equality, not a tolerance.
fn assert_probes_kept(before: &ProbeGridLayout, after: &ProbeGridLayout) {
    let by_coord: HashMap<ProbeLatticeCoord, usize> = (0..after.total_probes())
        .map(|probe| (after.lattice_coord(probe), probe))
        .collect();
    assert_eq!(
        by_coord.len(),
        after.total_probes(),
        "coordinates are unique"
    );
    for probe in 0..before.total_probes() {
        let coord = before.lattice_coord(probe);
        let &moved = by_coord
            .get(&coord)
            .unwrap_or_else(|| panic!("probe {coord:?} left the grown grid"));
        assert_eq!(after.probe_of(coord), Some(moved));
        assert_eq!(
            bits(after.probe_positions[moved]),
            bits(before.probe_positions[probe]),
            "probe {coord:?} moved",
        );
        assert_eq!(
            after.validity[moved], before.validity[probe],
            "probe {coord:?}"
        );
    }
}

fn assert_snapped(layout: &ProbeGridLayout, geometry: &GeometryResult) {
    let (mut min, mut max) = (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY));
    for v in &geometry.geometry.vertices {
        let p = DVec3::from(v.position.map(f64::from));
        min = min.min(p);
        max = max.max(p);
    }
    let last = *layout.probe_positions.last().expect("a non-empty grid");
    for axis in 0..3 {
        assert_eq!(
            layout.lattice_min[axis].rem_euclid(4),
            0,
            "axis {axis} snaps to a cell"
        );
        assert!(
            layout.origin[axis] <= min[axis],
            "axis {axis} covers the minimum"
        );
        assert!(last[axis] >= max[axis], "axis {axis} covers the maximum");
        assert!(
            layout.origin[axis] > min[axis] - 4.0 * f64::from(SPACING),
            "axis {axis} snaps to the nearest cell below",
        );
    }
    assert_eq!(bits(layout.origin), bits(layout.probe_positions[0]));
}

#[test]
fn growing_the_max_side_moves_no_probe() {
    let before_geometry = room_plus(&[]);
    let after_geometry = room_plus(&[sliver([9.4, 5.2, 3.3])]);
    let (before, after) = (layout(&before_geometry), layout(&after_geometry));
    assert_snapped(&before, &before_geometry);
    assert_snapped(&after, &after_geometry);
    assert_eq!(after.lattice_min, before.lattice_min);
    assert!(after.total_probes() > before.total_probes());
    assert_probes_kept(&before, &after);
}

#[test]
fn growing_the_min_side_moves_no_probe_though_every_index_shifts() {
    let before_geometry = room_plus(&[]);
    // Past several snap cells below on every axis: the case that moved the
    // origin, and so every probe, when the grid anchored to the bounds.
    let after_geometry = room_plus(&[sliver([-3.71, -2.05, -4.4])]);
    let (before, after) = (layout(&before_geometry), layout(&after_geometry));
    assert_snapped(&after, &after_geometry);
    for axis in 0..3 {
        assert!(
            after.lattice_min[axis] < before.lattice_min[axis],
            "axis {axis}: the test must shift the origin to prove anything",
        );
    }
    assert_ne!(after.lattice_coord(0), before.lattice_coord(0));
    assert_probes_kept(&before, &after);
}

#[test]
fn growing_the_min_side_within_one_snap_cell_keeps_the_origin() {
    let before_geometry = room_plus(&[]);
    // 1.13 → 1.0 on x stays inside the cell [0, 1.2): the snapped origin
    // already covered it.
    let after_geometry = room_plus(&[sliver([1.0, 1.0, 1.0])]);
    let (before, after) = (layout(&before_geometry), layout(&after_geometry));
    assert_eq!(after.lattice_min, before.lattice_min);
    assert_eq!(after.dims, before.dims);
    assert_probes_kept(&before, &after);
}

/// A linear affinity cell's identity: the lattice coordinate of its first
/// probe divided by the affinity factor, per axis (x fastest).
fn cell_id(lattice: &ProbeLattice, cell: usize) -> [i32; 3] {
    let [nx, ny, _] = lattice.affinity_dims().map(|d| d as usize);
    let local = [cell % nx, (cell / nx) % ny, cell / (nx * ny)];
    let factor = AFFINITY_FACTOR as i32;
    let min = lattice.min_coord();
    [0, 1, 2].map(|axis| min[axis] / factor + local[axis] as i32)
}

#[test]
fn growing_the_bounds_moves_no_affinity_cell() {
    let before_geometry = room_plus(&[]);
    for extra in [sliver([9.4, 5.2, 3.3]), sliver([-3.71, -2.05, -4.4])] {
        let after_geometry = room_plus(&[extra]);
        let vertices = |g: &GeometryResult| -> Vec<[f32; 3]> {
            g.geometry.vertices.iter().map(|v| v.position).collect()
        };
        let before = ProbeLattice::covering_vertices(&vertices(&before_geometry), SPACING)
            .expect("the room has vertices");
        let after = ProbeLattice::covering_vertices(&vertices(&after_geometry), SPACING)
            .expect("the room has vertices");

        // Every cell keeps its identity, its world corner and its probes.
        let [nx, ny, nz] = before.affinity_dims();
        let after_cells: HashMap<[i32; 3], [u32; 3]> = {
            let [ax, ay, az] = after.affinity_dims();
            (0..az)
                .flat_map(|z| (0..ay).flat_map(move |y| (0..ax).map(move |x| [x, y, z])))
                .enumerate()
                .map(|(cell, local)| (cell_id(&after, cell), local))
                .collect()
        };
        let mut cell = 0;
        for z in 0..nz {
            for y in 0..ny {
                for x in 0..nx {
                    let id = cell_id(&before, cell);
                    let &after_local = after_cells
                        .get(&id)
                        .unwrap_or_else(|| panic!("cell {id:?} left the grown grid"));
                    assert_eq!(
                        bits(after.affinity_cell_min(after_local)),
                        bits(before.affinity_cell_min([x, y, z])),
                        "cell {id:?} moved",
                    );
                    let first = ProbeLatticeCoord(id.map(|c| c * 4));
                    assert_eq!(
                        bits(before.position_of(first)),
                        bits(before.affinity_cell_min([x, y, z])),
                        "cell {id:?} starts at its first probe",
                    );
                    cell += 1;
                }
            }
        }

        // A light whose reach lies inside the room reaches the same
        // cells, by identity, whatever the grid's span. (A reach that crossed
        // the old grid's edge would rightly gain the cells growth adds.)
        // Its padded reach cube, 1.4 m about the room's centre, stays inside
        // the room's vertex box.
        let mut light = point_light_with_falloff(FalloffModel::Linear, 0.9);
        light.origin = DVec3::new(3.5, 1.65, 0.75);
        let reach = |lattice: &ProbeLattice, g: &GeometryResult| -> Vec<[i32; 3]> {
            let vertices = vertices(g);
            let tree = tree_all_empty();
            let exterior = HashSet::new();
            let decomposition = decompose_affinity_for_lights(
                &AffinityReachInputs {
                    geometry_vertices: &vertices,
                    tree: &tree,
                    exterior_leaves: &exterior,
                    portals: &[],
                    probe_spacing: SPACING,
                },
                &[&light],
                AffinityReachPolicy::DIRECT,
            );
            assert_eq!(decomposition.affinity_dims, lattice.affinity_dims());
            let mut cells: Vec<[i32; 3]> = decomposition.per_light_cells[0]
                .iter()
                .map(|&cell| cell_id(lattice, cell as usize))
                .collect();
            cells.sort_unstable();
            cells
        };
        let before_reach = reach(&before, &before_geometry);
        assert!(!before_reach.is_empty());
        assert_eq!(reach(&after, &after_geometry), before_reach);
    }
}

#[test]
fn coordinate_order_is_linear_order_in_any_grid() {
    let small = ProbeLattice::covering(DVec3::new(0.2, -1.0, 0.5), DVec3::new(2.0, 0.4, 1.9), 0.5);
    let grown = ProbeLattice::covering(DVec3::new(-3.2, -6.0, 0.5), DVec3::new(5.0, 0.4, 4.9), 0.5);
    let coords: Vec<ProbeLatticeCoord> = (0..small.probe_count()).map(|i| small.coord(i)).collect();
    for (i, &coord) in coords.iter().enumerate() {
        assert_eq!(small.linear(coord), Some(i));
        assert_eq!(
            grown.coord(grown.linear(coord).expect("grown holds it")),
            coord
        );
    }
    for pair in coords.windows(2) {
        assert!(pair[0] < pair[1], "coordinate order follows linear order");
        assert!(
            grown.linear(pair[0]) < grown.linear(pair[1]),
            "the grown grid lists shared probes in the same order",
        );
    }
    assert_eq!(small.linear(ProbeLatticeCoord([1000, 0, 0])), None);
}

/// Where lattice coordinate `g` sits on one axis at `spacing`, read from the
/// lattice itself so these tests hold at any phase.
fn at(g: i32, spacing: f32) -> f64 {
    ProbeLattice::span([0; 3], [1; 3], spacing)
        .position_of(ProbeLatticeCoord([g; 3]))
        .x
}

#[test]
fn snapping_is_decided_by_products_at_exact_boundaries() {
    // 0.5 m spacing: a snap cell is four probes, 2 m.
    let spacing = 0.5;
    let covering =
        |min: f64, max: f64| ProbeLattice::covering(DVec3::splat(min), DVec3::splat(max), spacing);

    // A minimum exactly on a cell's first probe starts the grid there; a
    // maximum exactly on a probe ends it there.
    let on_boundary = covering(at(4, spacing), at(6, spacing));
    assert_eq!(on_boundary.min_coord(), [4; 3]);
    assert_eq!(on_boundary.origin(), DVec3::splat(at(4, spacing)));
    assert_eq!(on_boundary.dims(), [3; 3], "probes 4, 5 and 6");

    // A hair past either end takes the next cell below and the next probe
    // above.
    let just_past = covering(at(4, spacing) - 1.0e-3, at(6, spacing) + 1.0e-3);
    assert_eq!(just_past.min_coord(), [0; 3]);
    assert_eq!(just_past.dims(), [8; 3], "probes 0 ..= 7");

    let negative = covering(at(0, spacing) - 1.0e-3, at(0, spacing));
    assert_eq!(negative.min_coord(), [-4; 3]);
    assert_eq!(negative.origin(), DVec3::splat(at(-4, spacing)));
    assert_eq!(negative.dims(), [5; 3], "probes -4 ..= 0");

    // A flat axis between two probes still lays out the cell to the probe
    // above it.
    let flat_at = at(13, spacing) + 0.1;
    let flat = covering(flat_at, flat_at);
    assert_eq!(flat.min_coord(), [12; 3]);
    assert_eq!(flat.dims(), [3; 3], "probes 12, 13, then 14 covers it");
}

#[test]
fn the_affinity_grid_divides_the_snapped_grid() {
    let p = |x: i32, y: i32, z: i32| DVec3::new(at(x, 1.0), at(y, 1.0), at(z, 1.0));
    let lattice = ProbeLattice::covering(p(-5, 0, 0), p(5, 0, 9) + DVec3::new(0.0, 0.1, 0.0), 1.0);
    // x: snapped to -8, last probe 5 → 14 probes → 4 cells; y: probes 0 and
    // 1 → one cell; z: probes 0 ..= 9 → 3 cells.
    assert_eq!(lattice.min_coord(), [-8, 0, 0]);
    assert_eq!(lattice.dims(), [14, 2, 10]);
    assert_eq!(lattice.affinity_dims(), [4, 1, 3]);
    assert_eq!(cell_id(&lattice, 0), [-2, 0, 0]);
    let factor = AFFINITY_FACTOR as i32;
    assert_eq!([-5, 0, 0].map(|c: i32| c.div_euclid(factor)), [-2, 0, 0]);
    assert_eq!([-4, 3, 4].map(|c: i32| c.div_euclid(factor)), [-1, 0, 1]);
    // A point on a cell's first probe resolves to the cell it starts.
    assert_eq!(lattice.affinity_cell_clamped(p(-4, 0, 0))[0], 1);
    assert_eq!(
        lattice.affinity_cell_clamped(p(-4, 0, 0) - DVec3::X * 1.0e-3)[0],
        0
    );
    // Clamped into the grid.
    assert_eq!(
        lattice.affinity_cell_clamped(DVec3::splat(-100.0)),
        [0, 0, 0]
    );
    assert_eq!(
        lattice.affinity_cell_clamped(DVec3::splat(100.0)),
        [3, 0, 2]
    );
    // A light with a non-finite reach clamps rather than overflowing; NaN
    // reads as 0.
    assert_eq!(
        lattice.affinity_cell_clamped(DVec3::splat(f64::INFINITY)),
        [3, 0, 2]
    );
    assert_eq!(
        lattice.affinity_cell_clamped(DVec3::splat(f64::NEG_INFINITY)),
        [0, 0, 0]
    );
    assert_eq!(
        lattice.affinity_cell_clamped(DVec3::splat(f64::NAN)),
        lattice.affinity_cell_clamped(DVec3::ZERO)
    );
}

#[test]
fn validity_diff_names_gained_and_lost_probes_by_coordinate() {
    let c = |x: i32| ProbeLatticeCoord([x, 0, 0]);
    let baseline = [
        (c(0), true),
        (c(1), true),
        (c(2), false),
        (c(3), true),
        (c(5), false),
    ];
    // 0 stays valid, 1 turns invalid, 2 turns valid, 3 leaves the grid,
    // 4 joins valid, 5 stays invalid, 6 joins invalid.
    let current = [
        (c(0), true),
        (c(1), false),
        (c(2), true),
        (c(4), true),
        (c(5), false),
        (c(6), false),
    ];
    let diff = validity_diff(baseline, current);
    assert_eq!(diff.gained, vec![c(2), c(4)]);
    assert_eq!(diff.lost, vec![c(1), c(3)]);
}

#[test]
fn validity_diff_over_grown_bounds_names_only_the_new_probes() {
    let before_geometry = room_plus(&[]);
    let after_geometry = room_plus(&[sliver([-3.71, -2.05, -4.4])]);
    let (before, after) = (layout(&before_geometry), layout(&after_geometry));
    let diff = validity_diff(before.probe_set(), after.probe_set());
    assert!(diff.lost.is_empty(), "no probe the room held changed");
    // Every probe is valid in an all-empty tree, so each new one is gained.
    let before_coords: HashSet<ProbeLatticeCoord> = (0..before.total_probes())
        .map(|p| before.lattice_coord(p))
        .collect();
    assert_eq!(
        diff.gained.len(),
        after.total_probes() - before.total_probes()
    );
    assert!(
        diff.gained
            .iter()
            .all(|coord| !before_coords.contains(coord))
    );
    assert_eq!(
        validity_diff(after.probe_set(), after.probe_set()),
        ValidityDiff::default()
    );
}

// Every probe-point bake seeds a probe from its identity: a grid grown on
// every low side shifts every linear index and moves no probe's seed, and
// each seed is the coordinate's own ([`ProbeLatticeCoord::seed_index`]).
#[test]
fn probe_seeds_read_the_lattice_coordinate_and_survive_bounds_growth() {
    let before = layout(&room_plus(&[]));
    let after = layout(&room_plus(&[sliver([-3.71, -2.05, -4.4])]));
    let mut shifted = 0;
    for probe in 0..before.total_probes() {
        let coord = before.lattice_coord(probe);
        let seed = before.probe_seed(probe);
        assert_eq!(seed, coord.seed_index(), "probe {coord:?}");
        let moved = after.probe_of(coord).expect("growth keeps every probe");
        assert_eq!(
            after.probe_seed(moved),
            seed,
            "probe {coord:?}'s seed moved"
        );
        shifted += usize::from(moved != probe);
    }
    assert!(
        shifted == before.total_probes(),
        "the growth must shift every linear index to prove anything"
    );
    let seeds: HashSet<u64> = (0..after.total_probes())
        .map(|probe| after.probe_seed(probe))
        .collect();
    assert_eq!(seeds.len(), after.total_probes(), "seeds are distinct");
}

#[test]
fn seed_indices_are_distinct_across_signs_and_axes() {
    let coords = [
        [0, 0, 0],
        [1, 0, 0],
        [0, 1, 0],
        [0, 0, 1],
        [-1, 0, 0],
        [0, -1, 0],
        [0, 0, -1],
        [-1, -1, -1],
        [(1 << 20) - 1, -(1 << 20), 7],
    ];
    let seeds: HashSet<u64> = coords
        .iter()
        .map(|&c| ProbeLatticeCoord(c).seed_index())
        .collect();
    assert_eq!(seeds.len(), coords.len());
}
