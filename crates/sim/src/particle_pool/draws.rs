// Repeatable random draws for thrown and emitted particles.
// See: context/lib/entity_model.md §8.

//! Seeds nest: an effect's, then one for each of its layers, then one for each
//! of a layer's particles. So a dropped particle, another layer or a different
//! frame rate never shifts anyone's draws.

use crate::trigger_pools::SplitMix64;

/// A seed that follows from `seed` and one more input.
pub(super) fn mix(seed: u64, input: u64) -> u64 {
    SplitMix64::new(seed ^ input).next_u64()
}

/// The seed of one throw or emitter of the effect called `name`.
pub(super) fn effect_seed(name: &str, inputs: impl IntoIterator<Item = u64>) -> u64 {
    let named = name.bytes().map(u64::from).fold(name.len() as u64, mix);
    inputs.into_iter().fold(named, mix)
}

/// One stream of draws. A reader takes every draw it may need, in a fixed
/// order, so one field's edit leaves the others' values alone.
#[derive(Clone)]
pub(super) struct Draws(SplitMix64);

impl Draws {
    pub(super) fn new(seed: u64) -> Self {
        Self(SplitMix64::new(seed))
    }

    /// The next draw in `[0, 1)`.
    pub(super) fn unit(&mut self) -> f32 {
        (self.0.next_u64() >> 40) as f32 / (1 << 24) as f32
    }

    /// A whole number from `min` to `max`, both included.
    pub(super) fn count(&mut self, [min, max]: [u32; 2]) -> u32 {
        let span = max.saturating_sub(min);
        let step = (f64::from(self.unit()) * (f64::from(span) + 1.0)) as u32;
        min + step.min(span)
    }
}
