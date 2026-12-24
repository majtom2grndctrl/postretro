// The lights that follow a body's glow: each multiplies its own intensity by
// the strength the body presents this frame.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use std::collections::HashMap;

use postretro_entities::EntityId;
use postretro_entities::components::light::LightComponent;
use postretro_level_loader::MapLight;

/// The strengths the light bridge packs following lights at. Presentation
/// only: a light's component keeps its authored intensity.
#[derive(Debug, Default)]
pub(crate) struct FollowedLights {
    strengths: HashMap<EntityId, f32>,
}

impl FollowedLights {
    /// Take this frame's strengths (`ModelGlow::followed`). Returns whether any
    /// changed, so a light holding steady costs no repack.
    pub(crate) fn update(&mut self, strengths: &HashMap<EntityId, f32>) -> bool {
        if self.strengths == *strengths {
            return false;
        }
        self.strengths.clear();
        self.strengths.extend(strengths);
        true
    }

    /// Dim or brighten the light packed for `entity`. A light that follows no
    /// glow is untouched.
    pub(crate) fn apply(&self, entity: EntityId, component: &LightComponent, light: &mut MapLight) {
        if component.follow_glow
            && let Some(strength) = self.strengths.get(&entity)
        {
            light.intensity *= strength;
        }
    }

    pub(crate) fn clear(&mut self) {
        self.strengths.clear();
    }
}
