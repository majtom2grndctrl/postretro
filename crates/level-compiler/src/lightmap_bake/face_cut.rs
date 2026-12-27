// Oversize-face cut: a face whose chart exceeds one pool layer becomes sub-faces whose charts window its grid.
// See: context/lib/build_pipeline.md §Compiler pipeline (atlas preparation)

use std::collections::BTreeSet;
use std::ops::Range;

use glam::{DVec3, Vec3};
use postretro_level_format::geometry::Vertex;

use super::charts::{Chart, ChartWindow};
use crate::chart_raster::CHART_PADDING_TEXELS;
use crate::geometry::{FaceIndexRange, GeometryResult};
use crate::ray_traversal::set_sky_faces;

/// Texels each sub-chart extends past its cut lines: the bilinear footprint
/// needs one, the second absorbs the fragment snap and vertex UV
/// quantization, so taps near a cut read real surface on both sides.
pub(crate) const CUT_OVERLAP_TEXELS: u32 = 2;

/// One oversize face's cut: grid lines `0 = c_0 < … < c_n = interior` on each
/// chart axis. An uncut axis is `[0, interior]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FaceCut {
    pub face: usize,
    pub u_lines: Vec<u32>,
    pub v_lines: Vec<u32>,
}

impl FaceCut {
    /// Windows (in parent-grid texels) in emission order: rows of `v`, then
    /// `u` within a row.
    #[cfg(test)]
    pub(crate) fn windows(&self) -> impl Iterator<Item = ([Range<u32>; 2], [usize; 2])> + '_ {
        (0..self.v_lines.len() - 1).flat_map(move |vi| {
            (0..self.u_lines.len() - 1).map(move |ui| {
                (
                    [
                        axis_window(&self.u_lines, ui),
                        axis_window(&self.v_lines, vi),
                    ],
                    [ui, vi],
                )
            })
        })
    }

    /// Sub-charts this cut can emit, at most (windows a polygon misses emit
    /// none).
    #[cfg(test)]
    pub(crate) fn window_count(&self) -> usize {
        (self.u_lines.len() - 1) * (self.v_lines.len() - 1)
    }
}

/// Interior texels a padded window may hold within `pool_edge`.
fn max_window_interior(pool_edge: u32) -> u32 {
    pool_edge - 2 * CHART_PADDING_TEXELS
}

/// Grid lines cutting an axis of `interior` texels into near-equal pieces
/// whose windows, overlap included, fit `pool_edge`: two when two fit, else
/// the fewest whose longest segment fits as a middle piece (overlap on both
/// sides), which can be one more than an exact fit of the end pieces needs.
pub(crate) fn axis_cut_lines(interior: u32, pool_edge: u32) -> Vec<u32> {
    let max_interior = max_window_interior(pool_edge);
    if interior <= max_interior {
        return vec![0, interior];
    }
    // Two pieces share one cut line, so each window widens on one side only;
    // three or more have middle pieces widened on both.
    let middle_room = max_interior
        .checked_sub(2 * CUT_OVERLAP_TEXELS)
        .filter(|&room| room > 0)
        .expect("a pool edge holds a middle piece");
    let pieces = if interior.div_ceil(2) + CUT_OVERLAP_TEXELS <= max_interior {
        2
    } else {
        interior.div_ceil(middle_room).max(3)
    };
    (0..=pieces)
        .map(|k| (u64::from(k) * u64::from(interior) / u64::from(pieces)) as u32)
        .collect()
}

/// Each piece's window: its segment widened by the overlap past every inner
/// cut line.
#[cfg(test)]
fn axis_windows(lines: &[u32]) -> Vec<Range<u32>> {
    (0..lines.len() - 1)
        .map(|piece| axis_window(lines, piece))
        .collect()
}

fn axis_window(lines: &[u32], piece: usize) -> Range<u32> {
    let last = *lines.last().expect("a cut axis has two lines");
    lines[piece].saturating_sub(CUT_OVERLAP_TEXELS)
        ..(lines[piece + 1] + CUT_OVERLAP_TEXELS).min(last)
}

/// The cut of every face whose own chart exceeds `pool_edge`, in face order.
/// Degenerate and already-windowed charts are never cut.
pub(crate) fn plan_face_cuts(charts: &[Chart], pool_edge: u32) -> Vec<FaceCut> {
    charts
        .iter()
        .enumerate()
        .filter(|(_, chart)| {
            chart.window.is_none()
                && chart.uv_extent[0] > 0.0
                && chart.uv_extent[1] > 0.0
                && (chart.width_texels > pool_edge || chart.height_texels > pool_edge)
        })
        .map(|(face, chart)| {
            let padding = 2 * CHART_PADDING_TEXELS;
            FaceCut {
                face,
                u_lines: axis_cut_lines(chart.width_texels - padding, pool_edge),
                v_lines: axis_cut_lines(chart.height_texels - padding, pool_edge),
            }
        })
        .collect()
}

/// Padded texel area of the charts once `cuts` apply, computed before any
/// geometry is cut, in time linear in the pieces (not the windows). Every
/// window counts as if its polygon reached it, so a non-rectangular cut face
/// counts corners it emits no sub-chart for. Saturates rather than wraps.
#[cfg(test)]
pub(crate) fn planned_chart_area(charts: &[Chart], cuts: &[FaceCut]) -> u64 {
    let padding = u64::from(2 * CHART_PADDING_TEXELS);
    let mut cuts = cuts.iter().peekable();
    let area = charts
        .iter()
        .enumerate()
        .map(|(face, chart)| match cuts.next_if(|cut| cut.face == face) {
            // Windows form a product grid: the sum over windows of
            // (u + pad)(v + pad) factors into two per-axis sums.
            Some(cut) => {
                let axis_sum = |lines: &[u32]| {
                    axis_windows(lines)
                        .iter()
                        .map(|window| u64::from(window.end - window.start) + padding)
                        .fold(0u64, u64::saturating_add)
                };
                axis_sum(&cut.u_lines).saturating_mul(axis_sum(&cut.v_lines))
            }
            None => u64::from(chart.width_texels) * u64::from(chart.height_texels),
        })
        .fold(0u64, u64::saturating_add);
    debug_assert!(cuts.next().is_none(), "cuts in face order, each in range");
    area
}

/// The faces and charts after a cut. `face_remap[old]` is the range of new
/// face indices that replaced old face `old` (one face when it was not cut,
/// possibly none when every window missed it).
#[derive(Debug)]
pub(crate) struct CutFaces {
    pub face_remap: Vec<Range<usize>>,
    pub cut_parents: Vec<CutParent>,
}

/// One cut face as mask ownership sees it: all its sub-faces share one owner
/// set. A sub-face's own segment is its piece between cut lines, without the
/// overlap past them, so each parent-grid texel belongs to exactly one
/// emitted sub-face.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CutParent {
    /// The face's index before the cut: how the drop report names it.
    pub parent: u32,
    /// The new face indices of its emitted sub-faces, contiguous.
    pub faces: Range<usize>,
    /// Per emitted sub-face, parallel to `faces`: its own `[u, v]` segment in
    /// parent-grid texels.
    pub own: Vec<[Range<u32>; 2]>,
}

/// The cut map as key bytes: the count, then each cut's parent, sub-face
/// range and own segments. A cached texel-step report names a cut face by
/// its pre-cut index and counts a pair in the sub-face that owns it, so a
/// key over such a report folds this; the cut geometry alone does not pin it.
pub(crate) fn cut_map_key_bytes(cut_parents: &[CutParent]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&(cut_parents.len() as u32).to_le_bytes());
    for cut in cut_parents {
        out.extend_from_slice(&cut.parent.to_le_bytes());
        for bound in [cut.faces.start, cut.faces.end] {
            out.extend_from_slice(&(bound as u32).to_le_bytes());
        }
        for [u, v] in &cut.own {
            for bound in [u.start, u.end, v.start, v.end] {
                out.extend_from_slice(&bound.to_le_bytes());
            }
        }
    }
    out
}

/// Replace each cut face in `geometry` and `charts` with its sub-faces, at
/// its own slot, in window order. Every face owns its vertices afterwards;
/// uncut faces keep their triangles, attributes and stable id, and each
/// sub-face takes an id from its parent's and its own corners
/// ([`crate::geometry::StableFaceId::sub_face`]) and its parent's
/// see-through flag.
/// A no-op without cuts.
pub(crate) fn apply_face_cuts(
    geometry: &mut GeometryResult,
    charts: &mut Vec<Chart>,
    cuts: &[FaceCut],
) -> CutFaces {
    let face_count = geometry.face_index_ranges.len();
    if cuts.is_empty() {
        return CutFaces {
            face_remap: (0..face_count).map(|face| face..face + 1).collect(),
            cut_parents: Vec::new(),
        };
    }
    let section = &geometry.geometry;
    let mut vertices: Vec<Vertex> = Vec::with_capacity(section.vertices.len());
    let mut indices: Vec<u32> = Vec::with_capacity(section.indices.len());
    let mut faces = Vec::with_capacity(face_count + cuts.len());
    let mut ranges = Vec::with_capacity(face_count + cuts.len());
    let mut face_ids = Vec::with_capacity(face_count + cuts.len());
    let mut new_charts = Vec::with_capacity(charts.len() + cuts.len());
    let mut face_remap = Vec::with_capacity(face_count);
    let mut cut_parents = Vec::with_capacity(cuts.len());
    let mut cuts = cuts.iter().peekable();
    debug_assert_eq!(charts.len(), face_count);

    for (face, (range, chart)) in geometry
        .face_index_ranges
        .iter()
        .zip(charts.iter())
        .enumerate()
    {
        let start = range.index_offset as usize;
        let face_indices = &section.indices[start..start + range.index_count as usize];
        let first_new = faces.len();
        let cut = cuts.next_if(|cut| cut.face == face);
        match cut {
            None => {
                // Copy the face, giving it its own vertices in first-use order.
                let mut local: Vec<(u32, u32)> = Vec::new();
                let index_offset = indices.len() as u32;
                for &index in face_indices {
                    let new = match local.iter().find(|(old, _)| *old == index) {
                        Some(&(_, new)) => new,
                        None => {
                            let new = vertices.len() as u32;
                            vertices.push(section.vertices[index as usize].clone());
                            local.push((index, new));
                            new
                        }
                    };
                    indices.push(new);
                }
                faces.push(section.faces[face].clone());
                ranges.push(FaceIndexRange {
                    index_offset,
                    index_count: face_indices.len() as u32,
                });
                face_ids.push(geometry.face_id(face));
                new_charts.push(chart.clone());
            }
            Some(cut) => {
                let parent = chart;
                let polygon = fan_polygon(face_indices, &section.vertices);
                let mut own = Vec::new();
                for (window, piece) in PieceCandidates::new(&polygon, parent, cut) {
                    let clipped = clip_to_piece(&polygon, parent, cut, piece);
                    if clipped.len() < 3 {
                        continue;
                    }
                    // A sub-face is named by its parent and its own corners
                    // in fan order, so it needs no index of its own.
                    let corners: Vec<[f32; 3]> =
                        clipped.iter().map(|vertex| vertex.position).collect();
                    face_ids.push(geometry.face_id(face).sub_face(&corners));
                    own.push([
                        cut.u_lines[piece[0]]..cut.u_lines[piece[0] + 1],
                        cut.v_lines[piece[1]]..cut.v_lines[piece[1] + 1],
                    ]);
                    let base = vertices.len() as u32;
                    let index_offset = indices.len() as u32;
                    vertices.extend(clipped.iter().cloned());
                    for i in 1..clipped.len() as u32 - 1 {
                        indices.extend([base, base + i, base + i + 1]);
                    }
                    faces.push(section.faces[face].clone());
                    ranges.push(FaceIndexRange {
                        index_offset,
                        index_count: indices.len() as u32 - index_offset,
                    });
                    new_charts.push(sub_chart(parent, &window));
                }
                if !own.is_empty() {
                    cut_parents.push(CutParent {
                        parent: face as u32,
                        faces: first_new..faces.len(),
                        own,
                    });
                }
            }
        }
        face_remap.push(first_new..faces.len());
    }

    debug_assert!(cuts.next().is_none(), "cuts in face order, each in range");
    geometry.geometry.vertices = vertices;
    geometry.geometry.indices = indices;
    geometry.geometry.faces = faces;
    geometry.face_index_ranges = ranges;
    geometry.face_ids = face_ids;
    if !geometry.see_through.is_empty() {
        geometry.see_through = face_remap
            .iter()
            .zip(&geometry.see_through)
            .flat_map(|(range, &flag)| std::iter::repeat_n(flag, range.len()))
            .collect();
    }
    if !geometry.sky.is_empty() {
        let shows = face_remap
            .iter()
            .enumerate()
            .flat_map(|(face, range)| std::iter::repeat_n(geometry.shows_sky(face), range.len()))
            .collect();
        set_sky_faces(geometry, shows);
    }
    *charts = new_charts;
    CutFaces {
        face_remap,
        cut_parents,
    }
}

/// A fan-triangulated face's polygon: `(0, 1, 2), (0, 2, 3), …` back to its
/// vertex loop.
fn fan_polygon(face_indices: &[u32], vertices: &[Vertex]) -> Vec<Vertex> {
    let mut loop_indices = vec![face_indices[0], face_indices[1], face_indices[2]];
    loop_indices.extend(
        face_indices
            .as_chunks::<3>()
            .0
            .iter()
            .skip(1)
            .map(|tri| tri[2]),
    );
    loop_indices
        .into_iter()
        .map(|index| vertices[index as usize].clone())
        .collect()
}

/// The parent chart's grid coordinate of a position along one axis, in
/// texels.
fn grid_coord(parent: &Chart, axis: usize, position: [f32; 3]) -> f64 {
    let interior = [
        f64::from(parent.width_texels - 2 * CHART_PADDING_TEXELS),
        f64::from(parent.height_texels - 2 * CHART_PADDING_TEXELS),
    ];
    let axis_vec = if axis == 0 {
        parent.u_axis
    } else {
        parent.v_axis
    };
    let rel = DVec3::from(Vec3::from(position)) - DVec3::from(parent.origin);
    let local = rel.dot(DVec3::from(axis_vec)) - f64::from(parent.uv_min[axis]);
    local * interior[axis] / f64::from(parent.uv_extent[axis])
}

/// Sweep only rows a column's polygon can reach. The first clip is exactly
/// the one `clip_to_piece` performs, including its f32-rounded crossings.
/// Taking bounds from that polygon avoids projection-error margins at large
/// world origins. Inclusive bounds retain boundary-only pieces; the first
/// and last row still extend beyond the parent grid, just like the clip.
/// Storage is linear in columns, never in their Cartesian product with rows.
struct PieceCandidates<'a> {
    cut: &'a FaceCut,
    starts: Vec<(usize, usize)>,
    ends: Vec<(usize, usize)>,
    start_index: usize,
    end_index: usize,
    active: BTreeSet<usize>,
    row: usize,
    next_column: usize,
    row_ready: bool,
}

impl<'a> PieceCandidates<'a> {
    fn new(polygon: &[Vertex], parent: &Chart, cut: &'a FaceCut) -> Self {
        let columns = cut.u_lines.len() - 1;
        let rows = cut.v_lines.len() - 1;
        let mut starts = Vec::with_capacity(columns);
        let mut ends = Vec::with_capacity(columns);
        for column in 0..columns {
            let (lo, hi) = piece_bounds(&cut.u_lines, column);
            let clipped = clip_slab(polygon, parent, 0, lo, hi);
            if clipped.len() < 3 {
                continue;
            }
            let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
            for vertex in &clipped {
                let v = grid_coord(parent, 1, vertex.position);
                min = min.min(v);
                max = max.max(v);
            }
            // Internal cut lines alone bound rows: outer sides never clip.
            let internal = &cut.v_lines[1..rows];
            let first = internal.partition_point(|&line| f64::from(line) < min);
            let end = 1 + internal.partition_point(|&line| f64::from(line) <= max);
            starts.push((first, column));
            ends.push((end, column));
        }
        starts.sort_unstable();
        ends.sort_unstable();
        Self {
            cut,
            starts,
            ends,
            start_index: 0,
            end_index: 0,
            active: BTreeSet::new(),
            row: 0,
            next_column: 0,
            row_ready: false,
        }
    }
}

impl Iterator for PieceCandidates<'_> {
    type Item = ([Range<u32>; 2], [usize; 2]);

    fn next(&mut self) -> Option<Self::Item> {
        while self.row < self.cut.v_lines.len() - 1 {
            if !self.row_ready {
                while let Some(&(row, column)) = self.ends.get(self.end_index) {
                    if row > self.row {
                        break;
                    }
                    self.active.remove(&column);
                    self.end_index += 1;
                }
                while let Some(&(row, column)) = self.starts.get(self.start_index) {
                    if row > self.row {
                        break;
                    }
                    self.active.insert(column);
                    self.start_index += 1;
                }
                self.row_ready = true;
            }
            if let Some(&column) = self.active.range(self.next_column..).next() {
                self.next_column = column + 1;
                return Some((
                    [
                        axis_window(&self.cut.u_lines, column),
                        axis_window(&self.cut.v_lines, self.row),
                    ],
                    [column, self.row],
                ));
            }
            self.row += 1;
            self.next_column = 0;
            self.row_ready = false;
        }
        None
    }
}

/// Outer chart edges do not clip the polygon.
fn piece_bounds(lines: &[u32], piece: usize) -> (Option<f64>, Option<f64>) {
    let (lo, hi) = (lines[piece], lines[piece + 1]);
    let last = *lines.last().expect("two lines");
    (
        (lo > 0).then_some(f64::from(lo)),
        (hi < last).then_some(f64::from(hi)),
    )
}

/// `polygon` clipped to piece `piece`'s cut-line segments (outer chart
/// edges never clip). Each axis clips its slab in one pass, so every
/// crossing comes from an edge of the polygon that axis receives: the face
/// itself for `u`, the piece's column for `v`, which every piece in the
/// column shares. Crossings take the edge's endpoints in a canonical order,
/// so the two faces sharing a cut produce bit-identical vertices on it.
fn clip_to_piece(
    polygon: &[Vertex],
    parent: &Chart,
    cut: &FaceCut,
    piece: [usize; 2],
) -> Vec<Vertex> {
    let mut clipped = polygon.to_vec();
    for (axis, piece_value) in piece.iter().copied().enumerate() {
        let lines = if axis == 0 {
            &cut.u_lines
        } else {
            &cut.v_lines
        };
        let (lo, hi) = piece_bounds(lines, piece_value);
        clipped = clip_slab(&clipped, parent, axis, lo, hi);
        if clipped.len() < 3 {
            return Vec::new();
        }
    }
    clipped.dedup_by(|a, b| a.position == b.position);
    if clipped.len() > 1
        && clipped.first().map(|v| v.position) == clipped.last().map(|v| v.position)
    {
        clipped.pop();
    }
    clipped
}

/// Clip convex `polygon` to the slab `lo <= c <= hi` on `axis` (a `None`
/// bound does not clip) in one Sutherland–Hodgman pass. An edge spanning the
/// slab yields both crossings, in order along the edge, each computed from
/// that edge's own endpoints.
fn clip_slab(
    polygon: &[Vertex],
    parent: &Chart,
    axis: usize,
    lo: Option<f64>,
    hi: Option<f64>,
) -> Vec<Vertex> {
    let coord = |v: &Vertex| grid_coord(parent, axis, v.position);
    let above_lo = |c: f64| lo.is_none_or(|lo| c >= lo);
    let below_hi = |c: f64| hi.is_none_or(|hi| c <= hi);
    let mut out = Vec::with_capacity(polygon.len() + 2);
    for i in 0..polygon.len() {
        let current = &polygon[i];
        let next = &polygon[(i + 1) % polygon.len()];
        let (c, n) = (coord(current), coord(next));
        if above_lo(c) && below_hi(c) {
            out.push(current.clone());
        }
        let lo_crossing = lo.filter(|_| above_lo(c) != above_lo(n));
        let hi_crossing = hi.filter(|_| below_hi(c) != below_hi(n));
        // From below `lo` the edge meets `lo` first; from above `hi`, `hi`
        // first. From inside the slab it meets only one.
        let ordered = if above_lo(c) {
            [hi_crossing, lo_crossing]
        } else {
            [lo_crossing, hi_crossing]
        };
        for line in ordered.into_iter().flatten() {
            out.push(crossing(current, next, parent, axis, line));
        }
    }
    out
}

/// Where edge `a`–`b` crosses grid line `line`, interpolating position and
/// texture UV. Endpoints are ordered by position bits first, so `a`–`b` and
/// `b`–`a` yield the same vertex.
fn crossing(a: &Vertex, b: &Vertex, parent: &Chart, axis: usize, line: f64) -> Vertex {
    let key = |v: &Vertex| v.position.map(f32::to_bits);
    let (p, q) = if key(a) <= key(b) { (a, b) } else { (b, a) };
    let (cp, cq) = (
        grid_coord(parent, axis, p.position),
        grid_coord(parent, axis, q.position),
    );
    let t = ((line - cp) / (cq - cp)).clamp(0.0, 1.0);
    let lerp = |x: f32, y: f32| (f64::from(x) + t * (f64::from(y) - f64::from(x))) as f32;
    let mut vertex = p.clone();
    vertex.position = [
        lerp(p.position[0], q.position[0]),
        lerp(p.position[1], q.position[1]),
        lerp(p.position[2], q.position[2]),
    ];
    vertex.uv = [lerp(p.uv[0], q.uv[0]), lerp(p.uv[1], q.uv[1])];
    vertex
}

/// The sub-chart of `parent` covering `window` (parent-grid texels).
fn sub_chart(parent: &Chart, window: &[Range<u32>; 2]) -> Chart {
    let padding = 2 * CHART_PADDING_TEXELS;
    let interior = [
        parent.width_texels - padding,
        parent.height_texels - padding,
    ];
    let pitch = [
        parent.uv_extent[0] / interior[0] as f32,
        parent.uv_extent[1] / interior[1] as f32,
    ];
    let len = [window[0].len() as u32, window[1].len() as u32];
    Chart {
        uv_min: [
            parent.uv_min[0] + window[0].start as f32 * pitch[0],
            parent.uv_min[1] + window[1].start as f32 * pitch[1],
        ],
        uv_extent: [len[0] as f32 * pitch[0], len[1] as f32 * pitch[1]],
        width_texels: len[0] + padding,
        height_texels: len[1] + padding,
        window: Some(ChartWindow {
            grid_uv_min: parent.uv_min,
            grid_uv_extent: parent.uv_extent,
            grid_interior: interior,
            origin: [window[0].start, window[1].start],
        }),
        ..parent.clone()
    }
}

#[cfg(test)]
mod tests;
