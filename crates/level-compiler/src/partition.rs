// BSP tree construction and brush-side face extraction. Wires the
// brush-volume builder (`brush_bsp`), one-tier or with an occluder tier, into
// the world-face emitter (`face_extract`) and exposes the combined output,
// and the cell view of a two-tier tree (`cell_tree`), to downstream stages.
// See: context/lib/build_pipeline.md §PRL Compilation

pub(crate) mod brush_bsp;
mod bsp;
mod cell_hull;
mod cell_tree;
pub mod door_recognition;
mod face_extract;
mod manifold;
pub mod occluder_classify;
pub mod occluder_cluster;
pub(crate) mod region_polytope;
pub mod seam_splitter;
mod types;

pub use brush_bsp::{
    CAP_AXES, CAP_MIN_OPEN_SLICE_FRACTION, CAP_MIN_PIECE_FRACTION, CELL_CEILING_M, CellSizeCap,
    FREE_END_MIN_OPEN_PROBES, FREE_END_PROBE_DEPTHS_M, FREE_END_PROBE_FRACTIONS,
    FREE_END_PROBE_OFFSET_M, GRID_FIRST_MIN_OPEN_SLICE_FRACTION, GRID_FIRST_MIN_WIDTH_PITCHES,
    OccluderTier, RegionKey, SHADOW_PRISM_LENGTH_FACTOR, ShadowPrism, TierLeaf, TierRegions,
    TierRole, build_bsp_from_brushes, build_bsp_from_solid_brushes, build_bsp_with_occluder_tier,
    resolve_cell_pitch, shadow_prisms,
};
pub use bsp::find_leaf_for_point;
pub use cell_hull::{CellHull, HullPiece};
pub use cell_tree::{CellTree, InteriorPockets};
pub use door_recognition::{DoorSplitter, recognize_doors};
pub use face_extract::{
    CoplanarConflict, ExteriorSide, FaceExtractionResult, PocketScope, extract_faces,
    extract_pocket_faces,
};
pub use manifold::{
    MAX_SAMPLES as OPEN_EDGE_SAMPLE_CAP, OpenEdge, WatertightReport, check_watertight,
};
pub use seam_splitter::{SeamBrush, SeamCuts};
pub use types::*;

use crate::map_data::{BrushVolume, Face};
use anyhow::Result;

/// Partition world brushes into a one-tier BSP tree with structural
/// solid/empty leaf classification, then extract world faces from brush
/// sides, one per side fragment in each open leaf ([`extract_faces`]).
///
/// Coordinates are expected in engine space (Y-up); the Quake-to-engine
/// transform is applied at the parse boundary.
///
/// Extraction populates each empty leaf's `face_indices` in place, so the
/// returned `PartitionResult.tree` and `PartitionResult.faces` are co-owned:
/// a leaf's face index list points into the same `faces` vector.
pub fn partition(brush_volumes: &[BrushVolume]) -> Result<PartitionResult> {
    if brush_volumes.is_empty() {
        return Ok(empty_partition());
    }
    let mut tree = build_bsp_from_brushes(brush_volumes)?;
    let extracted = extract_faces(&mut tree, brush_volumes);
    Ok(with_faces(tree, extracted))
}

/// Partition world brushes into a two-tier BSP tree: `roles[i]` says how
/// brush `i` splits inside the occluder tier, or that it is see-through and
/// outside the tree, each of `prisms` splits the
/// tier regions it overlaps on its free end planes, each of `doors` splits the
/// tier leaf holding its doorway, `cap` divides tier leaves wider than
/// the cell-size cap, with the cell pitch also ranking its grid line ahead of
/// every other plane in a region wider than three pitches, and `seams` cuts
/// what is left where a level seam's brush ends inside it; `sections` lists
/// each occluding cluster section's members, which the occluder rank's score
/// counts as one unit per section. Faces come later, from the tree, its
/// exterior flood and the tier's pockets ([`pocket_faces`]); the tier record
/// groups the tree's leaves into cells.
pub fn partition_with_occluder_tier(
    brush_volumes: &[BrushVolume],
    roles: &[TierRole],
    sections: &[&[usize]],
    prisms: &[ShadowPrism],
    doors: &[DoorSplitter],
    cap: Option<&CellSizeCap<'_>>,
    seams: Option<&SeamCuts<'_>>,
) -> Result<(BspTree, OccluderTier)> {
    if brush_volumes.is_empty() {
        let tier = OccluderTier {
            node_is_tier: Vec::new(),
            leaves: Vec::new(),
            leaf_tier_leaf: Vec::new(),
            regions: TierRegions::default(),
        };
        return Ok((empty_partition().tree, tier));
    }
    build_bsp_with_occluder_tier(brush_volumes, roles, sections, prisms, doors, cap, seams)
}

/// World faces per (brush side, interior pocket) over `tree`, as `scope`
/// names its tier, pockets and exterior ([`extract_pocket_faces`]).
pub fn pocket_faces(
    mut tree: BspTree,
    brush_volumes: &[BrushVolume],
    scope: &PocketScope<'_>,
) -> PartitionResult {
    let extracted = extract_pocket_faces(&mut tree, brush_volumes, scope);
    with_faces(tree, extracted)
}

fn empty_partition() -> PartitionResult {
    PartitionResult {
        tree: BspTree {
            nodes: Vec::new(),
            leaves: Vec::new(),
        },
        faces: Vec::new(),
        exterior_sides: Vec::new(),
    }
}

fn with_faces(tree: BspTree, extracted: FaceExtractionResult) -> PartitionResult {
    let FaceExtractionResult {
        faces,
        coplanar_conflicts,
        exterior_sides,
    } = extracted;

    if !coplanar_conflicts.is_empty() {
        log::info!(
            "Coplanar dedup resolved {} brush-side conflict(s)",
            coplanar_conflicts.len()
        );
    }

    PartitionResult {
        tree,
        faces,
        exterior_sides,
    }
}

pub fn log_stats(tree: &BspTree, faces: &[Face]) {
    let solid_count = tree.leaves.iter().filter(|l| l.is_solid).count();
    let empty_count = tree.leaves.len() - solid_count;
    log::info!("BSP leaves: {solid_count} solid, {empty_count} empty");

    let max_depth = compute_max_depth(tree);
    let avg_faces: f64 = if tree.leaves.is_empty() {
        0.0
    } else {
        let total: usize = tree.leaves.iter().map(|l| l.face_indices.len()).sum();
        total as f64 / tree.leaves.len() as f64
    };

    log::info!("BSP nodes: {}", tree.nodes.len());
    log::info!("BSP leaves: {}", tree.leaves.len());
    log::info!("BSP max depth: {max_depth}");
    log::info!("Total faces (after brush-side extraction): {}", faces.len());
    log::info!("Average faces per leaf: {avg_faces:.1}");
}

fn compute_max_depth(tree: &BspTree) -> usize {
    if tree.nodes.is_empty() {
        return if tree.leaves.is_empty() { 0 } else { 1 };
    }

    fn depth_of(tree: &BspTree, child: &BspChild, current: usize) -> usize {
        match child {
            BspChild::Leaf(_) => current + 1,
            BspChild::Node(idx) => {
                let node = &tree.nodes[*idx];
                let front = depth_of(tree, &node.front, current + 1);
                let back = depth_of(tree, &node.back, current + 1);
                front.max(back)
            }
        }
    }

    let root = &tree.nodes[0];
    let front = depth_of(tree, &root.front, 1);
    let back = depth_of(tree, &root.back, 1);
    front.max(back)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map_data::{BrushPlane, BrushSide, BrushVolume, TextureProjection};
    use glam::DVec3;

    fn tex_projection() -> TextureProjection {
        TextureProjection::default()
    }

    /// Build an axis-aligned box brush with textured sides, suitable as a
    /// direct input to the brush-volume partition pipeline.
    fn box_brush(min: DVec3, max: DVec3) -> BrushVolume {
        let sides = vec![
            BrushSide {
                vertices: vec![
                    DVec3::new(max.x, min.y, min.z),
                    DVec3::new(max.x, min.y, max.z),
                    DVec3::new(max.x, max.y, max.z),
                    DVec3::new(max.x, max.y, min.z),
                ],
                normal: DVec3::X,
                distance: max.x,
                texture: "test".to_string(),
                tex_projection: tex_projection(),
            },
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, min.z),
                    DVec3::new(min.x, max.y, min.z),
                    DVec3::new(min.x, max.y, max.z),
                    DVec3::new(min.x, min.y, max.z),
                ],
                normal: DVec3::NEG_X,
                distance: -min.x,
                texture: "test".to_string(),
                tex_projection: tex_projection(),
            },
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, max.y, min.z),
                    DVec3::new(max.x, max.y, min.z),
                    DVec3::new(max.x, max.y, max.z),
                    DVec3::new(min.x, max.y, max.z),
                ],
                normal: DVec3::Y,
                distance: max.y,
                texture: "test".to_string(),
                tex_projection: tex_projection(),
            },
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, min.z),
                    DVec3::new(min.x, min.y, max.z),
                    DVec3::new(max.x, min.y, max.z),
                    DVec3::new(max.x, min.y, min.z),
                ],
                normal: DVec3::NEG_Y,
                distance: -min.y,
                texture: "test".to_string(),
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
                texture: "test".to_string(),
                tex_projection: tex_projection(),
            },
            BrushSide {
                vertices: vec![
                    DVec3::new(min.x, min.y, min.z),
                    DVec3::new(max.x, min.y, min.z),
                    DVec3::new(max.x, max.y, min.z),
                    DVec3::new(min.x, max.y, min.z),
                ],
                normal: DVec3::NEG_Z,
                distance: -min.z,
                texture: "test".to_string(),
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

    /// Build a hollow room from 6 wall brushes (floor, ceiling, 4 walls).
    fn hollow_room(min: DVec3, max: DVec3, wall: f64) -> Vec<BrushVolume> {
        vec![
            box_brush(
                DVec3::new(min.x, min.y, min.z),
                DVec3::new(max.x, min.y + wall, max.z),
            ),
            box_brush(
                DVec3::new(min.x, max.y - wall, min.z),
                DVec3::new(max.x, max.y, max.z),
            ),
            box_brush(
                DVec3::new(min.x, min.y, min.z),
                DVec3::new(min.x + wall, max.y, max.z),
            ),
            box_brush(
                DVec3::new(max.x - wall, min.y, min.z),
                DVec3::new(max.x, max.y, max.z),
            ),
            box_brush(
                DVec3::new(min.x, min.y, min.z),
                DVec3::new(max.x, max.y, min.z + wall),
            ),
            box_brush(
                DVec3::new(min.x, min.y, max.z - wall),
                DVec3::new(max.x, max.y, max.z),
            ),
        ]
    }

    #[test]
    fn single_brush_produces_leaves() {
        let brushes = vec![box_brush(DVec3::ZERO, DVec3::new(64.0, 64.0, 64.0))];
        let result = partition(&brushes).expect("partition should succeed");

        assert!(!result.tree.leaves.is_empty(), "should produce leaves");
        assert!(!result.faces.is_empty());
    }

    #[test]
    fn two_disjoint_brushes_produce_multiple_leaves() {
        let brushes = vec![
            box_brush(DVec3::ZERO, DVec3::new(64.0, 64.0, 64.0)),
            box_brush(
                DVec3::new(1000.0, 1000.0, 1000.0),
                DVec3::new(1064.0, 1064.0, 1064.0),
            ),
        ];

        let result = partition(&brushes).expect("partition should succeed");

        assert!(
            result.tree.leaves.len() >= 2,
            "two distant brushes should produce at least 2 leaves, got {}",
            result.tree.leaves.len()
        );
    }

    #[test]
    fn empty_input_produces_empty_output() {
        let result = partition(&[]).expect("empty partition should succeed");
        assert!(result.tree.nodes.is_empty());
        assert!(result.tree.leaves.is_empty());
        assert!(result.faces.is_empty());
    }

    #[test]
    fn every_face_maps_to_exactly_one_leaf() {
        let brushes = vec![
            box_brush(DVec3::ZERO, DVec3::new(64.0, 64.0, 64.0)),
            box_brush(DVec3::new(200.0, 0.0, 0.0), DVec3::new(264.0, 64.0, 64.0)),
            box_brush(DVec3::new(0.0, 200.0, 0.0), DVec3::new(64.0, 264.0, 64.0)),
        ];

        let result = partition(&brushes).expect("partition should succeed");

        let mut face_leaf_count = vec![0usize; result.faces.len()];
        for leaf in &result.tree.leaves {
            for &fi in &leaf.face_indices {
                face_leaf_count[fi] += 1;
            }
        }
        for (i, count) in face_leaf_count.iter().enumerate() {
            assert_eq!(*count, 1, "face {i} appears in {count} leaves (expected 1)");
        }
    }

    #[test]
    fn leaf_bounds_are_valid() {
        let brushes = vec![box_brush(DVec3::ZERO, DVec3::new(64.0, 64.0, 64.0))];
        let result = partition(&brushes).expect("partition should succeed");

        for leaf in &result.tree.leaves {
            let b = &leaf.bounds;
            assert!(b.min.x <= b.max.x);
            assert!(b.min.y <= b.max.y);
            assert!(b.min.z <= b.max.z);
            assert!(b.min.x.is_finite());
            assert!(b.max.x.is_finite());
        }
    }

    /// Two box rooms connected by a corridor. Partition should produce both
    /// solid and empty leaves, and the face extraction should emit geometry
    /// bounding the air spaces.
    #[test]
    fn two_room_map_produces_solid_and_empty_leaves() {
        let wall = 16.0;

        let mut brushes = hollow_room(DVec3::ZERO, DVec3::splat(128.0), wall);

        brushes.extend(hollow_room(
            DVec3::new(112.0, 0.0, 40.0),
            DVec3::new(272.0, 128.0, 88.0),
            wall,
        ));

        brushes.extend(hollow_room(
            DVec3::new(256.0, 0.0, 0.0),
            DVec3::new(384.0, 128.0, 128.0),
            wall,
        ));

        let result = partition(&brushes).expect("two-room partition should succeed");

        let empty_count = result.tree.leaves.iter().filter(|l| !l.is_solid).count();
        let solid_count = result.tree.leaves.len() - empty_count;

        assert!(
            empty_count >= 2,
            "two-room map should produce at least 2 empty leaves, got {empty_count}"
        );
        assert!(
            solid_count >= 1,
            "two-room map should produce at least 1 solid leaf, got {solid_count}"
        );
    }
}
