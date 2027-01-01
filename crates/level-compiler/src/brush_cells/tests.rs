use super::*;
use crate::partition::HullPiece;
use postretro_level_format::cells::{CELL_FLAG_EXTERIOR, CELL_FLAG_SOLID, CellRecord};
use postretro_level_format::environment_volumes::EnvironmentPlane;

type Bounds = ([f32; 3], [f32; 3]);

fn plane(normal: [f32; 3], distance: f32) -> EnvironmentPlane {
    EnvironmentPlane { normal, distance }
}

fn box_brush((min, max): Bounds) -> EnvironmentBrush {
    let planes = (0..3)
        .flat_map(|axis| {
            [-1.0, 1.0].map(|sign: f32| {
                let mut normal = [0.0; 3];
                normal[axis] = sign;
                plane(normal, if sign > 0.0 { max[axis] } else { -min[axis] })
            })
        })
        .collect();
    EnvironmentBrush {
        aabb_min: min,
        aabb_max: max,
        planes,
    }
}

fn piece((min, max): Bounds) -> HullPiece {
    HullPiece {
        bounds: Aabb {
            min: DVec3::from(min.map(f64::from)),
            max: DVec3::from(max.map(f64::from)),
        },
        defining_planes: Vec::new(),
    }
}

/// One cell per entry: its flags and its hull's pieces.
fn level(cells: &[(u32, Vec<HullPiece>)]) -> (CellsSection, Vec<CellHull>) {
    let records = cells
        .iter()
        .map(|(flags, _)| CellRecord {
            bounds_min: [0.0; 3],
            bounds_max: [1.0; 3],
            flags: *flags,
            face_start: 0,
            face_count: 0,
            portal_ref_start: 0,
            portal_ref_count: 0,
        })
        .collect();
    let hulls = cells
        .iter()
        .map(|(_, pieces)| CellHull {
            pieces: pieces.clone(),
        })
        .collect();
    (
        CellsSection {
            cells: records,
            portal_refs: Vec::new(),
        },
        hulls,
    )
}

const UNIT_BOX: Bounds = ([0.0; 3], [1.0; 3]);

fn touches(brush: EnvironmentBrush, pieces: Vec<HullPiece>) -> bool {
    let (cells, hulls) = level(&[(0, pieces)]);
    let cell_hulls = playable_cell_hulls(&cells, &hulls, |_, _| true).unwrap();
    touched_cells(&brush_hulls(&[brush]), &cell_hulls) == [0]
}

fn overlaps(brush: EnvironmentBrush, pieces: Vec<HullPiece>) -> bool {
    let (cells, hulls) = level(&[(0, pieces)]);
    cells_overlapped_by(&[&[brush]], &cells, &hulls).unwrap() == [vec![0]]
}

/// A 2 m cube turned 45 degrees about Y, its nearest edge at `x`.
fn turned_cube(x: f32) -> EnvironmentBrush {
    let half = std::f32::consts::SQRT_2;
    let mut brush = box_brush(([x, 0.0, -half], [x + 2.0 * half, 1.0, half]));
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    for [sx, sz] in [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]] {
        let normal = [sx * diagonal, 0.0, sz * diagonal];
        brush
            .planes
            .push(plane(normal, 1.0 + normal[0] * (x + half)));
    }
    brush
}

#[test]
fn a_brush_touches_a_cell_it_overlaps_or_shares_a_face_edge_or_corner_with() {
    for brush in [
        ([0.5; 3], [2.0; 3]),
        ([1.0, 0.0, 0.0], [2.0, 1.0, 1.0]),
        ([1.0, 1.0, 0.0], [2.0, 2.0, 1.0]),
        ([1.0; 3], [2.0; 3]),
    ] {
        assert!(
            touches(box_brush(brush), vec![piece(UNIT_BOX)]),
            "{brush:?}"
        );
    }
    let apart = ([1.001, 0.0, 0.0], [2.0, 1.0, 1.0]);
    assert!(!touches(box_brush(apart), vec![piece(UNIT_BOX)]));
}

/// Half a millimetre is rounding; the finest editor grid step, an eighth of a
/// unit, is 3.2 mm.
#[test]
fn a_brush_overlaps_a_cell_only_past_the_flush_tolerance() {
    const ROUNDING: f32 = 0.0005;
    const FINEST_STEP: f32 = 0.0254 / 8.0;
    let cell = || vec![piece(([-4.0, 0.0, -4.0], [0.0, 3.0, 4.0]))];
    let square = |x: f32| box_brush(([x, 0.0, -1.0], [x + 2.0, 3.0, 1.0]));
    for brush in [square as fn(f32) -> EnvironmentBrush, turned_cube] {
        assert!(!overlaps(brush(0.0), cell()), "flush");
        assert!(touches(brush(0.0), cell()), "flush is still a contact");
        assert!(!overlaps(brush(-ROUNDING), cell()));
        assert!(overlaps(brush(-FINEST_STEP), cell()));
        assert!(overlaps(brush(-1.0), cell()));
    }
    // Off a face, only an edge or a corner is shared.
    let corner = box_brush(([0.0, 3.0, 4.0], [1.0, 4.0, 5.0]));
    assert!(touches(corner.clone(), cell()) && !overlaps(corner, cell()));
}

#[test]
fn a_flush_brush_overlaps_no_cell_far_from_the_origin_either() {
    // 16,384 units out, on a plane metres do not hold exactly.
    let x = 16_383.0 * 0.0254_f32;
    let mut far = piece(([0.0; 3], [1.0, 3.0, 1.0]));
    far.bounds.min.x = 16_383.0 * 0.0254 - 4.0;
    far.bounds.max.x = 16_383.0 * 0.0254;
    assert_ne!(f64::from(x), far.bounds.max.x, "the two round apart");
    let brush = box_brush(([x, 0.0, 0.0], [x + 2.0, 3.0, 1.0]));
    assert!(!overlaps(brush, vec![far]));
}

/// A brush or cell thinner than the tolerance still overlaps what holds it.
#[test]
fn a_sliver_inside_a_cell_overlaps_it() {
    let sliver: Bounds = ([0.5, 0.0, 0.0], [0.5004, 1.0, 1.0]);
    assert!(overlaps(box_brush(sliver), vec![piece(UNIT_BOX)]));
    assert!(overlaps(box_brush(UNIT_BOX), vec![piece(sliver)]));
}

/// The part of a 4 m box on the far side of `x + z = 4`, whose bounds are the
/// whole box: a brush at the near corner shares its bounds and not its hull.
#[test]
fn a_brush_that_only_shares_a_wedges_bounds_does_not_touch_it() {
    let diagonal = std::f32::consts::FRAC_1_SQRT_2;
    let wedge = |bounds: Bounds| {
        let mut brush = box_brush(bounds);
        brush
            .planes
            .push(plane([-diagonal, 0.0, -diagonal], -4.0 * diagonal));
        brush
    };
    let slab = ([0.0; 3], [4.0; 3]);
    let near = piece(([0.0; 3], [1.0; 3]));
    let across = piece(([1.5, 0.0, 1.5], [3.0, 1.0, 3.0]));
    assert!(!touches(wedge(slab), vec![near]));
    assert!(touches(wedge(slab), vec![across]));
}

#[test]
fn a_region_overlaps_a_cell_through_any_brush_and_any_piece() {
    let far_piece = ([10.0, 0.0, 0.0], [11.0, 1.0, 1.0]);
    let (cells, hulls) = level(&[(0, vec![piece(UNIT_BOX), piece(far_piece)])]);
    let miss = box_brush(([20.0, 0.0, 0.0], [21.0, 1.0, 1.0]));
    // The second region keeps the near piece in play while the first reaches
    // only the far one.
    let far = [miss.clone(), box_brush(far_piece)];
    let near = [box_brush(UNIT_BOX)];
    let overlapped = cells_overlapped_by(&[&far, &near, &[miss]], &cells, &hulls).unwrap();
    assert_eq!(overlapped, [vec![0], vec![0], vec![]]);
}

#[test]
fn a_region_never_overlaps_a_solid_or_exterior_cell() {
    let (cells, hulls) = level(&[
        (CELL_FLAG_SOLID, vec![piece(UNIT_BOX)]),
        (CELL_FLAG_EXTERIOR, vec![piece(UNIT_BOX)]),
        (0, vec![piece(UNIT_BOX)]),
    ]);
    let brush = [box_brush(UNIT_BOX)];
    let overlapped = cells_overlapped_by(&[&brush], &cells, &hulls).unwrap();
    assert_eq!(overlapped, [vec![2]]);
}

#[test]
fn hulls_for_another_cell_count_are_refused() {
    let (cells, mut hulls) = level(&[(0, vec![piece(UNIT_BOX)])]);
    hulls.push(CellHull::default());
    let error = cells_overlapped_by(&[], &cells, &hulls).unwrap_err();
    assert!(error.to_string().contains("2 cell hulls for 1"), "{error}");
}
