// Throwing an effect at a point, and the thrown layers still waiting or running.
// See: context/lib/entity_model.md §8.

use std::collections::BTreeSet;
use std::sync::Arc;

use glam::{Quat, Vec3};
use postretro_foundation::{ParticleEffect, ParticleLayer};

use super::ParticlePool;
use super::budget::Limit;
use super::draws::effect_seed;
use super::run::LayerRun;
use super::source::{EffectSource, SourceMotion};

/// Thrown layers that may wait out a delay or run a rate at once. A plain burst
/// is over as it is thrown and never counts.
pub const MAX_UNFINISHED_LAYERS: usize = 1_024;
/// Effects one session names for a rate no throw can end.
const MAX_REPORTED_EFFECTS: usize = 256;

/// One effect thrown at one point.
pub struct EffectThrow<'a> {
    pub effect: &'a ParticleEffect,
    pub point: Vec3,
    /// The way out; zero means up.
    pub normal: Vec3,
    /// Whether `normal` is that of a surface struck at `point`, which nothing
    /// starts behind.
    pub struck: bool,
    /// The shot's unit direction, where one was fired.
    pub shot: Option<Vec3>,
    /// The source's velocity.
    pub velocity: Vec3,
    /// The tick it was thrown on and its order within it. With the effect and
    /// the point, they seed every draw.
    pub tick: u64,
    pub order: u32,
    /// Seconds from the throw's moment to the start of the coming step:
    /// negative where that moment lies inside the frame.
    pub age: f32,
}

/// A layer with a delay to wait out or a rate to run. It holds the layers it
/// was thrown with, whatever becomes of its source or its effect.
#[derive(Clone)]
struct ThrownLayer {
    layers: Arc<[ParticleLayer]>,
    index: usize,
    run: LayerRun,
    source: EffectSource,
}

#[derive(Clone)]
pub(super) struct ThrownLayers {
    unfinished: Vec<ThrownLayer>,
    /// Effects already reported for a rate with no end.
    endless: BTreeSet<String>,
}

impl ThrownLayers {
    pub(super) fn new() -> Self {
        Self {
            unfinished: Vec::with_capacity(MAX_UNFINISHED_LAYERS),
            endless: BTreeSet::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.unfinished.clear();
    }

    fn report_endless(&mut self, name: &str, layer: usize) {
        if self.endless.len() >= MAX_REPORTED_EFFECTS || self.endless.contains(name) {
            return;
        }
        self.endless.insert(name.to_owned());
        log::warn!(
            "[Particles] `{name}` was thrown, and its layers[{layer}] has a `rate` with no \
             `durationMs`; a throw emits nothing from it"
        );
    }
}

impl ParticlePool {
    /// Throw every layer of an effect. `collection_of` numbers a sprite's
    /// collection as the collector does; a layer whose sprite has none throws
    /// nothing. A burst with no delay enters the pool now, and the rest as it
    /// falls due.
    pub fn throw(
        &mut self,
        throw: &EffectThrow<'_>,
        collection_of: impl FnMut(&str) -> Option<usize>,
    ) {
        self.throw_from(throw, throw.point, throw.normal, collection_of);
    }

    /// [`Self::throw`], for a surface that has moved since: the particles leave
    /// from `point` by `normal`, and draw as they would have where it was.
    pub fn throw_from(
        &mut self,
        throw: &EffectThrow<'_>,
        point: Vec3,
        normal: Vec3,
        mut collection_of: impl FnMut(&str) -> Option<usize>,
    ) {
        let effect = throw.effect;
        let source = EffectSource {
            point,
            normal,
            struck: throw.struck,
            shot: throw.shot,
            axes: Quat::IDENTITY,
            velocity: throw.velocity,
        };
        let [x, y, z] = throw.point.to_array().map(|axis| u64::from(axis.to_bits()));
        let seed = effect_seed(&effect.name, [x, y, z, throw.tick, u64::from(throw.order)]);
        for (index, layer) in effect.layers.iter().enumerate() {
            if layer.rate > 0.0 && layer.duration_ms.is_none() {
                self.thrown.report_endless(&effect.name, index);
            }
            let Some(collection) = collection_of(&layer.sprite) else {
                continue;
            };
            let mut run = LayerRun::new(layer, index, seed, throw.age, Some(collection));
            run.launch(self, layer, source);
            if run.finished(layer) {
                continue;
            }
            if self.thrown.unfinished.len() >= MAX_UNFINISHED_LAYERS {
                self.budget.warn(Limit::ThrownLayers);
                continue;
            }
            self.thrown.unfinished.push(ThrownLayer {
                layers: Arc::clone(&effect.layers),
                index,
                run,
                source,
            });
        }
    }

    /// Thrown layers still waiting or running.
    pub fn unfinished_layers(&self) -> usize {
        self.thrown.unfinished.len()
    }

    /// Throw what falls due from earlier throws in the coming step.
    pub(super) fn run_thrown(&mut self, delta: f32) {
        // Lent out while its layers throw into the pool; its storage comes back.
        let mut unfinished = std::mem::take(&mut self.thrown.unfinished);
        unfinished.retain_mut(|thrown| {
            let layer = &thrown.layers[thrown.index];
            // Only a rate with an end runs in a throw.
            let rate_scale = if layer.duration_ms.is_some() {
                1.0
            } else {
                0.0
            };
            let source = SourceMotion::still(thrown.source);
            let mut room = usize::MAX;
            thrown
                .run
                .advance(self, layer, source, delta, rate_scale, &mut room);
            !thrown.run.finished(layer)
        });
        self.thrown.unfinished = unfinished;
    }
}
