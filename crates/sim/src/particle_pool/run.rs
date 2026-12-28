// Running an effect's layers from a source: an emitter's, or a throw's.
// See: context/lib/entity_model.md §8.

use std::sync::Arc;

use postretro_foundation::{ParticleEffect, ParticleLayer};

use super::ParticlePool;
use super::birth::Birth;
use super::block::BlockRef;
use super::budget::{Limit, MAX_EMITTER_PARTICLES};
use super::clock::{Batch, LayerClock};
use super::draws::{Draws, effect_seed, mix};
use super::source::{EffectSource, SourceMotion};

/// One layer as it runs.
#[derive(Clone)]
pub(super) struct LayerRun {
    clock: LayerClock,
    seed: u64,
    /// The sprite's collection. A layer without one keeps time and throws
    /// nothing.
    collection: Option<usize>,
    /// The block its latest particles share.
    block: Option<BlockRef>,
}

impl LayerRun {
    /// The `index`th layer of an effect seeded with `seed`, `age` seconds after
    /// its beginning.
    pub(super) fn new(
        layer: &ParticleLayer,
        index: usize,
        seed: u64,
        age: f32,
        collection: Option<usize>,
    ) -> Self {
        let seed = mix(seed, index as u64);
        Self {
            clock: LayerClock::new(layer, Draws::new(seed), f64::from(age)),
            seed,
            collection,
            block: None,
        }
    }

    /// Throw the burst, where the throw itself is its moment.
    pub(super) fn launch(
        &mut self,
        pool: &mut ParticlePool,
        layer: &ParticleLayer,
        source: EffectSource,
    ) {
        let batch = self.clock.launch(layer);
        let mut room = usize::MAX;
        self.throw(
            pool,
            layer,
            batch,
            SourceMotion::still(source),
            0.0,
            &mut room,
        );
    }

    /// Throw what falls due in the coming step of `delta` seconds, up to `room`
    /// particles, and count those off it.
    pub(super) fn advance(
        &mut self,
        pool: &mut ParticlePool,
        layer: &ParticleLayer,
        source: SourceMotion,
        delta: f32,
        rate_scale: f32,
        room: &mut usize,
    ) {
        for batch in self.clock.advance(layer, delta, rate_scale) {
            self.throw(pool, layer, batch, source, delta, room);
        }
    }

    /// Go on as `layer`, edited or not. Returns the block its particles so far
    /// share.
    fn adopt(&mut self, layer: &ParticleLayer, collection: Option<usize>) -> Option<BlockRef> {
        let fresh = LayerClock::new(layer, Draws::new(self.seed), 0.0);
        self.clock.adopt(layer, fresh);
        self.collection = collection;
        self.block.take()
    }

    pub(super) fn finished(&self, layer: &ParticleLayer) -> bool {
        self.clock.finished(layer)
    }

    fn throw(
        &mut self,
        pool: &mut ParticlePool,
        layer: &ParticleLayer,
        batch: Batch,
        source: SourceMotion,
        delta: f32,
        room: &mut usize,
    ) {
        let Some(collection) = self.collection else {
            return;
        };
        for number in batch.numbers.clone() {
            let age = batch.age(number) as f32;
            let share = if delta > 0.0 {
                (-age / delta).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let draws = Draws::new(mix(self.seed, number));
            let birth = Birth::draw(layer, &source.at(share), age, draws);
            // Gone before the step that would first draw it.
            if age + delta >= birth.motion.lifetime {
                continue;
            }
            if *room == 0 {
                pool.budget.warn(Limit::Emitter);
                return;
            }
            // What the budget turns away it would turn away again.
            if !pool.admit(layer.blend) {
                return;
            }
            *room -= 1;
            let block = pool.block_for(&mut self.block, layer, collection);
            pool.push(block, birth);
        }
    }
}

/// An emitter's effect as it runs: each layer's own time, which moves only
/// while the emitter is shown. Dropping it ends the emitter; its particles live
/// on.
#[derive(Clone)]
pub struct EffectRun {
    seed: u64,
    layers: Arc<[ParticleLayer]>,
    /// By place in the layers. One whose layer a reload took away stays behind
    /// them, so putting the layer back does not run it again.
    runs: Vec<HeldLayer>,
    /// Blocks from before a reload, while their particles live.
    replaced: Vec<BlockRef>,
}

/// A run and the layer it last ran, by which a reload finds it again.
#[derive(Clone)]
struct HeldLayer {
    layer: ParticleLayer,
    run: LayerRun,
}

/// One step of an emitter's shown time.
pub struct RunStep {
    /// The source at the step's start and at its end, a particle leaving from
    /// where the source was at its own moment. Equal for an emitter just shown
    /// or moved by a jump.
    pub from: EffectSource,
    pub to: EffectSource,
    /// Seconds, the same the pool then steps by.
    pub delta: f32,
    /// Multiplies every layer's rate. At 0 rates stop, time runs on and bursts
    /// still fall due.
    pub rate_scale: f32,
}

impl EffectRun {
    /// Start `effect` from its beginning. `emitter` tells this emitter's draws
    /// from another's; `collection_of` numbers a sprite's collection as the
    /// collector does.
    pub fn new(
        effect: &ParticleEffect,
        emitter: u64,
        collection_of: impl FnMut(&str) -> Option<usize>,
    ) -> Self {
        let mut run = Self {
            seed: effect_seed(&effect.name, [emitter]),
            layers: Arc::new([]),
            runs: Vec::new(),
            replaced: Vec::new(),
        };
        run.adopt(effect, collection_of);
        run
    }

    /// Take up an effect a reload replaced; the one already running is left
    /// alone. Nothing starts again: a layer that is as it was goes on wherever
    /// it now stands, and an edited one goes on in the time of the one that held
    /// its place. A burst or a timed rate that is spent stays spent. Only a
    /// layer with neither begins now. Live particles keep the layers they were
    /// born with.
    pub fn adopt(
        &mut self,
        effect: &ParticleEffect,
        mut collection_of: impl FnMut(&str) -> Option<usize>,
    ) {
        if Arc::ptr_eq(&self.layers, &effect.layers) {
            return;
        }
        self.layers = Arc::clone(&effect.layers);
        let mut held: Vec<Option<HeldLayer>> = self.runs.drain(..).map(Some).collect();
        let mut kept: Vec<Option<HeldLayer>> = self
            .layers
            .iter()
            .map(|layer| {
                held.iter_mut()
                    .find(|held| held.as_ref().is_some_and(|held| held.layer == *layer))
                    .and_then(Option::take)
            })
            .collect();
        for (index, kept) in kept.iter_mut().enumerate() {
            if kept.is_none() {
                *kept = held.get_mut(index).and_then(Option::take);
            }
        }
        // A newcomer draws from a place past every run there is, not from that
        // of a layer that has moved on.
        let mut place = held.len();
        for (layer, kept) in self.layers.iter().zip(kept) {
            let collection = collection_of(&layer.sprite);
            let run = match kept {
                Some(HeldLayer { mut run, .. }) => {
                    self.replaced.extend(run.adopt(layer, collection));
                    run
                }
                None => {
                    place += 1;
                    LayerRun::new(layer, place - 1, self.seed, 0.0, collection)
                }
            };
            self.runs.push(HeldLayer {
                layer: layer.clone(),
                run,
            });
        }
        self.runs.extend(held.into_iter().flatten());
    }

    /// Throw what falls due in the step. Call it before the pool's own step,
    /// and not at all while the emitter is hidden.
    pub fn advance(&mut self, pool: &mut ParticlePool, step: &RunStep) {
        self.replaced
            .retain(|&block| pool.blocks.live_in(block) > 0);
        let mut room = MAX_EMITTER_PARTICLES.saturating_sub(self.live(pool));
        let source = SourceMotion::new(step.from, step.to);
        for (layer, held) in self.layers.iter().zip(&mut self.runs) {
            held.run
                .advance(pool, layer, source, step.delta, step.rate_scale, &mut room);
        }
    }

    /// Particles this emitter has alive.
    pub fn live(&self, pool: &ParticlePool) -> usize {
        self.runs
            .iter()
            .filter_map(|held| held.run.block)
            .chain(self.replaced.iter().copied())
            .map(|block| pool.blocks.live_in(block))
            .sum()
    }
}
