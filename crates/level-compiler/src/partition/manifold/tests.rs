use super::*;
use crate::map_data::TextureProjection;

/// A polygon face on a given brush, wound in order.
fn poly(v: &[DVec3], brush_index: usize) -> Face {
    Face {
        vertices: v.to_vec(),
        normal: DVec3::Z,
        distance: 0.0,
        texture: "test".to_string(),
        tex_projection: TextureProjection::default(),
        brush_index,
        source_side: Default::default(),
    }
}

fn quad(v: [DVec3; 4], brush_index: usize) -> Face {
    poly(&v, brush_index)
}

fn p(x: f64, y: f64, z: f64) -> DVec3 {
    DVec3::new(x, y, z)
}

/// The six faces of a unit box mapped through `at`, each face given its own
/// copy of its corners through `noise(face, corner)`. Wound consistently;
/// with zero noise every edge is shared by exactly two faces.
fn box_faces(at: impl Fn(DVec3) -> DVec3, noise: impl Fn(usize, usize) -> DVec3) -> Vec<Face> {
    let sides: [[DVec3; 4]; 6] = [
        [p(0., 0., 0.), p(1., 0., 0.), p(1., 1., 0.), p(0., 1., 0.)], // -Z
        [p(0., 0., 1.), p(0., 1., 1.), p(1., 1., 1.), p(1., 0., 1.)], // +Z
        [p(0., 0., 0.), p(0., 1., 0.), p(0., 1., 1.), p(0., 0., 1.)], // -X
        [p(1., 0., 0.), p(1., 0., 1.), p(1., 1., 1.), p(1., 1., 0.)], // +X
        [p(0., 0., 0.), p(0., 0., 1.), p(1., 0., 1.), p(1., 0., 0.)], // -Y
        [p(0., 1., 0.), p(1., 1., 0.), p(1., 1., 1.), p(0., 1., 1.)], // +Y
    ];
    sides
        .iter()
        .enumerate()
        .map(|(f, corners)| {
            let v: Vec<DVec3> = corners
                .iter()
                .enumerate()
                .map(|(c, &corner)| at(corner) + noise(f, c))
                .collect();
            poly(&v, 0)
        })
        .collect()
}

fn closed_box() -> Vec<Face> {
    box_faces(|c| c, |_, _| DVec3::ZERO)
}

/// Whether some sample lies within 1 cm of `point`.
fn sampled_near(report: &WatertightReport, point: DVec3) -> bool {
    report
        .samples
        .iter()
        .any(|edge| edge.midpoint.distance(point) < 0.01)
}

/// A 45° horizontal edge about 65 m from the origin, as the stress hallway's
/// rotated pillars place them: start, unit direction, and the horizontal
/// perpendicular.
fn far_diagonal() -> (DVec3, DVec3, DVec3) {
    let d = DVec3::new(1.0, 0.0, 1.0).normalize();
    (DVec3::new(-65.181, 3.251, 40.887), d, d.cross(DVec3::Y))
}

#[test]
fn closed_box_is_watertight() {
    let report = check_watertight(&closed_box());
    assert!(
        report.is_watertight(),
        "closed box reported {} open edges",
        report.open_edge_count
    );
}

#[test]
fn box_missing_a_face_reports_open_edges() {
    let mut faces = closed_box();
    faces.pop(); // Remove the +Y face, opening a square hole.
    let report = check_watertight(&faces);
    // The 4 edges of the removed face are each covered once (odd) now.
    assert_eq!(report.open_edge_count, 4);
    assert!(!report.samples.is_empty());
}

/// The critical property: a T-junction must NOT report. Splitting one face
/// of a closed box into two coplanar halves leaves the surface fully
/// covered, but its outer edges are now opposed by full-length edges on the
/// neighbouring faces — the exact configuration a naive shared-edge count
/// would flag. Per-line coverage parity must see it as still closed.
#[test]
fn t_junction_does_not_report() {
    let mut faces = closed_box();
    faces.pop(); // drop the single +Y quad...
    // ...and re-add it as two coplanar halves split at x = 0.5. Every edge
    // the halves share with the ±X/±Z side faces is now a T-junction.
    faces.push(quad(
        [
            p(0.0, 1.0, 0.0),
            p(0.5, 1.0, 0.0),
            p(0.5, 1.0, 1.0),
            p(0.0, 1.0, 1.0),
        ],
        0,
    ));
    faces.push(quad(
        [
            p(0.5, 1.0, 0.0),
            p(1.0, 1.0, 0.0),
            p(1.0, 1.0, 1.0),
            p(0.5, 1.0, 1.0),
        ],
        0,
    ));
    let report = check_watertight(&faces);
    assert!(
        report.is_watertight(),
        "T-junction split reported {} open edges (should be 0)",
        report.open_edge_count
    );
}

#[test]
fn welds_across_float_noise() {
    // A shared edge whose endpoints differ by noise still groups onto one
    // line: only the two floating strips' outer edges are open, not the seam.
    let eps = 4e-8;
    let faces = vec![
        quad(
            [
                p(0.0, 0.0, 0.0),
                p(1.0, 0.0, 0.0),
                p(1.0, 1.0, 0.0),
                p(0.0, 1.0, 0.0),
            ],
            0,
        ),
        // Shares the (0,0,0)-(1,0,0) edge, nudged by noise.
        quad(
            [
                p(0.0, eps, 0.0),
                p(0.0, -1.0, 0.0),
                p(1.0, -1.0, 0.0),
                p(1.0, -eps, 0.0),
            ],
            1,
        ),
    ];
    let report = check_watertight(&faces);
    // The seam welds (coverage 2); the 6 other outer edges are open.
    assert_eq!(report.open_edge_count, 6);
}

#[test]
fn empty_input_is_watertight() {
    assert!(check_watertight(&[]).is_watertight());
}

/// The hallway pillars' false positive: two copies of one 45° edge, 65 m
/// out, whose directions differ by 3e-6 (f32 plane-intersection noise of
/// 3 µm over 1 m), must cancel.
#[test]
fn far_coincident_edges_with_turned_directions_cancel() {
    let (a, d, side) = far_diagonal();
    let b = a + d;
    // The floor piece's copy of the far end sits 3 µm to the side.
    let b2 = b + side * 3e-6;
    let turn = d.angle_between((b2 - a).normalize());
    assert!(turn > 2.5e-6, "the copies turn apart by {turn}");
    let faces = vec![
        quad([a, b, b + DVec3::Y, a + DVec3::Y], 0),
        quad([b2, a, a - side, b2 - side], 1),
    ];
    let report = check_watertight(&faces);
    assert!(!sampled_near(&report, a + d * 0.5), "{:?}", report.samples);
    // Only each quad's three other edges are open.
    assert_eq!(report.open_edge_count, 6, "{:?}", report.samples);
}

/// A closed box turned 45° and placed 65 m out, every face carrying its own
/// copy of each corner moved by up to 2.6 µm, is closed.
#[test]
fn far_turned_box_with_corner_noise_is_closed() {
    let turn = glam::DQuat::from_rotation_y(std::f64::consts::FRAC_PI_4);
    let at = |c: DVec3| DVec3::new(-65.181, 3.251, 40.887) + turn * (c * 1.3);
    // Deterministic per-copy noise in [-2.6, 2.6] µm on each axis.
    let noise = |f: usize, c: usize| {
        let h = |k: usize| ((f * 31 + c * 17 + k * 7) % 11) as f64 / 10.0 * 2.0 - 1.0;
        DVec3::new(h(0), h(1), h(2)) * 2.6e-6
    };
    let report = check_watertight(&box_faces(at, noise));
    assert!(report.is_watertight(), "{:?}", report.samples);
}

/// Two faces meant to share a 45° edge, 65 m out, whose edges stand
/// `offset` apart all along it.
fn far_crack(offset: f64) -> Vec<Face> {
    let (a, d, side) = far_diagonal();
    let b = a + d;
    let (a2, b2) = (a + side * offset, b + side * offset);
    vec![
        quad([a, b, b + DVec3::Y, a + DVec3::Y], 0),
        quad([b2, a2, a2 + side, b2 + side], 1),
    ]
}

#[test]
fn one_millimetre_crack_is_reported() {
    let (a, d, _) = far_diagonal();
    let report = check_watertight(&far_crack(1e-3));
    assert_eq!(report.open_edge_count, 8, "{:?}", report.samples);
    assert!(sampled_near(&report, a + d * 0.5));
}

#[test]
fn crack_just_wider_than_the_weld_is_reported() {
    let report = check_watertight(&far_crack(2.0 * WELD));
    assert_eq!(report.open_edge_count, 8, "{:?}", report.samples);
    // The same faces within the weld close the seam.
    let welded = check_watertight(&far_crack(0.5 * WELD));
    assert_eq!(welded.open_edge_count, 6, "{:?}", welded.samples);
}

#[test]
fn gap_along_a_seam_is_reported() {
    // A 2 m edge opposed by two 0.999 m edges leaves 2 mm of it unmatched.
    let (a, d, side) = far_diagonal();
    let (m0, m1, end) = (a + d * 0.999, a + d * 1.001, a + d * 2.0);
    let faces = vec![
        quad([a, end, end + DVec3::Y, a + DVec3::Y], 0),
        quad([m0, a, a - side, m0 - side], 1),
        quad([end, m1, m1 - side, end - side], 2),
    ];
    let report = check_watertight(&faces);
    assert!(sampled_near(&report, a + d), "{:?}", report.samples);
    // The gap, the wall's 3 other edges, the floor pieces' 4 side edges and
    // their 2 far edges.
    assert_eq!(report.open_edge_count, 10, "{:?}", report.samples);
}

/// One long edge met by two short ones covering it, their shared vertex
/// computed twice with µm noise, 65 m out on a diagonal: it cancels.
#[test]
fn far_diagonal_t_junction_cancels() {
    let (a, d, side) = far_diagonal();
    let end = a + d * 2.0;
    let (m, m2) = (a + d + side * 2e-6, a + d - DVec3::Y * 2e-6);
    let faces = vec![
        quad([a, end, end + DVec3::Y, a + DVec3::Y], 0),
        quad([m, a, a - side, m - side], 1),
        quad([end, m2, m2 - side, end - side], 2),
    ];
    let report = check_watertight(&faces);
    for s in [0.5, 1.0, 1.5] {
        assert!(!sampled_near(&report, a + d * s), "{:?}", report.samples);
    }
    // The wall's 3 other edges, the floor pieces' 2 far edges and 2 outer
    // side edges; their shared side edge cancels.
    assert_eq!(report.open_edge_count, 7, "{:?}", report.samples);
}

/// Links chained wider than the weld fail closed: four edges on one span,
/// two at 0 and the others 80 µm and 160 µm off, link into one line (each
/// link is within δ) but spread past δ, so the even count does not cancel.
#[test]
fn chained_links_wider_than_the_weld_are_reported() {
    let (a, d, side) = far_diagonal();
    let b = a + d;
    let faces: Vec<Face> = [0.0, 0.0, 0.8 * WELD, 1.6 * WELD]
        .iter()
        .enumerate()
        .map(|(k, &off)| {
            let s = side * off;
            let turn = 0.7 * k as f64;
            let wing = DVec3::Y * turn.cos() + side * turn.sin();
            poly(&[a + s, b + s, a + s + wing], k)
        })
        .collect();
    let report = check_watertight(&faces);
    assert!(sampled_near(&report, a + d * 0.5), "{:?}", report.samples);
}

#[test]
fn result_does_not_depend_on_face_order() {
    let (a, d, side) = far_diagonal();
    let end = a + d * 2.0;
    let mut faces = far_crack(1e-3);
    faces.push(quad([a + d, a, a - side, a + d - side], 2));
    faces.push(quad([end, a + d, a + d - side, end - side], 3));
    let forward = check_watertight(&faces);
    faces.reverse();
    for face in &mut faces {
        face.vertices.rotate_left(1);
    }
    let backward = check_watertight(&faces);
    assert_eq!(forward.open_edge_count, backward.open_edge_count);
    let mids = |r: &WatertightReport| -> Vec<_> {
        r.samples
            .iter()
            .map(|e| (e.midpoint.to_array(), e.brush_index))
            .collect()
    };
    assert_eq!(mids(&forward), mids(&backward));
}

fn f32_cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn f32_dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// A brush from Quake plane-point triples (map units), its corners computed
/// as the parser's shambler does: each plane in `f32` from its points, and
/// each side's corners intersected three planes at a time in `f32`, side by
/// side, so two sides' copies of one corner differ by `f32` noise. Converted
/// to engine space (Y-up, meters) and wound counter-clockwise from outside.
fn f32_brush(sides: &[[[f64; 3]; 3]]) -> crate::map_data::BrushVolume {
    use crate::map_data::{BrushPlane, BrushSide, BrushVolume};
    let to_engine = |q: [f64; 3]| DVec3::new(-q[1], q[2], -q[0]) * 0.0254;
    let planes: Vec<([f32; 3], f32)> = sides
        .iter()
        .map(|[v0, v1, v2]| {
            let [v0, v1, v2] = [v0, v1, v2].map(|v| v.map(|c| c as f32));
            let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
            let n = f32_cross(sub(v2, v0), sub(v1, v0));
            let len = f32_dot(n, n).sqrt();
            let n = n.map(|c| c / len);
            (n, f32_dot(n, v0))
        })
        .collect();
    let corner = |i: usize, j: usize, k: usize| -> Option<[f32; 3]> {
        let ((n0, d0), (n1, d1), (n2, d2)) = (planes[i], planes[j], planes[k]);
        let den = f32_dot(f32_cross(n0, n1), n2);
        if den.abs() < 1e-3 {
            return None;
        }
        let terms = [
            (f32_cross(n1, n2), d0),
            (f32_cross(n2, n0), d1),
            (f32_cross(n0, n1), d2),
        ];
        let sum = terms.iter().fold([0.0f32; 3], |acc, (c, d)| {
            [acc[0] + c[0] * d, acc[1] + c[1] * d, acc[2] + c[2] * d]
        });
        Some(sum.map(|c| c / den))
    };
    let mut brush_sides = Vec::new();
    for i in 0..planes.len() {
        let mut corners: Vec<DVec3> = Vec::new();
        for j in 0..planes.len() {
            for k in j + 1..planes.len() {
                if j == i || k == i {
                    continue;
                }
                let Some(c) = corner(i, j, k) else { continue };
                if planes.iter().any(|(n, d)| f32_dot(*n, c) - d > 0.01) {
                    continue;
                }
                let e = to_engine(c.map(f64::from));
                if corners.iter().all(|q| q.distance(e) > 1e-4) {
                    corners.push(e);
                }
            }
        }
        let normal = to_engine(planes[i].0.map(f64::from)) / 0.0254;
        let centre = corners.iter().sum::<DVec3>() / corners.len() as f64;
        let u = (corners[0] - centre).normalize();
        let v = normal.cross(u);
        corners.sort_by(|a, b| {
            let angle = |p: &DVec3| (*p - centre).dot(v).atan2((*p - centre).dot(u));
            angle(a).total_cmp(&angle(b))
        });
        brush_sides.push(BrushSide {
            vertices: corners,
            normal,
            distance: f64::from(planes[i].1) * 0.0254,
            texture: "test".to_string(),
            tex_projection: TextureProjection::default(),
        });
    }
    let all = brush_sides.iter().flat_map(|s| s.vertices.iter().copied());
    let (min, max) = all.fold(
        (DVec3::splat(f64::MAX), DVec3::splat(f64::MIN)),
        |(lo, hi), p| (lo.min(p), hi.max(p)),
    );
    BrushVolume {
        planes: brush_sides
            .iter()
            .map(|s| BrushPlane {
                normal: s.normal,
                distance: s.distance,
            })
            .collect(),
        sides: brush_sides,
        aabb: crate::partition::Aabb { min, max },
    }
}

/// An axis-aligned slab's six plane-point triples, as TrenchBroom writes them.
fn slab_sides(min: [f64; 3], max: [f64; 3]) -> Vec<[[f64; 3]; 3]> {
    let ([x0, y0, z0], [x1, y1, z1]) = (min, max);
    vec![
        [[x0, y1, z0], [x0, y0, z1], [x0, y0, z0]],
        [[x0, y0, z0], [x1, y0, z1], [x1, y0, z0]],
        [[x0, y0, z0], [x1, y1, z0], [x0, y1, z0]],
        [[x0, y1, z1], [x1, y0, z1], [x0, y0, z1]],
        [[x1, y1, z0], [x0, y1, z1], [x0, y1, z0]],
        [[x1, y0, z0], [x1, y1, z1], [x1, y1, z0]],
    ]
}

/// The stress hallway's 45° pillar (brush 1025, about 74 m out) between a
/// floor slab whose top is z = 128 and a ceiling slab whose underside is
/// z = 320, through partition. The pillar's top is flush with the ceiling;
/// its base stands at `bottom`: on the floor at 128, or buried at 64 as in
/// the hallway.
fn pillar_on_floor_faces(bottom: f64) -> Vec<Face> {
    let (b, t) = (bottom, 320.0);
    let pillar = vec![
        [
            [-1712.083, -2419.632, b],
            [-1740.368, -2447.917, t],
            [-1740.368, -2447.917, b],
        ],
        [
            [-1740.368, -2447.917, b],
            [-1615.917, -2572.368, t],
            [-1615.917, -2572.368, b],
        ],
        [
            [-1740.368, -2447.917, b],
            [-1587.632, -2544.083, b],
            [-1712.083, -2419.632, b],
        ],
        [
            [-1712.083, -2419.632, t],
            [-1615.917, -2572.368, t],
            [-1740.368, -2447.917, t],
        ],
        [
            [-1587.632, -2544.083, b],
            [-1712.083, -2419.632, t],
            [-1712.083, -2419.632, b],
        ],
        [
            [-1615.917, -2572.368, b],
            [-1587.632, -2544.083, t],
            [-1587.632, -2544.083, b],
        ],
    ];
    let brushes = vec![
        f32_brush(&slab_sides(
            [-1800.0, -2650.0, 0.0],
            [-1500.0, -2350.0, 128.0],
        )),
        f32_brush(&slab_sides(
            [-1800.0, -2650.0, 320.0],
            [-1500.0, -2350.0, 384.0],
        )),
        f32_brush(&pillar),
    ];
    crate::partition::partition(&brushes)
        .expect("fixture partitions")
        .faces
}

#[test]
fn diagonal_pillar_resting_on_a_floor_is_closed() {
    let report = check_watertight(&pillar_on_floor_faces(128.0));
    assert!(report.is_watertight(), "{report:?}");
}

#[test]
fn diagonal_pillar_buried_in_a_floor_is_closed() {
    let report = check_watertight(&pillar_on_floor_faces(64.0));
    assert!(report.is_watertight(), "{report:?}");
}
