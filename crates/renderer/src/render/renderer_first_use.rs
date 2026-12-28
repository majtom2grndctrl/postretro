// Test seam: what a drawn frame did for shadows.
// See: context/lib/rendering_pipeline.md §7.8, §12

use super::*;

/// The shadow maps one drawn frame filled, a map being a spot light's or one
/// face of a cube light's.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ShadowWork {
    /// Baked lights lit live, for a mesh near them.
    pub lights_promoted: u32,
    /// Cached maps of those lights that the level's static geometry was drawn
    /// into, their cache being cold.
    pub static_maps: u32,
    /// The same for the moving lights' cached maps.
    pub dynamic_maps: u32,
    /// Maps in use, cached or not: each holds this frame's meshes and movers.
    pub live_maps: u32,
    /// Maps whose light's reach of static geometry was walked, cached or not.
    pub world_walks: u32,
}

impl Renderer {
    /// What the last frame drawn did for shadows.
    pub fn shadow_work(&self) -> ShadowWork {
        const FACES: u32 = 6;
        let full = self.full();
        let count = |maps: usize| maps as u32;
        let promoted = &full.promoted_depth_cache_frame_plan;
        let dynamic = &full.dynamic_depth_cache_frame_plan;
        let spots = promoted.spot.iter().filter(|plan| plan.needs_world_render);
        let cubes = promoted.cube.iter().filter(|plan| plan.needs_world_render);
        let static_maps = count(spots.count()) + count(cubes.count()) * FACES;
        let spots = dynamic.spot().iter().filter(|plan| plan.needs_world_render);
        let cubes = dynamic.cube().iter().filter(|plan| plan.needs_world_render);
        let dynamic_maps = count(spots.count()) + count(cubes.count()) * FACES;
        let spots = full.spot_shadow_pool.slot_cone_matrices.iter().flatten();
        let faces = full
            .cube_shadow_pool
            .iter()
            .flat_map(|pool| pool.face_matrices.iter().flatten());
        ShadowWork {
            lights_promoted: full.promoted_depth_cache_promoted_count,
            static_maps,
            dynamic_maps,
            live_maps: count(spots.count()) + count(faces.count()),
            world_walks: full.dynamic_depth_cache_diagnostics.frame.reach_walks,
        }
    }
}
