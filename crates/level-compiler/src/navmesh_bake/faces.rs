// Which triangles make up one face, and how steep and tall that face is.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::{DVec3, Vec2};

use super::slope::{FaceSlope, LEVEL_DEG, slope_deg, within_ceiling};
use super::{STEP_EPS, Triangle};
use crate::map_data::NavParams;

/// How far a corner may stand off another triangle's plane and still be on it.
/// Corners are f32 and cut by several planes, so they miss by well under this.
const PLANE_EPS_M: f64 = 1.0e-3;

/// How far apart two edges may run and still touch, and the least length they
/// must share.
const EDGE_EPS_M: f64 = 1.0e-3;

/// Triangles this far past the ceiling still join a face, in degrees. A sliver's
/// own normal is unreliable, and its face decides for it.
const SLIVER_MARGIN_DEG: f64 = 1.0;

/// What the bake makes of one triangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Surface {
    /// No area: it contributes nothing.
    Degenerate,
    /// A ceiling, a wall or a face past the slope ceiling. It bounds clearance.
    Solid,
    Walkable(FaceSlope),
}

/// A sloped triangle that may be part of a walkable face.
struct Facet {
    triangle: usize,
    corners: [DVec3; 3],
    /// Unit length.
    normal: DVec3,
    slope_deg: f64,
    area: f64,
}

impl Facet {
    fn edge(&self, side: usize) -> (DVec3, DVec3) {
        (self.corners[side], self.corners[(side + 1) % 3])
    }

    fn holds(&self, other: &Facet) -> bool {
        other
            .corners
            .iter()
            .all(|corner| self.normal.dot(*corner - self.corners[0]).abs() <= PLANE_EPS_M)
    }
}

/// Classify every triangle, index for index.
///
/// The bake sees a face in pieces, fanned and cut by the BSP, so one triangle
/// under-reads how tall its face is. Sloped triangles are grouped first: two
/// belong to one face when they are coplanar and touch along an edge, T-junctions
/// included. The whole face then decides, by its largest piece, how steep it is,
/// and by its height whether that counts.
pub(super) fn classify(triangles: &[Triangle], params: &NavParams) -> Vec<Surface> {
    let mut surfaces = vec![Surface::Solid; triangles.len()];
    let mut facets = Vec::new();
    for (index, triangle) in triangles.iter().enumerate() {
        let corners = [triangle.a, triangle.b, triangle.c].map(|corner| corner.as_dvec3());
        let normal = (corners[1] - corners[0]).cross(corners[2] - corners[0]);
        let area = normal.length();
        if area <= f64::from(f32::EPSILON) {
            surfaces[index] = Surface::Degenerate;
            continue;
        }
        let slope_deg = slope_deg(normal);
        if slope_deg <= LEVEL_DEG {
            surfaces[index] = Surface::Walkable(FaceSlope::LEVEL);
        } else if within_ceiling(slope_deg - SLIVER_MARGIN_DEG, params) {
            facets.push(Facet {
                triangle: index,
                corners,
                normal: normal / area,
                slope_deg,
                area,
            });
        }
    }

    let faces = group_faces(&facets);
    let mut extents = vec![(f64::INFINITY, f64::NEG_INFINITY); facets.len()];
    let mut largest: Vec<usize> = (0..facets.len()).collect();
    for (index, facet) in facets.iter().enumerate() {
        let face = faces[index];
        for corner in facet.corners {
            extents[face].0 = extents[face].0.min(corner.y);
            extents[face].1 = extents[face].1.max(corner.y);
        }
        if facet.area > facets[largest[face]].area {
            largest[face] = index;
        }
    }

    let step = f64::from(params.step_height + STEP_EPS);
    for (index, facet) in facets.iter().enumerate() {
        let face = faces[index];
        // A finely cut curve can chain into one face. A piece that has turned
        // away from the largest keeps its own plane.
        let plane = Some(&facets[largest[face]])
            .filter(|largest| largest.holds(facet))
            .unwrap_or(facet);
        if !within_ceiling(plane.slope_deg, params) {
            continue;
        }
        let (low, high) = extents[face];
        surfaces[facet.triangle] = Surface::Walkable(FaceSlope {
            face: Some(face as u32),
            gradient: Vec2::new(
                (-plane.normal.x / plane.normal.y) as f32,
                (-plane.normal.z / plane.normal.y) as f32,
            ),
            recorded_deg: if high - low > step {
                plane.slope_deg as f32
            } else {
                0.0
            },
        });
    }
    surfaces
}

/// The face each facet belongs to, named by its lowest facet index.
///
/// Edges are binned on an XZ grid as coarse as they are long on average, which
/// bounds the entries to a few per edge, and only edges sharing a bin are
/// compared. The bins are a sorted list, so nothing depends on hash order.
fn group_faces(facets: &[Facet]) -> Vec<usize> {
    let mut faces: Vec<usize> = (0..facets.len()).collect();
    if facets.len() < 2 {
        return faces;
    }

    let total_length: f64 = facets
        .iter()
        .flat_map(|facet| (0..3).map(|side| facet.edge(side)))
        .map(|(from, to)| from.distance(to))
        .sum();
    let bin = (total_length / (facets.len() * 3) as f64).max(EDGE_EPS_M * 4.0);

    let mut binned: Vec<(i32, i32, u32, u8)> = Vec::new();
    for (index, facet) in facets.iter().enumerate() {
        for side in 0..3 {
            for_each_bin(facet.edge(side), bin, |x, z| {
                binned.push((x, z, index as u32, side as u8));
            });
        }
    }
    binned.sort_unstable();

    for bin_edges in binned.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
        for (first, &(_, _, a, a_side)) in bin_edges.iter().enumerate() {
            for &(_, _, b, b_side) in &bin_edges[first + 1..] {
                let (a, b) = (a as usize, b as usize);
                let (a_face, b_face) = (find(&mut faces, a), find(&mut faces, b));
                if a_face != b_face
                    && coplanar(&facets[a], &facets[b])
                    && edges_touch(facets[a].edge(a_side.into()), facets[b].edge(b_side.into()))
                {
                    faces[a_face.max(b_face)] = a_face.min(b_face);
                }
            }
        }
    }
    for index in 0..faces.len() {
        faces[index] = find(&mut faces, index);
    }
    faces
}

/// The face `index` belongs to, halving the path on the way.
fn find(faces: &mut [usize], mut index: usize) -> usize {
    while faces[index] != index {
        faces[index] = faces[faces[index]];
        index = faces[index];
    }
    index
}

/// Visit every bin the edge passes within [`EDGE_EPS_M`] of, seen from above.
fn for_each_bin((from, to): (DVec3, DVec3), bin: f64, mut visit: impl FnMut(i32, i32)) {
    let index = |at: f64| (at / bin).floor() as i32;
    let (from, to) = if from.x <= to.x {
        (from, to)
    } else {
        (to, from)
    };
    let run = to.x - from.x;
    for x in index(from.x - EDGE_EPS_M)..=index(to.x + EDGE_EPS_M) {
        // The part of the edge inside this column of bins.
        let along = |at: f64| {
            if run > EDGE_EPS_M {
                ((at - from.x) / run).clamp(0.0, 1.0)
            } else if at <= from.x {
                0.0
            } else {
                1.0
            }
        };
        let enter = along(f64::from(x) * bin - EDGE_EPS_M);
        let leave = along(f64::from(x + 1) * bin + EDGE_EPS_M);
        let (z0, z1) = (
            from.z + (to.z - from.z) * enter,
            from.z + (to.z - from.z) * leave,
        );
        for z in index(z0.min(z1) - EDGE_EPS_M)..=index(z0.max(z1) + EDGE_EPS_M) {
            visit(x, z);
        }
    }
}

/// Whether two facets lie in one plane, judged by the larger one's.
fn coplanar(a: &Facet, b: &Facet) -> bool {
    if a.area >= b.area {
        a.holds(b)
    } else {
        b.holds(a)
    }
}

/// Whether two edges run along one line and share more than a point of it.
fn edges_touch(a: (DVec3, DVec3), b: (DVec3, DVec3)) -> bool {
    let (long, short) = if a.0.distance_squared(a.1) >= b.0.distance_squared(b.1) {
        (a, b)
    } else {
        (b, a)
    };
    let length = long.0.distance(long.1);
    if length <= EDGE_EPS_M {
        return false;
    }
    let along = (long.1 - long.0) / length;
    let [start, end] = [short.0, short.1].map(|corner| {
        let from_start = corner - long.0;
        let at = from_start.dot(along);
        ((from_start - along * at).length() <= EDGE_EPS_M).then_some(at)
    });
    let (Some(start), Some(end)) = (start, end) else {
        return false;
    };
    start.max(end).min(length) - start.min(end).max(0.0) > EDGE_EPS_M
}
