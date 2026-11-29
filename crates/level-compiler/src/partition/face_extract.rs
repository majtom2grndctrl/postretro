// Brush-side face extraction: two-pass BSP walk that builds per-side visible
// hulls then distributes them into empty leaves as emitted faces.
//
// Plane-equality routing avoids epsilon failures when a polygon sits exactly
// on a splitting plane. The splitter pool is built from the same brush-side
// planes the walker compares against, so equivalence is exact rather than
// approximate.
//
// Mirrors id Tech 4 ClipSideByTree_r / PutWindingIntoAreas_r (Doom 3 GPL dmap).
// See: context/lib/build_pipeline.md §PRL Compilation

use glam::DVec3;

use super::brush_bsp::REGION_CLASSIFICATION_EPSILON;
use super::types::*;
use crate::geometry::SourceSideDigest;
use crate::geometry_utils::split_polygon;
use crate::map_data::{BrushVolume, Face};

/// Tolerance for splitting a brush side against BSP node planes. Derived from
/// the BSP builder's region classification tolerance: a wider value here drops
/// any exposed strip narrower than itself beside a splitting plane, while the
/// BSP still calls that region open, leaving a see-through hole. A tighter
/// value adds sliver triangles along sloped creases without closing their
/// sub-millimetre cracks, and slows the lightmap bake.
const SPLIT_EPSILON: f64 = REGION_CLASSIFICATION_EPSILON;

/// Tight on purpose: the splitter pool reuses the same brush-side plane objects
/// the walker reads back, so this checks for exact reuse, not approximate parallelism.
const PLANE_NORMAL_EPSILON_SQ: f64 = 1e-6;
const PLANE_DISTANCE_EPSILON: f64 = 1e-4;

/// Looser than the node-equality tolerance: independently authored brushes may
/// carry slightly different plane coefficients that still collapse to the same surface.
const COPLANAR_NORMAL_EPSILON: f64 = 1e-4;
const COPLANAR_DISTANCE_EPSILON: f64 = 1e-3;

/// Emitted when coplanar dedup drops a brush side with a mismatched texture.
/// Surfaces overlapping brushes that would otherwise produce non-deterministic z-fighting.
#[derive(Debug, Clone)]
pub struct CoplanarConflict {
    pub winner_brush: usize,
    pub loser_brush: usize,
    pub winner_texture: String,
    pub loser_texture: String,
}

/// Output of `extract_faces`. Callers log conflicts; tests inspect the vec directly.
#[derive(Debug, Default)]
pub struct FaceExtractionResult {
    pub faces: Vec<Face>,
    pub coplanar_conflicts: Vec<CoplanarConflict>,
}

/// Extract the final world face list from a completed BSP tree.
///
/// Pass 1: walk each brush side through the tree, accumulating a visible hull
/// from every fragment that survives into an empty leaf.
/// Pass 2: walk each visible hull back through the tree, emitting one `Face`
/// per empty-leaf fragment and recording its index on that leaf.
///
/// `leaves[i].face_indices` are populated in place; the returned vec owns the faces.
pub fn extract_faces(tree: &mut BspTree, brushes: &[BrushVolume]) -> FaceExtractionResult {
    if tree.leaves.is_empty() {
        return FaceExtractionResult::default();
    }

    // Clear prior face assignments so this pass is authoritative.
    for leaf in tree.leaves.iter_mut() {
        leaf.face_indices.clear();
    }

    // Pass 1: build each brush side's visible hull.
    let mut side_records = collect_side_records(brushes);
    for record in side_records.iter_mut() {
        let polygon = record.source_polygon();
        clip_side_by_tree(
            tree,
            tree_root(tree),
            &polygon,
            record.plane_normal,
            record.plane_distance,
            &mut record.visible_hull,
        );
    }

    // Pass 2: distribute surviving hulls into empty leaves. Coplanar dedup runs
    // at leaf emission — non-overlapping coplanar sides land in different leaves
    // and never collide, so the rule is correctly scoped.
    let mut faces: Vec<Face> = Vec::new();
    let mut coplanar_conflicts: Vec<CoplanarConflict> = Vec::new();
    for record in &side_records {
        if record.visible_hull.is_empty() {
            continue;
        }
        put_hull_into_areas(
            tree,
            tree_root(tree),
            &record.visible_hull,
            record,
            &mut faces,
            &mut coplanar_conflicts,
        );
    }

    let faces = compact_unlinked_faces(tree, faces);

    for conflict in &coplanar_conflicts {
        log::warn!(
            "Coplanar brush sides with mismatched textures: \
             brush {} (tex '{}') wins over brush {} (tex '{}'). \
             Check brush placement — overlapping coplanar surfaces should \
             carry the same material.",
            conflict.winner_brush,
            conflict.winner_texture,
            conflict.loser_brush,
            conflict.loser_texture,
        );
    }

    FaceExtractionResult {
        faces,
        coplanar_conflicts,
    }
}

/// Drop faces that coplanar dedup unlinked from their leaf, remapping every
/// leaf's indices. The returned vec is then exactly the emitted surface: the
/// watertightness check and any other whole-vec consumer would otherwise count a
/// superseded face that is never drawn as a duplicate surface.
fn compact_unlinked_faces(tree: &mut BspTree, faces: Vec<Face>) -> Vec<Face> {
    const UNLINKED: usize = usize::MAX;
    let mut remap = vec![UNLINKED; faces.len()];
    for leaf in &tree.leaves {
        for &fi in &leaf.face_indices {
            remap[fi] = 0;
        }
    }
    let mut compacted = Vec::with_capacity(faces.len());
    for (old, face) in faces.into_iter().enumerate() {
        if remap[old] != UNLINKED {
            remap[old] = compacted.len();
            compacted.push(face);
        }
    }
    for leaf in tree.leaves.iter_mut() {
        for fi in leaf.face_indices.iter_mut() {
            *fi = remap[*fi];
        }
    }
    compacted
}

struct SideRecord {
    brush_index: usize,
    source_side: SourceSideDigest,
    plane_normal: DVec3,
    plane_distance: f64,
    texture: String,
    tex_projection: crate::map_data::TextureProjection,
    source_vertices: Vec<DVec3>,
    /// Accumulated convex hull of every fragment that landed in an empty
    /// leaf during Pass 1.
    visible_hull: Vec<DVec3>,
}

impl SideRecord {
    fn source_polygon(&self) -> Vec<DVec3> {
        self.source_vertices.clone()
    }
}

fn collect_side_records(brushes: &[BrushVolume]) -> Vec<SideRecord> {
    let mut records = Vec::new();
    for (brush_index, brush) in brushes.iter().enumerate() {
        for side in &brush.sides {
            if side.vertices.len() < 3 {
                continue;
            }
            records.push(SideRecord {
                brush_index,
                source_side: SourceSideDigest::of_polygon(&side.vertices),
                plane_normal: side.normal,
                plane_distance: side.distance,
                texture: side.texture.clone(),
                tex_projection: side.tex_projection.clone(),
                source_vertices: side.vertices.clone(),
                visible_hull: Vec::new(),
            });
        }
    }
    records
}

/// Returns the root child handle. A no-node tree routes straight to leaf 0.
fn tree_root(tree: &BspTree) -> BspChild {
    if tree.nodes.is_empty() {
        BspChild::Leaf(0)
    } else {
        BspChild::Node(0)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PlaneMatch {
    /// Same oriented plane — route to front child only.
    Same,
    /// Same plane, opposite orientation — route to back child only.
    Opposite,
    /// Distinct planes — split normally.
    Different,
}

fn classify_plane_vs_node(
    side_normal: DVec3,
    side_distance: f64,
    node_normal: DVec3,
    node_distance: f64,
) -> PlaneMatch {
    if (side_normal - node_normal).length_squared() < PLANE_NORMAL_EPSILON_SQ
        && (side_distance - node_distance).abs() < PLANE_DISTANCE_EPSILON
    {
        return PlaneMatch::Same;
    }
    if (side_normal + node_normal).length_squared() < PLANE_NORMAL_EPSILON_SQ
        && (side_distance + node_distance).abs() < PLANE_DISTANCE_EPSILON
    {
        return PlaneMatch::Opposite;
    }
    PlaneMatch::Different
}

/// Pass 1: accumulate a visible hull from every fragment that reaches an empty leaf.
fn clip_side_by_tree(
    tree: &BspTree,
    child: BspChild,
    polygon: &[DVec3],
    side_normal: DVec3,
    side_distance: f64,
    visible_hull: &mut Vec<DVec3>,
) {
    if polygon.len() < 3 {
        return;
    }

    match child {
        BspChild::Leaf(idx) => {
            if !tree.leaves[idx].is_solid {
                hull_union_into(visible_hull, polygon, side_normal);
            }
            // Solid leaf: fragment buried, drop it.
        }
        BspChild::Node(idx) => {
            let node = &tree.nodes[idx];
            match classify_plane_vs_node(
                side_normal,
                side_distance,
                node.plane_normal,
                node.plane_distance,
            ) {
                PlaneMatch::Same => {
                    // Outward normal matches the splitting plane's +normal;
                    // polygon lives entirely in front.
                    clip_side_by_tree(
                        tree,
                        node.front.clone(),
                        polygon,
                        side_normal,
                        side_distance,
                        visible_hull,
                    );
                }
                PlaneMatch::Opposite => {
                    // Outward normal opposes the splitting plane;
                    // polygon lives entirely behind.
                    clip_side_by_tree(
                        tree,
                        node.back.clone(),
                        polygon,
                        side_normal,
                        side_distance,
                        visible_hull,
                    );
                }
                PlaneMatch::Different => {
                    let (front, back) = split_polygon(
                        polygon,
                        node.plane_normal,
                        node.plane_distance,
                        SPLIT_EPSILON,
                    );
                    if let Some(front_poly) = front {
                        clip_side_by_tree(
                            tree,
                            node.front.clone(),
                            &front_poly,
                            side_normal,
                            side_distance,
                            visible_hull,
                        );
                    }
                    if let Some(back_poly) = back {
                        clip_side_by_tree(
                            tree,
                            node.back.clone(),
                            &back_poly,
                            side_normal,
                            side_distance,
                            visible_hull,
                        );
                    }
                }
            }
        }
    }
}

/// Pass 2: emit one `Face` per empty-leaf fragment. Routing mirrors Pass 1.
fn put_hull_into_areas(
    tree: &mut BspTree,
    child: BspChild,
    polygon: &[DVec3],
    record: &SideRecord,
    faces: &mut Vec<Face>,
    conflicts: &mut Vec<CoplanarConflict>,
) {
    if polygon.len() < 3 {
        return;
    }

    match child {
        BspChild::Leaf(idx) => {
            if tree.leaves[idx].is_solid {
                return;
            }

            // Coplanar dedup uses containment, not brush index order.
            //
            // Two coplanar sides can reach the same leaf with different clipped
            // shapes. A naive "lower index wins, overwrite" tiebreak trades a
            // large polygon for a small one and punches holes in the world.
            //
            // Containment rule:
            //   • Incoming inside existing → drop incoming (existing covers it).
            //   • Existing inside incoming → unlink existing, emit incoming.
            //   • Partial overlap → the existing face keeps the overlap; emit
            //     incoming minus existing. Overlapping brushes are ordinary
            //     authoring (corner overlaps), and both faces drawn on one plane
            //     z-fight. Convex minus convex is a chain of edge-plane splits,
            //     so no general polygon union is needed.
            //   • Disjoint or edge-sharing → emit both.
            //
            // Unlinked entries stay in `faces` as orphans until
            // `compact_unlinked_faces` drops them after the walk, so indices
            // already on other leaves stay valid mid-walk.
            let coplanar_existing: Vec<usize> = tree.leaves[idx]
                .face_indices
                .iter()
                .copied()
                .filter(|&fi| {
                    planes_match_oriented(
                        faces[fi].normal,
                        faces[fi].distance,
                        record.plane_normal,
                        record.plane_distance,
                    )
                })
                .collect();

            for &existing_idx in &coplanar_existing {
                if convex_contains(&faces[existing_idx].vertices, polygon, record.plane_normal) {
                    if faces[existing_idx].texture != record.texture {
                        conflicts.push(CoplanarConflict {
                            winner_brush: faces[existing_idx].brush_index,
                            loser_brush: record.brush_index,
                            winner_texture: faces[existing_idx].texture.clone(),
                            loser_texture: record.texture.clone(),
                        });
                    }
                    return;
                }
            }

            let mut newly_orphaned: Vec<usize> = Vec::new();
            for &existing_idx in &coplanar_existing {
                if convex_contains(polygon, &faces[existing_idx].vertices, record.plane_normal) {
                    if faces[existing_idx].texture != record.texture {
                        conflicts.push(CoplanarConflict {
                            winner_brush: record.brush_index,
                            loser_brush: faces[existing_idx].brush_index,
                            winner_texture: record.texture.clone(),
                            loser_texture: faces[existing_idx].texture.clone(),
                        });
                    }
                    newly_orphaned.push(existing_idx);
                }
            }
            if !newly_orphaned.is_empty() {
                tree.leaves[idx]
                    .face_indices
                    .retain(|fi| !newly_orphaned.contains(fi));
            }

            let mut pieces = vec![polygon.to_vec()];
            for &existing_idx in &coplanar_existing {
                if newly_orphaned.contains(&existing_idx)
                    || !convex_overlaps(&faces[existing_idx].vertices, polygon, record.plane_normal)
                {
                    continue;
                }
                if faces[existing_idx].texture != record.texture {
                    conflicts.push(CoplanarConflict {
                        winner_brush: faces[existing_idx].brush_index,
                        loser_brush: record.brush_index,
                        winner_texture: faces[existing_idx].texture.clone(),
                        loser_texture: record.texture.clone(),
                    });
                }
                pieces = pieces
                    .iter()
                    .flat_map(|piece| {
                        convex_subtract(piece, &faces[existing_idx].vertices, record.plane_normal)
                    })
                    .collect();
            }

            for piece in pieces {
                let face_idx = faces.len();
                faces.push(Face {
                    vertices: piece,
                    normal: record.plane_normal,
                    distance: record.plane_distance,
                    texture: record.texture.clone(),
                    tex_projection: record.tex_projection.clone(),
                    brush_index: record.brush_index,
                    source_side: record.source_side,
                });
                tree.leaves[idx].face_indices.push(face_idx);
            }
        }
        BspChild::Node(idx) => {
            // Snapshot before recursing so the immutable borrow on `tree.nodes`
            // is released before `put_hull_into_areas` takes `&mut tree`.
            let node_normal;
            let node_distance;
            let node_front;
            let node_back;
            {
                let node = &tree.nodes[idx];
                node_normal = node.plane_normal;
                node_distance = node.plane_distance;
                node_front = node.front.clone();
                node_back = node.back.clone();
            }

            match classify_plane_vs_node(
                record.plane_normal,
                record.plane_distance,
                node_normal,
                node_distance,
            ) {
                PlaneMatch::Same => {
                    put_hull_into_areas(tree, node_front, polygon, record, faces, conflicts);
                }
                PlaneMatch::Opposite => {
                    put_hull_into_areas(tree, node_back, polygon, record, faces, conflicts);
                }
                PlaneMatch::Different => {
                    let (front, back) =
                        split_polygon(polygon, node_normal, node_distance, SPLIT_EPSILON);
                    if let Some(front_poly) = front {
                        put_hull_into_areas(
                            tree,
                            node_front,
                            &front_poly,
                            record,
                            faces,
                            conflicts,
                        );
                    }
                    if let Some(back_poly) = back {
                        put_hull_into_areas(tree, node_back, &back_poly, record, faces, conflicts);
                    }
                }
            }
        }
    }
}

/// Expand the running visible hull to include `fragment`.
///
/// Coplanarity is guaranteed by Pass 1's routing: on-plane polygons are never
/// split, so every fragment and the hull share the same 2D subspace. A plain
/// 2D convex hull over the union of points is correct — no coplanarity test needed.
///
/// Projects to 2D via an orthonormal basis built from `side_normal`, runs
/// monotone-chain hull, lifts back to 3D.
fn hull_union_into(hull: &mut Vec<DVec3>, fragment: &[DVec3], side_normal: DVec3) {
    if fragment.len() < 3 {
        return;
    }

    // Pick the helper axis least aligned with the normal to avoid a degenerate cross product.
    let n = side_normal.normalize_or_zero();
    if n.length_squared() < 0.5 {
        return;
    }
    let helper = if n.x.abs() < 0.9 { DVec3::X } else { DVec3::Y };
    let u = n.cross(helper).normalize();
    let v = n.cross(u).normalize();

    // Local origin keeps 2D coordinates near zero for numerical stability.
    let origin = if hull.is_empty() {
        fragment[0]
    } else {
        hull[0]
    };

    let mut points_2d: Vec<(f64, f64)> = Vec::with_capacity(hull.len() + fragment.len());
    for &p in hull.iter() {
        let d = p - origin;
        points_2d.push((d.dot(u), d.dot(v)));
    }
    for &p in fragment.iter() {
        let d = p - origin;
        points_2d.push((d.dot(u), d.dot(v)));
    }

    let hull_2d = monotone_chain_hull(&points_2d);
    if hull_2d.len() < 3 {
        return;
    }

    hull.clear();
    for (x, y) in hull_2d {
        hull.push(origin + u * x + v * y);
    }
}

/// Andrew's monotone chain, O(n log n). CCW from lowest-leftmost; no repeated start point.
///
/// Robustness: the input points come from clipping a large brush side and carry
/// floating-point noise (~1e-13 at metre scale), so points that are geometrically
/// collinear — e.g. the shared edge of two abutting floor fragments — differ by
/// that noise. Monotone chain anchors its hull on the sort-order extremes, and an
/// anchor is never subject to the turn test, so a noise-perturbed interior edge
/// point can become a false anchor and evict the true corner (dropping a whole
/// triangle of world geometry). To defeat this, all ordering and orientation
/// decisions run off a **quantized** copy of each coordinate — a fixed grid far
/// below any real feature but far above FP noise — while the original, un-rounded
/// points are emitted so vertex positions stay exact.
fn monotone_chain_hull(points: &[(f64, f64)]) -> Vec<(f64, f64)> {
    // 0.1 µm grid: ~6 orders above f64 noise at metre scale, ~5 below the finest
    // real geometry (inch-scale maps), so it only collapses coincident points.
    const QUANTUM: f64 = 1e-7;
    let q = |v: f64| (v / QUANTUM).round() * QUANTUM;

    // (quantized key, original point). Decisions read `.0`; output emits `.1`.
    let mut pts: Vec<((f64, f64), (f64, f64))> =
        points.iter().map(|&p| ((q(p.0), q(p.1)), p)).collect();
    pts.sort_by(|a, b| {
        a.0.0
            .partial_cmp(&b.0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.0.1
                    .partial_cmp(&b.0.1)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    pts.dedup_by(|a, b| a.0 == b.0);

    if pts.len() < 3 {
        return pts.iter().map(|x| x.1).collect();
    }

    // Orientation on quantized keys: exactly-collinear points cross to 0 and are
    // popped (minimal hull preserved); genuine corners survive.
    let cross = |o: (f64, f64), a: (f64, f64), b: (f64, f64)| -> f64 {
        (a.0 - o.0) * (b.1 - o.1) - (a.1 - o.1) * (b.0 - o.0)
    };

    let mut lower: Vec<((f64, f64), (f64, f64))> = Vec::new();
    for &p in pts.iter() {
        while lower.len() >= 2
            && cross(lower[lower.len() - 2].0, lower[lower.len() - 1].0, p.0) <= 0.0
        {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<((f64, f64), (f64, f64))> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2
            && cross(upper[upper.len() - 2].0, upper[upper.len() - 1].0, p.0) <= 0.0
        {
            upper.pop();
        }
        upper.push(p);
    }

    let mut lower: Vec<(f64, f64)> = lower.into_iter().map(|x| x.1).collect();
    let mut upper: Vec<(f64, f64)> = upper.into_iter().map(|x| x.1).collect();

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn planes_match_oriented(n1: DVec3, d1: f64, n2: DVec3, d2: f64) -> bool {
    (n1 - n2).length_squared() < COPLANAR_NORMAL_EPSILON * COPLANAR_NORMAL_EPSILON
        && (d1 - d2).abs() < COPLANAR_DISTANCE_EPSILON
}

/// True when convex `inner` lies fully inside convex `outer`, both on the same
/// oriented plane (`plane_normal`, CCW from +normal). Points on an edge pass;
/// 1 mm tolerance absorbs split-clipping noise without admitting visible outsiders.
fn convex_contains(outer: &[DVec3], inner: &[DVec3], plane_normal: DVec3) -> bool {
    const INSIDE_TOLERANCE: f64 = 1e-3;

    if outer.len() < 3 || inner.is_empty() {
        return false;
    }

    for &p in inner {
        for i in 0..outer.len() {
            let a = outer[i];
            let b = outer[(i + 1) % outer.len()];
            let edge = b - a;
            let edge_len = edge.length();
            if edge_len < 1e-12 {
                continue;
            }
            // For CCW from +plane_normal: inside edge a→b is where
            // cross(edge, p-a)·normal ≥ 0. Dividing by edge length gives
            // perpendicular distance in world units.
            let signed_distance = edge.cross(p - a).dot(plane_normal) / edge_len;
            if signed_distance < -INSIDE_TOLERANCE {
                return false;
            }
        }
    }
    true
}

/// Penetration below this is touching, not overlap, in meters. Matches
/// `convex_contains`: abutting coplanar faces share an edge and must stay whole.
const OVERLAP_TOLERANCE: f64 = 1e-3;
/// Split epsilon for coplanar subtraction, in meters. Tighter than
/// `SPLIT_EPSILON`: it cuts visible faces, so it must not round off real edges.
const SUBTRACT_EPSILON: f64 = 1e-4;

/// In-plane outward unit normals of a convex polygon's edges, with each edge's
/// start vertex. Orientation comes from the centroid, so it holds for either
/// winding.
fn edge_outward_normals(poly: &[DVec3], plane_normal: DVec3) -> Vec<(DVec3, DVec3)> {
    let centroid = poly.iter().copied().sum::<DVec3>() / poly.len() as f64;
    let mut out = Vec::with_capacity(poly.len());
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let outward = (b - a).cross(plane_normal);
        if outward.length_squared() < 1e-24 {
            continue;
        }
        let mut outward = outward.normalize();
        if (centroid - a).dot(outward) > 0.0 {
            outward = -outward;
        }
        out.push((a, outward));
    }
    out
}

/// True when convex coplanar `a` and `b` overlap by more than
/// `OVERLAP_TOLERANCE` (separating-axis test over both polygons' edges).
/// Polygons that only share an edge or a vertex do not overlap.
fn convex_overlaps(a: &[DVec3], b: &[DVec3], plane_normal: DVec3) -> bool {
    if a.len() < 3 || b.len() < 3 {
        return false;
    }
    let separated_by = |edges_of: &[DVec3], other: &[DVec3]| {
        edge_outward_normals(edges_of, plane_normal)
            .iter()
            .any(|&(start, outward)| {
                other
                    .iter()
                    .all(|&p| (p - start).dot(outward) >= -OVERLAP_TOLERANCE)
            })
    };
    !separated_by(a, b) && !separated_by(b, a)
}

/// `subject` minus `clip`, both convex and coplanar, as convex pieces that
/// tile the difference. Each clip edge plane peels off the part of the
/// remainder outside it; what survives every edge lies inside `clip`.
fn convex_subtract(subject: &[DVec3], clip: &[DVec3], plane_normal: DVec3) -> Vec<Vec<DVec3>> {
    if !convex_overlaps(subject, clip, plane_normal) {
        return vec![subject.to_vec()];
    }
    let mut pieces = Vec::new();
    let mut remainder = subject.to_vec();
    for (start, outward) in edge_outward_normals(clip, plane_normal) {
        let (outside, inside) =
            split_polygon(&remainder, outward, outward.dot(start), SUBTRACT_EPSILON);
        if let Some(outside) = outside
            && polygon_area(&outside, plane_normal) > 1e-12
        {
            pieces.push(outside);
        }
        match inside {
            Some(inside) => remainder = inside,
            None => break,
        }
    }
    pieces
}

fn polygon_area(poly: &[DVec3], plane_normal: DVec3) -> f64 {
    let mut twice = DVec3::ZERO;
    for i in 0..poly.len() {
        twice += poly[i].cross(poly[(i + 1) % poly.len()]);
    }
    0.5 * twice.dot(plane_normal).abs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_data::{BrushPlane, BrushSide, Face, TextureProjection};
    use crate::partition::brush_bsp::build_bsp_from_brushes;

    fn tex_projection() -> TextureProjection {
        TextureProjection::default()
    }

    /// Canonical test fixture — BSP-builder tests' `box_brush` leaves `sides` empty.
    fn box_brush_with_sides(min: DVec3, max: DVec3, texture: &str) -> BrushVolume {
        box_brush_with_sides_per_face(
            min,
            max,
            [texture, texture, texture, texture, texture, texture],
        )
    }

    fn box_brush_with_sides_per_face(min: DVec3, max: DVec3, textures: [&str; 6]) -> BrushVolume {
        // Winding chosen so the polygon normal matches the outward face normal (right-hand rule).
        let sides = vec![
            // +X
            BrushSide {
                vertices: vec![
                    DVec3::new(max.x, min.y, min.z),
                    DVec3::new(max.x, min.y, max.z),
                    DVec3::new(max.x, max.y, max.z),
                    DVec3::new(max.x, max.y, min.z),
                ],
                normal: DVec3::X,
                distance: max.x,
                texture: textures[0].to_string(),
                tex_projection: tex_projection(),
            },
            // -X
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, min.z),
                    DVec3::new(min.x, max.y, min.z),
                    DVec3::new(min.x, max.y, max.z),
                    DVec3::new(min.x, min.y, max.z),
                ],
                normal: DVec3::NEG_X,
                distance: -min.x,
                texture: textures[1].to_string(),
                tex_projection: tex_projection(),
            },
            // +Y
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, max.y, min.z),
                    DVec3::new(max.x, max.y, min.z),
                    DVec3::new(max.x, max.y, max.z),
                    DVec3::new(min.x, max.y, max.z),
                ],
                normal: DVec3::Y,
                distance: max.y,
                texture: textures[2].to_string(),
                tex_projection: tex_projection(),
            },
            // -Y
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, min.z),
                    DVec3::new(min.x, min.y, max.z),
                    DVec3::new(max.x, min.y, max.z),
                    DVec3::new(max.x, min.y, min.z),
                ],
                normal: DVec3::NEG_Y,
                distance: -min.y,
                texture: textures[3].to_string(),
                tex_projection: tex_projection(),
            },
            // +Z
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, max.z),
                    DVec3::new(max.x, min.y, max.z),
                    DVec3::new(max.x, max.y, max.z),
                    DVec3::new(min.x, max.y, max.z),
                ],
                normal: DVec3::Z,
                distance: max.z,
                texture: textures[4].to_string(),
                tex_projection: tex_projection(),
            },
            // -Z
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, min.z),
                    DVec3::new(max.x, min.y, min.z),
                    DVec3::new(max.x, max.y, min.z),
                    DVec3::new(min.x, max.y, min.z),
                ],
                normal: DVec3::NEG_Z,
                distance: -min.z,
                texture: textures[5].to_string(),
                tex_projection: tex_projection(),
            },
        ];

        BrushVolume {
            planes: vec![
                BrushPlane {
                    normal: DVec3::X,
                    distance: max.x,
                },
                BrushPlane {
                    normal: DVec3::NEG_X,
                    distance: -min.x,
                },
                BrushPlane {
                    normal: DVec3::Y,
                    distance: max.y,
                },
                BrushPlane {
                    normal: DVec3::NEG_Y,
                    distance: -min.y,
                },
                BrushPlane {
                    normal: DVec3::Z,
                    distance: max.z,
                },
                BrushPlane {
                    normal: DVec3::NEG_Z,
                    distance: -min.z,
                },
            ],
            sides,
            aabb: Aabb { min, max },
        }
    }

    #[derive(Clone, Copy)]
    enum WedgeHalf {
        XLessEqualZ,
        XGreaterEqualZ,
    }

    fn wedge_brush_with_sides(
        min: DVec3,
        max: DVec3,
        half: WedgeHalf,
        texture: &str,
    ) -> BrushVolume {
        debug_assert!(
            ((max.x - min.x) - (max.z - min.z)).abs() < 1e-9,
            "test wedge split assumes a square X/Z footprint"
        );

        let tex = texture.to_string();
        let diagonal = DVec3::new(1.0, 0.0, -1.0).normalize();
        let diagonal_distance = diagonal.dot(DVec3::new(min.x, 0.0, min.z));

        let (planes, sides) = match half {
            WedgeHalf::XLessEqualZ => {
                let planes = vec![
                    BrushPlane {
                        normal: DVec3::NEG_X,
                        distance: -min.x,
                    },
                    BrushPlane {
                        normal: DVec3::Y,
                        distance: max.y,
                    },
                    BrushPlane {
                        normal: DVec3::NEG_Y,
                        distance: -min.y,
                    },
                    BrushPlane {
                        normal: DVec3::Z,
                        distance: max.z,
                    },
                    BrushPlane {
                        normal: diagonal,
                        distance: diagonal_distance,
                    },
                ];
                let sides = vec![
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, min.z),
                            DVec3::new(min.x, min.y, max.z),
                            DVec3::new(min.x, max.y, max.z),
                            DVec3::new(min.x, max.y, min.z),
                        ],
                        normal: DVec3::NEG_X,
                        distance: -min.x,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, max.y, min.z),
                            DVec3::new(min.x, max.y, max.z),
                            DVec3::new(max.x, max.y, max.z),
                        ],
                        normal: DVec3::Y,
                        distance: max.y,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, min.z),
                            DVec3::new(max.x, min.y, max.z),
                            DVec3::new(min.x, min.y, max.z),
                        ],
                        normal: DVec3::NEG_Y,
                        distance: -min.y,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, max.z),
                            DVec3::new(max.x, min.y, max.z),
                            DVec3::new(max.x, max.y, max.z),
                            DVec3::new(min.x, max.y, max.z),
                        ],
                        normal: DVec3::Z,
                        distance: max.z,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, min.z),
                            DVec3::new(min.x, max.y, min.z),
                            DVec3::new(max.x, max.y, max.z),
                            DVec3::new(max.x, min.y, max.z),
                        ],
                        normal: diagonal,
                        distance: diagonal_distance,
                        texture: tex,
                        tex_projection: tex_projection(),
                    },
                ];
                (planes, sides)
            }
            WedgeHalf::XGreaterEqualZ => {
                let normal = -diagonal;
                let distance = -diagonal_distance;
                let planes = vec![
                    BrushPlane {
                        normal: DVec3::X,
                        distance: max.x,
                    },
                    BrushPlane {
                        normal: DVec3::Y,
                        distance: max.y,
                    },
                    BrushPlane {
                        normal: DVec3::NEG_Y,
                        distance: -min.y,
                    },
                    BrushPlane {
                        normal: DVec3::NEG_Z,
                        distance: -min.z,
                    },
                    BrushPlane { normal, distance },
                ];
                let sides = vec![
                    BrushSide {
                        vertices: vec![
                            DVec3::new(max.x, min.y, min.z),
                            DVec3::new(max.x, max.y, min.z),
                            DVec3::new(max.x, max.y, max.z),
                            DVec3::new(max.x, min.y, max.z),
                        ],
                        normal: DVec3::X,
                        distance: max.x,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, max.y, min.z),
                            DVec3::new(max.x, max.y, max.z),
                            DVec3::new(max.x, max.y, min.z),
                        ],
                        normal: DVec3::Y,
                        distance: max.y,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, min.z),
                            DVec3::new(max.x, min.y, min.z),
                            DVec3::new(max.x, min.y, max.z),
                        ],
                        normal: DVec3::NEG_Y,
                        distance: -min.y,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, min.z),
                            DVec3::new(min.x, max.y, min.z),
                            DVec3::new(max.x, max.y, min.z),
                            DVec3::new(max.x, min.y, min.z),
                        ],
                        normal: DVec3::NEG_Z,
                        distance: -min.z,
                        texture: tex.clone(),
                        tex_projection: tex_projection(),
                    },
                    BrushSide {
                        vertices: vec![
                            DVec3::new(min.x, min.y, min.z),
                            DVec3::new(max.x, min.y, max.z),
                            DVec3::new(max.x, max.y, max.z),
                            DVec3::new(min.x, max.y, min.z),
                        ],
                        normal,
                        distance,
                        texture: tex,
                        tex_projection: tex_projection(),
                    },
                ];
                (planes, sides)
            }
        };

        BrushVolume {
            planes,
            sides,
            aabb: Aabb { min, max },
        }
    }

    fn face_count_in_leaves(tree: &BspTree) -> usize {
        tree.leaves.iter().map(|l| l.face_indices.len()).sum()
    }

    fn face_lies_on_either_orientation(face: &Face, normal: DVec3, distance: f64) -> bool {
        planes_match_oriented(face.normal, face.distance, normal, distance)
            || planes_match_oriented(face.normal, face.distance, -normal, -distance)
    }

    #[test]
    fn monotone_chain_hull_of_square_recovers_four_corners() {
        let pts = vec![
            (0.0, 0.0),
            (2.0, 0.0),
            (2.0, 2.0),
            (0.0, 2.0),
            // Interior point — should be discarded.
            (1.0, 1.0),
        ];
        let hull = monotone_chain_hull(&pts);
        assert_eq!(hull.len(), 4, "hull of a square has 4 extreme points");
    }

    #[test]
    fn hull_union_keeps_extreme_corner_under_fp_noise() {
        // Regression: clipping a large floor brush side yields fragments whose
        // shared edges carry f64 noise (~1e-14), making geometrically collinear
        // points slightly non-collinear. A noise-sensitive hull anchored the
        // chain on a false extreme and evicted the true +X/+Z corner, cutting a
        // triangular hole in the floor you could fall through. The hull must
        // still recover that corner. Coordinates are the real values captured
        // from `movement-feel.map`.
        let mut hull = vec![
            DVec3::new(-4.064, 0.0, 35.559999999999995),
            DVec3::new(25.4, 0.0, 0.0),
            DVec3::new(25.4, 0.0, -40.64000000000001),
            DVec3::new(-26.416, 0.0, -40.64000000000001),
            DVec3::new(-40.64, 0.0, -40.63999999999999),
            DVec3::new(-40.64, 0.0, 35.55999999999999),
        ];
        let fragment = vec![
            DVec3::new(25.4, 0.0, 2.0319999999999965),
            DVec3::new(4.064, 0.0, 2.032),
            DVec3::new(4.064, 0.0, 35.56),
            DVec3::new(25.4, 0.0, 35.559999999999995),
        ];
        hull_union_into(&mut hull, &fragment, DVec3::new(-0.0, 1.0, -0.0));
        assert!(
            hull.iter()
                .any(|v| (v.x - 25.4).abs() < 0.1 && (v.z - 35.56).abs() < 0.1),
            "hull dropped the extreme +X/+Z corner (25.4, *, 35.56): {hull:?}"
        );
    }

    #[test]
    fn hull_union_merges_two_coplanar_fragments() {
        // Two rectangles sharing an edge on X=0..5, Y=0..2 and X=0..5, Y=2..4.
        // Union should be a single X=0..5, Y=0..4 rectangle.
        let mut hull: Vec<DVec3> = Vec::new();
        let frag_a = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(5.0, 0.0, 0.0),
            DVec3::new(5.0, 2.0, 0.0),
            DVec3::new(0.0, 2.0, 0.0),
        ];
        let frag_b = vec![
            DVec3::new(0.0, 2.0, 0.0),
            DVec3::new(5.0, 2.0, 0.0),
            DVec3::new(5.0, 4.0, 0.0),
            DVec3::new(0.0, 4.0, 0.0),
        ];
        hull_union_into(&mut hull, &frag_a, DVec3::Z);
        hull_union_into(&mut hull, &frag_b, DVec3::Z);

        assert_eq!(hull.len(), 4, "union of abutting rectangles is a rectangle");
        let min_y = hull.iter().map(|p| p.y).fold(f64::INFINITY, f64::min);
        let max_y = hull.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max);
        assert!((min_y - 0.0).abs() < 1e-6);
        assert!((max_y - 4.0).abs() < 1e-6);
    }

    #[test]
    fn single_box_brush_emits_six_faces() {
        let brushes = vec![box_brush_with_sides(
            DVec3::splat(0.0),
            DVec3::splat(10.0),
            "wall",
        )];
        let mut tree = build_bsp_from_brushes(&brushes).expect("single box should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(
            result.faces.len(),
            6,
            "simple box has six visible quad sides — got {}",
            result.faces.len()
        );
        assert!(result.coplanar_conflicts.is_empty());

        assert_eq!(
            face_count_in_leaves(&tree),
            6,
            "every face must appear in exactly one leaf"
        );
        for leaf in &tree.leaves {
            if !leaf.face_indices.is_empty() {
                assert!(
                    !leaf.is_solid,
                    "only empty leaves should carry face indices"
                );
            }
        }
    }

    #[test]
    fn narrow_air_gap_produces_facing_walls() {
        // Two brushes separated by a 2-unit gap in Z. The gap is an empty
        // leaf sandwiched between two solid brushes.
        let brushes = vec![
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(20.0, 20.0, 10.0),
                "wall",
            ),
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 12.0),
                DVec3::new(20.0, 20.0, 22.0),
                "wall",
            ),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("narrow gap should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(
            result.faces.len(),
            12,
            "two disjoint boxes with an air gap should emit 12 faces"
        );

        let mut has_plus_z_at_top_of_a = false;
        let mut has_neg_z_at_bottom_of_b = false;
        for face in &result.faces {
            if face.normal.z > 0.99 && (face.distance - 10.0).abs() < 1e-6 {
                has_plus_z_at_top_of_a = true;
            }
            if face.normal.z < -0.99 && (face.distance - (-12.0)).abs() < 1e-6 {
                has_neg_z_at_bottom_of_b = true;
            }
        }
        assert!(
            has_plus_z_at_top_of_a,
            "brush A should emit a +Z face on top at Z=10"
        );
        assert!(
            has_neg_z_at_bottom_of_b,
            "brush B should emit a -Z face on bottom at Z=12"
        );
    }

    #[test]
    fn abutting_brushes_do_not_emit_shared_boundary_face() {
        // Opposite-normal touching sides (brush A's +X, brush B's -X) are both
        // buried in solid — Pass 1 leaves them with empty hulls. The shared plane
        // contributes zero output faces.
        let brushes = vec![
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(10.0, 10.0, 10.0),
                "wall",
            ),
            box_brush_with_sides(
                DVec3::new(10.0, 0.0, 0.0),
                DVec3::new(20.0, 10.0, 10.0),
                "wall",
            ),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("abutting boxes should build");
        let result = extract_faces(&mut tree, &brushes);

        for face in &result.faces {
            let on_shared_plane =
                face.normal.x.abs() > 0.99 && (face.distance.abs() - 10.0).abs() < 1e-6;
            assert!(
                !on_shared_plane,
                "no face should lie on the shared X=10 plane (normal={:?}, distance={})",
                face.normal, face.distance
            );
        }
    }

    #[test]
    fn step_back_ledge_strip_narrower_than_ten_cm_keeps_its_face() {
        // A box sits 2.54 cm (one inch) back from the box below it, exposing a
        // strip of the lower box's top. The BSP splits at the upper box's wall
        // plane and calls the strip open; a split tolerance of 0.1 m would drop
        // it, leaving a see-through hole.
        let inset = 0.0254;
        let brushes = vec![
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(10.0, 10.0, 5.0),
                "wall",
            ),
            box_brush_with_sides(
                DVec3::new(inset, 0.0, 5.0),
                DVec3::new(10.0, 10.0, 10.0),
                "wall",
            ),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("stepped boxes should build");
        let result = extract_faces(&mut tree, &brushes);

        let strip_area: f64 = result
            .faces
            .iter()
            .filter(|f| f.normal.z > 0.99 && (f.distance - 5.0).abs() < 1e-6)
            .map(|f| polygon_area(&f.vertices, DVec3::Z))
            .sum();
        let expected = inset * 10.0;
        assert!(
            (strip_area - expected).abs() < 1e-6,
            "exposed ledge strip must keep its full area: got {strip_area}, expected {expected}"
        );
    }

    #[test]
    fn sloped_side_strip_narrower_than_ten_cm_keeps_its_face() {
        // A box buries a wedge's sloped side except an 8 cm band along one
        // edge, the movement-feel shape: a sloped brush meeting a wall. The BSP
        // splits at the box's wall plane and calls the band open; a split
        // tolerance of 0.1 m would drop it, leaving a see-through hole.
        let band = 0.08;
        let brushes = vec![
            wedge_brush_with_sides(
                DVec3::ZERO,
                DVec3::splat(10.0),
                WedgeHalf::XLessEqualZ,
                "wall",
            ),
            box_brush_with_sides(DVec3::new(0.0, band, 0.0), DVec3::splat(10.0), "wall"),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("wedge and box should build");
        let result = extract_faces(&mut tree, &brushes);

        let slope = DVec3::new(1.0, 0.0, -1.0).normalize();
        let band_area: f64 = result
            .faces
            .iter()
            .filter(|f| f.normal.dot(slope) > 0.99 && f.distance.abs() < 1e-6)
            .map(|f| polygon_area(&f.vertices, slope))
            .sum();
        let expected = band * 10.0 * 2.0_f64.sqrt();
        assert!(
            (band_area - expected).abs() < 1e-6,
            "exposed sloped band must keep its full area: got {band_area}, expected {expected}"
        );
    }

    #[test]
    fn abutting_wedge_brushes_do_not_emit_shared_boundary_face() {
        let min = DVec3::ZERO;
        let max = DVec3::splat(32.0);
        let diagonal = DVec3::new(1.0, 0.0, -1.0).normalize();
        let diagonal_distance = 0.0;

        let a = wedge_brush_with_sides(min, max, WedgeHalf::XLessEqualZ, "wall");
        let b = wedge_brush_with_sides(min, max, WedgeHalf::XGreaterEqualZ, "wall");

        for brushes in [vec![a.clone(), b.clone()], vec![b, a]] {
            let mut tree = build_bsp_from_brushes(&brushes).expect("abutting wedges should build");
            let result = extract_faces(&mut tree, &brushes);

            for face in &result.faces {
                assert!(
                    !face_lies_on_either_orientation(face, diagonal, diagonal_distance),
                    "no face should lie on the shared diagonal plane (normal={:?}, distance={})",
                    face.normal,
                    face.distance
                );
            }
        }
    }

    #[test]
    fn wedges_forming_cuboid_emit_only_outer_cuboid_planes() {
        let min = DVec3::ZERO;
        let max = DVec3::splat(32.0);
        let brushes = vec![
            wedge_brush_with_sides(min, max, WedgeHalf::XLessEqualZ, "wall"),
            wedge_brush_with_sides(min, max, WedgeHalf::XGreaterEqualZ, "wall"),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("wedge cuboid should build");
        let result = extract_faces(&mut tree, &brushes);

        let mut planes = std::collections::BTreeSet::new();
        for face in &result.faces {
            let key = if planes_match_oriented(face.normal, face.distance, DVec3::X, max.x) {
                "+X"
            } else if planes_match_oriented(face.normal, face.distance, DVec3::NEG_X, -min.x) {
                "-X"
            } else if planes_match_oriented(face.normal, face.distance, DVec3::Y, max.y) {
                "+Y"
            } else if planes_match_oriented(face.normal, face.distance, DVec3::NEG_Y, -min.y) {
                "-Y"
            } else if planes_match_oriented(face.normal, face.distance, DVec3::Z, max.z) {
                "+Z"
            } else if planes_match_oriented(face.normal, face.distance, DVec3::NEG_Z, -min.z) {
                "-Z"
            } else {
                panic!(
                    "unexpected emitted plane normal={:?} distance={}",
                    face.normal, face.distance
                );
            };
            planes.insert(key);
        }

        let expected = ["+X", "-X", "+Y", "-Y", "+Z", "-Z"].into_iter().collect();
        assert_eq!(
            planes, expected,
            "wedge cuboid should cover exactly the six outer planes"
        );
    }

    #[test]
    fn standalone_wedge_emits_five_faces() {
        let brushes = vec![wedge_brush_with_sides(
            DVec3::ZERO,
            DVec3::splat(32.0),
            WedgeHalf::XLessEqualZ,
            "wall",
        )];
        let mut tree = build_bsp_from_brushes(&brushes).expect("single wedge should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(
            result.faces.len(),
            5,
            "standalone triangular prism should emit its five side/cap faces"
        );
        assert_eq!(
            face_count_in_leaves(&tree),
            5,
            "each standalone wedge face should appear in one leaf"
        );
    }

    #[test]
    fn coplanar_identical_brushes_dedup_to_first_arrival() {
        // Polygons are mutually contained (identical shape), so dedup drops the
        // second arrival (brush 1). Conflicts fire because textures differ.
        let brushes = vec![
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(10.0, 10.0, 10.0),
                "brush_zero",
            ),
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(10.0, 10.0, 10.0),
                "brush_one",
            ),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("stacked boxes should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(
            result.faces.len(),
            6,
            "stacked identical boxes should dedup to a single box's six faces"
        );
        for face in &result.faces {
            assert_eq!(
                face.brush_index, 0,
                "lower-index brush should win the coplanar tiebreak"
            );
            assert_eq!(
                face.texture, "brush_zero",
                "surviving face should carry the winner's texture"
            );
        }

        // One conflict per side pair (six sides).
        assert_eq!(
            result.coplanar_conflicts.len(),
            6,
            "each of the six coplanar same-orientation pairs should emit a texture conflict"
        );
        for conflict in &result.coplanar_conflicts {
            assert_eq!(conflict.winner_brush, 0);
            assert_eq!(conflict.loser_brush, 1);
            assert_eq!(conflict.winner_texture, "brush_zero");
            assert_eq!(conflict.loser_texture, "brush_one");
        }
    }

    #[test]
    fn spatially_disjoint_coplanar_sides_both_emit() {
        // Both have +Z faces coplanar at Z=10 but hulls are disjoint (X=0..5 vs X=10..15).
        // The tree splits on X=5 and X=10, placing each hull in a different empty leaf —
        // they never collide so dedup never fires.
        let brushes = vec![
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(5.0, 5.0, 10.0),
                "wall",
            ),
            box_brush_with_sides(
                DVec3::new(10.0, 0.0, 0.0),
                DVec3::new(15.0, 5.0, 10.0),
                "wall",
            ),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("two disjoint boxes should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(
            result.faces.len(),
            12,
            "two disjoint boxes should emit 12 faces total with no false dedup"
        );
        assert!(
            result.coplanar_conflicts.is_empty(),
            "disjoint hulls should not produce coplanar conflicts"
        );

        let plus_z_from_zero = result
            .faces
            .iter()
            .any(|f| f.brush_index == 0 && f.normal.z > 0.99);
        let plus_z_from_one = result
            .faces
            .iter()
            .any(|f| f.brush_index == 1 && f.normal.z > 0.99);
        assert!(plus_z_from_zero, "brush 0 should own a +Z face");
        assert!(plus_z_from_one, "brush 1 should own a +Z face");
    }

    #[test]
    fn convex_contains_recognises_inner_outer_relationships() {
        // All polygons live on Z=0 with +Z normal, CCW from above.
        let normal = DVec3::Z;
        let big = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(10.0, 0.0, 0.0),
            DVec3::new(10.0, 10.0, 0.0),
            DVec3::new(0.0, 10.0, 0.0),
        ];
        let small_inside = vec![
            DVec3::new(2.0, 2.0, 0.0),
            DVec3::new(8.0, 2.0, 0.0),
            DVec3::new(8.0, 8.0, 0.0),
            DVec3::new(2.0, 8.0, 0.0),
        ];
        let partial_overlap = vec![
            DVec3::new(5.0, 5.0, 0.0),
            DVec3::new(15.0, 5.0, 0.0),
            DVec3::new(15.0, 15.0, 0.0),
            DVec3::new(5.0, 15.0, 0.0),
        ];
        let disjoint = vec![
            DVec3::new(20.0, 20.0, 0.0),
            DVec3::new(25.0, 20.0, 0.0),
            DVec3::new(25.0, 25.0, 0.0),
            DVec3::new(20.0, 25.0, 0.0),
        ];

        assert!(convex_contains(&big, &small_inside, normal));
        assert!(!convex_contains(&small_inside, &big, normal));
        assert!(!convex_contains(&big, &partial_overlap, normal));
        assert!(!convex_contains(&partial_overlap, &big, normal));
        assert!(!convex_contains(&big, &disjoint, normal));
        // Identical polygons mutually contain each other — required for first-arrival dedup.
        assert!(convex_contains(&big, &big, normal));
    }

    #[test]
    fn coplanar_matching_textures_emit_no_conflict() {
        // Same stacked configuration as above, same texture on both brushes.
        // Dedup runs, but no conflict is reported.
        let brushes = vec![
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(10.0, 10.0, 10.0),
                "wall",
            ),
            box_brush_with_sides(
                DVec3::new(0.0, 0.0, 0.0),
                DVec3::new(10.0, 10.0, 10.0),
                "wall",
            ),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("matched boxes should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_eq!(result.faces.len(), 6);
        assert!(
            result.coplanar_conflicts.is_empty(),
            "matching textures should not emit a conflict"
        );
    }

    /// Six slabs enclosing `[min, max]`, overlapping along every room edge the
    /// way mappers build rooms: the X and Y walls span the full Z extent and the
    /// floor and ceiling span the full X/Y extent.
    fn overlapping_room(min: DVec3, max: DVec3, wall: f64, texture: &str) -> Vec<BrushVolume> {
        vec![
            box_brush_with_sides(min, DVec3::new(min.x + wall, max.y, max.z), texture),
            box_brush_with_sides(DVec3::new(max.x - wall, min.y, min.z), max, texture),
            box_brush_with_sides(min, DVec3::new(max.x, min.y + wall, max.z), texture),
            box_brush_with_sides(DVec3::new(min.x, max.y - wall, min.z), max, texture),
            box_brush_with_sides(min, DVec3::new(max.x, max.y, min.z + wall), texture),
            box_brush_with_sides(DVec3::new(min.x, min.y, max.z - wall), max, texture),
        ]
    }

    fn assert_no_overlapping_coplanar_faces(faces: &[Face]) {
        for (i, a) in faces.iter().enumerate() {
            for b in &faces[i + 1..] {
                if planes_match_oriented(a.normal, a.distance, b.normal, b.distance) {
                    assert!(
                        !convex_overlaps(&a.vertices, &b.vertices, a.normal),
                        "brush {} and brush {} emit overlapping faces on plane {:?}/{} — they z-fight",
                        a.brush_index,
                        b.brush_index,
                        a.normal,
                        a.distance,
                    );
                }
            }
        }
    }

    #[test]
    fn overlapping_room_walls_emit_only_linked_faces() {
        // Corner-overlapping walls make coplanar sides land in one leaf, where
        // containment dedup unlinks the smaller one. The returned vec must not
        // keep it: the watertightness check reads the whole vec, and a stale
        // face there is reported as an open edge around its outline.
        let brushes = overlapping_room(DVec3::ZERO, DVec3::new(640.0, 512.0, 192.0), 16.0, "wall");
        let mut tree = build_bsp_from_brushes(&brushes).expect("room should build");
        let result = extract_faces(&mut tree, &brushes);

        let mut links = vec![0usize; result.faces.len()];
        for leaf in &tree.leaves {
            for &fi in &leaf.face_indices {
                links[fi] += 1;
            }
        }
        for (fi, count) in links.iter().enumerate() {
            assert_eq!(
                *count, 1,
                "face {fi} is linked from {count} leaves (expected 1)"
            );
        }
        let report = crate::partition::check_watertight(&result.faces);
        assert!(
            report.is_watertight(),
            "overlapping room should be closed, got {} open edge(s): {:?}",
            report.open_edge_count,
            report.samples,
        );
    }

    #[test]
    fn partially_overlapping_coplanar_wall_emits_single_layer() {
        // The +Y wall is two brushes overlapping over x = 300..400. Their inner
        // sides share the visible plane y = 496 and neither contains the other.
        // That overlap must be drawn once, or the two faces z-fight in view.
        let (min, max, wall) = (DVec3::ZERO, DVec3::new(640.0, 512.0, 192.0), 16.0);
        let mut brushes = overlapping_room(min, max, wall, "wall");
        brushes.remove(3);
        brushes.push(box_brush_with_sides(
            DVec3::new(0.0, 496.0, 0.0),
            DVec3::new(400.0, 512.0, 192.0),
            "wall",
        ));
        brushes.push(box_brush_with_sides(
            DVec3::new(300.0, 496.0, 0.0),
            DVec3::new(640.0, 512.0, 192.0),
            "wall",
        ));
        let mut tree = build_bsp_from_brushes(&brushes).expect("room should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_no_overlapping_coplanar_faces(&result.faces);

        // The interior face of the +Y wall is still covered exactly: x 16..624
        // between the floor and ceiling at z 16..176.
        let inner_area: f64 = result
            .faces
            .iter()
            .filter(|f| planes_match_oriented(f.normal, f.distance, DVec3::NEG_Y, -496.0))
            .map(|f| polygon_area(&f.vertices, f.normal))
            .sum();
        assert!(
            (inner_area - 608.0 * 160.0).abs() < 1e-6,
            "inner +Y wall face should cover 608x160, covers {inner_area}"
        );

        let report = crate::partition::check_watertight(&result.faces);
        assert!(
            report.is_watertight(),
            "room should be closed, got {} open edge(s): {:?}",
            report.open_edge_count,
            report.samples,
        );
    }

    #[test]
    fn partial_overlap_with_mismatched_textures_keeps_first_arrival() {
        // An exposed corner overlap: the west wall's top and bottom partially
        // overlap the south wall's. The first-arriving brush keeps the overlap
        // and the loser's mismatched texture is reported.
        let brushes = vec![
            box_brush_with_sides(DVec3::ZERO, DVec3::new(16.0, 512.0, 192.0), "west"),
            box_brush_with_sides(DVec3::ZERO, DVec3::new(640.0, 16.0, 192.0), "south"),
        ];
        let mut tree = build_bsp_from_brushes(&brushes).expect("corner should build");
        let result = extract_faces(&mut tree, &brushes);

        assert_no_overlapping_coplanar_faces(&result.faces);
        let report = crate::partition::check_watertight(&result.faces);
        assert!(
            report.is_watertight(),
            "corner should be closed, got {} open edge(s): {:?}",
            report.open_edge_count,
            report.samples,
        );

        // West wins its -X side (contains the south's) and both partial
        // overlaps (top, bottom); south wins the -Y side (contains the west's
        // end cap).
        let west_wins = result
            .coplanar_conflicts
            .iter()
            .filter(|c| c.winner_brush == 0 && c.winner_texture == "west")
            .count();
        let south_wins = result
            .coplanar_conflicts
            .iter()
            .filter(|c| c.winner_brush == 1 && c.winner_texture == "south")
            .count();
        assert_eq!(west_wins, 3, "conflicts: {:?}", result.coplanar_conflicts);
        assert_eq!(south_wins, 1, "conflicts: {:?}", result.coplanar_conflicts);
    }

    #[test]
    fn convex_subtract_tiles_the_difference() {
        let normal = DVec3::Z;
        let square = |x0: f64, y0: f64, x1: f64, y1: f64| {
            vec![
                DVec3::new(x0, y0, 0.0),
                DVec3::new(x1, y0, 0.0),
                DVec3::new(x1, y1, 0.0),
                DVec3::new(x0, y1, 0.0),
            ]
        };
        let subject = square(0.0, 0.0, 10.0, 10.0);
        let total =
            |pieces: &[Vec<DVec3>]| -> f64 { pieces.iter().map(|p| polygon_area(p, normal)).sum() };

        let partial = square(5.0, 5.0, 15.0, 15.0);
        let pieces = convex_subtract(&subject, &partial, normal);
        assert!((total(&pieces) - 75.0).abs() < 1e-9);
        assert!(pieces.iter().all(|p| !convex_overlaps(p, &partial, normal)));

        let hole = square(2.0, 2.0, 8.0, 8.0);
        let pieces = convex_subtract(&subject, &hole, normal);
        assert!((total(&pieces) - 64.0).abs() < 1e-9);
        assert!(pieces.iter().all(|p| !convex_overlaps(p, &hole, normal)));

        // Edge-sharing and disjoint neighbours leave the subject whole.
        let abutting = square(10.0, 0.0, 20.0, 10.0);
        assert!(!convex_overlaps(&subject, &abutting, normal));
        assert_eq!(
            convex_subtract(&subject, &abutting, normal),
            vec![subject.clone()]
        );
        let disjoint = square(20.0, 20.0, 30.0, 30.0);
        assert_eq!(
            convex_subtract(&subject, &disjoint, normal),
            vec![subject.clone()]
        );

        // Fully covered → nothing left.
        assert!(convex_subtract(&hole, &subject, normal).is_empty());
    }
}
