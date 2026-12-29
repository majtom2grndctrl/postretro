// The lights that follow a body's glow: each multiplies its own intensity by
// the strength the body presents this frame.
// See: context/lib/rendering_pipeline.md §7.8 (Photosensitivity limiter)

use std::collections::HashMap;

use postretro_entities::EntityId;
use postretro_entities::components::light::LightComponent;
use postretro_level_loader::MapLight;

/// The strengths the light bridge packs following lights at. Presentation
/// only: a light's component keeps its authored intensity.
#[derive(Clone, Debug, Default)]
pub(crate) struct FollowedLights {
    strengths: HashMap<EntityId, f32>,
}

impl FollowedLights {
    /// Take this frame's strengths (`ModelGlow::followed`). Returns whether one
    /// changed on a light that `draws`: a light holding steady costs no repack,
    /// nor does a hidden one, which packs as zeros whatever its strength.
    pub(crate) fn update(
        &mut self,
        strengths: &HashMap<EntityId, f32>,
        draws: impl Fn(EntityId) -> bool,
    ) -> bool {
        if self.strengths == *strengths {
            return false;
        }
        let shows = strengths
            .iter()
            .any(|(id, strength)| self.strengths.get(id) != Some(strength) && draws(*id))
            || self
                .strengths
                .keys()
                .any(|id| !strengths.contains_key(id) && draws(*id));
        self.strengths.clear();
        self.strengths.extend(strengths);
        shows
    }

    /// Dim or brighten the light packed for `entity`. A light that follows no
    /// glow is untouched.
    pub(crate) fn apply(&self, entity: EntityId, component: &LightComponent, light: &mut MapLight) {
        if component.follow_glow
            && let Some(strength) = self.strengths.get(&entity)
        {
            // Two finite factors can overflow, and an infinite light packs NaN
            // wherever its colour is black. Any finite product stands.
            light.intensity = (light.intensity * strength).clamp(f32::MIN, f32::MAX);
        }
    }

    pub(crate) fn clear(&mut self) {
        self.strengths.clear();
    }
}
