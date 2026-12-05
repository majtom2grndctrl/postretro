// Edge-parity watertightness diagnostic (info-level): odd-covered edge spans in
// the emitted world-face set. Not a hole test: parity flags spans that are not
// holes (an authored open boundary), and cracks under the weld pass. The
// coverage proof owns hole warnings.
// See: context/lib/build_pipeline.md §PRL Compilation
//
// It reads the drawn world faces: every brush side, or piece of one, that
// faces open interior space. The boundary between solid and interior space is
// a closed 2-manifold, so along every line in space the surface covers each
// point an even number of times (0, or 2 where two faces meet, 4 at a brush
// hinge). A point covered an ODD number of times is an open boundary —
// usually the signature of a face the clipper dropped, though not always.
// Exterior faces are never drawn, and the interior boundary closes without
// them.
//
// Why per-line coverage and not a plain shared-edge count: BSP face extraction is
// inherently T-junction dense — a long floor edge is routinely opposed by two
// shorter wall-fragment edges that meet at a vertex on its interior. A naive
// "every edge shared by exactly two faces" test flags every one of those, firing
// hundreds of times on clean maps. Grouping collinear edges into lines and
// testing coverage parity per sub-interval makes a T-junction cancel (the long
// edge's span is covered by the two short edges → even) while a truly missing
// face leaves an odd-covered span. Coverage count is unsigned, so the check
// needs no assumption about consistent face winding.
//
// How edges group into lines, and why no real gap cancels:
// - Two edges link when they run within MAX_LINK_SINE of parallel, overlap
//   along their shared axis by at least a reportable span, and stand within
//   the coverage proof's weld δ of each other at both ends of that overlap.
//   The gap between two segments is convex along the overlap, so they stay
//   within δ all along it. A spatial hash finds the candidates; the test is
//   symmetric, so the linked components do not depend on input order.
// - No quantized key groups them. A key splits two copies of one edge that
//   land either side of a cell boundary, and a direction-and-anchor key does
//   so far from the origin: f32 plane-intersection noise of a few µm turns a
//   1 m edge by a few 1e-6, past any fine direction quantum, and the anchor
//   moves by that turn times the distance to the origin.
// - Each linked component is swept along its longest edge's axis. A span
//   cancels only when an even number of edges covers it AND every pair of
//   them stands within δ of each other at both span ends (so along the whole
//   span). A chain of links can reach wider than δ; a span whose edges spread
//   past δ is reported, never cancelled. An edge turned so far off the axis
//   that its projection would shrink is reported whole.
//
// Diagnostic only — never fails the build. A compiler bug must not halt a level
// designer; the finding is logged so it can still be investigated.

use std::collections::HashMap;

use glam::DVec3;

use crate::map_data::Face;

/// δ: edges this close along their shared stretch are one edge, in meters.
/// Equal to the coverage proof's `WELD_RADIUS_METERS`, so parity and the proof
/// agree on what coincides. A literal: the proof lives in the `prl-build`
/// binary, this module in the library.
const WELD: f64 = 100e-6;
/// Largest sine of the angle between two edges that may share a line. Two
/// edges within δ over a span of 2δ / `MAX_LINK_SINE` (2 cm) or longer are
/// within it anyway; the bound stops edges that only meet at a corner from
/// linking.
const MAX_LINK_SINE: f64 = 1e-2;
/// An edge whose direction falls this far below the component axis (cosine)
/// cannot be measured along it, and is reported whole. About 2.6°.
const MIN_AXIS_COSINE: f64 = 0.999;
/// Cell edge of the spatial hash that finds candidate partner edges, in
/// meters.
const CELL_SIZE: f64 = 2.0;
/// Breakpoints closer than this along a line are merged, in meters.
const PARAM_MERGE: f64 = 1e-6;
/// Edges shorter than this are skipped as degenerate, in meters.
const MIN_EDGE_LEN: f64 = 1e-6;
/// Open spans shorter than this are ignored as clip/quantization noise rather
/// than reported as holes, in meters. A hole you can see through is far larger.
/// Two edges must also overlap this far to link.
const MIN_OPEN_SPAN: f64 = 1e-3;
/// Max open-edge locations to surface. Re-exported as `OPEN_EDGE_SAMPLE_CAP`,
/// it also caps the coverage proof's hole-warning samples. A holed map can
/// produce many open spans; the count conveys severity, the samples convey
/// where to look.
pub const MAX_SAMPLES: usize = 12;

/// One face edge, endpoints in lexicographic order so a shared edge reads the
/// same from both faces.
struct Edge {
    a: DVec3,
    b: DVec3,
    /// Unit direction from `a` to `b`.
    dir: DVec3,
    len: f64,
    brush_index: usize,
}

impl Edge {
    /// The edge's endpoint coordinates along axis `u`, ascending.
    fn range(&self, u: DVec3) -> (f64, f64) {
        let (ta, tb) = (self.a.dot(u), self.b.dot(u));
        if ta <= tb { (ta, tb) } else { (tb, ta) }
    }

    /// The point on the edge's line whose coordinate along `u` is `s`. The
    /// edge must not be perpendicular to `u`.
    fn point_at(&self, u: DVec3, s: f64) -> DVec3 {
        self.a + self.dir * ((s - self.a.dot(u)) / self.dir.dot(u))
    }
}

fn lex_cmp(a: DVec3, b: DVec3) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

/// Every face edge, sorted by content so every later choice (link roots, a
/// component's reference edge) is independent of face order.
fn collect_edges(faces: &[Face]) -> Vec<Edge> {
    let mut edges = Vec::new();
    for face in faces {
        let n = face.vertices.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let (p, q) = (face.vertices[i], face.vertices[(i + 1) % n]);
            let (a, b) = if lex_cmp(p, q).is_le() {
                (p, q)
            } else {
                (q, p)
            };
            let len = (b - a).length();
            // Not-finite corners have no line to test.
            if !len.is_finite() || len < MIN_EDGE_LEN {
                continue;
            }
            edges.push(Edge {
                a,
                b,
                dir: (b - a) / len,
                len,
                brush_index: face.brush_index,
            });
        }
    }
    edges.sort_by(|e, f| {
        lex_cmp(e.a, f.a)
            .then(lex_cmp(e.b, f.b))
            .then(e.brush_index.cmp(&f.brush_index))
    });
    edges
}

/// Whether two edges are one stretch of one line: near parallel, overlapping
/// by a reportable span, and within δ of each other at both overlap ends (so,
/// by convexity, all along it). Symmetric in its arguments.
fn coincide(e: &Edge, f: &Edge) -> bool {
    let fd = if e.dir.dot(f.dir) < 0.0 {
        -f.dir
    } else {
        f.dir
    };
    if e.dir.cross(fd).length() > MAX_LINK_SINE {
        return false;
    }
    let u = (e.dir + fd).normalize();
    let ((e0, e1), (f0, f1)) = (e.range(u), f.range(u));
    let (lo, hi) = (e0.max(f0), e1.min(f1));
    if hi - lo < MIN_OPEN_SPAN {
        return false;
    }
    [lo, hi]
        .into_iter()
        .all(|s| e.point_at(u, s).distance(f.point_at(u, s)) <= WELD)
}

/// Union-find root with path halving.
fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Spatial-hash cells an edge's δ-padded segment touches, ascending. Long
/// edges walk in chunks no longer than a cell, so a diagonal edge does not
/// claim its whole bounding box.
fn edge_cells(edge: &Edge, cells: &mut Vec<[i64; 3]>) {
    cells.clear();
    let chunks = (edge.len / CELL_SIZE).ceil().max(1.0) as usize;
    let cell = |c: f64| (c / CELL_SIZE).floor() as i64;
    for k in 0..chunks {
        let p0 = edge.a + (edge.b - edge.a) * (k as f64 / chunks as f64);
        let p1 = edge.a + (edge.b - edge.a) * ((k + 1) as f64 / chunks as f64);
        let (lo, hi) = (
            p0.min(p1) - DVec3::splat(WELD),
            p0.max(p1) + DVec3::splat(WELD),
        );
        for x in cell(lo.x)..=cell(hi.x) {
            for y in cell(lo.y)..=cell(hi.y) {
                for z in cell(lo.z)..=cell(hi.z) {
                    cells.push([x, y, z]);
                }
            }
        }
    }
    cells.sort_unstable();
    cells.dedup();
}

/// Link coinciding edges; returns each component's members, ascending, in
/// order of their smallest member. Two edges within δ somewhere share a cell,
/// since each is listed in every cell its δ-padded segment touches.
fn link_lines(edges: &[Edge]) -> Vec<Vec<usize>> {
    let mut grid: HashMap<[i64; 3], Vec<usize>> = HashMap::new();
    let mut cells = Vec::new();
    for (i, edge) in edges.iter().enumerate() {
        edge_cells(edge, &mut cells);
        for &c in &cells {
            grid.entry(c).or_default().push(i);
        }
    }
    let mut parent: Vec<usize> = (0..edges.len()).collect();
    for members in grid.values() {
        for (k, &i) in members.iter().enumerate() {
            for &j in &members[k + 1..] {
                let (ri, rj) = (find(&mut parent, i), find(&mut parent, j));
                if ri != rj && coincide(&edges[i], &edges[j]) {
                    // The smaller index roots, so roots are content-ordered.
                    parent[ri.max(rj)] = ri.min(rj);
                }
            }
        }
    }
    let mut components: Vec<Vec<usize>> = Vec::new();
    let mut slot: Vec<usize> = vec![usize::MAX; edges.len()];
    for i in 0..edges.len() {
        let root = find(&mut parent, i);
        if slot[root] == usize::MAX {
            slot[root] = components.len();
            components.push(Vec::new());
        }
        components[slot[root]].push(i);
    }
    components
}

/// Whether every pair of `covering` edges stands within δ at axis coordinate
/// `s`.
fn tight_at(edges: &[Edge], covering: &[usize], u: DVec3, s: f64) -> bool {
    let points: Vec<DVec3> = covering.iter().map(|&i| edges[i].point_at(u, s)).collect();
    points
        .iter()
        .enumerate()
        .all(|(k, p)| points[k + 1..].iter().all(|q| p.distance(*q) <= WELD))
}

/// Sweep one linked component along its longest edge's axis, pushing every
/// span covered an odd number of times, or by edges spread wider than δ.
fn sweep_component(edges: &[Edge], members: &[usize], open: &mut Vec<OpenEdge>) {
    // Longest edge; ties keep the first, which is content order.
    let Some(reference) = members.iter().copied().reduce(|best, i| {
        if edges[i].len > edges[best].len {
            i
        } else {
            best
        }
    }) else {
        return;
    };
    let (u, origin) = (edges[reference].dir, edges[reference].a);

    let mut measured: Vec<(usize, f64, f64)> = Vec::with_capacity(members.len());
    for &i in members {
        let edge = &edges[i];
        if edge.dir.dot(u).abs() < MIN_AXIS_COSINE {
            // Too far off the axis to measure along it: fail closed.
            open.push(OpenEdge {
                midpoint: (edge.a + edge.b) * 0.5,
                brush_index: edge.brush_index,
            });
            continue;
        }
        let (t0, t1) = edge.range(u);
        measured.push((i, t0, t1));
    }

    let mut breaks: Vec<f64> = measured.iter().flat_map(|&(_, t0, t1)| [t0, t1]).collect();
    breaks.sort_by(f64::total_cmp);
    breaks.dedup_by(|a, b| (*a - *b).abs() < PARAM_MERGE);

    let mut covering: Vec<usize> = Vec::new();
    for w in breaks.windows(2) {
        if w[1] - w[0] < MIN_OPEN_SPAN {
            continue;
        }
        let mid = 0.5 * (w[0] + w[1]);
        covering.clear();
        covering.extend(
            measured
                .iter()
                .filter(|&&(_, t0, t1)| t0 <= mid && mid <= t1)
                .map(|&(i, _, _)| i),
        );
        let closed = covering.len().is_multiple_of(2)
            && tight_at(edges, &covering, u, w[0])
            && tight_at(edges, &covering, u, w[1]);
        if !closed {
            open.push(OpenEdge {
                midpoint: origin + u * (mid - origin.dot(u)),
                brush_index: covering
                    .iter()
                    .map(|&i| edges[i].brush_index)
                    .min()
                    .unwrap_or(0),
            });
        }
    }
}

/// Every odd-covered or unmatched span in `faces`, sorted by location, then
/// brush.
fn odd_spans(faces: &[Face]) -> Vec<OpenEdge> {
    let edges = collect_edges(faces);
    let mut open: Vec<OpenEdge> = Vec::new();
    for members in link_lines(&edges) {
        sweep_component(&edges, &members, &mut open);
    }
    open.sort_by(|a, b| lex_cmp(a.midpoint, b.midpoint).then(a.brush_index.cmp(&b.brush_index)));
    open
}

/// One open-edge location, for surfacing to the designer.
#[derive(Debug, Clone)]
pub struct OpenEdge {
    /// World-space midpoint of the open span (engine space, meters).
    pub midpoint: DVec3,
    /// Source brush of a face touching this span — a starting point for the fix.
    pub brush_index: usize,
}

/// Result of the watertightness check.
#[derive(Debug, Default)]
pub struct WatertightReport {
    /// Total number of open (odd-coverage) spans found.
    pub open_edge_count: usize,
    /// A deterministic, bounded sample of open-span locations for logging.
    pub samples: Vec<OpenEdge>,
}

impl WatertightReport {
    pub fn is_watertight(&self) -> bool {
        self.open_edge_count == 0
    }
}

/// Check whether the emitted world faces form a closed surface.
///
/// Pass the `faces` from `PartitionResult` *before* exterior culling. Links
/// every face edge with the edges it coincides with (within the coverage
/// proof's weld δ), then walks each linked line looking for sub-intervals
/// covered an odd number of times, or by edges farther apart than δ — open
/// boundaries, usually a dropped face but possibly an authored open edge.
/// T-junctions cancel because the interior surface is still fully covered
/// there. Deterministic: linking and coverage are order-independent and
/// sampled locations are sorted before truncation.
pub fn check_watertight(faces: &[Face]) -> WatertightReport {
    let mut open = odd_spans(faces);
    let open_edge_count = open.len();
    open.truncate(MAX_SAMPLES);
    WatertightReport {
        open_edge_count,
        samples: open,
    }
}

#[cfg(test)]
mod tests;
