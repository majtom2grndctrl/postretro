// The view history a level's drawn frames leave in the renderer, and its reset to a fresh level's.
// See: context/lib/rendering_pipeline.md §4, §7.8

use super::dynamic_depth_cache::DynamicDepthCachePlan;
use super::promoted_depth_cache::PromotedDepthCacheFramePlan;
use super::renderer_light_slots::forward_light_count;
use super::renderer_types::{FullRenderer, PromotedBakedLightState};
use super::{LevelResourceSet, Renderer};

impl Renderer {
    /// Forget every earlier frame's view, so the next drawn frame equals the
    /// first a freshly loaded level draws at the same pose and time, with the
    /// lights it promotes at full weight.
    ///
    /// Left alone: what the level holds (uploads, resident pages, probe
    /// installs and their fade starts), what the app sets (draw lists, light
    /// and fog values, the planar camera) and the flash limiter. The composed
    /// SH volumes stay too: a frame recomposes them whenever its promotion
    /// weights differ from theirs.
    pub fn drop_view_history(&mut self) {
        let Some(full) = self.full.as_mut() else {
            return;
        };
        full.clear_shadow_seats();
        full.reset_shadow_depth_caches();
        full.mesh_pass.clear_for_level_load();
        if let Some(level) = full.level.as_mut() {
            level.clear_promotions();
            level.promoted_baked_last_update_time = None;
            level.promotions_start_whole = true;
            level.mirror_lighting.clear_frame();
            level.fog.clear_for_level_load();
        }
    }

    /// While held, frames leave the last sampled pose of each skinned instance
    /// as they found it. For a frame that stands apart from the run of frames a
    /// distant instance's animation counts by.
    pub fn hold_pose_history(&mut self, held: bool) {
        if let Some(full) = self.full.as_mut() {
            full.mesh_pass.hold_pose_history(held);
        }
    }
}

impl FullRenderer {
    /// No light holds a shadow slot, and no shadow pass is planned.
    pub(super) fn clear_shadow_seats(&mut self) {
        self.spot_shadow_pool.clear_occupancy();
        if let Some(pool) = &mut self.cube_shadow_pool {
            pool.clear_occupancy();
        }
        self.promoted_depth_cache_frame_plan = PromotedDepthCacheFramePlan::default();
        self.dynamic_depth_cache_frame_plan = DynamicDepthCachePlan::default();
    }

    /// Every cached layer of static-world shadow depth is cold.
    pub(super) fn reset_shadow_depth_caches(&mut self) {
        if let Some(cache) = &mut self.promoted_depth_cache {
            cache.reset_level();
        }
        self.dynamic_depth_cache.state.reset_level();
    }
}

impl LevelResourceSet {
    /// No baked light is promoted, held or fading.
    pub(super) fn clear_promotions(&mut self) {
        self.promoted_baked_records.clear();
        self.promoted_baked_cache_layers.clear();
        self.promoted_static_weights.fill(0.0);
        self.promoted_static_states
            .fill(PromotedBakedLightState::default());
        self.promoted_animated_states
            .fill(PromotedBakedLightState::default());
        self.total_light_count = forward_light_count(self);
    }
}
