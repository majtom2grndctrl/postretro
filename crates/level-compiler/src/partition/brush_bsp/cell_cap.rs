// Cell-size cap of the occluder tier: world-grid splitters that divide an
// occluder-tier leaf wider than the cap, ranked after occluder, wall free-end
// and door planes, and ahead of all of them in a region wider than the
// grid-first limit. The cap is the map's cell-grid pitch, which its front end
// resolves under the engine's cell ceiling.
// See: context/lib/build_pipeline.md §Compiler pipeline, §Source-format neutrality

use anyhow::{Result, bail};
use glam::DVec3;

use super::{REGION_CLASSIFICATION_EPSILON, planes_equivalent};
use crate::geometry_utils::{clip_winding_to_half_spaces, polygon_area};
use crate::partition::occluder_classify::{BrushFrame, OccluderClassification, OpenSpace};
use crate::partition::region_polytope::RegionPolytope;
use crate::partition::types::Aabb;

/// Widest a capped cell may be, in metres. Without a cap, one interior cell
/// holds everything exempt brushes used to cut apart, so it draws whole and
/// its residency cannot divide. Each front end supplies its cell-grid pitch,
/// the largest step of its own authoring grid at or under this ceiling, so
/// grid lines fall where walls and floors already meet; the pitch rounds
/// down, never up, since the ceiling is what lets residency divide. Quake
/// maps resolve 1024 units, 26.0096 m: q3map's blocksize, and of the swept
/// 512, 768 and 1024 units the one that walks least on every map. 32 m sits
/// clear of the Quake steps either side. The portal-walk step-cap backstop
/// (`rendering_pipeline.md` §2) was sized at the Quake pitch; resize it if
/// that changes.
pub const CELL_CEILING_M: f64 = 32.0;

/// The cell-grid pitch the tier reads: the front end's, or the ceiling when
/// the map supplies none. A pitch over the ceiling, or not a positive finite
/// number, fails the build by name.
pub fn resolve_cell_pitch(pitch_m: Option<f64>) -> Result<f64> {
    match pitch_m {
        None => Ok(CELL_CEILING_M),
        Some(pitch) if pitch.is_finite() && pitch > 0.0 && pitch <= CELL_CEILING_M => Ok(pitch),
        Some(pitch) => bail!(
            "cell-grid pitch {pitch} m is not a positive number at or under the \
             {CELL_CEILING_M} m cell ceiling"
        ),
    }
}

/// A cap line must leave each piece at least this share of the pitch along the
/// split axis, so the cap never cuts a sliver cell off a region's edge, such
/// as a section's slab, which bounds the region it lies in. Only a region
/// under one and a half pitches can stay whole on this guard alone: wider, the
/// line nearest its middle leaves both pieces at least a quarter pitch.
pub const CAP_MIN_PIECE_FRACTION: f64 = 0.25;

/// A cap line's slice through its region, within the bounds of the region's
/// open space, must be strictly more than this share open by area: neither
/// solid nor exterior void in the first pass. A line run along a wall's
/// thickness or through a solid filled by touching brushes adds a boundary
/// where little crosses it, and a region of exterior void, such as the slack
/// around the world, has no open slice to split. Solid outside the bounds of
/// the region's open space, such as exempt mass over a corridor in a taller
/// region, is not judged: no open space lies across it to divide.
pub const CAP_MIN_OPEN_SLICE_FRACTION: f64 = 0.5;

/// Grid first: a region whose open space spans strictly more than this many
/// pitches on a horizontal axis takes a grid line before any occluder plane,
/// so each occluder's planes split only the blocks it touches and the score
/// runs on room-scale regions. Three pitches, about 78 m on Quake maps, is a
/// vista's scale, past the genre's arenas and rooms, which keep the rank
/// order below. Width is the extent of all the region's open space together,
/// sealed pockets included, not its bounds with walls and the slack around
/// the world: authors build on a doubling grid, so a hall exactly three
/// pitches wide inside its walls is common, and takes no grid-first line.
/// Chosen by scale, not fitted to fixtures. The rank exists because ranking
/// every occluder plane first lets each one cross a whole vista-scale region
/// before the cap cuts it into slabs, so the split score picks over blocks
/// larger than the room-scale ones it was tuned on.
pub const GRID_FIRST_MIN_WIDTH_PITCHES: f64 = 3.0;

/// Grid first's open-slice share: strictly more than this share of a grid
/// line's slice must be open, on each side, for it to split ahead of the
/// occluder planes. Stricter than the cap's own half keeps grid-first lines
/// out of walls and rooms; 0.97 measured no better.
pub const GRID_FIRST_MIN_OPEN_SLICE_FRACTION: f64 = 0.9;

/// Clipping tolerance for a cap line's slice against the bounds of its
/// region's open space, as region clipping uses.
const SLICE_CLIP_EPSILON_M: f64 = 1e-6;

/// How far to either side of a cap line the open-slice guard reads its
/// slice. A slice on the line itself can lie on brush faces, where the first
/// pass files it to whichever side its node plane, chosen by brush order,
/// puts in front; just off the line, each reading is exact.
const SLICE_SIDE_OFFSET_M: f64 = REGION_CLASSIFICATION_EPSILON;

/// Share of a slice's area by which its open area must clear the open-slice
/// share, so a slice exactly half open on the authoring grid, such as a
/// corridor under exempt mass as tall again, reads half open whatever the
/// rounding of its summed pieces.
const SLICE_AREA_TOLERANCE: f64 = 1e-9;

/// A section whose slab normal lies within 30° of a cap axis runs along that
/// axis's lines: one crossing its slab stays inside it for at least twice the
/// slab's thickness, and would cut the openings along it back into thin cells
/// of their own, the window cells one portal per window removed.
const SLAB_ALONG_MIN_COS: f64 = 0.866_025_403_784_438_6;

/// The horizontal world axes the cap splits on; it never splits along up.
pub const CAP_AXES: [usize; 2] = [0, 2];

/// What the cap reads besides region geometry: the cell-grid pitch, the
/// first pass's open space, for the open-slice guard, and the slabs of
/// occluding cluster sections.
pub struct CellSizeCap<'a> {
    pitch: f64,
    space: OpenSpace<'a>,
    slabs: Vec<Slab>,
}

/// An occluding section's bounding box, as the slab guard tests it.
struct Slab {
    /// Across the slab: the section's normal.
    normal: DVec3,
    /// Inward half-spaces of the box, inset by the classification epsilon so
    /// a region that only touches the slab does not reach into it.
    inward: [(DVec3, f64); 6],
    bounds: Aabb,
}

impl Slab {
    fn of(frame: &BrushFrame) -> Self {
        let mut inward = [(DVec3::ZERO, 0.0); 6];
        for axis in 0..3 {
            let (dir, centre) = (frame.axes[axis], frame.center.dot(frame.axes[axis]));
            let half = frame.extents[axis] * 0.5 - REGION_CLASSIFICATION_EPSILON;
            inward[2 * axis] = (dir, centre - half);
            inward[2 * axis + 1] = (-dir, -(centre + half));
        }
        Self {
            normal: frame.axes[2],
            inward,
            bounds: frame_bounds(frame),
        }
    }

    /// True when the part of `region` inside the slab reaches both sides of
    /// the plane: the plane runs through the slab within the region.
    fn crossed_within(&self, region: &RegionPolytope, (normal, line): (DVec3, f64)) -> bool {
        let mut inside = region.clone();
        for &(dir, distance) in &self.inward {
            inside = inside.clip(dir, distance).0;
            if inside.vertices().next().is_none() {
                return false;
            }
        }
        inside.plane_spans(normal, line, REGION_CLASSIFICATION_EPSILON)
    }
}

impl<'a> CellSizeCap<'a> {
    /// `pitch` is the resolved cell-grid pitch ([`resolve_cell_pitch`]).
    pub fn new(pitch: f64, space: OpenSpace<'a>, classification: &OccluderClassification) -> Self {
        let slabs = classification
            .clusters
            .iter()
            .flat_map(|cluster| &cluster.sections)
            .filter(|section| section.occludes)
            .map(|section| Slab::of(&section.frame))
            .collect();
        Self {
            pitch,
            space,
            slabs,
        }
    }

    /// The cap splitter for a region no occluder, wall free-end or door plane
    /// spans, or `None` when the region fits the cap or no line passes the
    /// guards.
    /// Axes go widest first, ties in axis order; on each axis, world-grid
    /// lines at multiples of the pitch go nearest the region's middle first,
    /// ties to the lower line. The choice reads only the region, the first
    /// pass and the classification, so it does not depend on brush order.
    pub(super) fn splitter(
        &self,
        region: &RegionPolytope,
        ancestor_planes: &[(DVec3, f64)],
    ) -> Option<(DVec3, f64)> {
        self.splitter_with_share(region, ancestor_planes, CAP_MIN_OPEN_SLICE_FRACTION)
    }

    /// The grid-first splitter: in a region whose open space spans strictly
    /// more than `GRID_FIRST_MIN_WIDTH_PITCHES` pitches on a horizontal axis,
    /// the cap's line by its own rule and guards, but with the stricter
    /// `GRID_FIRST_MIN_OPEN_SLICE_FRACTION` open share. `None` leaves the
    /// region to the occluder, prism, door and cap ranks.
    pub(super) fn grid_first_splitter(
        &self,
        region: &RegionPolytope,
        ancestor_planes: &[(DVec3, f64)],
    ) -> Option<(DVec3, f64)> {
        if !self.wider_than_grid_first_limit(region) {
            return None;
        }
        self.splitter_with_share(region, ancestor_planes, GRID_FIRST_MIN_OPEN_SLICE_FRACTION)
    }

    /// True when the region's open space, all of it together, spans strictly
    /// more than the grid-first limit on a horizontal axis.
    fn wider_than_grid_first_limit(&self, region: &RegionPolytope) -> bool {
        let bounds = region.vertex_aabb();
        if !bounds.is_valid() {
            return false;
        }
        let open = self.space.open_bounds_within(&bounds);
        if !open.is_valid() {
            return false;
        }
        let limit = GRID_FIRST_MIN_WIDTH_PITCHES * self.pitch + REGION_CLASSIFICATION_EPSILON;
        CAP_AXES
            .into_iter()
            .any(|axis| open.max[axis] - open.min[axis] > limit)
    }

    /// The cap splitter, demanding strictly more than `min_open` of each
    /// side of a line's slice open.
    fn splitter_with_share(
        &self,
        region: &RegionPolytope,
        ancestor_planes: &[(DVec3, f64)],
        min_open: f64,
    ) -> Option<(DVec3, f64)> {
        let bounds = region.vertex_aabb();
        if !bounds.is_valid() {
            return None;
        }
        let extent = |axis: usize| bounds.max[axis] - bounds.min[axis];
        let mut axes: Vec<usize> = CAP_AXES
            .into_iter()
            .filter(|&axis| extent(axis) > self.pitch + REGION_CLASSIFICATION_EPSILON)
            .collect();
        if axes.is_empty() {
            return None;
        }
        axes.sort_by(|&a, &b| extent(b).total_cmp(&extent(a)).then(a.cmp(&b)));
        let open = self.space.open_bounds_within(&bounds);
        if !open.is_valid() {
            return None;
        }

        axes.into_iter().find_map(|axis| {
            grid_lines(bounds.min[axis], bounds.max[axis], self.pitch)
                .into_iter()
                .map(|line| {
                    let mut normal = DVec3::ZERO;
                    normal[axis] = 1.0;
                    (normal, line)
                })
                .find(|&plane| {
                    self.accepts(
                        axis,
                        plane,
                        region,
                        &bounds,
                        &open,
                        ancestor_planes,
                        min_open,
                    )
                })
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn accepts(
        &self,
        axis: usize,
        (normal, line): (DVec3, f64),
        region: &RegionPolytope,
        bounds: &Aabb,
        open: &Aabb,
        ancestor_planes: &[(DVec3, f64)],
        min_open: f64,
    ) -> bool {
        let least_piece = CAP_MIN_PIECE_FRACTION * self.pitch;
        if line - bounds.min[axis] < least_piece || bounds.max[axis] - line < least_piece {
            return false;
        }
        if ancestor_planes.iter().any(|&ancestor| {
            planes_equivalent(ancestor, (normal, line))
                || planes_equivalent(ancestor, (-normal, -line))
        }) {
            return false;
        }
        region.plane_spans(normal, line, REGION_CLASSIFICATION_EPSILON)
            && !self.inside_a_slab(axis, (normal, line), region, bounds)
            && self.slice_mostly_open(axis, (normal, line), region, open, min_open)
    }

    /// True when the line runs through the slab of an occluding section that
    /// lies along it, within the region.
    fn inside_a_slab(
        &self,
        axis: usize,
        plane: (DVec3, f64),
        region: &RegionPolytope,
        region_bounds: &Aabb,
    ) -> bool {
        self.slabs.iter().any(|slab| {
            slab.normal[axis].abs() >= SLAB_ALONG_MIN_COS
                && (0..3).all(|a| {
                    slab.bounds.min[a] < region_bounds.max[a]
                        && region_bounds.min[a] < slab.bounds.max[a]
                })
                && slab.crossed_within(region, plane)
        })
    }

    /// True when, just to each side of the line, strictly more than
    /// `min_open` of the slice through `region`, clipped
    /// to `open`, the bounds of the region's open space, lies in open space,
    /// by area. Each side is read on its own, so a line passes only where
    /// each side's slice is mostly open, not where the two sides together
    /// are; neither reading depends on how the first pass oriented a node
    /// plane lying on the line.
    fn slice_mostly_open(
        &self,
        axis: usize,
        (normal, line): (DVec3, f64),
        region: &RegionPolytope,
        open: &Aabb,
        min_open: f64,
    ) -> bool {
        [-SLICE_SIDE_OFFSET_M, SLICE_SIDE_OFFSET_M]
            .into_iter()
            .all(|offset| self.slice_open_at(axis, (normal, line + offset), region, open, min_open))
    }

    /// The open-slice test on the slice of `region` along the plane
    /// `normal · p = line`.
    fn slice_open_at(
        &self,
        axis: usize,
        (normal, line): (DVec3, f64),
        region: &RegionPolytope,
        open: &Aabb,
        min_open: f64,
    ) -> bool {
        let Some(slice) = region.slice(normal, line) else {
            return false;
        };
        let mut within_open = Vec::with_capacity(4);
        for a in [(axis + 1) % 3, (axis + 2) % 3] {
            let mut across = DVec3::ZERO;
            across[a] = 1.0;
            within_open.push((across, open.min[a]));
            within_open.push((-across, -open.max[a]));
        }
        let Some(slice) = clip_winding_to_half_spaces(slice, &within_open, SLICE_CLIP_EPSILON_M)
        else {
            return false;
        };
        let area = polygon_area(&slice);
        let least_open = (min_open + SLICE_AREA_TOLERANCE) * area;
        area > 0.0 && self.space.open_area(&slice) > least_open
    }
}

// Hooks for the cap rows, which run bin-side in `pipeline::runtime_cells`
// against the first pass's exterior flood; the lib test target never calls them.
#[cfg(test)]
#[allow(dead_code)]
impl CellSizeCap<'_> {
    /// Whether the cap takes the grid line at `line` on world `axis` in
    /// `region`, with no ancestor planes.
    pub(crate) fn accepts_line(&self, axis: usize, line: f64, region: &RegionPolytope) -> bool {
        self.accepts_line_with_share(axis, line, region, CAP_MIN_OPEN_SLICE_FRACTION)
    }

    /// [`Self::accepts_line`] at grid first's open share.
    pub(crate) fn accepts_grid_first_line(
        &self,
        axis: usize,
        line: f64,
        region: &RegionPolytope,
    ) -> bool {
        self.accepts_line_with_share(axis, line, region, GRID_FIRST_MIN_OPEN_SLICE_FRACTION)
    }

    fn accepts_line_with_share(
        &self,
        axis: usize,
        line: f64,
        region: &RegionPolytope,
        min_open: f64,
    ) -> bool {
        let mut normal = DVec3::ZERO;
        normal[axis] = 1.0;
        let bounds = region.vertex_aabb();
        let open = self.space.open_bounds_within(&bounds);
        self.accepts(axis, (normal, line), region, &bounds, &open, &[], min_open)
    }

    /// Whether grid first acts in `region`: its open space is wider than
    /// the limit.
    pub(crate) fn grid_first_acts_in(&self, region: &RegionPolytope) -> bool {
        self.wider_than_grid_first_limit(region)
    }

    /// Whether the line runs through any occluding section's slab within
    /// `region`, whatever the slab's direction.
    pub(crate) fn crosses_a_slab(&self, axis: usize, line: f64, region: &RegionPolytope) -> bool {
        let mut normal = DVec3::ZERO;
        normal[axis] = 1.0;
        self.slabs
            .iter()
            .any(|slab| slab.crossed_within(region, (normal, line)))
    }
}

/// The world-grid lines at multiples of `pitch` between `min` and `max`,
/// nearest their middle first, ties to the lower line.
fn grid_lines(min: f64, max: f64, pitch: f64) -> Vec<f64> {
    let first = (min / pitch).ceil() as i64;
    let last = (max / pitch).floor() as i64;
    let middle = 0.5 * (min + max);
    let mut lines: Vec<i64> = (first..=last).collect();
    lines.sort_by(|&a, &b| {
        let off = |k: i64| (k as f64 * pitch - middle).abs();
        off(a).total_cmp(&off(b)).then(a.cmp(&b))
    });
    lines.into_iter().map(|k| k as f64 * pitch).collect()
}

/// World bounds of an own-frame box.
fn frame_bounds(frame: &BrushFrame) -> Aabb {
    let reach = (0..3)
        .map(|axis| frame.axes[axis].abs() * (frame.extents[axis] * 0.5))
        .fold(DVec3::ZERO, |sum, half| sum + half);
    Aabb {
        min: frame.center - reach,
        max: frame.center + reach,
    }
}
