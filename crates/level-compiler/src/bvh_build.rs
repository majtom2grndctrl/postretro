// SAH BVH construction and flattening for the level compiler.
// See: context/lib/build_pipeline.md

use bvh::aabb::{Aabb, Bounded};
use bvh::bounding_hierarchy::BHShape;
use bvh::bvh::{Bvh, BvhNode};
use nalgebra::Point3;
use postretro_level_format::bvh::{
    BVH_NODE_FLAG_LEAF, BVH_NODE_FLAG_NO_SHADOW, BvhLeaf, BvhNode as FlatNode, BvhSection,
    derive_bucket_ranges,
};
use postretro_level_format::geometry::GeometrySection;

use crate::geometry::GeometryResult;

/// Runtime visible-cell bitmask capacity. The bitmask is a fixed 131072-bit
/// (16 KiB) structure; any leaf with a higher cell id would be silently dropped
/// by the traversal shader, so BVH construction rejects it at compile time.
const MAX_CELL_ID_EXCLUSIVE: u32 = 131072;

/// `bvh`'s allocation-free traversal iterator has a fixed 32-entry
/// stack. Keep every compiled tree within that limit so bake-time traversal
/// reports a map-build error instead of panicking while tracing a ray.
const MAX_BVH_TRAVERSE_ITERATOR_DEPTH: usize = 32;

#[derive(Debug, thiserror::Error)]
pub enum BvhBuildError {
    #[error(
        "cell_id {cell_id} exceeds the runtime visible-cell bitmask capacity ({max}); \
         the map has more than {max} BSP leaves contributing geometry and cannot be rendered"
    )]
    CellIdOutOfRange { cell_id: u32, max: u32 },
    #[error(
        "BVH maximum depth {depth} exceeds the bvh traverse_iterator limit of {max} nodes \
         (counting the root)"
    )]
    TraverseIteratorDepthExceeded { depth: usize, max: usize },
}

/// One primitive fed to the BVH builder: a contiguous index-buffer slice for a
/// single `(face, material_bucket)` pair. `material_bucket_id` must remain the
/// face's texture index for the SH bounce material lookup; future bucket
/// expansion must preserve that identity or carry it explicitly.
#[derive(Debug, Clone)]
pub struct BvhPrimitive {
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub cell_id: u32,
    pub material_bucket_id: u32,
    pub index_offset: u32,
    pub index_count: u32,
    /// Stable sort key for deterministic builder input regardless of face interleaving order.
    pub sort_key: u64,
    /// A see-through brush's face: it draws, so the section keeps it, and no
    /// tree a bake traces holds it.
    see_through: bool,
    /// Written by `Bvh::build`; not set by this module.
    node_index: usize,
}

impl Bounded<f32, 3> for BvhPrimitive {
    fn aabb(&self) -> Aabb<f32, 3> {
        Aabb::with_bounds(
            Point3::new(self.aabb_min[0], self.aabb_min[1], self.aabb_min[2]),
            Point3::new(self.aabb_max[0], self.aabb_max[1], self.aabb_max[2]),
        )
    }
}

impl BHShape<f32, 3> for BvhPrimitive {
    fn set_bh_node_index(&mut self, index: usize) {
        self.node_index = index;
    }

    fn bh_node_index(&self) -> usize {
        self.node_index
    }
}

/// Collect one `BvhPrimitive` per face and sort by stable key before returning.
/// Sorting here guarantees deterministic SAH builder input regardless of geometry
/// extractor iteration order.
pub fn collect_primitives(geo: &GeometryResult) -> Vec<BvhPrimitive> {
    let section = &geo.geometry;
    let mut primitives: Vec<BvhPrimitive> = Vec::with_capacity(section.faces.len());

    for (face_idx, face) in section.faces.iter().enumerate() {
        let range = geo.face_index_ranges[face_idx];
        if range.index_count == 0 {
            continue;
        }

        let (aabb_min, aabb_max) = face_aabb(section, range.index_offset, range.index_count);

        primitives.push(BvhPrimitive {
            aabb_min,
            aabb_max,
            cell_id: face.leaf_index,
            material_bucket_id: face.texture_index,
            index_offset: range.index_offset,
            index_count: range.index_count,
            sort_key: primitive_sort_key(face.texture_index, face.leaf_index, range.index_offset),
            see_through: geo.is_see_through(face_idx),
            node_index: 0,
        });
    }

    primitives.sort_by_key(|p| p.sort_key);
    primitives
}

/// [`collect_primitives`] of the faces that block light: the set a bake
/// tree holds.
#[cfg(test)]
pub(crate) fn collect_occluders(geo: &GeometryResult) -> Vec<BvhPrimitive> {
    let mut primitives = collect_primitives(geo);
    primitives.retain(|prim| !prim.see_through);
    primitives
}

fn primitive_sort_key(material_bucket_id: u32, cell_id: u32, index_offset: u32) -> u64 {
    // Material in high bits clusters same-bucket primitives after sort.
    // index_offset breaks ties. Texture indices and cell ids are well under
    // 2^20 for realistic maps so 64 bits is sufficient.
    ((material_bucket_id as u64) << 40)
        | ((cell_id as u64 & 0xF_FFFF) << 20)
        | (index_offset as u64 & 0xF_FFFF)
}

fn face_aabb(
    section: &GeometrySection,
    index_offset: u32,
    index_count: u32,
) -> ([f32; 3], [f32; 3]) {
    let start = index_offset as usize;
    let end = start + index_count as usize;
    let mut min = [f32::INFINITY; 3];
    let mut max = [f32::NEG_INFINITY; 3];
    for &vertex_idx in &section.indices[start..end] {
        let pos = &section.vertices[vertex_idx as usize].position;
        for i in 0..3 {
            min[i] = min[i].min(pos[i]);
            max[i] = max[i].max(pos[i]);
        }
    }
    (min, max)
}

/// Build a SAH BVH and flatten it into `BvhSection`.
///
/// Returns the live `bvh::Bvh` and primitive vector alongside the flattened
/// section so callers (e.g. SH baker) can traverse the tree on the CPU without
/// rebuilding from the PRL file. Leaves in `BvhSection` are sorted so each
/// material bucket owns a contiguous range.
///
/// The section holds every face, since every face draws. The live tree and
/// primitives hold only the faces that block light: a see-through brush's
/// are left out, so no bake ray can hit one and the per-ray loop needs no
/// check. With no such face the two are one tree. The section keeps the exact
/// boxes; the live tree and primitives come back padded for the bake tracer
/// (`ray_traversal::pad_bake_tree`), so every tree a bake traces is padded.
pub fn build_bvh(
    geo: &GeometryResult,
) -> Result<(Bvh<f32, 3>, Vec<BvhPrimitive>, BvhSection), BvhBuildError> {
    let (mut bvh, mut primitives, section) = build_bvh_exact(geo)?;
    crate::ray_traversal::pad_bake_tree(&mut bvh, &mut primitives);
    Ok((bvh, primitives, section))
}

/// [`build_bvh`] before the bake pad: every box exact.
pub(crate) fn build_bvh_exact(
    geo: &GeometryResult,
) -> Result<(Bvh<f32, 3>, Vec<BvhPrimitive>, BvhSection), BvhBuildError> {
    let mut drawn = collect_primitives(geo);

    for prim in &drawn {
        if prim.cell_id >= MAX_CELL_ID_EXCLUSIVE {
            return Err(BvhBuildError::CellIdOutOfRange {
                cell_id: prim.cell_id,
                max: MAX_CELL_ID_EXCLUSIVE,
            });
        }
    }

    let bvh = build_tree(&mut drawn)?;
    let section = flatten(&bvh, &drawn);
    if !drawn.iter().any(|prim| prim.see_through) {
        return Ok((bvh, drawn, section));
    }
    let mut occluders = drawn;
    occluders.retain(|prim| !prim.see_through);
    let bvh = build_tree(&mut occluders)?;
    Ok((bvh, occluders, section))
}

/// The SAH tree over `primitives`, within the traversal's depth limit; no
/// node for no primitive.
fn build_tree(primitives: &mut [BvhPrimitive]) -> Result<Bvh<f32, 3>, BvhBuildError> {
    if primitives.is_empty() {
        return Ok(Bvh { nodes: Vec::new() });
    }
    let bvh = Bvh::build(primitives);
    validate_traverse_iterator_depth(&bvh)?;
    Ok(bvh)
}

fn validate_traverse_iterator_depth(bvh: &Bvh<f32, 3>) -> Result<(), BvhBuildError> {
    let max_depth = bvh_max_depth(bvh);
    if max_depth > MAX_BVH_TRAVERSE_ITERATOR_DEPTH {
        return Err(BvhBuildError::TraverseIteratorDepthExceeded {
            depth: max_depth,
            max: MAX_BVH_TRAVERSE_ITERATOR_DEPTH,
        });
    }
    Ok(())
}

/// Return the maximum node depth, counting the root as depth one.
fn bvh_max_depth(bvh: &Bvh<f32, 3>) -> usize {
    if bvh.nodes.is_empty() {
        return 0;
    }

    let mut max_depth = 0;
    let mut stack = vec![(0usize, 1usize)];
    while let Some((node_index, depth)) = stack.pop() {
        max_depth = max_depth.max(depth);
        if let BvhNode::Node {
            child_l_index,
            child_r_index,
            ..
        } = bvh.nodes[node_index]
        {
            stack.push((child_r_index, depth + 1));
            stack.push((child_l_index, depth + 1));
        }
    }
    max_depth
}

/// Flatten `bvh::Bvh` into the dense `BvhSection` layout.
///
/// Emits one flat node per BVH node in DFS order. Leaf nodes also get a
/// `BvhLeaf` entry. Leaves are stable-sorted by `material_bucket_id` so each
/// bucket owns a contiguous range; `left_child_or_leaf_index` on each leaf
/// node is patched to point at the post-sort slot.
///
/// `skip_index` is the "skip to next sibling" pointer used by the stack-free
/// WGSL traversal shader: the flat slot at which DFS resumes after finishing
/// the current subtree.
fn flatten(bvh: &Bvh<f32, 3>, primitives: &[BvhPrimitive]) -> BvhSection {
    let src_nodes = &bvh.nodes;
    if src_nodes.is_empty() {
        return BvhSection {
            nodes: Vec::new(),
            leaves: Vec::new(),
            root_node_index: 0,
        };
    }

    // Iterative DFS to avoid stack overflow on deep trees.
    let mut flat_index_of: Vec<u32> = vec![u32::MAX; src_nodes.len()];
    let mut dfs_order: Vec<usize> = Vec::with_capacity(src_nodes.len());
    let mut stack: Vec<usize> = Vec::with_capacity(64);
    stack.push(0);
    while let Some(src_idx) = stack.pop() {
        flat_index_of[src_idx] = dfs_order.len() as u32;
        dfs_order.push(src_idx);
        if let BvhNode::Node {
            child_l_index,
            child_r_index,
            ..
        } = src_nodes[src_idx]
        {
            // Right pushed first so left is popped first.
            stack.push(child_r_index);
            stack.push(child_l_index);
        }
    }

    // Leaf nodes point at unsorted-leaf slots; patched after the sort below.
    let mut flat_nodes: Vec<FlatNode> = Vec::with_capacity(src_nodes.len());
    let mut unsorted_leaves: Vec<BvhLeaf> = Vec::new();
    let mut leaf_slot_for_flat: Vec<Option<u32>> = Vec::with_capacity(src_nodes.len());

    for (flat_idx, &src_idx) in dfs_order.iter().enumerate() {
        match src_nodes[src_idx] {
            BvhNode::Leaf { shape_index, .. } => {
                let prim = &primitives[shape_index];
                let unsorted_slot = unsorted_leaves.len() as u32;
                unsorted_leaves.push(BvhLeaf {
                    aabb_min: prim.aabb_min,
                    material_bucket_id: prim.material_bucket_id,
                    aabb_max: prim.aabb_max,
                    index_offset: prim.index_offset,
                    index_count: prim.index_count,
                    cell_id: prim.cell_id,
                    // Stamped at serialization time by the animated-light-chunks
                    // builder; zero for maps without animated lights.
                    chunk_range_start: 0,
                    chunk_range_count: 0,
                });
                flat_nodes.push(FlatNode {
                    aabb_min: prim.aabb_min,
                    skip_index: 0, // patched in subtree_end pass below
                    aabb_max: prim.aabb_max,
                    left_child_or_leaf_index: unsorted_slot,
                    flags: if prim.see_through {
                        BVH_NODE_FLAG_LEAF | BVH_NODE_FLAG_NO_SHADOW
                    } else {
                        BVH_NODE_FLAG_LEAF
                    },
                    _padding: 0,
                });
                leaf_slot_for_flat.push(Some(unsorted_slot));
            }
            BvhNode::Node {
                child_l_index,
                child_l_aabb,
                child_r_aabb,
                ..
            } => {
                let min_x = child_l_aabb.min.x.min(child_r_aabb.min.x);
                let min_y = child_l_aabb.min.y.min(child_r_aabb.min.y);
                let min_z = child_l_aabb.min.z.min(child_r_aabb.min.z);
                let max_x = child_l_aabb.max.x.max(child_r_aabb.max.x);
                let max_y = child_l_aabb.max.y.max(child_r_aabb.max.y);
                let max_z = child_l_aabb.max.z.max(child_r_aabb.max.z);
                flat_nodes.push(FlatNode {
                    aabb_min: [min_x, min_y, min_z],
                    skip_index: 0, // patched in subtree_end pass below
                    aabb_max: [max_x, max_y, max_z],
                    left_child_or_leaf_index: 0, // unused for internal nodes
                    flags: 0,
                    _padding: 0,
                });
                leaf_slot_for_flat.push(None);

                // DFS invariant: left child immediately follows parent in flat order.
                debug_assert_eq!(
                    flat_index_of[child_l_index],
                    flat_idx as u32 + 1,
                    "DFS invariant violated: left child is not current + 1"
                );
            }
        }
    }

    // Compute subtree_end[f] = one past the last flat slot in f's subtree.
    // Leaf: flat_idx + 1. Internal: subtree_end of right child.
    // Reverse pass works because children always appear after their parent in
    // flat order, so a child's subtree_end is already set when we reach the parent.
    let mut subtree_end = vec![0u32; flat_nodes.len()];
    for flat_idx in (0..flat_nodes.len()).rev() {
        let src_idx = dfs_order[flat_idx];
        match src_nodes[src_idx] {
            BvhNode::Leaf { .. } => {
                subtree_end[flat_idx] = flat_idx as u32 + 1;
            }
            BvhNode::Node { child_r_index, .. } => {
                let right_flat = flat_index_of[child_r_index] as usize;
                subtree_end[flat_idx] = subtree_end[right_flat];
            }
        }
    }

    for flat_idx in 0..flat_nodes.len() {
        flat_nodes[flat_idx].skip_index = subtree_end[flat_idx];
    }

    // Stable sort by (bucket, cell, index_offset) so identical inputs produce
    // identical output and each bucket owns a contiguous leaf range.
    let mut sorted_order: Vec<u32> = (0..unsorted_leaves.len() as u32).collect();
    sorted_order.sort_by_key(|&i| {
        let leaf = &unsorted_leaves[i as usize];
        (leaf.material_bucket_id, leaf.cell_id, leaf.index_offset)
    });
    let mut new_slot_of = vec![0u32; unsorted_leaves.len()];
    for (new_slot, &old_slot) in sorted_order.iter().enumerate() {
        new_slot_of[old_slot as usize] = new_slot as u32;
    }
    let leaves: Vec<BvhLeaf> = sorted_order
        .iter()
        .map(|&old| unsorted_leaves[old as usize])
        .collect();

    // Patch leaf nodes to point at their post-sort slot.
    for (flat_idx, maybe_slot) in leaf_slot_for_flat.iter().enumerate() {
        if let Some(old_slot) = maybe_slot {
            flat_nodes[flat_idx].left_child_or_leaf_index = new_slot_of[*old_slot as usize];
        }
    }

    BvhSection {
        nodes: flat_nodes,
        leaves,
        root_node_index: 0,
    }
}

pub fn log_stats(section: &BvhSection) {
    let internal = section
        .nodes
        .iter()
        .filter(|n| n.flags & BVH_NODE_FLAG_LEAF == 0)
        .count();
    let leaves = section.nodes.len() - internal;
    log::info!(
        "Bvh: {} nodes ({} internal, {} leaf), {} leaf entries",
        section.nodes.len(),
        internal,
        leaves,
        section.leaves.len()
    );
    if !section.leaves.is_empty() {
        let bucket_count = derive_bucket_ranges(&section.leaves).len();
        log::info!("  Material buckets: {bucket_count}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use postretro_level_format::bvh::BVH_NODE_FLAG_LEAF;
    use postretro_level_format::geometry::{FaceMeta, GeometrySection, Vertex};
    use postretro_level_format::texture_names::TextureNamesSection;

    use crate::geometry::FaceIndexRange;

    fn make_geometry(
        positions: &[[f32; 3]],
        faces: &[(u32, u32, u32, u32)], // (index_offset, index_count, leaf_index, texture_index)
        indices: &[u32],
    ) -> GeometryResult {
        let vertices: Vec<Vertex> = positions
            .iter()
            .map(|&pos| {
                Vertex::new(
                    pos,
                    [0.0, 0.0],
                    [0.0, 1.0, 0.0],
                    [1.0, 0.0, 0.0],
                    true,
                    [0.0, 0.0],
                    0,
                )
            })
            .collect();
        let face_metas: Vec<FaceMeta> = faces
            .iter()
            .map(|&(_, _, leaf_index, texture_index)| FaceMeta {
                leaf_index,
                texture_index,
            })
            .collect();
        let face_index_ranges: Vec<FaceIndexRange> = faces
            .iter()
            .map(|&(index_offset, index_count, _, _)| FaceIndexRange {
                index_offset,
                index_count,
            })
            .collect();
        GeometryResult {
            geometry: GeometrySection {
                vertices,
                indices: indices.to_vec(),
                faces: face_metas,
            },
            texture_names: TextureNamesSection { names: Vec::new() },
            face_index_ranges,
            face_ids: Vec::new(),
            see_through: Vec::new(),
            sky: Default::default(),
        }
    }

    #[test]
    fn single_face_single_leaf() {
        let geo = make_geometry(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[(0, 3, 0, 0)],
            &[0, 1, 2],
        );
        let (_bvh, _prims, section) = build_bvh(&geo).unwrap();
        assert_eq!(section.leaves.len(), 1);
        assert_eq!(section.nodes.len(), 1);
        assert_eq!(
            section.nodes[0].flags & BVH_NODE_FLAG_LEAF,
            BVH_NODE_FLAG_LEAF
        );
        assert_eq!(section.leaves[0].cell_id, 0);
        assert_eq!(section.leaves[0].material_bucket_id, 0);
        assert_eq!(section.leaves[0].index_offset, 0);
        assert_eq!(section.leaves[0].index_count, 3);
    }

    #[test]
    fn deterministic_build() {
        let geo = multi_face_geometry();
        let (_, _, a) = build_bvh(&geo).unwrap();
        let (_, _, b) = build_bvh(&geo).unwrap();
        assert_eq!(a.to_bytes(), b.to_bytes(), "BVH build is not deterministic");
    }

    #[test]
    fn deterministic_across_input_reorder() {
        // Same primitives in reverse order must produce identical bytes.
        // The reversed faces/face_index_ranges are consistent because each face
        // still points at its original index slice.
        let geo_forward = multi_face_geometry();
        let mut geo_reverse = multi_face_geometry();
        geo_reverse.geometry.faces.reverse();
        geo_reverse.face_index_ranges.reverse();
        let (_, _, a) = build_bvh(&geo_forward).unwrap();
        let (_, _, b) = build_bvh(&geo_reverse).unwrap();
        assert_eq!(
            a.to_bytes(),
            b.to_bytes(),
            "BVH output depends on primitive feed order"
        );
    }

    #[test]
    fn leaves_sorted_by_material_bucket() {
        let geo = multi_face_geometry();
        let (_, _, section) = build_bvh(&geo).unwrap();
        for w in section.leaves.windows(2) {
            assert!(
                w[0].material_bucket_id <= w[1].material_bucket_id,
                "leaves not sorted by material bucket"
            );
        }
    }

    #[test]
    fn every_triangle_appears_in_exactly_one_leaf() {
        let geo = multi_face_geometry();
        let total_indices: u32 = geo.face_index_ranges.iter().map(|r| r.index_count).sum();

        let (_, _, section) = build_bvh(&geo).unwrap();

        let leaf_indices: u32 = section.leaves.iter().map(|l| l.index_count).sum();
        assert_eq!(leaf_indices, total_indices, "leaf coverage mismatch");

        let mut seen = vec![0u8; geo.geometry.indices.len()];
        for leaf in &section.leaves {
            for slot in leaf.index_offset..leaf.index_offset + leaf.index_count {
                seen[slot as usize] += 1;
            }
        }
        for (slot, count) in seen.iter().enumerate() {
            assert_eq!(*count, 1, "index slot {slot} covered {count} times");
        }
    }

    #[test]
    fn leaf_aabbs_tightly_bound_geometry() {
        let geo = multi_face_geometry();
        let (_, _, section) = build_bvh(&geo).unwrap();

        for leaf in &section.leaves {
            let mut min = [f32::INFINITY; 3];
            let mut max = [f32::NEG_INFINITY; 3];
            for slot in leaf.index_offset..leaf.index_offset + leaf.index_count {
                let vertex_idx = geo.geometry.indices[slot as usize] as usize;
                let pos = geo.geometry.vertices[vertex_idx].position;
                for i in 0..3 {
                    min[i] = min[i].min(pos[i]);
                    max[i] = max[i].max(pos[i]);
                }
            }
            assert_eq!(leaf.aabb_min, min);
            assert_eq!(leaf.aabb_max, max);
        }
    }

    #[test]
    fn round_trip_through_format_crate() {
        let geo = multi_face_geometry();
        let (_, _, section) = build_bvh(&geo).unwrap();
        let bytes = section.to_bytes();
        let restored = BvhSection::from_bytes(&bytes).expect("round-trip should succeed");
        assert_eq!(section, restored);
    }

    /// Leaf slots of `section` whose node is flagged to cast no shadow.
    fn unshadowed_slots(section: &BvhSection) -> Vec<u32> {
        let mut slots: Vec<u32> = section
            .nodes
            .iter()
            .filter(|node| node.flags & BVH_NODE_FLAG_NO_SHADOW != 0)
            .map(|node| {
                assert_eq!(node.flags, BVH_NODE_FLAG_LEAF | BVH_NODE_FLAG_NO_SHADOW);
                node.left_child_or_leaf_index
            })
            .collect();
        slots.sort_unstable();
        slots
    }

    #[test]
    fn see_through_faces_stay_in_the_section_and_leave_the_bake_tree() {
        let opaque = multi_face_geometry();
        let (_, _, opaque_section) = build_bvh(&opaque).unwrap();
        let mut geo = multi_face_geometry();
        // Face 1: cell 0, bucket 0, indices 3..6.
        geo.see_through = vec![false, true, false, false];
        let (bvh, primitives, section) = build_bvh(&geo).unwrap();

        assert_eq!(section.leaves, opaque_section.leaves, "every face draws");
        assert!(unshadowed_slots(&opaque_section).is_empty());
        let flagged: Vec<u32> = unshadowed_slots(&section)
            .into_iter()
            .map(|slot| section.leaves[slot as usize].index_offset)
            .collect();
        assert_eq!(flagged, [3]);

        let mut held: Vec<u32> = primitives.iter().map(|prim| prim.index_offset).collect();
        held.sort_unstable();
        assert_eq!(held, [0, 6, 9]);
        let leaf_count = bvh
            .nodes
            .iter()
            .filter(|node| matches!(node, BvhNode::Leaf { .. }))
            .count();
        assert_eq!(leaf_count, 3, "the tree holds the occluders alone");
    }

    // A map of nothing but glass still draws, and a bake ray meets no tree.
    #[test]
    fn a_geometry_of_see_through_faces_alone_builds_an_empty_bake_tree() {
        let mut geo = multi_face_geometry();
        geo.see_through = vec![true; 4];
        let (bvh, primitives, section) = build_bvh(&geo).unwrap();
        assert_eq!(section.leaves.len(), 4);
        assert_eq!(unshadowed_slots(&section), [0, 1, 2, 3]);
        assert!(bvh.nodes.is_empty() && primitives.is_empty());
        assert!(crate::ray_traversal::segment_clear(
            &bvh,
            &primitives,
            &geo,
            glam::Vec3::new(0.2, 0.2, -1.0),
            glam::Vec3::new(0.2, 0.2, 1.0),
            crate::ray_traversal::AtSky::Blocked,
        ));
    }

    #[test]
    fn build_bvh_rejects_cell_id_at_or_above_limit() {
        let geo = make_geometry(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[(0, 3, MAX_CELL_ID_EXCLUSIVE, 0)],
            &[0, 1, 2],
        );
        match build_bvh(&geo) {
            Err(BvhBuildError::CellIdOutOfRange { cell_id, max }) => {
                assert_eq!(cell_id, MAX_CELL_ID_EXCLUSIVE);
                assert_eq!(max, MAX_CELL_ID_EXCLUSIVE);
            }
            Err(other) => panic!("unexpected BVH build error: {other}"),
            Ok(_) => panic!("expected CellIdOutOfRange error"),
        }
    }

    #[test]
    fn build_bvh_accepts_cell_id_just_below_limit() {
        let geo = make_geometry(
            &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
            &[(0, 3, MAX_CELL_ID_EXCLUSIVE - 1, 0)],
            &[0, 1, 2],
        );
        let (_, _, section) = build_bvh(&geo).expect("cell_id = limit - 1 must be accepted");
        assert_eq!(section.leaves[0].cell_id, MAX_CELL_ID_EXCLUSIVE - 1);
    }

    #[test]
    fn traverse_iterator_depth_limit_rejects_overdeep_tree() {
        let at_limit = skewed_bvh(MAX_BVH_TRAVERSE_ITERATOR_DEPTH);
        assert_eq!(bvh_max_depth(&at_limit), MAX_BVH_TRAVERSE_ITERATOR_DEPTH);
        validate_traverse_iterator_depth(&at_limit)
            .expect("a tree at the iterator's depth limit must be accepted");

        let over_limit = skewed_bvh(MAX_BVH_TRAVERSE_ITERATOR_DEPTH + 1);
        match validate_traverse_iterator_depth(&over_limit) {
            Err(BvhBuildError::TraverseIteratorDepthExceeded { depth, max }) => {
                assert_eq!(depth, MAX_BVH_TRAVERSE_ITERATOR_DEPTH + 1);
                assert_eq!(max, MAX_BVH_TRAVERSE_ITERATOR_DEPTH);
            }
            Ok(()) => panic!("expected traverse iterator depth validation to fail"),
            Err(other) => panic!("unexpected BVH build error: {other}"),
        }
    }

    #[test]
    fn empty_geometry_produces_empty_section() {
        let geo = GeometryResult {
            geometry: GeometrySection {
                vertices: Vec::new(),
                indices: Vec::new(),
                faces: Vec::new(),
            },
            texture_names: TextureNamesSection { names: Vec::new() },
            face_index_ranges: Vec::new(),
            face_ids: Vec::new(),
            see_through: Vec::new(),
            sky: Default::default(),
        };
        let (_, prims, section) = build_bvh(&geo).unwrap();
        assert!(prims.is_empty());
        assert!(section.nodes.is_empty());
        assert!(section.leaves.is_empty());
    }

    #[test]
    fn skip_index_past_subtree() {
        let geo = multi_face_geometry();
        let (_, _, section) = build_bvh(&geo).unwrap();

        let total = section.nodes.len() as u32;
        for (idx, node) in section.nodes.iter().enumerate() {
            assert!(
                node.skip_index > idx as u32,
                "node {idx} has skip_index {} <= current",
                node.skip_index
            );
            assert!(node.skip_index <= total, "node {idx} skip_index past end");
        }
    }

    fn multi_face_geometry() -> GeometryResult {
        // 4 faces · 3 material buckets · 2 cells; vertices spread for SAH.
        let positions = vec![
            [0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [10.0, 10.0, 10.0],
            [11.0, 10.0, 10.0],
            [10.0, 11.0, 10.0],
            [20.0, 0.0, 5.0],
            [21.0, 0.0, 5.0],
            [20.0, 1.0, 5.0],
            [0.0, 20.0, -5.0],
            [1.0, 20.0, -5.0],
            [0.0, 21.0, -5.0],
        ];
        let faces = vec![
            (0u32, 3u32, 0u32, 2u32), // cell 0, bucket 2
            (3u32, 3u32, 0u32, 0u32), // cell 0, bucket 0
            (6u32, 3u32, 1u32, 1u32), // cell 1, bucket 1
            (9u32, 3u32, 1u32, 0u32), // cell 1, bucket 0
        ];
        let indices: Vec<u32> = (0u32..12u32).collect();
        make_geometry(&positions, &faces, &indices)
    }

    /// Build a deliberately skewed tree because the production SAH builder
    /// normally keeps input geometry much shallower than the iterator limit.
    fn skewed_bvh(depth: usize) -> Bvh<f32, 3> {
        assert!(depth > 0, "a BVH root has depth one");

        fn push_chain(
            nodes: &mut Vec<BvhNode<f32, 3>>,
            depth: usize,
            parent_index: usize,
            aabb: Aabb<f32, 3>,
        ) -> usize {
            let node_index = nodes.len();
            nodes.push(BvhNode::Leaf {
                parent_index,
                shape_index: 0,
            });
            if depth == 1 {
                return node_index;
            }

            let child_l_index = push_chain(nodes, depth - 1, node_index, aabb);
            let child_r_index = nodes.len();
            nodes.push(BvhNode::Leaf {
                parent_index: node_index,
                shape_index: 0,
            });
            nodes[node_index] = BvhNode::Node {
                parent_index,
                child_l_index,
                child_l_aabb: aabb,
                child_r_index,
                child_r_aabb: aabb,
            };
            node_index
        }

        let aabb = Aabb::with_bounds(Point3::new(0.0, 0.0, 0.0), Point3::new(1.0, 1.0, 1.0));
        let mut nodes = Vec::new();
        assert_eq!(push_chain(&mut nodes, depth, 0, aabb), 0);
        Bvh { nodes }
    }
}
