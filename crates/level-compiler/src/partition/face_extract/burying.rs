// Burying brushes: subtract from a side fragment every brush that covers it
// from the front, each as its cross-section on the side's plane, in brush
// content order, at the BSP's own classification tolerance, so the surface
// left is the surface the tree calls open.
// See: context/lib/build_pipeline.md §Compiler pipeline (step 3)

use glam::DVec3;

use super::convex::{convex_width, subtract_half_spaces};
use crate::geometry::SourceSideDigest;
use crate::geometry_utils::split_polygon;
use crate::map_data::BrushVolume;
use crate::partition::brush_bsp::{REGION_CLASSIFICATION_EPSILON, canonical_plane, plane_order};
use crate::partition::types::Aabb;
use crate::texture_mips::normalize_map_texture_name;

/// The tolerance a cross-section cuts and touches at: the BSP's region
/// classification tolerance. A brush within it of a region is inside it to
/// the tree, so a brush within it of a fragment buries that part, and one
/// overlapping it by no more than this only touches.
const BURY_EPSILON: f64 = REGION_CLASSIFICATION_EPSILON;

/// A brush plane this close to parallel with the side's plane never bounds a
/// cross-section: it holds the whole plane or none of it.
const PARALLEL_COSINE: f64 = 1.0 - 1e-9;

/// Horizontal grid cell of the brush index, in metres, before it widens to
/// keep the grid under `MAX_GRID_CELLS`.
const GRID_CELL_M: f64 = 4.0;
const MAX_GRID_CELLS: usize = 1 << 20;

/// What a brush buries.
enum Buries {
    /// An opaque brush: every side it covers.
    All,
    /// A see-through brush wearing one texture on every side: the see-through
    /// sides that wear it too, by normalised name. Such a side would show
    /// only the same surface again behind it.
    Wearing(String),
    /// A see-through brush of several textures.
    Nothing,
}

impl Buries {
    fn of(brush: &BrushVolume, see_through: bool) -> Self {
        if !see_through {
            return Self::All;
        }
        let mut names = brush
            .sides
            .iter()
            .map(|side| normalize_map_texture_name(&side.texture));
        match names.next() {
            Some(first) if names.all(|name| name == first) => Self::Wearing(first),
            _ => Self::Nothing,
        }
    }
}

/// The world brushes as burying candidates: each brush's planes in canonical
/// order, its corners, its rank in content order, what it buries, and a
/// horizontal grid over the bounds of those that bury anything.
pub(super) struct BuryingBrushes<'a> {
    brushes: &'a [BrushVolume],
    see_through: &'a [bool],
    buries: Vec<Buries>,
    planes: Vec<Vec<(DVec3, f64)>>,
    corners: Vec<Vec<DVec3>>,
    content_rank: Vec<u32>,
    grid: BrushGrid,
}

impl<'a> BuryingBrushes<'a> {
    pub(super) fn new(brushes: &'a [BrushVolume], see_through: &'a [bool]) -> Self {
        let planes = brushes
            .iter()
            .map(|brush| {
                let mut planes: Vec<(DVec3, f64)> = brush
                    .planes
                    .iter()
                    .map(|plane| canonical_plane((plane.normal, plane.distance)))
                    .collect();
                planes.sort_by(|a, b| plane_order(*a, *b));
                planes
            })
            .collect();
        let corners = brushes.iter().map(brush_corners).collect();
        let buries: Vec<Buries> = brushes
            .iter()
            .zip(see_through)
            .map(|(brush, &see_through)| Buries::of(brush, see_through))
            .collect();
        let grid = BrushGrid::new(brushes, &buries);
        Self {
            brushes,
            see_through,
            buries,
            planes,
            corners,
            content_rank: content_ranks(brushes),
            grid,
        }
    }

    /// `fragment` of a side of brush `own` wearing `texture`, on `plane`
    /// (normal, distance), less every other brush that buries part of it, as
    /// convex pieces. Brushes subtract in content order, so the pieces are a
    /// function of the brush set's geometry, never of brush or side order.
    pub(super) fn subtract(
        &self,
        own: usize,
        texture: &str,
        fragment: Vec<DVec3>,
        plane: (DVec3, f64),
    ) -> Vec<Vec<DVec3>> {
        let worn = self.see_through[own].then(|| normalize_map_texture_name(texture));
        let buries_side = |brush: usize| match &self.buries[brush] {
            Buries::All => true,
            Buries::Wearing(name) => worn.as_ref() == Some(name),
            Buries::Nothing => false,
        };
        let mut bounds = Aabb::from_points(&fragment);
        bounds.min -= DVec3::splat(BURY_EPSILON);
        bounds.max += DVec3::splat(BURY_EPSILON);
        let mut candidates: Vec<usize> = self
            .grid
            .query(&bounds)
            .into_iter()
            .filter(|&brush| {
                brush != own
                    && buries_side(brush)
                    && self.brushes[brush].aabb.intersects(&bounds)
                    && self.reaches_in_front(brush, plane)
            })
            .collect();
        candidates.sort_by_key(|&brush| (self.content_rank[brush], brush));
        let mut pieces = vec![fragment];
        for brush in candidates {
            pieces = pieces
                .into_iter()
                .flat_map(|piece| self.subtract_brush(brush, piece, plane))
                .collect();
            if pieces.is_empty() {
                break;
            }
        }
        pieces
    }

    /// Whether `brush` has volume in front of the plane past the tolerance:
    /// a brush behind the plane, or touching it from behind, buries nothing
    /// on it.
    fn reaches_in_front(&self, brush: usize, (normal, distance): (DVec3, f64)) -> bool {
        self.corners[brush]
            .iter()
            .any(|corner| corner.dot(normal) - distance > BURY_EPSILON)
    }

    /// `piece` less `brush`'s cross-section on the plane. The cross-section
    /// is the piece clipped by every brush plane; it buries only when it is
    /// wider than the tolerance, and only the brush planes it has an edge on
    /// cut, so a plane whose line misses the overlap splits nothing.
    fn subtract_brush(
        &self,
        brush: usize,
        piece: Vec<DVec3>,
        (normal, _): (DVec3, f64),
    ) -> Vec<Vec<DVec3>> {
        let planes = &self.planes[brush];
        let mut overlap = piece.clone();
        for &(plane_normal, plane_distance) in planes {
            match split_polygon(&overlap, plane_normal, plane_distance, BURY_EPSILON).1 {
                Some(inside) => overlap = inside,
                None => return vec![piece],
            }
        }
        if convex_width(&overlap, normal) <= BURY_EPSILON {
            return vec![piece];
        }
        let cutting: Vec<(DVec3, f64)> = planes
            .iter()
            .copied()
            .filter(|&(plane_normal, plane_distance)| {
                plane_normal.dot(normal).abs() < PARALLEL_COSINE
                    && has_edge_on(&overlap, plane_normal, plane_distance)
            })
            .collect();
        subtract_half_spaces(&piece, &cutting, normal, BURY_EPSILON)
    }
}

/// Whether convex `poly` has an edge longer than the tolerance lying on the
/// plane (`normal`, `distance`).
fn has_edge_on(poly: &[DVec3], normal: DVec3, distance: f64) -> bool {
    let on = |p: DVec3| (p.dot(normal) - distance).abs() <= BURY_EPSILON;
    (0..poly.len()).any(|i| {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        on(a) && on(b) && a.distance(b) > BURY_EPSILON
    })
}

/// A brush's corners: its sides' vertices, or its bounds' corners for a
/// brush built with planes alone.
fn brush_corners(brush: &BrushVolume) -> Vec<DVec3> {
    let corners: Vec<DVec3> = brush
        .sides
        .iter()
        .flat_map(|side| side.vertices.iter().copied())
        .collect();
    if !corners.is_empty() {
        return corners;
    }
    let (min, max) = (brush.aabb.min, brush.aabb.max);
    (0..8)
        .map(|bits| {
            DVec3::new(
                if bits & 1 == 0 { min.x } else { max.x },
                if bits & 2 == 0 { min.y } else { max.y },
                if bits & 4 == 0 { min.z } else { max.z },
            )
        })
        .collect()
}

/// Each brush's rank in content order: the digest of its sides' polygon
/// identities as a set. Brushes of equal geometry tie and keep brush order
/// between them; their cross-sections are equal, so either order cuts the
/// same pieces.
fn content_ranks(brushes: &[BrushVolume]) -> Vec<u32> {
    let digests: Vec<[u8; 32]> = brushes
        .iter()
        .map(|brush| {
            let mut sides: Vec<u128> = brush
                .sides
                .iter()
                .filter(|side| side.vertices.len() >= 3)
                .map(|side| SourceSideDigest::of_polygon(&side.vertices).0)
                .collect();
            sides.sort_unstable();
            let mut hasher = blake3::Hasher::new();
            hasher.update(b"postretro burying brush content v1\0");
            for side in sides {
                hasher.update(&side.to_le_bytes());
            }
            *hasher.finalize().as_bytes()
        })
        .collect();
    let mut order: Vec<usize> = (0..brushes.len()).collect();
    order.sort_by(|&a, &b| digests[a].cmp(&digests[b]).then(a.cmp(&b)));
    let mut rank = vec![0u32; brushes.len()];
    for (position, brush) in order.into_iter().enumerate() {
        rank[brush] = position as u32;
    }
    rank
}

/// Brush indices bucketed on a horizontal grid (engine x and z) by bounds.
struct BrushGrid {
    origin: [f64; 2],
    cell: f64,
    dims: [usize; 2],
    cells: Vec<Vec<u32>>,
}

impl BrushGrid {
    fn new(brushes: &[BrushVolume], buries: &[Buries]) -> Self {
        let mut world = Aabb::empty();
        for brush in brushes {
            world.expand_aabb(&brush.aabb);
        }
        if brushes.is_empty() || !world.is_valid() {
            return Self {
                origin: [0.0; 2],
                cell: GRID_CELL_M,
                dims: [0, 0],
                cells: Vec::new(),
            };
        }
        let origin = [world.min.x, world.min.z];
        let extent = [world.max.x - world.min.x, world.max.z - world.min.z];
        let mut cell = GRID_CELL_M;
        let dims = loop {
            let dims = extent.map(|e| (e / cell).floor() as usize + 1);
            if dims[0].saturating_mul(dims[1]) <= MAX_GRID_CELLS {
                break dims;
            }
            cell *= 2.0;
        };
        let mut grid = Self {
            origin,
            cell,
            dims,
            cells: vec![Vec::new(); dims[0] * dims[1]],
        };
        for (index, brush) in brushes.iter().enumerate() {
            if matches!(buries[index], Buries::Nothing) {
                continue;
            }
            let ([x0, x1], [z0, z1]) = grid.span(&brush.aabb);
            for z in z0..=z1 {
                for x in x0..=x1 {
                    grid.cells[z * dims[0] + x].push(index as u32);
                }
            }
        }
        grid
    }

    /// The cell ranges `bounds` covers on each axis, clamped to the grid.
    fn span(&self, bounds: &Aabb) -> ([usize; 2], [usize; 2]) {
        let index = |value: f64, axis: usize| -> usize {
            let at = ((value - self.origin[axis]) / self.cell).floor();
            (at.max(0.0) as usize).min(self.dims[axis] - 1)
        };
        (
            [index(bounds.min.x, 0), index(bounds.max.x, 0)],
            [index(bounds.min.z, 1), index(bounds.max.z, 1)],
        )
    }

    /// Every brush whose cells meet `bounds`, ascending, once each.
    fn query(&self, bounds: &Aabb) -> Vec<usize> {
        if self.cells.is_empty() {
            return Vec::new();
        }
        let ([x0, x1], [z0, z1]) = self.span(bounds);
        let mut found: Vec<usize> = Vec::new();
        for z in z0..=z1 {
            for x in x0..=x1 {
                found.extend(
                    self.cells[z * self.dims[0] + x]
                        .iter()
                        .map(|&brush| brush as usize),
                );
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }
}
