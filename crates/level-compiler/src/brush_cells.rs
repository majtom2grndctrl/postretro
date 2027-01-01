//! Which runtime cells an authored brush region reaches, by one of two rules.
//! - Touch, for a teleporter's residency: closed contacts count, so a brush that
//!   only shares a cell's face, edge or corner touches it. A cell too many is
//!   light held for nothing; one too few is a hole in what an arrival sees.
//! - Overlap, for a level seam and its prefetch region: the brush must reach
//!   into the cell. A brush that ends in a doorway's plane leaves out the room
//!   past it, which a player there can still see.
//!
//! Both are convex SAT; AABBs only reject candidates.
//! See: context/lib/build_pipeline.md §PRL section IDs (Teleporters, SeamWindows)

use glam::{DQuat, DVec3};
use postretro_level_format::cells::CellsSection;
use postretro_level_format::environment_volumes::EnvironmentBrush;

use crate::parse::FLUSH_TOLERANCE_METERS;
use crate::partition::{Aabb, CellHull, region_polytope::RegionPolytope};

/// Metres. Same tolerance as RegionPolytope.
const CONTACT_EPSILON: f64 = 1.0e-6;

/// Per region of `regions`, the playable cells any of its brushes overlaps,
/// ascending. A solid or exterior cell is never one. `hulls` holds each runtime
/// cell's convex pieces, in cell order.
pub(crate) fn cells_overlapped_by(
    regions: &[&[EnvironmentBrush]],
    cells: &CellsSection,
    hulls: &[CellHull],
) -> anyhow::Result<Vec<Vec<u32>>> {
    let regions: Vec<Vec<Hull>> = regions.iter().map(|brushes| brush_hulls(brushes)).collect();
    // Clipping every piece dominates on large maps, and a piece whose bounds
    // miss every brush's cannot overlap one.
    let cell_hulls = playable_cell_hulls(cells, hulls, |_, piece| {
        regions
            .iter()
            .flatten()
            .any(|brush| may_touch(piece, &brush.bounds))
    })?;
    Ok(regions
        .iter()
        .map(|region| cells_where(region, &cell_hulls, Hull::overlaps))
        .collect())
}

/// Each cell's pieces that `keep` accepts, by cell and piece bounds, clipped to
/// their planes. Solid and exterior cells have none.
pub(crate) fn playable_cell_hulls(
    cells: &CellsSection,
    hulls: &[CellHull],
    keep: impl Fn(usize, &Aabb) -> bool,
) -> anyhow::Result<Vec<Vec<Hull>>> {
    anyhow::ensure!(
        hulls.len() == cells.cells.len(),
        "brush regions: {} cell hulls for {} runtime cells",
        hulls.len(),
        cells.cells.len()
    );
    Ok(cells
        .cells
        .iter()
        .zip(hulls)
        .enumerate()
        .map(|(index, (cell, hull))| {
            if cell.is_solid() || cell.is_exterior() {
                return Vec::new();
            }
            hull.pieces
                .iter()
                .filter(|piece| keep(index, &piece.bounds))
                .filter_map(|piece| {
                    let mut polytope = RegionPolytope::from_aabb(&piece.bounds);
                    for &(normal, distance) in &piece.defining_planes {
                        polytope = polytope.clip(normal, distance).0;
                    }
                    Hull::from_polytope(&polytope, piece.defining_planes.iter().map(|&(n, _)| n))
                })
                .collect()
        })
        .collect())
}

/// The brushes' hulls; a degenerate brush has none.
pub(crate) fn brush_hulls(brushes: &[EnvironmentBrush]) -> Vec<Hull> {
    brushes.iter().filter_map(brush_hull).collect()
}

/// Conservative AABB overlap: twice the SAT contact epsilon, so a clipped
/// hull's rounding past its piece bounds can never be culled here.
pub(crate) fn may_touch(piece: &Aabb, region: &Aabb) -> bool {
    let margin = DVec3::splat(2.0 * CONTACT_EPSILON);
    !((piece.max + margin).cmplt(region.min).any() || (region.max + margin).cmplt(piece.min).any())
}

/// Use the compiler clipper to construct full-dimensional hulls, then SAT for
/// intersection. Clipping alone discards boundary-only regions, which would
/// miss a source brush touching a cell face, edge or vertex.
pub(crate) struct Hull {
    pub(crate) bounds: Aabb,
    vertices: Vec<DVec3>,
    normals: Vec<DVec3>,
    edges: Vec<DVec3>,
}
impl Hull {
    fn from_polytope(
        polytope: &RegionPolytope,
        normals: impl Iterator<Item = DVec3>,
    ) -> Option<Self> {
        let vertices: Vec<_> = polytope.vertices().collect();
        if vertices.is_empty() {
            return None;
        }
        let normals = normals.chain([DVec3::X, DVec3::Y, DVec3::Z]).collect();
        let edges = polytope
            .facets()
            .flat_map(|(_, _, winding)| {
                let count = winding.len();
                (0..count).map(move |i| winding[(i + 1) % count] - winding[i])
            })
            .filter(|edge| edge.length_squared() > 0.0)
            .collect();
        Some(Self {
            bounds: polytope.vertex_aabb(),
            vertices,
            normals,
            edges,
        })
    }

    pub(crate) fn transformed(&self, rotation: DQuat, translation: DVec3) -> Self {
        let vertices: Vec<_> = self
            .vertices
            .iter()
            .map(|&v| rotation * v + translation)
            .collect();
        let mut bounds = Aabb::empty();
        for &vertex in &vertices {
            bounds.expand_point(vertex);
        }
        Self {
            bounds,
            vertices,
            normals: self.normals.iter().map(|&n| rotation * n).collect(),
            edges: self.edges.iter().map(|&e| rotation * e).collect(),
        }
    }

    /// Whether the two meet at all, in a face, an edge or a corner included.
    fn touches(&self, other: &Self) -> bool {
        !self.clears(other, CONTACT_EPSILON)
    }

    /// Whether one reaches more than [`FLUSH_TOLERANCE_METERS`] into the other,
    /// measured along the direction it reaches in least. Rounding never makes a
    /// flush pair overlap, and the finest grid step always does.
    fn overlaps(&self, other: &Self) -> bool {
        !self.clears(other, -FLUSH_TOLERANCE_METERS)
    }

    /// Whether some direction holds the two more than `gap` apart. A negative
    /// gap lets them reach that far into each other.
    fn clears(&self, other: &Self, gap: f64) -> bool {
        let gap_vector = DVec3::splat(gap);
        if (self.bounds.max + gap_vector).cmplt(other.bounds.min).any()
            || (other.bounds.max + gap_vector).cmplt(self.bounds.min).any()
        {
            return true;
        }
        let separated = |axis: DVec3| {
            let length = axis.length();
            if length <= f64::EPSILON {
                return false;
            }
            let axis = axis / length;
            let span = |vertices: &[DVec3]| {
                vertices
                    .iter()
                    .map(|v| v.dot(axis))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(min, max), v| {
                        (min.min(v), max.max(v))
                    })
            };
            let (a0, a1) = span(&self.vertices);
            let (b0, b1) = span(&other.vertices);
            a1 < b0 - gap || b1 < a0 - gap
        };
        self.normals
            .iter()
            .chain(&other.normals)
            .copied()
            .any(separated)
            || self
                .edges
                .iter()
                .any(|a| other.edges.iter().any(|b| separated(a.cross(*b))))
    }
}

fn brush_hull(brush: &EnvironmentBrush) -> Option<Hull> {
    let bounds = Aabb {
        min: DVec3::from(brush.aabb_min.map(f64::from)),
        max: DVec3::from(brush.aabb_max.map(f64::from)),
    };
    let mut polytope = RegionPolytope::from_aabb(&bounds);
    for plane in &brush.planes {
        polytope = polytope
            .clip(
                DVec3::from(plane.normal.map(f64::from)),
                f64::from(plane.distance),
            )
            .1;
    }
    Hull::from_polytope(
        &polytope,
        brush
            .planes
            .iter()
            .map(|p| DVec3::from(p.normal.map(f64::from))),
    )
}

/// Cells any of whose pieces a region touches, ascending.
pub(crate) fn touched_cells(regions: &[Hull], cells: &[Vec<Hull>]) -> Vec<u32> {
    cells_where(regions, cells, Hull::touches)
}

/// Cells any of whose pieces `meets` some hull of the region, ascending.
fn cells_where(
    regions: &[Hull],
    cells: &[Vec<Hull>],
    meets: impl Fn(&Hull, &Hull) -> bool,
) -> Vec<u32> {
    cells
        .iter()
        .enumerate()
        .filter(|(_, pieces)| {
            pieces
                .iter()
                .any(|piece| regions.iter().any(|region| meets(region, piece)))
        })
        .map(|(id, _)| id as u32)
        .collect()
}

#[cfg(test)]
mod tests;
