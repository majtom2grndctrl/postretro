// The walkable grid: triangles sampled at column centres, merged into floor spans.
// See: context/lib/build_pipeline.md §Navigation bake

use std::ops::Range;

use glam::{Vec2, Vec3};

use super::Triangle;
use super::faces::{Surface, classify};
use super::hull_solid::{Hull, HullSolid};
use super::join::SlopedGround;
use super::slope::FaceSlope;
use crate::map_data::NavParams;

/// Two walkable surfaces this close in one column meet there: the column's
/// centre is on the edge they share. The sampler reaches a little past a
/// triangle's edge, more on a large one, so the steeper surface can read this
/// far off.
const SAME_FLOOR_M: f32 = 0.03;

/// Where an agent stands in one column.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct FloorSpan {
    /// The floor an agent stands on in the merged band ([`stood_on`]), at the
    /// column's centre.
    pub(super) floor_y: f32,
    pub(super) slope: FaceSlope,
}

/// One walkable cell instance: a column position plus the specific span that
/// survived filtering. Stacked floors over a column produce distinct `NavCell`s
/// (one per height). The decomposition and portal passes operate on these so a
/// region never spans two floor levels.
#[derive(Debug, Clone, Copy)]
pub(super) struct NavCell {
    pub(super) x: u32,
    pub(super) z: u32,
    pub(super) floor: FloorSpan,
}

/// One merged vertical span in a grid column: a walkable (or non-walkable)
/// floor band plus the vertical clearance above it. Bake-internal only — never
/// serialized.
struct Span {
    /// Bottom of the merged solid band (world meters).
    bottom_y: f32,
    /// Top of the merged solid band (world meters). Clearance is measured from
    /// here to the next span's bottom.
    top_y: f32,
    /// The standable floor, or `None` when no surface in the band is walkable.
    floor: Option<FloorSpan>,
    /// Vertical gap to the next span above (open sky = +inf).
    clearance: f32,
}

/// One triangle's surface at one column's centre, before per-column merging.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fragment {
    pub(super) y: f32,
    /// `None` for a surface no agent stands on.
    slope: Option<FaceSlope>,
}

impl Fragment {
    /// The floor this surface is, or `None` where no agent stands on it.
    pub(super) fn floor(&self) -> Option<FloorSpan> {
        self.slope.map(|slope| FloorSpan {
            floor_y: self.y,
            slope,
        })
    }
}

/// The walkable grid: per `(x, z)` column, the ascending-sorted floors of every
/// surviving walkable span (slope + clearance + erosion passed). A column holds
/// more than one entry only over stacked floors. Bake-internal; only the grid
/// header is serialized.
pub(super) struct WalkGrid {
    pub(super) origin: Vec3,
    pub(super) cell_size: f32,
    pub(super) dim_x: u32,
    pub(super) dim_z: u32,
    /// Row-major (`z * dim_x + x`) list of walkable floors for the column,
    /// ascending. Empty where no walkable span exists.
    pub(super) cells: Vec<Vec<FloorSpan>>,
    /// The triangles around sloped spans, which [`Self::joined`] walks over.
    pub(super) ground: SlopedGround,
}

impl WalkGrid {
    /// An empty grid over the triangles' XZ extent, or `None` when they have no
    /// finite one.
    fn over(triangles: &[Triangle], cell_size: f32) -> Option<Self> {
        let mut min = Vec3::INFINITY;
        let mut max = Vec3::NEG_INFINITY;
        for t in triangles {
            for v in [t.a, t.b, t.c] {
                min = min.min(v);
                max = max.max(v);
            }
        }
        if !(min.x.is_finite() && min.z.is_finite() && max.x.is_finite() && max.z.is_finite()) {
            return None;
        }

        // Grid origin snaps to a cell-size lattice anchored at the world min
        // corner so decoded region coords map back to world via
        // `origin + cell_size * i`.
        let dim_x = (((max.x - min.x) / cell_size).ceil() as i64).max(1) as u32;
        let dim_z = (((max.z - min.z) / cell_size).ceil() as i64).max(1) as u32;
        Some(Self {
            origin: min,
            cell_size,
            dim_x,
            dim_z,
            cells: vec![Vec::new(); (dim_x as usize) * (dim_z as usize)],
            ground: SlopedGround::default(),
        })
    }

    #[inline]
    pub(super) fn idx(&self, x: u32, z: u32) -> usize {
        (z as usize) * (self.dim_x as usize) + (x as usize)
    }

    /// World `(x, z)` of a column's centre, where its surfaces are sampled.
    #[inline]
    pub(super) fn center(&self, x: u32, z: u32) -> Vec2 {
        Vec2::new(
            self.origin.x + (x as f32 + 0.5) * self.cell_size,
            self.origin.z + (z as f32 + 0.5) * self.cell_size,
        )
    }

    #[inline]
    pub(super) fn spans_at(&self, x: u32, z: u32) -> &[FloorSpan] {
        &self.cells[self.idx(x, z)]
    }

    /// The columns a triangle's bounds overlap: `(x, z)` ranges.
    pub(super) fn columns_under(&self, t: &Triangle) -> (Range<u32>, Range<u32>) {
        let min = t.a.min(t.b).min(t.c) - self.origin;
        let max = t.a.max(t.b).max(t.c) - self.origin;
        let cell = self.cell_size;
        (
            column_index_floor(min.x, cell, self.dim_x)..column_index_ceil(max.x, cell, self.dim_x),
            column_index_floor(min.z, cell, self.dim_z)..column_index_ceil(max.z, cell, self.dim_z),
        )
    }

    /// The walkable span at `(x, z)` closest to `reference` and within `reach`
    /// of it, or `None` when the column has no such span.
    pub(super) fn span_near(
        &self,
        x: u32,
        z: u32,
        reference: f32,
        reach: f32,
    ) -> Option<&FloorSpan> {
        let distance = |span: &FloorSpan| (span.floor_y - reference).abs();
        self.spans_at(x, z)
            .iter()
            .filter(|span| distance(span) <= reach)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// Flatten the per-column spans into one `NavCell` per walkable span,
    /// ascending by `(z, x, floor_y)` for a deterministic scan order.
    pub(super) fn flatten_cells(&self) -> Vec<NavCell> {
        let mut cells = Vec::new();
        for z in 0..self.dim_z {
            for x in 0..self.dim_x {
                for &floor in self.spans_at(x, z) {
                    cells.push(NavCell { x, z, floor });
                }
            }
        }
        cells
    }
}

/// Rasterize triangles into column spans, bury the floors the drawn `hulls`
/// cover, merge per column, then take out what `hulls` block or cut off. Returns
/// the grid of walkable spans before erosion, which then keeps the agent radius
/// off a hull as it does off a wall, or `None` if the geometry has no finite XZ
/// extent.
pub(super) fn rasterize(
    triangles: &[Triangle],
    hulls: &[Hull],
    params: &NavParams,
) -> Option<WalkGrid> {
    let mut grid = WalkGrid::over(triangles, params.cell_size)?;
    let surfaces = classify(triangles, params);

    // Per-column fragment lists, indexed row-major (z * dim_x + x).
    let mut fragments: Vec<Vec<Fragment>> = vec![Vec::new(); grid.cells.len()];
    for (triangle, surface) in triangles.iter().zip(&surfaces) {
        let slope = match *surface {
            Surface::Degenerate => continue,
            Surface::Solid => None,
            Surface::Walkable(slope) => Some(slope),
        };
        // Clip the triangle's XZ footprint to the overlapped columns. The
        // per-column fragment is the triangle's interpolated Y at the column
        // center.
        let (columns_x, columns_z) = grid.columns_under(triangle);
        for z in columns_z {
            for x in columns_x.clone() {
                if let Some(y) = sample_triangle_y(triangle, grid.center(x, z)) {
                    let idx = grid.idx(x, z);
                    fragments[idx].push(Fragment { y, slope });
                }
            }
        }
    }

    let hulls = HullSolid::over(&grid, hulls, triangles, params);
    let buried = hulls.bury_floors(&mut fragments, merge_distance(params.agent_height));

    // Merge fragments per column bottom-up into spans, then keep every walkable
    // span whose clearance admits the agent (ascending by floor height). A
    // column with two stacked floors keeps both, so the decomposition can build
    // a region on each level.
    for (cell, frags) in grid.cells.iter_mut().zip(&mut fragments) {
        *cell = merge_column(frags, params.agent_height)
            .iter()
            .filter(|span| span.clearance >= params.agent_height)
            .filter_map(|span| span.floor)
            .collect();
    }
    grid.ground = SlopedGround::around_slopes(&grid, triangles, &surfaces);
    hulls.drop_blocked_spans(&mut grid, buried);
    Some(grid)
}

/// Floor of the column index for a coordinate offset from the grid origin,
/// clamped to `[0, dim)`.
fn column_index_floor(offset: f32, cell: f32, dim: u32) -> u32 {
    if offset <= 0.0 {
        return 0;
    }
    ((offset / cell).floor() as i64).clamp(0, dim as i64 - 1) as u32
}

/// One past the last column index a coordinate offset touches, clamped to
/// `[1, dim]` (an exclusive upper bound for iteration).
fn column_index_ceil(offset: f32, cell: f32, dim: u32) -> u32 {
    if offset <= 0.0 {
        return 1;
    }
    (((offset / cell).floor() as i64) + 1).clamp(1, dim as i64) as u32
}

/// Interpolate the triangle's Y at world `(x, z)` via barycentric coordinates
/// in the XZ plane. Returns `None` when the point lies outside the triangle or
/// the triangle is XZ-degenerate (vertical wall — contributes no floor).
fn sample_triangle_y(t: &Triangle, at: Vec2) -> Option<f32> {
    let (x, z) = (at.x, at.y);
    let (ax, az) = (t.a.x, t.a.z);
    let (bx, bz) = (t.b.x, t.b.z);
    let (cx, cz) = (t.c.x, t.c.z);

    let det = (bz - cz) * (ax - cx) + (cx - bx) * (az - cz);
    if det.abs() <= f32::EPSILON {
        return None;
    }
    let l1 = ((bz - cz) * (x - cx) + (cx - bx) * (z - cz)) / det;
    let l2 = ((cz - az) * (x - cx) + (ax - cx) * (z - cz)) / det;
    let l3 = 1.0 - l1 - l2;
    // Small epsilon tolerance so a column center exactly on a shared edge is
    // attributed to at least one triangle.
    const BARY_EPS: f32 = 1.0e-4;
    if l1 < -BARY_EPS || l2 < -BARY_EPS || l3 < -BARY_EPS {
        return None;
    }
    Some(l1 * t.a.y + l2 * t.b.y + l3 * t.c.y)
}

/// The gap up to which [`merge_column`] reads two fragments as one physical
/// surface sampled by adjacent triangles: a small fraction of agent height.
fn merge_distance(agent_height: f32) -> f32 {
    (agent_height * 0.25).max(1.0e-3)
}

/// Merge a column's raw fragments into bottom-up spans and compute clearance.
/// Fragments whose floors are within [`merge_distance`] collapse into one span; a span
/// is walkable iff any contributing fragment is walkable (a walkable surface is
/// not masked by a coincident non-walkable one). A merged span's floor tracks
/// the highest WALKABLE surface — the height an agent stands on, since nothing
/// fits between surfaces this close. Recording a lower one, a thin deck's
/// underside or the ground under a ramp's foot, would sink the region below the
/// walk surface, and the step up to the next column could exceed `step_height`,
/// leaving a disconnected island. Where two walkable surfaces meet, the shallower
/// one is the floor. Clearance is the gap from a span's top to the underside of
/// the next, never to the floor on it: a slab's thickness is no headroom. The
/// topmost span has open sky (+inf).
fn merge_column(fragments: &mut [Fragment], agent_height: f32) -> Vec<Span> {
    // Stable sort by height so identical inputs merge identically.
    fragments.sort_by(|a, b| a.y.total_cmp(&b.y));

    let merge_eps = merge_distance(agent_height);

    let mut spans: Vec<Span> = Vec::new();
    for frag in fragments.iter() {
        let floor = frag.floor();
        if let Some(last) = spans.last_mut()
            && frag.y - last.top_y <= merge_eps
        {
            last.top_y = frag.y;
            last.floor = match (last.floor, floor) {
                (Some(lower), Some(upper)) => Some(stood_on(lower, upper)),
                // A walkable fragment merging onto a non-walkable span (a thin
                // deck's top over its own underside) lifts the floor to it.
                (lower, upper) => lower.or(upper),
            };
            continue;
        }
        spans.push(Span {
            bottom_y: frag.y,
            top_y: frag.y,
            floor,
            clearance: f32::INFINITY,
        });
    }

    for i in 1..spans.len() {
        spans[i - 1].clearance = spans[i].bottom_y - spans[i - 1].top_y;
    }
    spans
}

/// The floor of a column holding both surfaces: the upper, unless they meet
/// there and the lower is shallower. Without that a column centred on a ramp's
/// foot or lip would mark level ground steep.
fn stood_on(lower: FloorSpan, upper: FloorSpan) -> FloorSpan {
    let meet = upper.floor_y - lower.floor_y <= SAME_FLOOR_M;
    let shallower = lower.slope.gradient.length_squared() <= upper.slope.gradient.length_squared();
    if meet && shallower { lower } else { upper }
}
