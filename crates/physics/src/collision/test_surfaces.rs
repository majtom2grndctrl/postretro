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

/// A cutout authored to stop shots; sight still passes.
pub fn stopping_fence() -> TextureSurface {
    TextureSurface::Cutout(SeeThroughRules {
        shots: SurfaceRule::Stop,
        ..SeeThroughRules::CUTOUT_DEFAULT
    })
}

/// A translucent surface authored to let shots through.
pub fn shot_through_glass() -> TextureSurface {
    TextureSurface::Translucent(SeeThroughRules {
        shots: SurfaceRule::Pass,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    })
}

/// A translucent surface authored to stop sight, which stops shots too.
pub fn blind_glass() -> TextureSurface {
    TextureSurface::Translucent(SeeThroughRules {
        sight: SurfaceRule::Stop,
        ..SeeThroughRules::TRANSLUCENT_DEFAULT
    })
}

/// Fences 0.1 thick across `direction` at 2, 4 and 6.
pub fn three_fences(direction: Vec3) -> SurfacedLevel {
    [2.0, 4.0, 6.0]
        .into_iter()
        .fold(SurfacedLevel::default(), |level, distance| {
            level.with_pane(direction, distance, 0.1, fence())
        })
}

/// Eight fences 0.1 thick across `direction`, from 1 to 4.5.
pub fn eight_fences(direction: Vec3) -> SurfacedLevel {
    (0..8).fold(SurfacedLevel::default(), |level, layer| {
        level.with_pane(direction, 1.0 + 0.5 * layer as f32, 0.1, fence())
    })
}

/// The near face of the glass in [`fence_before_glass`].
pub const GLASS_BEHIND_FENCE: f32 = 3.07;

/// A fence across `direction` at 3, glass two centimetres behind it.
pub fn fence_before_glass(direction: Vec3) -> SurfacedLevel {
    SurfacedLevel::default()
        .with_pane(direction, 3.0, 0.05, fence())
        .with_pane(direction, GLASS_BEHIND_FENCE, 0.05, glass())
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
    pub fn with_box(self, min: Vec3, max: Vec3, surface: TextureSurface) -> Self {
        self.with_sided_box(min, max, [surface; 6])
    }

    /// Add the closed box `min..max` wearing `sides`, in the order of
    /// [`door_slab_triangles`].
    pub fn with_sided_box(mut self, min: Vec3, max: Vec3, sides: [TextureSurface; 6]) -> Self {
        let half = (max - min) * 0.5;
        let foot = Vec3::new(min.x + half.x, min.y, min.z + half.z);
        let (vertices, triangles) = door_slab_triangles(half.x, max.y - min.y, half.z);
        let base = self.vertices.len() as u32;
        self.vertices
            .extend(vertices.into_iter().map(|vertex| foot + vertex));
        // Two triangles to a side.
        self.surfaces
            .extend(sides.into_iter().flat_map(|surface| [surface; 2]));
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
