// Reach geometry and its diff: the triangles a baked answer may depend on, by stable
// identity, and the changed set an edit leaves between a baseline and the current build.
// See: context/lib/build_pipeline.md §Build Cache (Local-edit locality) · §Ray traversal
//
// Every warm diff that re-traces per sample or per ray reads this one model:
// the SH ray records, the lightmap and shadowmask partitions, and the SH
// patch-direct layers. A triangle that keeps its `StableTriangleId` keeps its
// corners, so the symmetric difference of two id sets is the whole change,
// and a segment the traversal's own padded-box query never offers a changed
// triangle keeps its answer (the tracer's locality contract).

use std::collections::HashSet;

use bvh::aabb::{Aabb, Bounded, IntersectsAabb};
use bvh::bounding_hierarchy::BHShape;
use bvh::bvh::{Bvh, BvhNode};
use glam::Vec3;
use nalgebra::Point3;

use crate::bvh_build::BvhPrimitive;
use crate::geometry::{GeometryResult, StableFaceId, StableTriangleId};
use crate::ray_traversal::{ShadowSegment, TraceRay, box_pad, pad_box};

mod dense;

pub(crate) use dense::{ChangedShare, DenseSignal, bakes_whole};

/// Every triangle of `geometry` with its stable identity and its exact
/// `f32` box, in index-buffer order.
pub(crate) fn triangle_boxes(geometry: &GeometryResult) -> Vec<TriangleBox> {
    let section = &geometry.geometry;
    let mut out = Vec::with_capacity(section.indices.len() / 3);
    for (face, range) in geometry.face_index_ranges.iter().enumerate() {
        let id = stable_face_id(geometry, face);
        for (ordinal, tri) in (range.index_offset..range.index_offset + range.index_count)
            .step_by(3)
            .enumerate()
        {
            let corners = crate::ray_traversal::triangle_points(geometry, tri as usize);
            let min = corners[0].min(corners[1]).min(corners[2]).to_array();
            let max = corners[0].max(corners[1]).max(corners[2]).to_array();
            out.push(TriangleBox {
                id: StableTriangleId {
                    face: id,
                    ordinal: ordinal as u32,
                },
                offset: tri,
                min,
                max,
            });
        }
    }
    out
}

/// One triangle's identity, index-buffer offset and exact box.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TriangleBox {
    pub(crate) id: StableTriangleId,
    pub(crate) offset: u32,
    pub(crate) min: [f32; 3],
    pub(crate) max: [f32; 3],
}

/// The largest coordinate magnitude over `boxes`: the extent the bake
/// tree's box pad reads (`ray_traversal::box_pad`).
pub(crate) fn extent(boxes: &[TriangleBox]) -> f32 {
    boxes
        .iter()
        .flat_map(|b| b.min.iter().chain(&b.max))
        .fold(0.0f32, |extent, &c| extent.max(c.abs()))
}

/// The triangles of every face whose bake-tree primitive box overlaps the
/// world box `[min, max]`, each with its exact box, sorted by stable id.
/// The primitive boxes are the padded bake tree's, so the set holds every
/// triangle the traversal can offer a segment inside that box.
pub(crate) fn reach_triangles(
    geometry: &GeometryResult,
    primitives: &[BvhPrimitive],
    min: [f32; 3],
    max: [f32; 3],
) -> Vec<TriangleBox> {
    let mut out = Vec::new();
    for prim in primitives {
        if prim.index_count == 0
            || (0..3).any(|axis| prim.aabb_max[axis] < min[axis] || prim.aabb_min[axis] > max[axis])
        {
            continue;
        }
        out.extend(primitive_boxes(geometry, prim));
    }
    out.sort_unstable_by_key(|t| t.id);
    out.dedup_by_key(|t| t.id);
    out
}

/// Each triangle of bake-tree primitive `prim`, with its identity and exact
/// box.
pub(crate) fn primitive_boxes<'g>(
    geometry: &'g GeometryResult,
    prim: &'g BvhPrimitive,
) -> impl Iterator<Item = TriangleBox> + 'g {
    let face = geometry.face_of_triangle(prim.index_offset);
    let range = geometry.face_index_ranges[face];
    let id = stable_face_id(geometry, face);
    crate::ray_traversal::primitive_triangles(prim).map(move |tri| {
        let corners = crate::ray_traversal::triangle_points(geometry, tri);
        TriangleBox {
            id: StableTriangleId {
                face: id,
                ordinal: (tri as u32 - range.index_offset) / 3,
            },
            offset: tri as u32,
            min: corners[0].min(corners[1]).min(corners[2]).to_array(),
            max: corners[0].max(corners[1]).max(corners[2]).to_array(),
        }
    })
}

/// Face `face`'s identity as every warm diff reads it: its stable id, or,
/// on hand-built geometry with no identity table, [`content_face_id`].
pub(crate) fn stable_face_id(geometry: &GeometryResult, face: usize) -> StableFaceId {
    if geometry.face_ids.is_empty() {
        content_face_id(geometry, face)
    } else {
        geometry.face_id(face)
    }
}

/// The identity of the triangle at index-buffer offset `triangle`, as every
/// warm diff reads it: its face's [`stable_face_id`] and its fan ordinal.
pub(crate) fn stable_triangle_id(geometry: &GeometryResult, triangle: u32) -> StableTriangleId {
    let face = geometry.face_of_triangle(triangle);
    let range = geometry.face_index_ranges[face];
    StableTriangleId {
        face: stable_face_id(geometry, face),
        ordinal: (triangle - range.index_offset) / 3,
    }
}

/// A hand-built geometry's face carries no identity table, so its reach
/// geometry names each face by its stored corners and its index instead:
/// any corner edit is then a change, as a stable id's would be.
fn content_face_id(geometry: &GeometryResult, face: usize) -> StableFaceId {
    let range = geometry.face_index_ranges[face];
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro hand-built face content\0");
    for tri in (range.index_offset..range.index_offset + range.index_count).step_by(3) {
        for corner in crate::ray_traversal::triangle_points(geometry, tri as usize) {
            for c in corner.to_array() {
                hasher.update(&c.to_le_bytes());
            }
        }
    }
    StableFaceId {
        geometry: u128::from_le_bytes(
            hasher.finalize().as_bytes()[..16]
                .try_into()
                .expect("16 bytes"),
        ),
        variant: face as u64,
    }
}

/// blake3 over a sorted triangle set's ids: what a reach geometry's
/// content key folds. Ids alone suffice: an id names its corners.
pub(crate) fn reach_digest(sorted: &[TriangleBox]) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"postretro reach geometry v1\0");
    hasher.update(&(sorted.len() as u64).to_le_bytes());
    for t in sorted {
        hasher.update(&t.id.face.geometry.to_le_bytes());
        hasher.update(&t.id.face.variant.to_le_bytes());
        hasher.update(&t.id.ordinal.to_le_bytes());
    }
    *hasher.finalize().as_bytes()
}

/// The triangles an edit changed: every triangle of the baseline or the
/// current geometry whose [`StableTriangleId`] the other lacks, each box
/// padded as the bake tree pads its boxes. A triangle that keeps its id
/// keeps its corners in canonical order, so the set difference is the whole
/// change.
pub(crate) struct ChangedTriangles {
    boxes: Vec<PaddedBox>,
    bvh: Bvh<f32, 3>,
    /// Current triangles the baseline lacks.
    added: usize,
    removed: usize,
    /// The faces of the current triangles the baseline lacks, sorted, once
    /// each: what the Build Summary names by source brush.
    added_faces: Vec<StableFaceId>,
}

impl ChangedTriangles {
    /// The change from `baseline` to `current`. The pad follows the bake
    /// tree's rule (τ plus one `f32` ulp, `ray_traversal::box_pad`) at
    /// `extent`, which callers pass as the larger of the two triangle sets'
    /// extents, not the whole geometry's: it bounds every changed triangle's
    /// coordinates, so each box still holds every hit the test accepts on its
    /// triangle, though it may pad less than the bake tree does.
    pub(crate) fn between(baseline: &[TriangleBox], current: &[TriangleBox], extent: f32) -> Self {
        let old: HashSet<StableTriangleId> = baseline.iter().map(|t| t.id).collect();
        let new: HashSet<StableTriangleId> = current.iter().map(|t| t.id).collect();
        let pad = box_pad(extent);
        let removed: Vec<&TriangleBox> = baseline.iter().filter(|t| !new.contains(&t.id)).collect();
        let added: Vec<&TriangleBox> = current.iter().filter(|t| !old.contains(&t.id)).collect();
        let mut boxes: Vec<PaddedBox> = removed
            .iter()
            .chain(&added)
            .map(|t| {
                let (min, max) = pad_box(t.min, t.max, pad);
                PaddedBox {
                    min,
                    max,
                    node_index: 0,
                }
            })
            .collect();
        let bvh = Bvh::build(&mut boxes);
        let mut added_faces: Vec<StableFaceId> = added.iter().map(|t| t.id.face).collect();
        added_faces.sort_unstable();
        added_faces.dedup();
        Self {
            boxes,
            bvh,
            added: added.len(),
            removed: removed.len(),
            added_faces,
        }
    }

    /// Whether nothing changed.
    pub(crate) fn is_empty(&self) -> bool {
        self.boxes.is_empty()
    }

    /// Every changed triangle's padded box, as `(min, max)`. The capsule
    /// test scans these and stops at the first box it passes. A tree walk
    /// measured twice the scan's cost on a 436-triangle change: a node test
    /// conservative for the capsule costs as much as a box test and passes
    /// most nodes near the capsule.
    pub(crate) fn padded_boxes(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3])> + '_ {
        self.boxes.iter().map(|b| (b.min, b.max))
    }

    /// Whether the tree offers `query` a changed triangle's padded box: the
    /// same answer as `!bvh.traverse(query, ..).is_empty()`, from the same
    /// box tests in the same order up to the first box reached, where it
    /// returns, with no allocation. A root that is a leaf is tested by its
    /// own box, as `Bvh::traverse` tests it.
    fn offers(&self, query: &impl IntersectsAabb<f32, 3>) -> bool {
        match self.bvh.nodes.first() {
            None => false,
            Some(&BvhNode::Leaf { shape_index, .. }) => {
                query.intersects_aabb(&self.boxes[shape_index].aabb())
            }
            Some(BvhNode::Node { .. }) => self.offers_below(0, query),
        }
    }

    /// [`Self::offers`] below node `node`, whose box the query entered:
    /// each child whose box it enters, left before right as `Bvh::traverse`
    /// walks them, down to the first leaf. Recursive, as `Bvh::traverse`
    /// is, so no tree depth bounds it.
    fn offers_below(&self, node: usize, query: &impl IntersectsAabb<f32, 3>) -> bool {
        match self.bvh.nodes[node] {
            BvhNode::Node {
                ref child_l_aabb,
                child_l_index,
                ref child_r_aabb,
                child_r_index,
                ..
            } => {
                (query.intersects_aabb(child_l_aabb) && self.offers_below(child_l_index, query))
                    || (query.intersects_aabb(child_r_aabb)
                        && self.offers_below(child_r_index, query))
            }
            BvhNode::Leaf { .. } => true,
        }
    }

    /// Whether the shadow segment `from → to`, as `segment_clear` and the
    /// footprint's clip test trace it (lifted `RAY_EPSILON`, bounded at its
    /// end), can meet a changed triangle: its own box query accepts one.
    pub(crate) fn crosses_segment(&self, from: Vec3, to: Vec3) -> bool {
        if self.boxes.is_empty() {
            return false;
        }
        let Some(segment) = ShadowSegment::new(from, to) else {
            return false;
        };
        let query = segment.ray().query(segment.max_distance());
        self.offers(&query)
    }

    /// Whether the whole-length segment `from → to`, as the footprint's
    /// lead-in test traces it (`texel_footprint::front_faces_clear`, no lift),
    /// can meet a changed triangle.
    pub(crate) fn crosses_front_segment(&self, from: Vec3, to: Vec3) -> bool {
        if self.boxes.is_empty() {
            return false;
        }
        let delta = to - from;
        let length = delta.length();
        if length <= 0.0 {
            return false;
        }
        let query = TraceRay::new(from, delta / length).query(length);
        self.offers(&query)
    }

    /// Whether a changed triangle's padded box overlaps the box `query`.
    pub(crate) fn meets_box(&self, query: &Aabb<f32, 3>) -> bool {
        !self.boxes.is_empty() && self.offers(query)
    }

    pub(crate) fn added(&self) -> usize {
        self.added
    }

    pub(crate) fn removed(&self) -> usize {
        self.removed
    }

    /// The faces holding a current triangle the baseline lacks.
    pub(crate) fn added_faces(&self) -> &[StableFaceId] {
        &self.added_faces
    }

    /// Whether the traced ray from `origin` (already lifted) along `dir`
    /// can meet a changed triangle at or before `bound`: the traversal's own
    /// box query, bounded there, accepts a changed triangle's padded box.
    /// The query keeps every box a hit at `bound` or nearer lies in, tied
    /// hits included, so a ray this rejects keeps its recorded answer.
    pub(crate) fn crosses(&self, origin: Vec3, dir: Vec3, bound: f32) -> bool {
        if self.boxes.is_empty() {
            return false;
        }
        let query = TraceRay::new(origin, dir).query(bound);
        self.offers(&query)
    }
}

/// A changed triangle's padded box, as a shape the box tree holds.
struct PaddedBox {
    min: [f32; 3],
    max: [f32; 3],
    node_index: usize,
}

impl Bounded<f32, 3> for PaddedBox {
    fn aabb(&self) -> Aabb<f32, 3> {
        Aabb::with_bounds(
            Point3::new(self.min[0], self.min[1], self.min[2]),
            Point3::new(self.max[0], self.max[1], self.max[2]),
        )
    }
}

impl BHShape<f32, 3> for PaddedBox {
    fn set_bh_node_index(&mut self, index: usize) {
        self.node_index = index;
    }

    fn bh_node_index(&self) -> usize {
        self.node_index
    }
}

#[cfg(test)]
mod tests;
