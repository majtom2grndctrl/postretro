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
    let touched = cells_touched_by(&[&[brush]], &cells, &hulls).unwrap();
    touched == [vec![0]]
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
fn a_region_touches_a_cell_through_any_brush_and_any_piece() {
    let far_piece = ([10.0, 0.0, 0.0], [11.0, 1.0, 1.0]);
    let (cells, hulls) = level(&[(0, vec![piece(UNIT_BOX), piece(far_piece)])]);
    let miss = box_brush(([20.0, 0.0, 0.0], [21.0, 1.0, 1.0]));
    // The second region keeps the near piece in play while the first touches
    // only the far one.
    let far = [miss.clone(), box_brush(far_piece)];
    let near = [box_brush(UNIT_BOX)];
    let touched = cells_touched_by(&[&far, &near, &[miss]], &cells, &hulls).unwrap();
    assert_eq!(touched, [vec![0], vec![0], vec![]]);
}

#[test]
fn a_region_never_touches_a_solid_or_exterior_cell() {
    let (cells, hulls) = level(&[
        (CELL_FLAG_SOLID, vec![piece(UNIT_BOX)]),
        (CELL_FLAG_EXTERIOR, vec![piece(UNIT_BOX)]),
        (0, vec![piece(UNIT_BOX)]),
    ]);
    let brush = [box_brush(UNIT_BOX)];
    let touched = cells_touched_by(&[&brush], &cells, &hulls).unwrap();
    assert_eq!(touched, [vec![2]]);
}

#[test]
fn hulls_for_another_cell_count_are_refused() {
    let (cells, mut hulls) = level(&[(0, vec![piece(UNIT_BOX)])]);
    hulls.push(CellHull::default());
    let error = cells_touched_by(&[], &cells, &hulls).unwrap_err();
    assert!(error.to_string().contains("2 cell hulls for 1"), "{error}");
}
