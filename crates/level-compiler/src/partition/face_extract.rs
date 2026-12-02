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

use std::cmp::Ordering;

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

    // Pass 1: build each brush side's visible hull. Sides go in content
    // order, so which of two coplanar sides arrives first and keeps their
    // overlap, and the order faces are emitted in, follow the brush set's
    // geometry and never its brush or side order.
    let mut side_records = collect_side_records(brushes);
    side_records.sort_by(SideRecord::content_order);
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

    /// An exact order on sides by content: the source polygon's identity
    /// digest, then the texture name, then the projection. Sides equal in
    /// all three emit equal faces whichever arrives first; only the brush a
    /// face names follows file order between them.
    fn content_order(&self, other: &Self) -> Ordering {
        self.source_side
            .0
            .cmp(&other.source_side.0)
            .then_with(|| self.texture.cmp(&other.texture))
            .then_with(|| {
                let (a, b) = (
                    projection_words(&self.tex_projection),
                    projection_words(&other.tex_projection),
                );
                a.iter()
                    .zip(&b)
                    .map(|(x, y)| x.total_cmp(y))
                    .find(|order| order.is_ne())
                    .unwrap_or(Ordering::Equal)
            })
    }
}

/// A projection's fields in a fixed order, led by its kind.
fn projection_words(projection: &crate::map_data::TextureProjection) -> Vec<f64> {
    use crate::map_data::TextureProjection::{Standard, Valve};
    match *projection {
        Standard {
            u_offset,
            v_offset,
            angle,
            scale_u,
            scale_v,
        } => vec![0.0, u_offset, v_offset, angle, scale_u, scale_v],
        Valve {
            u_axis,
            u_offset,
            v_axis,
            v_offset,
            scale_u,
            scale_v,
        } => {
            let mut words = vec![1.0];
            words.extend(u_axis.to_array());
            words.extend([u_offset]);
            words.extend(v_axis.to_array());
            words.extend([v_offset, scale_u, scale_v]);
            words
        }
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
    // The least point, never a start corner (which follows the file's plane
    // points): the output and the quantized decisions round about it.
    let least = |a: &DVec3, b: &DVec3| -> Ordering {
        a.to_array()
            .iter()
            .zip(b.to_array())
            .map(|(x, y)| x.total_cmp(&y))
            .fold(Ordering::Equal, Ordering::then)
    };
    let origin = hull
        .iter()
        .chain(fragment)
        .copied()
        .min_by(least)
        .expect("corners");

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
    // Equal keys keep the least original point, never the first one input.
    pts.sort_by(|a, b| {
        a.0.0
            .partial_cmp(&b.0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                a.0.1
                    .partial_cmp(&b.0.1)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
            .then(a.1.0.total_cmp(&b.1.0))
            .then(a.1.1.total_cmp(&b.1.1))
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
mod tests;
