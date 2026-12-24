//! VM-free payloads shared by presentation producers and the registry intake.

use std::collections::BTreeMap;

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// Hard ceiling for registry-side spawn intake between render frames. It is
/// intentionally separate from the smaller live-pool budget: a same-frame
/// burst may still reach the pool's deterministic eviction policy, but neither
/// side of the bridge can grow without bound.
pub const MAX_PENDING_PRESENTATION_SPAWNS: usize = 128;

/// Prefix reserved for engine-owned presentation identifiers. Author templates
/// are rejected from it so they can never collide with an engine id.
pub const BUILTIN_PRESENTATION_TEMPLATE_ID_PREFIX: &str = "postretro.builtin.";

/// Whether an author-facing presentation template id collides with the
/// engine-owned presentation namespace.
pub fn is_builtin_presentation_template_id(id: &str) -> bool {
    id.starts_with(BUILTIN_PRESENTATION_TEMPLATE_ID_PREFIX)
}

/// Stable handle for a presentation template registered by the script authoring
/// surface. The registry carries the handle but never resolves it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PresentationTemplateHandle(pub String);

impl From<String> for PresentationTemplateHandle {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for PresentationTemplateHandle {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Producer-stamped scalar presentation facts. They deliberately do not read
/// from the registry after intake, so a transient remains valid when its source
/// entity is removed later in the same frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PresentationFact {
    Number(f32),
    Text(String),
    Bool(bool),
}

/// Facts keyed by the template-visible name. An ordered map makes future
/// serialization and diagnostics deterministic without giving producers access
/// to renderer state.
pub type PresentationFacts = BTreeMap<String, PresentationFact>;

/// One live, app-projected passive presentation instance for a render frame.
///
/// The app owns its lifetime and producer-stamped facts; the renderer consumes
/// this VM-free input to resolve template layout and font measurement. Keeping
/// the record beside its field types prevents simulation from naming renderer
/// types merely to hand presentation data across the app/renderer boundary.
#[derive(Debug, Clone)]
pub struct PresentationDrawInput {
    pub instance_id: u64,
    pub template: PresentationTemplateHandle,
    pub facts: PresentationFacts,
    pub anchor: [f32; 2],
    pub opacity: f32,
    /// False when the live instance is camera-culled. The renderer still
    /// advances retained facts/tweens, but emits no draw items this frame.
    pub visible: bool,
}

/// Opaque source identity stamped by an impact presenter. The packed value
/// avoids a foundation dependency on the entity registry while retaining impact
/// provenance. Shared damage-number routing does not restrict its audience by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PresentationPresenter(pub u32);

/// A cubic easing curve a script names: for a transient presentation instance's
/// authored motion, and for a weapon's visual heat. Kept VM-free because the
/// app samples it at frame time, while scripts merely retain the descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PresentationEasing {
    #[default]
    Linear,
    EaseIn,
    EaseOut,
    EaseInOut,
}

impl PresentationEasing {
    /// The curve at `progress`, clamped to `[0, 1]`: 0 at 0 and 1 at 1.
    pub fn ease(self, progress: f32) -> f32 {
        let progress = progress.clamp(0.0, 1.0);
        match self {
            Self::Linear => progress,
            Self::EaseIn => progress * progress * progress,
            Self::EaseOut => {
                let inverse = 1.0 - progress;
                1.0 - inverse * inverse * inverse
            }
            Self::EaseInOut => {
                if progress < 0.5 {
                    4.0 * progress * progress * progress
                } else {
                    let inverse = -2.0 * progress + 2.0;
                    1.0 - inverse * inverse * inverse / 2.0
                }
            }
        }
    }
}

/// Screen-space motion applied by the app-side transient pool.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PresentationMotion {
    /// Total upward displacement in device pixels over the transient lifetime.
    pub rise_pixels: f32,
    /// Curve applied to the transient lifetime fraction before rise is sampled.
    pub easing: PresentationEasing,
}

impl Default for PresentationMotion {
    fn default() -> Self {
        Self {
            rise_pixels: 0.0,
            easing: PresentationEasing::Linear,
        }
    }
}

/// Fade parameters applied by the app-side transient pool.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PresentationFade {
    /// Fade-out duration at the end of the transient lifetime, in seconds.
    pub duration_seconds: f32,
}

impl Default for PresentationFade {
    fn default() -> Self {
        Self {
            duration_seconds: 0.0,
        }
    }
}

/// One spawn request crossing from registry-side presentation producers to the
/// app-side pool. Time is intentionally absent: intake stamps it from the
/// frame-time clock so fixed-tick producers cannot make the visual clock drift.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresentationSpawn {
    pub world_anchor: Vec3,
    pub template: PresentationTemplateHandle,
    pub facts: PresentationFacts,
    /// Local presentation does not dereference this. It is carried from the
    /// dispatch as impact provenance, independently of its presentation audience.
    pub presenter: Option<PresentationPresenter>,
    pub lifetime_seconds: f32,
    pub motion: PresentationMotion,
    pub fade: PresentationFade,
    /// Maximum deterministic device-pixel screen-space horizontal scatter
    /// applied by the app-side pool when the instance enters its live bounded ring.
    pub scatter_radius: f32,
}

#[cfg(test)]
mod tests {
    use super::*;

    // Regression: an author template could claim the built-in splash id and
    // silently render as the engine impact burst before template lookup.
    #[test]
    fn builtin_presentation_namespace_is_reserved_for_engine_effects() {
        assert!(is_builtin_presentation_template_id(
            "postretro.builtin.splash-impact"
        ));
        assert!(is_builtin_presentation_template_id(
            "postretro.builtin.future-effect"
        ));
        assert!(!is_builtin_presentation_template_id("damage-number"));
    }
}
