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
    /// By place in the layers. One whose layer a reload took away stays, so
    /// putting the layer back does not run it again.
    runs: Vec<LayerRun>,
    /// Blocks from before a reload, while their particles live.
    replaced: Vec<BlockRef>,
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
    /// alone. Nothing starts again: a layer goes on in the time of the one that
    /// held its place, a burst or a timed rate that is spent stays spent, and
    /// only a place that never held a layer begins now. Live particles keep the
    /// layers they were born with.
    pub fn adopt(
        &mut self,
        effect: &ParticleEffect,
        mut collection_of: impl FnMut(&str) -> Option<usize>,
    ) {
        if Arc::ptr_eq(&self.layers, &effect.layers) {
            return;
        }
        self.layers = Arc::clone(&effect.layers);
        for (index, layer) in self.layers.iter().enumerate() {
            let fresh = LayerRun::new(layer, index, self.seed, 0.0, collection_of(&layer.sprite));
            match self.runs.get_mut(index) {
                Some(run) => {
                    run.clock.adopt(fresh.clock);
                    run.collection = fresh.collection;
                    self.replaced.extend(run.block.take());
                }
                None => self.runs.push(fresh),
            }
        }
    }

    /// Throw what falls due in the step. Call it before the pool's own step,
    /// and not at all while the emitter is hidden.
    pub fn advance(&mut self, pool: &mut ParticlePool, step: &RunStep) {
        self.replaced
            .retain(|&block| pool.blocks.live_in(block) > 0);
        let mut room = MAX_EMITTER_PARTICLES.saturating_sub(self.live(pool));
        let source = SourceMotion::new(step.from, step.to);
        for (layer, run) in self.layers.iter().zip(&mut self.runs) {
            run.advance(pool, layer, source, step.delta, step.rate_scale, &mut room);
        }
    }

    /// Particles this emitter has alive.
    pub fn live(&self, pool: &ParticlePool) -> usize {
        self.runs
            .iter()
            .filter_map(|run| run.block)
            .chain(self.replaced.iter().copied())
            .map(|block| pool.blocks.live_in(block))
            .sum()
    }
}
