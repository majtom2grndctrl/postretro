// The billboard emitter: a named effect and a scale over its rates.
// See: context/lib/entity_model.md §8

use serde::{Deserialize, Serialize};

/// Keys an emitter does not take, each a layer's to author. Whatever reads an
/// emitter refuses them by name, so none is dropped in silence.
pub const LAYER_OWNED_EMITTER_KEYS: [&str; 13] = [
    "rate",
    "burst",
    "spread",
    "lifetime",
    "velocity",
    "buoyancy",
    "drag",
    "size_over_lifetime",
    "opacity_over_lifetime",
    "color",
    "sprite",
    "spin_rate",
    "spin_animation",
];

/// An entity that throws an effect for as long as it is drawn. The app's bridge
/// resolves the name each frame, so the effect's own fields are never copied
/// here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BillboardEmitterComponent {
    /// The effect's name. Empty throws nothing.
    pub particles: String,
    /// Multiplies every layer's authored rate, and nothing else. From 0 to
    /// [`MAX_RATE_SCALE`].
    pub rate_scale: f32,
}

impl BillboardEmitterComponent {
    /// `particles` at its authored rates.
    pub fn new(particles: impl Into<String>) -> Self {
        Self {
            particles: particles.into(),
            rate_scale: 1.0,
        }
    }
}

/// The highest rate scale. Far past any sensible one: it keeps a slip from
/// overflowing the count of particles due.
pub const MAX_RATE_SCALE: f32 = 1_000.0;

/// Whether `scale` may multiply an emitter's rates.
pub fn is_rate_scale(scale: f32) -> bool {
    (0.0..=MAX_RATE_SCALE).contains(&scale)
}

/// The nearest rate scale to `scale`: 0 for one that is no number.
pub fn clamp_rate_scale(scale: f32) -> f32 {
    // `max` first: it takes the number where `clamp` would keep a NaN.
    scale.max(0.0).clamp(0.0, MAX_RATE_SCALE)
}
