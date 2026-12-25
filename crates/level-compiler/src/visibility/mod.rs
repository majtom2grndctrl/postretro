// Visibility encoding: BSP node/leaf sections and exterior leaf culling.
// See: context/lib/build_pipeline.md §PRL

use std::collections::{HashSet, VecDeque};

use crate::partition::{self, BspChild, BspTree};
use crate::portals::Portal;
use glam::DVec3;
use postretro_level_format::bsp::{
    BspLeafRecord, BspLeavesSection, BspNodeRecord, BspNodesSection,
};

/// Narrow a compile-time `DVec3` to the `[f32; 3]` layout used in the PRL file
/// format. Called at the compiler's output boundary only — internal geometry
/// stays in double precision.
#[inline]
fn dvec3_to_f32_array(v: DVec3) -> [f32; 3] {
    [v.x as f32, v.y as f32, v.z as f32]
}

/// Computed visibility data from the compiler's visibility pass.
pub struct VisibilityResult {
    pub nodes_section: BspNodesSection,
    pub leaves_section: BspLeavesSection,
    /// Non-solid leaves of the tree given to `encode_vis` (cells, when the
    /// pipeline passes the cell view).
    pub empty_leaf_count: usize,
}

/// Identify BSP leaves reachable from outside the sealed map volume.
///
/// Mirrors Doom 3 dmap's exterior flood-fill: probe a point just outside the
/// map's AABB to find a void seed leaf, then BFS through the portal graph to
/// every leaf reachable from that seed. Reachable leaves represent open space
/// the player can never legitimately occupy, and their geometry (the back of
/// brush exterior faces) is culled from the packed output.
///
/// Returns an empty set if the probe lands in a solid leaf (brush touches the
/// boundary), so culling becomes a no-op and ambiguous boundary maps keep their
/// geometry.
pub fn find_exterior_leaves(tree: &BspTree, portals: &[Portal]) -> HashSet<usize> {
    flood_exterior(tree, portals, FloodLog::Report)
}

/// `find_exterior_leaves` without its log lines, for a pass whose leak
/// status is not the build's: the occluder classifier's first-pass tree.
pub fn find_exterior_leaves_quietly(tree: &BspTree, portals: &[Portal]) -> HashSet<usize> {
    flood_exterior(tree, portals, FloodLog::Quiet)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FloodLog {
    Report,
    Quiet,
}

/// Where the exterior flood starts: the leaf holding a point one unit past
/// the maximum corner of every leaf's bounds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExteriorProbe {
    /// No leaf carries bounds: nothing to flood.
    NoBounds,
    /// The probe lands in a solid leaf, so the outside cannot be told.
    Solid,
    /// The empty leaf the flood starts from.
    Empty(usize),
}

/// The exterior flood's start, shared by the build's exterior set and the
/// leak test so both read the same outside.
pub fn exterior_probe(tree: &BspTree) -> ExteriorProbe {
    let Some(probe) = exterior_probe_point(tree) else {
        return ExteriorProbe::NoBounds;
    };
    let seed = partition::find_leaf_for_point(tree, probe);
    if tree.leaves[seed].is_solid {
        ExteriorProbe::Solid
    } else {
        ExteriorProbe::Empty(seed)
    }
}

/// The point the flood starts from, `None` when no leaf carries bounds.
fn exterior_probe_point(tree: &BspTree) -> Option<DVec3> {
    // Compute AABB over all leaf bounds. Skip faceless leaves whose bounds are
    // still the empty sentinel (min=+INF, max=-INF) so they don't poison the
    // extent.
    let mut map_max = DVec3::splat(f64::NEG_INFINITY);
    let mut had_bounds = false;
    for leaf in &tree.leaves {
        let b = &leaf.bounds;
        if !b.is_valid() {
            continue;
        }
        map_max = map_max.max(b.max);
        had_bounds = true;
    }

    // Probe one unit outside the AABB's maximum corner. Any point outside the
    // sealed volume lands in the exterior region.
    had_bounds.then(|| map_max + DVec3::splat(1.0))
}

/// Every empty leaf the outside reaches over `portals`, with the step each
/// took toward the probe: the void flood the leak test reads. It is computed
/// apart from the build's exterior set, so a change to which leaves a build
/// treats as exterior cannot hide a leak (`build_pipeline.md` §Read
/// surface).
#[derive(Debug, Clone)]
pub struct VoidReach {
    probe: ExteriorProbe,
    /// The point the probe tested, in the leaf the flood starts from.
    probe_point: Option<DVec3>,
    /// For each leaf the flood reached, its distance in portals from the
    /// probe leaf, and the neighbour one portal nearer with the centre of
    /// the portal between them; the probe leaf holds no step.
    reached: Vec<Option<(usize, Option<VoidStep>)>>,
}

/// One portal crossed toward the outside.
#[derive(Debug, Clone, Copy)]
struct VoidStep {
    toward: usize,
    centre: DVec3,
}

impl VoidReach {
    pub fn probe(&self) -> ExteriorProbe {
        self.probe
    }

    /// The point outside the map the flood starts from, `None` with no leaf.
    pub fn probe_point(&self) -> Option<DVec3> {
        self.probe_point
    }

    /// The flood's portal count from the probe to `leaf`, `None` when it
    /// does not reach it.
    pub fn depth(&self, leaf: usize) -> Option<usize> {
        self.reached
            .get(leaf)
            .copied()
            .flatten()
            .map(|(depth, _)| depth)
    }

    /// The centres of the portals a shortest chain of empty leaves crosses
    /// from `leaf` to the probe leaf, nearest `leaf` first; empty when the
    /// flood does not reach it.
    pub fn path_out(&self, leaf: usize) -> Vec<DVec3> {
        let mut path = Vec::new();
        let mut at = leaf;
        while let Some(Some((_, Some(step)))) = self.reached.get(at) {
            path.push(step.centre);
            at = step.toward;
        }
        path
    }
}

/// Flood the outside over `portals` from the shared probe, breadth first,
/// keeping each reached leaf's step toward it.
pub fn void_reach(tree: &BspTree, portals: &[Portal]) -> VoidReach {
    let probe = exterior_probe(tree);
    let probe_point = exterior_probe_point(tree);
    let mut reached: Vec<Option<(usize, Option<VoidStep>)>> = vec![None; tree.leaves.len()];
    let ExteriorProbe::Empty(seed) = probe else {
        return VoidReach {
            probe,
            probe_point,
            reached,
        };
    };
    // Adjacency in portal order, so the first parent a leaf takes is
    // deterministic.
    let mut adjacency: Vec<Vec<(usize, usize)>> = vec![Vec::new(); tree.leaves.len()];
    for (index, portal) in portals.iter().enumerate() {
        adjacency[portal.front_leaf].push((portal.back_leaf, index));
        adjacency[portal.back_leaf].push((portal.front_leaf, index));
    }
    reached[seed] = Some((0, None));
    let mut queue = VecDeque::from([seed]);
    while let Some(leaf) = queue.pop_front() {
        let depth = reached[leaf].map_or(0, |(depth, _)| depth);
        for &(neighbour, portal) in &adjacency[leaf] {
            if tree.leaves[neighbour].is_solid || reached[neighbour].is_some() {
                continue;
            }
            reached[neighbour] = Some((
                depth + 1,
                Some(VoidStep {
                    toward: leaf,
                    centre: polygon_centre(&portals[portal].polygon),
                }),
            ));
            queue.push_back(neighbour);
        }
    }
    VoidReach {
        probe,
        probe_point,
        reached,
    }
}

/// A convex portal polygon's area centroid, so a vertex left on an edge by
/// clipping does not pull it off centre; the vertex mean for a polygon with
/// no area, and the origin for an empty one.
fn polygon_centre(polygon: &[DVec3]) -> DVec3 {
    let Some(&first) = polygon.first() else {
        return DVec3::ZERO;
    };
    let mean = polygon.iter().copied().sum::<DVec3>() / polygon.len() as f64;
    let mut weighted = DVec3::ZERO;
    let mut total = 0.0;
    for pair in polygon[1..].windows(2) {
        let area = (pair[0] - first).cross(pair[1] - first).length();
        weighted += (first + pair[0] + pair[1]) / 3.0 * area;
        total += area;
    }
    if total > f64::EPSILON {
        weighted / total
    } else {
        mean
    }
}

fn flood_exterior(tree: &BspTree, portals: &[Portal], log_mode: FloodLog) -> HashSet<usize> {
    let seed = match exterior_probe(tree) {
        ExteriorProbe::NoBounds => return HashSet::new(),
        ExteriorProbe::Empty(seed) => seed,
        ExteriorProbe::Solid => {
            if log_mode == FloodLog::Quiet {
                return HashSet::new();
            }
            log::warn!(
                "Exterior probe landed in a solid leaf — exterior culling is disabled for this \
                 compile (no leaves classified as exterior, all geometry treated as interior). \
                 The map likely has a boundary leak: a brush touches or extends past the outer \
                 AABB so the void seed point falls inside solid space."
            );
            return HashSet::new();
        }
    };

    // Adjacency: for each leaf index, list of neighbor leaves via portals.
    let mut adjacency: Vec<Vec<usize>> = vec![Vec::new(); tree.leaves.len()];
    for portal in portals {
        adjacency[portal.front_leaf].push(portal.back_leaf);
        adjacency[portal.back_leaf].push(portal.front_leaf);
    }

    let mut exterior: HashSet<usize> = HashSet::new();
    let mut queue: VecDeque<usize> = VecDeque::new();
    exterior.insert(seed);
    queue.push_back(seed);

    while let Some(leaf_idx) = queue.pop_front() {
        for &neighbor in &adjacency[leaf_idx] {
            if tree.leaves[neighbor].is_solid {
                continue;
            }
            if exterior.insert(neighbor) {
                queue.push_back(neighbor);
            }
        }
    }

    if log_mode == FloodLog::Quiet {
        return exterior;
    }
    let exterior_count = exterior.len();
    if log::log_enabled!(log::Level::Info) {
        let interior_empty_count = tree
            .leaves
            .iter()
            .enumerate()
            .filter(|(idx, leaf)| !leaf.is_solid && !exterior.contains(idx))
            .count();

        log::info!(
            "Exterior flood-fill: {exterior_count} exterior leaves, {interior_empty_count} interior empty leaves"
        );
    }

    if exterior_count > 0 {
        let interior_empty_count = tree
            .leaves
            .iter()
            .enumerate()
            .filter(|(idx, leaf)| !leaf.is_solid && !exterior.contains(idx))
            .count();
        if interior_empty_count == 0 {
            log::warn!(
                "No interior empty leaves remain after exterior culling — map may be unsealed or have a leak"
            );
        }
    }

    exterior
}

/// Encode the BSP node and leaf sections for the PRL file; no portal section
/// is built here.
///
/// In the pipeline `tree` is the cell view, so the encoded "leaves" are cell
/// records. Zeroes face counts for any leaf in `exterior_leaves` so exterior
/// geometry is dropped in lockstep with the geometry section.
pub fn encode_vis(tree: &BspTree, exterior_leaves: &HashSet<usize>) -> VisibilityResult {
    let nodes_section = encode_nodes(tree);
    let (leaves_section, empty_leaf_count) = encode_leaves(tree, exterior_leaves);

    VisibilityResult {
        nodes_section,
        leaves_section,
        empty_leaf_count,
    }
}

/// Encode BSP interior nodes into the flat node array.
fn encode_nodes(tree: &BspTree) -> BspNodesSection {
    let nodes = tree
        .nodes
        .iter()
        .map(|n| {
            let front = match &n.front {
                BspChild::Node(idx) => *idx as i32,
                BspChild::Leaf(idx) => -1 - (*idx as i32),
            };
            let back = match &n.back {
                BspChild::Node(idx) => *idx as i32,
                BspChild::Leaf(idx) => -1 - (*idx as i32),
            };
            BspNodeRecord {
                plane_normal: dvec3_to_f32_array(n.plane_normal),
                plane_distance: n.plane_distance as f32,
                front,
                back,
            }
        })
        .collect();

    BspNodesSection { nodes }
}

/// Encode BSP leaves into the PRL leaves section. In the pipeline the tree is
/// the cell view, so each "leaf" here is a cell.
///
/// Faces are ordered by leaf in the geometry section (all faces for leaf 0
/// first, then leaf 1, etc.; in the pipeline, cell 0 first, then cell 1).
/// `face_start` / `face_count` index into that ordering.
/// Only empty leaves contribute faces; solid leaves get face_start=0, face_count=0.
fn encode_leaves(tree: &BspTree, exterior_leaves: &HashSet<usize>) -> (BspLeavesSection, usize) {
    let mut leaf_records: Vec<BspLeafRecord> = Vec::with_capacity(tree.leaves.len());
    let mut empty_leaf_count = 0usize;

    // Face cursor tracks the face_start for each empty leaf in the geometry
    // section's leaf-ordered face list.
    let mut face_cursor: u32 = 0;

    for (leaf_idx, leaf) in tree.leaves.iter().enumerate() {
        // `leaf_idx` is a cell index when `tree` is the cell view.
        let b = &leaf.bounds;

        if leaf.is_solid {
            leaf_records.push(BspLeafRecord {
                face_start: 0,
                face_count: 0,
                bounds_min: dvec3_to_f32_array(b.min),
                bounds_max: dvec3_to_f32_array(b.max),
                is_solid: 1,
            });
            continue;
        }

        empty_leaf_count += 1;

        // Exterior leaves are retained in the section so BSP child indices
        // stay valid, but carry zero faces so no geometry references them.
        // Must stay in lockstep with the exterior filter in
        // `geometry::build_leaf_ordered_faces`.
        let face_count = if exterior_leaves.contains(&leaf_idx) {
            0u32
        } else {
            leaf.face_indices.len() as u32
        };

        leaf_records.push(BspLeafRecord {
            face_start: face_cursor,
            face_count,
            bounds_min: dvec3_to_f32_array(b.min),
            bounds_max: dvec3_to_f32_array(b.max),
            is_solid: 0,
        });

        face_cursor += face_count;
    }

    (
        BspLeavesSection {
            leaves: leaf_records,
        },
        empty_leaf_count,
    )
}

/// Log visibility statistics.
pub fn log_stats(result: &VisibilityResult, portal_count: usize) {
    log::info!(
        "Visibility: {} non-solid cells, {} portals",
        result.empty_leaf_count,
        portal_count,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::partition::{Aabb, BspChild, BspLeaf, BspNode, BspTree};
    use crate::portals::Portal;
    use glam::DVec3;

    fn make_tree(leaves: Vec<(Vec<usize>, bool)>) -> BspTree {
        let bsp_leaves: Vec<BspLeaf> = leaves
            .into_iter()
            .map(|(face_indices, is_solid)| BspLeaf {
                face_indices,
                bounds: Aabb {
                    min: DVec3::ZERO,
                    max: DVec3::splat(64.0),
                },
                is_solid,
                defining_planes: Vec::new(),
            })
            .collect();

        BspTree {
            nodes: Vec::new(),
            leaves: bsp_leaves,
        }
    }

    fn encode_vis_for_test(tree: &BspTree) -> VisibilityResult {
        let exterior = HashSet::new();
        encode_vis(tree, &exterior)
    }

    #[test]
    fn empty_tree_produces_empty_vis() {
        let tree = BspTree {
            nodes: Vec::new(),
            leaves: Vec::new(),
        };
        let result = encode_vis_for_test(&tree);
        assert_eq!(result.empty_leaf_count, 0);
        assert!(result.leaves_section.leaves.is_empty());
    }

    #[test]
    fn all_solid_leaves_produce_no_empty_leaf_count() {
        let tree = make_tree(vec![(vec![0], true), (vec![1], true)]);
        let result = encode_vis_for_test(&tree);
        assert_eq!(result.empty_leaf_count, 0);
        assert_eq!(result.leaves_section.leaves.len(), 2);
        for leaf in &result.leaves_section.leaves {
            assert_eq!(leaf.is_solid, 1);
        }
    }

    #[test]
    fn single_empty_leaf_encoded_correctly() {
        let tree = make_tree(vec![(vec![0, 1], false)]);

        let result = encode_vis_for_test(&tree);
        assert_eq!(result.empty_leaf_count, 1);
        assert_eq!(result.leaves_section.leaves.len(), 1);
        assert_eq!(result.leaves_section.leaves[0].face_start, 0);
        assert_eq!(result.leaves_section.leaves[0].face_count, 2);
    }

    #[test]
    fn bsp_nodes_section_round_trips() {
        let tree = make_tree(vec![(vec![0], false), (vec![1], false), (vec![2], false)]);

        let result = encode_vis_for_test(&tree);
        let bytes = result.nodes_section.to_bytes();
        let restored = BspNodesSection::from_bytes(&bytes).unwrap();
        assert_eq!(result.nodes_section, restored);
    }

    #[test]
    fn bsp_leaves_section_round_trips() {
        let tree = make_tree(vec![(vec![0], false), (vec![1], false), (vec![2], false)]);

        let result = encode_vis_for_test(&tree);
        let bytes = result.leaves_section.to_bytes();
        let restored = BspLeavesSection::from_bytes(&bytes).unwrap();
        assert_eq!(result.leaves_section, restored);
    }

    // -- Exterior leaf culling --

    /// Build a BSP tree with a single splitting plane on X=0. The front child
    /// is the "interior" leaf and the back child is the "exterior" void leaf.
    /// Leaf bounds are set so the combined AABB max corner is strictly inside
    /// the void leaf's half-space, so `find_exterior_leaves` probes the back
    /// leaf. A pair of portals models the sealed/unsealed topology.
    fn two_leaf_tree(interior_solid: bool, exterior_solid: bool) -> BspTree {
        // interior leaf (index 0) occupies -10..0 in X, the "inside" of the map.
        // exterior leaf (index 1) occupies 0..10 in X, the void.
        // The probe lands at max + (1,1,1) = (11, 11, 11), which is strictly
        // on the positive X side of the plane, so find_leaf_for_point walks
        // to the exterior child.
        let interior = BspLeaf {
            face_indices: vec![0],
            bounds: Aabb {
                min: DVec3::new(-10.0, 0.0, 0.0),
                max: DVec3::new(0.0, 10.0, 10.0),
            },
            is_solid: interior_solid,
            defining_planes: Vec::new(),
        };
        let exterior = BspLeaf {
            face_indices: vec![],
            bounds: Aabb {
                min: DVec3::new(0.0, 0.0, 0.0),
                max: DVec3::new(10.0, 10.0, 10.0),
            },
            is_solid: exterior_solid,
            defining_planes: Vec::new(),
        };

        let root = BspNode {
            plane_normal: DVec3::X,
            plane_distance: 0.0,
            // Back of plane (negative X) is interior leaf; front of plane is
            // exterior leaf. The probe at +11 X lands in the exterior leaf.
            front: BspChild::Leaf(1),
            back: BspChild::Leaf(0),
            parent: None,
        };

        BspTree {
            nodes: vec![root],
            leaves: vec![interior, exterior],
        }
    }

    #[test]
    fn find_exterior_leaves_normal_sealed_map_classifies_void_leaf() {
        let tree = two_leaf_tree(false, false);
        // No portals: interior is sealed off from exterior. Only the void
        // seed leaf itself should be marked exterior.
        let portals: Vec<Portal> = Vec::new();
        let exterior = find_exterior_leaves(&tree, &portals);
        assert_eq!(exterior.len(), 1);
        assert!(exterior.contains(&1), "exterior void leaf should be marked");
        assert!(
            !exterior.contains(&0),
            "sealed interior leaf should not be marked exterior"
        );
    }

    #[test]
    fn find_exterior_leaves_flood_fills_through_portals() {
        // A portal connecting the interior and exterior leaves means the
        // interior is not sealed: the flood-fill reaches it from the void.
        let tree = two_leaf_tree(false, false);
        let leak_portal = Portal {
            polygon: Vec::new(),
            front_leaf: 1,
            back_leaf: 0,
        };
        let exterior = find_exterior_leaves(&tree, &[leak_portal]);
        assert_eq!(exterior.len(), 2);
        assert!(exterior.contains(&0));
        assert!(exterior.contains(&1));
    }

    #[test]
    fn find_exterior_leaves_solid_seed_guard_returns_empty_set() {
        // The probe lands in a solid leaf (brush touches the map boundary).
        // Culling is skipped; the returned set is empty and the compiler keeps
        // all geometry unchanged.
        let tree = two_leaf_tree(false, true);
        let exterior = find_exterior_leaves(&tree, &[]);
        assert!(
            exterior.is_empty(),
            "solid seed guard should return empty set, got {exterior:?}"
        );
    }

    #[test]
    fn find_exterior_leaves_zero_portal_edge_case() {
        // With no portals at all, BFS from the seed cannot spread. Only the
        // seed itself is classified exterior.
        let tree = two_leaf_tree(false, false);
        let exterior = find_exterior_leaves(&tree, &[]);
        assert_eq!(exterior.len(), 1);
        assert!(exterior.contains(&1));
    }

    #[test]
    fn find_exterior_leaves_empty_tree_returns_empty() {
        let tree = BspTree {
            nodes: Vec::new(),
            leaves: Vec::new(),
        };
        let exterior = find_exterior_leaves(&tree, &[]);
        assert!(exterior.is_empty());
    }

    #[test]
    fn exterior_leaves_get_zero_face_count_in_encoded_section() {
        // Verify acceptance criterion 6: BspLeafRecord.face_count == 0 for
        // every exterior leaf in the packed output.
        let tree = two_leaf_tree(false, false);
        let mut exterior = HashSet::new();
        exterior.insert(1usize);

        // Give the exterior leaf a face index to prove it gets zeroed out.
        let mut tree = tree;
        tree.leaves[1].face_indices = vec![42];

        let result = encode_vis(&tree, &exterior);
        assert_eq!(result.leaves_section.leaves.len(), 2);
        let ext_record = &result.leaves_section.leaves[1];
        assert_eq!(
            ext_record.face_count, 0,
            "exterior leaf should carry zero faces regardless of BSP face_indices"
        );
        // Interior leaf keeps its one face.
        assert_eq!(result.leaves_section.leaves[0].face_count, 1);
    }

    // -- Full-pipeline sealed box diagnostic --

    /// Construct a BrushVolume for an axis-aligned box with textured sides
    /// populated — required inputs for the brush-volume partition pipeline.
    fn box_volume(min: DVec3, max: DVec3) -> crate::map_data::BrushVolume {
        use crate::map_data::{BrushPlane, BrushSide, BrushVolume, TextureProjection};
        let tex = "test".to_string();
        let projection = TextureProjection::default();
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
                texture: tex.clone(),
                tex_projection: projection.clone(),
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
                texture: tex.clone(),
                tex_projection: projection.clone(),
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
                texture: tex.clone(),
                tex_projection: projection.clone(),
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
                texture: tex.clone(),
                tex_projection: projection.clone(),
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
                tex_projection: projection.clone(),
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
                texture: tex,
                tex_projection: projection,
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

    fn wedge_volume(min: DVec3, max: DVec3, half: WedgeHalf) -> crate::map_data::BrushVolume {
        use crate::map_data::{BrushPlane, BrushSide, BrushVolume, TextureProjection};

        debug_assert!(((max.x - min.x) - (max.z - min.z)).abs() < 1e-9);

        let tex = "test".to_string();
        let projection = TextureProjection::default();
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection,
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection.clone(),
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
                        tex_projection: projection,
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

    /// Build a sealed room as six wall slabs around an interior air pocket.
    /// Outer extent: -60..60 on each axis. Interior air: -50..50 on each axis.
    /// Wall thickness: 10.
    fn sealed_box() -> Vec<crate::map_data::BrushVolume> {
        let wall_slabs = [
            // -X wall
            (
                DVec3::new(-60.0, -60.0, -60.0),
                DVec3::new(-50.0, 60.0, 60.0),
            ),
            // +X wall
            (DVec3::new(50.0, -60.0, -60.0), DVec3::new(60.0, 60.0, 60.0)),
            // -Y wall (floor)
            (
                DVec3::new(-60.0, -60.0, -60.0),
                DVec3::new(60.0, -50.0, 60.0),
            ),
            // +Y wall (ceiling)
            (DVec3::new(-60.0, 50.0, -60.0), DVec3::new(60.0, 60.0, 60.0)),
            // -Z wall
            (
                DVec3::new(-60.0, -60.0, -60.0),
                DVec3::new(60.0, 60.0, -50.0),
            ),
            // +Z wall
            (DVec3::new(-60.0, -60.0, 50.0), DVec3::new(60.0, 60.0, 60.0)),
        ];

        let mut brushes = Vec::new();
        for (min, max) in wall_slabs {
            brushes.push(box_volume(min, max));
        }
        brushes
    }

    fn sealed_box_with_wedge_ceiling() -> Vec<crate::map_data::BrushVolume> {
        let ceiling_min = DVec3::new(-60.0, 50.0, -60.0);
        let ceiling_max = DVec3::new(60.0, 60.0, 60.0);
        vec![
            box_volume(
                DVec3::new(-60.0, -60.0, -60.0),
                DVec3::new(-50.0, 60.0, 60.0),
            ),
            box_volume(DVec3::new(50.0, -60.0, -60.0), DVec3::new(60.0, 60.0, 60.0)),
            box_volume(
                DVec3::new(-60.0, -60.0, -60.0),
                DVec3::new(60.0, -50.0, 60.0),
            ),
            box_volume(
                DVec3::new(-60.0, -60.0, -60.0),
                DVec3::new(60.0, 60.0, -50.0),
            ),
            box_volume(DVec3::new(-60.0, -60.0, 50.0), DVec3::new(60.0, 60.0, 60.0)),
            wedge_volume(ceiling_min, ceiling_max, WedgeHalf::XLessEqualZ),
            wedge_volume(ceiling_min, ceiling_max, WedgeHalf::XGreaterEqualZ),
        ]
    }

    #[test]
    fn sealed_box_center_point_is_not_classified_exterior() {
        // Sealed-box invariant under brush-volume construction: a hand-crafted
        // box of six wall brushes around an interior air pocket must classify
        // its centre point as interior, not exterior. Solidity is structural,
        // so this exercises the full path — partition, portal generation,
        // exterior flood-fill — without any post-hoc filtering.
        let brushes = sealed_box();

        let result =
            crate::partition::partition(&brushes).expect("partition should succeed on sealed box");
        let generated_portals = crate::portals::generate_portals(&result.tree);
        let exterior = find_exterior_leaves(&result.tree, &generated_portals);

        let center_leaf = crate::partition::find_leaf_for_point(&result.tree, DVec3::ZERO);

        assert!(
            !exterior.contains(&center_leaf),
            "center point (0,0,0) of a sealed box was classified as exterior. \
             Leaf index: {center_leaf}, total leaves: {}, exterior: {}, portals: {}. \
             A sealed shell should never leak from outside-the-map into the air pocket.",
            result.tree.leaves.len(),
            exterior.len(),
            generated_portals.len(),
        );
    }

    #[test]
    fn sealed_box_with_wedge_ceiling_keeps_interior_leaves_interior() {
        let brushes = sealed_box_with_wedge_ceiling();

        let result = crate::partition::partition(&brushes)
            .expect("partition should succeed on sealed box with wedge ceiling");
        let generated_portals = crate::portals::generate_portals(&result.tree);
        let exterior = find_exterior_leaves(&result.tree, &generated_portals);

        for point in [
            DVec3::ZERO,
            DVec3::new(-25.0, 0.0, -25.0),
            DVec3::new(25.0, 0.0, 25.0),
            DVec3::new(0.0, 40.0, 0.0),
        ] {
            let leaf = crate::partition::find_leaf_for_point(&result.tree, point);
            assert!(
                !result.tree.leaves[leaf].is_solid,
                "interior sample point {point:?} should resolve to empty room space"
            );
            assert!(
                !exterior.contains(&leaf),
                "interior sample point {point:?} leaked to exterior leaf {leaf}"
            );
        }
    }

    #[test]
    fn exterior_leaf_face_ranges_stay_in_lockstep_with_geometry_filter() {
        // Integration check for acceptance criterion 7: BspLeavesSection face
        // ranges and what the geometry pipeline would produce agree when the
        // exterior set is threaded through both.
        //
        // Two interior leaves and one exterior leaf. The exterior leaf sits
        // between them in the tree; its faces should not consume any space in
        // the face cursor, so the third leaf's face_start equals the first
        // leaf's face_count.
        let tree = BspTree {
            nodes: Vec::new(),
            leaves: vec![
                BspLeaf {
                    face_indices: vec![0, 1],
                    bounds: Aabb {
                        min: DVec3::ZERO,
                        max: DVec3::splat(10.0),
                    },
                    is_solid: false,
                    defining_planes: Vec::new(),
                },
                BspLeaf {
                    face_indices: vec![2, 3],
                    bounds: Aabb {
                        min: DVec3::ZERO,
                        max: DVec3::splat(10.0),
                    },
                    is_solid: false,
                    defining_planes: Vec::new(),
                },
                BspLeaf {
                    face_indices: vec![4, 5],
                    bounds: Aabb {
                        min: DVec3::ZERO,
                        max: DVec3::splat(10.0),
                    },
                    is_solid: false,
                    defining_planes: Vec::new(),
                },
            ],
        };

        let mut exterior = HashSet::new();
        exterior.insert(1usize);

        let result = encode_vis(&tree, &exterior);

        assert_eq!(result.leaves_section.leaves[0].face_start, 0);
        assert_eq!(result.leaves_section.leaves[0].face_count, 2);
        // Exterior leaf contributes zero, but still has a face_start at the
        // current cursor position (which is whatever the previous cumulative
        // count was).
        assert_eq!(result.leaves_section.leaves[1].face_count, 0);
        assert_eq!(result.leaves_section.leaves[1].face_start, 2);
        // The third leaf picks up right where the first left off — the
        // exterior leaf did not consume any face-range slots.
        assert_eq!(result.leaves_section.leaves[2].face_start, 2);
        assert_eq!(result.leaves_section.leaves[2].face_count, 2);
    }
}
