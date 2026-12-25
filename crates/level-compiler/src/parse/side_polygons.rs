//! Brush side polygons from the parser's plane set, independent of the
//! file's side and plane-point order.
//! See: context/lib/build_pipeline.md §Build Cache (Local-edit locality)
//!
//! shambler intersects each side's plane with every pair of the brush's
//! other planes, in file side order, so a corner where n planes meet comes
//! out once per pair of the other n − 1, as near-equal `f32` points whose
//! sequence, survivors and centroid follow the file. Its plane is computed
//! from the side's first plane point, so a plane-point rotation moves a
//! non-axial plane's bits. Here the plane points start at their least, and
//! each side's corners are sorted, welded and deduplicated before shambler
//! winds them, so a re-save that only reorders moves no corner bit.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use shambler::brush::{BrushId, brush_hulls};
use shambler::face::{
    FaceId, FaceIndices, FacePlanes, FaceVertices, FaceWinding, face_centers, face_indices,
    face_planes, face_vertices,
};
use shambler::shalrath::repr::{Point, TrianglePlane};
use shambler::{GeoMap, Vector3};

/// Corners within this distance of each other weld into one: the coverage
/// proof's δ (100 µm, at most τ/4). The near-equal copies of one apex lie
/// a few `f32` ulps apart (32 µm measured on an 8-sided cone 2,000 u out).
const WELD_RADIUS_METERS: f64 = crate::coverage_proof::WELD_RADIUS_METERS;

/// Each side's plane, corners and winding, in shambler's form and Quake
/// space.
pub(super) struct SidePolygons {
    /// The planes, from plane points that start at their least point.
    pub(super) planes: FacePlanes,
    /// Each side's corners, sorted, welded and deduplicated.
    pub(super) corners: FaceVertices,
    /// Each side's corners in winding order, as indices into `corners`.
    pub(super) winding: FaceIndices,
}

/// The side polygons of `brush_faces`. `scale` is metres per map unit.
///
/// Order-free by construction: each plane is computed from its points
/// rotated to start at the least (`total_cmp` x, y, z), a rotation that
/// keeps the plane's facing; a side's corner set does not depend on the
/// order shambler meets the brush's planes in; and the weld reads that set
/// alone. The winding is shambler's, over the sorted corners, measured from
/// the file's first plane point as before. A side with no corner where four
/// or more planes meet, whose plane its points' rotation leaves unchanged
/// (every axial one), keeps every corner bit and its start corner.
pub(super) fn side_polygons(
    geo_map: &GeoMap,
    brush_faces: &BTreeMap<BrushId, Vec<FaceId>>,
    scale: f64,
) -> SidePolygons {
    let planes = canonical_face_planes(geo_map, brush_faces);
    let hulls = brush_hulls(brush_faces, &planes);
    let (raw, _) = face_vertices(brush_faces, &planes, &hulls);
    let radius = WELD_RADIUS_METERS / scale;
    let corners: FaceVertices = raw
        .iter()
        .map(|(face, points)| (*face, weld(points, radius)))
        .collect::<BTreeMap<_, _>>()
        .into();
    let centers = face_centers(&corners);
    // shambler's winding is relative to the solid side of the brush:
    // `Clockwise` produces ascending-angle (CCW-from-front) order, which is
    // what wgpu `FrontFace::Ccw` requires.
    let winding = face_indices(
        &geo_map.face_planes,
        &planes,
        &corners,
        &centers,
        FaceWinding::Clockwise,
    );
    SidePolygons {
        planes,
        corners,
        winding,
    }
}

/// The plane of each side of `brush_faces`, from its plane points rotated to
/// start at their least. A cyclic rotation keeps the plane and its facing. Only
/// those sides: some callers ask brush by brush, and the whole map's sides each
/// time would cost the square of its brush count.
fn canonical_face_planes(
    geo_map: &GeoMap,
    brush_faces: &BTreeMap<BrushId, Vec<FaceId>>,
) -> FacePlanes {
    let canonical: BTreeMap<FaceId, TrianglePlane> = brush_faces
        .values()
        .flatten()
        .filter_map(|face| Some((*face, canonical_points(geo_map.face_planes.get(face)?))))
        .collect();
    face_planes(&canonical)
}

fn canonical_points(plane: &TrianglePlane) -> TrianglePlane {
    let points = [plane.v0, plane.v1, plane.v2];
    let start = (1..3).fold(0, |least, k| {
        if point_cmp(&points[k], &points[least]).is_lt() {
            k
        } else {
            least
        }
    });
    TrianglePlane {
        v0: points[start],
        v1: points[(start + 1) % 3],
        v2: points[(start + 2) % 3],
    }
}

fn point_cmp(a: &Point, b: &Point) -> Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

fn corner_cmp(a: &Vector3, b: &Vector3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

fn distance(a: &Vector3, b: &Vector3) -> f64 {
    let d = [a.x - b.x, a.y - b.y, a.z - b.z].map(f64::from);
    (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
}

/// One side's corners, sorted by `total_cmp` (x, y, z), welded and
/// deduplicated. Corners within `radius` of each other link; each linked
/// cluster no wider than `radius` becomes its least corner, and a wider one
/// stays as it is, so a chain of near corners never drifts. Both rules read
/// the corner set alone, so the result is independent of input order.
fn weld(points: &[Vector3], radius: f64) -> Vec<Vector3> {
    let mut sorted = points.to_vec();
    sorted.sort_by(corner_cmp);
    sorted.dedup_by(|a, b| corner_cmp(a, b).is_eq());
    let n = sorted.len();
    // Union-find over the sorted corners: each root is its cluster's lowest
    // index, so its least corner.
    let mut root: Vec<usize> = (0..n).collect();
    fn find(root: &mut [usize], mut i: usize) -> usize {
        while root[i] != i {
            root[i] = root[root[i]];
            i = root[i];
        }
        i
    }
    for i in 0..n {
        for j in i + 1..n {
            if distance(&sorted[i], &sorted[j]) <= radius {
                let (a, b) = (find(&mut root, i), find(&mut root, j));
                root[a.max(b)] = a.min(b);
            }
        }
    }
    let clusters: Vec<usize> = (0..n).map(|i| find(&mut root, i)).collect();
    let tight = |cluster: usize| {
        let members: Vec<usize> = (0..n).filter(|&i| clusters[i] == cluster).collect();
        members.iter().all(|&i| {
            members
                .iter()
                .all(|&j| distance(&sorted[i], &sorted[j]) <= radius)
        })
    };
    (0..n)
        .filter(|&i| clusters[i] == i || !tight(clusters[i]))
        .map(|i| sorted[i])
        .collect()
}
