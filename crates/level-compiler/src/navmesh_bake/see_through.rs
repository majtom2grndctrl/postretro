// See-through brushes as solids in the walkable grid: the floor each covers and
// the body space each stands in. A solid brush buries that floor's geometry; a
// see-through one buries none, so its hull answers here.
// See: context/lib/build_pipeline.md §Navigation bake

use glam::DVec3;

use super::Fragment;
use super::mover_footprint::column_span;
use crate::geometry_utils::{clip_winding_to_half_spaces, polygon_area};
use crate::map_data::{BrushVolume, NavParams};
use crate::partition::Aabb;

/// How far the body box is drawn in on every side, so a hull lying on a cell
/// edge blocks only the cell it stands in, and one topping out exactly a step
/// up stays climbable.
const CONTACT_EPS_M: f64 = 1.0e-4;

/// How far over a floor to look for a hull covering it. A brush's own top is
/// this far outside its hull, a floor under a brush this far inside.
const COVERED_PROBE_M: f64 = 1.0e-3;

/// A hull meeting a face of the body box by less area than this only touches it.
const MIN_OVERLAP_M2: f64 = 1.0e-9;

/// The brushes of `brushes` that `see_through` flags, in map order.
pub fn see_through_hulls<'a>(
    brushes: &'a [BrushVolume],
    see_through: &[bool],
) -> Vec<&'a BrushVolume> {
    brushes
        .iter()
        .zip(see_through)
        .filter_map(|(brush, &see_through)| see_through.then_some(brush))
        .collect()
}

/// The see-through brushes over the grid being rasterized. Both passes only
/// drop entries, each on its own test, so brush order changes nothing.
pub(super) struct SeeThroughSolid<'a> {
    pub(super) brushes: &'a [&'a BrushVolume],
    pub(super) origin: DVec3,
    pub(super) cell_size: f64,
    pub(super) dim_x: u32,
    pub(super) dim_z: u32,
}

impl SeeThroughSolid<'_> {
    /// Drop every floor sample a hull covers, as a solid brush would have buried
    /// it. Left in, the floor under a grate step or ramp merges with the walk
    /// surface just above it and sinks that column to the floor, out of step
    /// with the next one up.
    pub(super) fn bury_floors(&self, fragments: &mut [Vec<Fragment>]) {
        for brush in self.brushes {
            for (x, z) in self.columns_near(&brush.aabb) {
                let at = self.corner(x, z) + DVec3::new(0.5, 0.0, 0.5) * self.cell_size;
                fragments[self.index(x, z)].retain(|fragment| {
                    let over = f64::from(fragment.max_y) + COVERED_PROBE_M;
                    !(fragment.walkable && hull_holds(brush, DVec3::new(at.x, over, at.z)))
                });
            }
        }
    }

    /// Drop every walkable span with a hull in the space a body on it needs: the
    /// whole cell square, from step height to agent height above the floor. The
    /// square and not its centre, since a fence is often thinner than a cell.
    /// From step height, so a curb a body steps over drops nothing.
    ///
    /// A ramp never blocks a column it carries a route through: its rise from a
    /// column's centre to the square's corner is half its rise to the next
    /// column along each axis, summed, and a route needs each of those to be
    /// within step height.
    pub(super) fn drop_blocked_spans(&self, cells: &mut [Vec<f32>], params: &NavParams) {
        let step = f64::from(params.step_height);
        let height = f64::from(params.agent_height);
        for brush in self.brushes {
            let inward: Vec<(DVec3, f64)> = brush
                .planes
                .iter()
                .map(|plane| (-plane.normal, -plane.distance))
                .collect();
            for (x, z) in self.columns_near(&brush.aabb) {
                let corner = self.corner(x, z);
                cells[self.index(x, z)].retain(|&floor| {
                    let floor = f64::from(floor);
                    let body = Aabb {
                        min: DVec3::new(corner.x, floor + step, corner.z) + CONTACT_EPS_M,
                        max: DVec3::new(
                            corner.x + self.cell_size,
                            floor + height,
                            corner.z + self.cell_size,
                        ) - CONTACT_EPS_M,
                    };
                    !hull_meets_box(&brush.aabb, &inward, &body)
                });
            }
        }
    }

    /// The columns `bounds` reaches into, or merely touches.
    fn columns_near(&self, bounds: &Aabb) -> impl Iterator<Item = (u32, u32)> {
        let (min, max) = (bounds.min - self.origin, bounds.max - self.origin);
        let (x0, x1) = column_span(min.x, max.x, self.cell_size, self.dim_x);
        let (z0, z1) = column_span(min.z, max.z, self.cell_size, self.dim_z);
        (z0..z1).flat_map(move |z| (x0..x1).map(move |x| (x, z)))
    }

    /// The low corner of column `(x, z)`, at the grid origin's height.
    fn corner(&self, x: u32, z: u32) -> DVec3 {
        self.origin + DVec3::new(f64::from(x), 0.0, f64::from(z)) * self.cell_size
    }

    fn index(&self, x: u32, z: u32) -> usize {
        z as usize * self.dim_x as usize + x as usize
    }
}

fn hull_holds(brush: &BrushVolume, point: DVec3) -> bool {
    let mut planes = brush.planes.iter();
    !brush.planes.is_empty() && planes.all(|plane| plane.normal.dot(point) < plane.distance)
}

/// Whether a hull, given as its `bounds` and the half-spaces `inward` of its
/// planes, and the box `body` share volume. Exact: a hull that shares volume
/// with the box lies wholly inside it or crosses one of its faces. So a column
/// drops only where the hull stands in its own square, never a column beside it.
fn hull_meets_box(bounds: &Aabb, inward: &[(DVec3, f64)], body: &Aabb) -> bool {
    let apart = bounds.max.cmple(body.min).any() || bounds.min.cmpge(body.max).any();
    if apart || !body.is_valid() || inward.is_empty() {
        return false;
    }
    let inside = bounds.min.cmpge(body.min).all() && bounds.max.cmple(body.max).all();
    inside
        || box_faces(body).any(|face| {
            clip_winding_to_half_spaces(face, inward, 0.0)
                .is_some_and(|shared| polygon_area(&shared) > MIN_OVERLAP_M2)
        })
}

/// The six faces of `body`, each a quad; which way it winds is not kept.
fn box_faces(body: &Aabb) -> impl Iterator<Item = Vec<DVec3>> {
    let (min, max) = (body.min, body.max);
    (0..3_usize).flat_map(move |axis| {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        [min, max].map(|level| {
            [(min, min), (max, min), (max, max), (min, max)]
                .map(|(along_u, along_v)| {
                    let mut corner = DVec3::ZERO;
                    corner[axis] = level[axis];
                    corner[u] = along_u[u];
                    corner[v] = along_v[v];
                    corner
                })
                .to_vec()
        })
    })
}
