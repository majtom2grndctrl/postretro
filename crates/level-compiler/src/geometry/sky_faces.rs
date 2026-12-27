// Which faces show a sky: the flags, their triangles for a sun's rays, and their ids.
// See: context/lib/build_pipeline.md §Ray traversal

use std::sync::Arc;

use bvh::aabb::{Aabb, Bounded};
use bvh::bounding_hierarchy::BHShape;
use bvh::bvh::Bvh;
use glam::Vec3;
use nalgebra::Point3;

use super::{GeometryResult, StableFaceId};

/// The faces of one geometry that show a sky. Empty, and no larger than two
/// words, for a level with none. A face that shows one stays in the bake tree
/// as an ordinary face; a sun's ray also asks [`Self::tree`] where the sky is
/// (`ray_traversal::AtSky`).
#[derive(Clone, Default)]
pub struct SkyFaces(Option<Arc<Shown>>);

struct Shown {
    /// Index-aligned with `geometry.faces`.
    faces: Vec<bool>,
    tree: SkyTree,
}

/// The triangles of every face that shows a sky, each under its padded box.
pub struct SkyTree {
    pub bvh: Bvh<f32, 3>,
    pub triangles: Vec<SkyTriangle>,
}

/// One triangle of a sky face: its corners in index order and the box that
/// holds every point the hit test accepts on it.
pub struct SkyTriangle {
    pub corners: [Vec3; 3],
    min: [f32; 3],
    max: [f32; 3],
    node_index: usize,
}

impl SkyTriangle {
    pub fn new(corners: [Vec3; 3], (min, max): ([f32; 3], [f32; 3])) -> Self {
        Self {
            corners,
            min,
            max,
            node_index: 0,
        }
    }
}

impl Bounded<f32, 3> for SkyTriangle {
    fn aabb(&self) -> Aabb<f32, 3> {
        Aabb::with_bounds(Point3::from(self.min), Point3::from(self.max))
    }
}

impl BHShape<f32, 3> for SkyTriangle {
    fn set_bh_node_index(&mut self, index: usize) {
        self.node_index = index;
    }

    fn bh_node_index(&self) -> usize {
        self.node_index
    }
}

impl SkyFaces {
    /// `faces` flags each face; `triangles` are the flagged ones'.
    pub fn new(faces: Vec<bool>, mut triangles: Vec<SkyTriangle>) -> Self {
        if !faces.contains(&true) {
            return Self::default();
        }
        let bvh = Bvh::build(&mut triangles);
        Self(Some(Arc::new(Shown {
            faces,
            tree: SkyTree { bvh, triangles },
        })))
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_none()
    }

    /// Whether face `face` shows a sky.
    pub fn shows(&self, face: usize) -> bool {
        self.0
            .as_ref()
            .is_some_and(|shown| shown.faces.get(face).copied().unwrap_or(false))
    }

    /// `None` when no face shows a sky.
    pub fn tree(&self) -> Option<&SkyTree> {
        self.0.as_ref().map(|shown| &shown.tree)
    }
}

impl GeometryResult {
    /// Whether output face `face` shows a sky: a sun shines through it, and
    /// every other baked ray ends on it.
    pub fn shows_sky(&self, face: usize) -> bool {
        self.sky.shows(face)
    }

    /// Give each face `shows` flags the id it has while it shows a sky, so
    /// every key and warm diff that reads whole ids sees a sky come or go as
    /// one face replaced by another. The geometry part, and so every seed,
    /// stays.
    pub fn stamp_sky_ids(&mut self, shows: &[bool]) {
        if self.face_ids.is_empty() {
            self.face_ids = (0..self.face_index_ranges.len())
                .map(|face| self.face_id(face))
                .collect();
        }
        for (id, _) in self
            .face_ids
            .iter_mut()
            .zip(shows)
            .filter(|&(_, &shows)| shows)
        {
            *id = id.showing_sky();
        }
    }
}

impl StableFaceId {
    fn showing_sky(self) -> Self {
        let mut hasher = blake3::Hasher::new();
        hasher.update(b"postretro stable identity: shows a sky v1\0");
        hasher.update(&self.variant.to_le_bytes());
        let mut variant = [0u8; 8];
        variant.copy_from_slice(&hasher.finalize().as_bytes()[..8]);
        Self {
            geometry: self.geometry,
            variant: u64::from_le_bytes(variant),
        }
    }
}
