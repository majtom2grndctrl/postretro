// See-through level fixtures for shot, sight and movement tests across crates.
// See: context/lib/testing_guide.md §4 (Test fixtures)

use glam::Vec3;
pub use postretro_level_format::surface_class::{
    SeeThroughRules, SurfaceClass, SurfaceRule, TextureSurface,
};

use super::CollisionWorld;
use super::test_movers::door_slab_triangles;

/// How far a pane or wall reaches to each side of its axis.
const PANE_REACH: f32 = 2.0;

/// A cutout at its default rules: shots and sight pass.
pub fn fence() -> TextureSurface {
    TextureSurface::with_default_rules(SurfaceClass::Cutout)
}

/// A translucent surface at its default rules: sight passes, shots stop.
pub fn glass() -> TextureSurface {
    TextureSurface::with_default_rules(SurfaceClass::Translucent)
}

/// A static level of axis-aligned boxes, each wearing one surface.
#[derive(Debug, Default, Clone)]
pub struct SurfacedLevel {
    vertices: Vec<Vec3>,
    triangles: Vec<[u32; 3]>,
    surfaces: Vec<TextureSurface>,
}

impl SurfacedLevel {
    /// Add the closed box `min..max` wearing `surface`.
    pub fn with_box(mut self, min: Vec3, max: Vec3, surface: TextureSurface) -> Self {
        let half = (max - min) * 0.5;
        let foot = Vec3::new(min.x + half.x, min.y, min.z + half.z);
        let (vertices, triangles) = door_slab_triangles(half.x, max.y - min.y, half.z);
        let base = self.vertices.len() as u32;
        self.vertices
            .extend(vertices.into_iter().map(|vertex| foot + vertex));
        self.surfaces.extend(triangles.iter().map(|_| surface));
        self.triangles.extend(
            triangles
                .into_iter()
                .map(|triangle| triangle.map(|index| index + base)),
        );
        self
    }

    /// Add a slab across the world axis `direction` from the origin: its near
    /// face at `distance`, its far face `thickness` beyond.
    pub fn with_pane(
        self,
        direction: Vec3,
        distance: f32,
        thickness: f32,
        surface: TextureSurface,
    ) -> Self {
        let near = direction * distance;
        let far = direction * (distance + thickness);
        let side = (Vec3::ONE - direction.abs()) * PANE_REACH;
        self.with_box(near.min(far) - side, near.max(far) + side, surface)
    }

    pub fn build(self) -> CollisionWorld {
        CollisionWorld::from_surfaced_triangles_for_test(
            self.vertices,
            self.triangles,
            &self.surfaces,
        )
    }
}
