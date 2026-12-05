// BSP partition types: tree nodes, leaves, bounding volumes.
// See: context/lib/build_pipeline.md §PRL

use crate::map_data::Face;
use glam::DVec3;

/// Axis-aligned bounding box.
#[derive(Debug, Clone)]
pub struct Aabb {
    pub min: DVec3,
    pub max: DVec3,
}

impl Aabb {
    pub fn empty() -> Self {
        Self {
            min: DVec3::splat(f64::INFINITY),
            max: DVec3::splat(f64::NEG_INFINITY),
        }
    }

    pub fn expand_point(&mut self, p: DVec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    pub fn expand_aabb(&mut self, other: &Aabb) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    pub fn centroid(&self) -> DVec3 {
        (self.min + self.max) * 0.5
    }

    pub fn is_valid(&self) -> bool {
        self.min.x <= self.max.x
            && self.min.y <= self.max.y
            && self.min.z <= self.max.z
            && self.min.is_finite()
            && self.max.is_finite()
    }

    /// Test whether two AABBs overlap (share any interior volume).
    pub fn intersects(&self, other: &Aabb) -> bool {
        self.min.x <= other.max.x
            && self.max.x >= other.min.x
            && self.min.y <= other.max.y
            && self.max.y >= other.min.y
            && self.min.z <= other.max.z
            && self.max.z >= other.min.z
    }

    /// True when this AABB lies entirely on the back side of the given plane —
    /// i.e., every point in the box satisfies `dot(p, normal) < distance`.
    ///
    /// Uses a support-point test: the corner farthest in the `+normal` direction
    /// is the box's maximum projection onto the plane normal. If even that corner
    /// is strictly below `distance`, the whole box is behind the plane.
    ///
    /// Strict less-than (`<`) is intentional: a box whose farthest corner exactly
    /// touches the plane is NOT considered entirely behind it. This preserves the
    /// inclusive-boundary behavior of `intersects` at portal edges.
    pub fn is_entirely_behind_plane(&self, normal: DVec3, distance: f64) -> bool {
        // max_support: corner farthest in +normal direction.
        let max_support = DVec3::new(
            if normal.x >= 0.0 {
                self.max.x
            } else {
                self.min.x
            },
            if normal.y >= 0.0 {
                self.max.y
            } else {
                self.min.y
            },
            if normal.z >= 0.0 {
                self.max.z
            } else {
                self.min.z
            },
        );
        max_support.dot(normal) < distance
    }

    /// Build an AABB from a set of points.
    pub fn from_points(points: &[DVec3]) -> Self {
        let mut aabb = Self::empty();
        for &p in points {
            aabb.expand_point(p);
        }
        aabb
    }
}

/// Reference to a BSP tree child (node or leaf).
#[derive(Debug, Clone)]
pub enum BspChild {
    Node(usize),
    Leaf(usize),
}

/// Interior BSP node with a splitting plane.
#[derive(Debug, Clone)]
pub struct BspNode {
    pub plane_normal: DVec3,
    pub plane_distance: f64,
    pub front: BspChild,
    pub back: BspChild,
    /// Parent node index (None for root).
    pub parent: Option<usize>,
}

/// BSP leaf containing face references and a bounding volume.
#[derive(Debug, Clone)]
pub struct BspLeaf {
    pub face_indices: Vec<usize>,
    pub bounds: Aabb,
    /// True if this leaf represents solid space (inside a brush volume).
    /// Solid leaves block portal generation and are excluded from PVS.
    pub is_solid: bool,
    /// The BSP splitting planes that bound this leaf's convex region.
    /// Each entry is `(normal, distance)` with the normal pointing *inward*
    /// (toward the interior of the leaf's convex region).
    ///
    /// Used for exact fog-volume intersection: a fog AABB entirely behind any
    /// one of these planes lies outside the leaf's convex region and should not
    /// set a fog bit for this leaf, even if the AABB-vs-AABB coarse test passes.
    pub defining_planes: Vec<(DVec3, f64)>,
}

/// Arena-based BSP tree.
#[derive(Debug)]
pub struct BspTree {
    pub nodes: Vec<BspNode>,
    pub leaves: Vec<BspLeaf>,
}

/// Complete partition result: BSP tree and post-split faces.
#[derive(Debug)]
pub struct PartitionResult {
    pub tree: BspTree,
    /// Every face some open leaf lists, each in exactly one leaf.
    pub faces: Vec<Face>,
    /// Brush and texture pairs whose visible surface faces only the
    /// exterior, so they emit no face (`ExteriorSide`).
    pub exterior_sides: Vec<super::ExteriorSide>,
}
