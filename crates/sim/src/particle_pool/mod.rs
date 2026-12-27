// Bounded presentation particles: their storage, who is admitted, and the view
// the collector reads.
// See: context/lib/entity_model.md §8.

use glam::Vec3;
use postretro_entities::EntityId;
use postretro_foundation::{ParticleBlend, ParticleFrames, ParticleLayer};

mod birth;
mod block;
mod budget;
mod clock;
mod draws;
mod flight;
mod legacy;
mod run;
mod source;
mod step;
mod throw;

use birth::{Birth, Motion, Shade};
use block::{BlockRef, Blocks, ParameterBlock};
use budget::{Budget, Limit, SettledOrder};
use flight::{Flight, Stretch};
use legacy::EmitterSpins;
use throw::ThrownLayers;

pub use budget::{
    MAX_ADDITIVE_PARTICLES, MAX_CUTOUT_PARTICLES, MAX_EMITTER_PARTICLES, MAX_LIVE_PARTICLES,
};
pub use flight::ParticleWorld;
pub use legacy::{IMPACT_PARTICLE_COUNT, ParticleParameters};
pub use run::{EffectRun, RunStep};
pub use source::EffectSource;
pub use throw::{EffectThrow, MAX_UNFINISHED_LAYERS};

/// Read-only rendering snapshot. Pool order is unspecified after expiry.
#[derive(Clone, Copy, Debug)]
pub struct ParticleView {
    pub position: Vec3,
    pub velocity: Vec3,
    pub age: f32,
    pub lifetime: f32,
    /// Metres across at birth. `None` keeps the art's own size, which only the
    /// collection's art can say.
    pub size: Option<f32>,
    /// Multiplies the size now.
    pub growth: f32,
    /// Share of the sprite drawn now.
    pub opacity: f32,
    /// Radians.
    pub rotation: f32,
    /// Colour now, its curve included.
    pub color: [f32; 3],
    /// Emissive strength now, its curve included.
    pub emissive: f32,
    pub frames: ParticleFrames,
    /// Picks the frame under [`ParticleFrames::Random`], in `[0, 1)`.
    pub frame_draw: f32,
    /// Seconds of travel the particle is drawn long; 0 draws no streak.
    pub stretch: f32,
    pub scatter_bias: f32,
    pub pixel_look: bool,
    pub collection: usize,
    pub blend: ParticleBlend,
    pub emitter: Option<EntityId>,
}

impl ParticleView {
    /// Metres across now, for art `art_size` metres across.
    pub fn across(&self, art_size: f32) -> f32 {
        self.size.unwrap_or(art_size) * self.growth
    }
}

/// How far through its life a particle is, from 0 to 1.
fn life_share(age: f32, lifetime: f32) -> f32 {
    (age / lifetime.max(f32::MIN_POSITIVE)).clamp(0.0, 1.0)
}

/// Game-layer-owned SoA storage. Reserving the bound once keeps admission and
/// swap-removal allocation-free, even at a new block high-water mark. Only a
/// newly minted block clones curve handles; particles hold compact indices.
pub struct ParticlePool {
    positions: Vec<Vec3>,
    velocities: Vec<Vec3>,
    ages: Vec<f32>,
    /// Radians before the particle's own spin, which its age gives.
    rotations: Vec<f32>,
    motions: Vec<Motion>,
    shades: Vec<Shade>,
    flights: Vec<Flight>,
    /// Read only while a particle is flying.
    stretches: Vec<Stretch>,
    block_indices: Vec<u32>,
    settled: SettledOrder,
    blocks: Blocks,
    budget: Budget,
    thrown: ThrownLayers,
    spins: EmitterSpins,
}

impl Default for ParticlePool {
    fn default() -> Self {
        Self::new()
    }
}

impl ParticlePool {
    pub fn new() -> Self {
        let mut blocks = Blocks::with_capacity(MAX_LIVE_PARTICLES + IMPACT_PARTICLE_COUNT);
        legacy::mint_impact_blocks(&mut blocks);
        Self {
            positions: Vec::with_capacity(MAX_LIVE_PARTICLES),
            velocities: Vec::with_capacity(MAX_LIVE_PARTICLES),
            ages: Vec::with_capacity(MAX_LIVE_PARTICLES),
            rotations: Vec::with_capacity(MAX_LIVE_PARTICLES),
            motions: Vec::with_capacity(MAX_LIVE_PARTICLES),
            shades: Vec::with_capacity(MAX_LIVE_PARTICLES),
            flights: Vec::with_capacity(MAX_LIVE_PARTICLES),
            stretches: Vec::with_capacity(MAX_LIVE_PARTICLES),
            block_indices: Vec::with_capacity(MAX_LIVE_PARTICLES),
            settled: SettledOrder::with_capacity(MAX_LIVE_PARTICLES),
            blocks,
            budget: Budget::default(),
            thrown: ThrownLayers::new(),
            spins: EmitterSpins::new(),
        }
    }

    /// Clock injection keeps overflow throttling deterministic and off wall time.
    pub fn set_current_time(&mut self, current_time: f64) {
        self.budget.set_time(current_time);
    }

    pub fn len(&self) -> usize {
        self.positions.len()
    }

    pub fn is_empty(&self) -> bool {
        self.positions.is_empty()
    }

    /// Includes the permanent impact blocks, even when no impacts are live.
    pub fn parameter_block_count(&self) -> usize {
        self.blocks.count()
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = ParticleView> + '_ {
        (0..self.len()).map(|index| {
            let block = self.blocks.get(self.block_indices[index] as usize);
            let motion = &self.motions[index];
            let shade = &self.shades[index];
            let age = self.ages[index];
            let life = life_share(age, motion.lifetime);
            let color = block.color_curve.at(life);
            ParticleView {
                position: self.positions[index],
                velocity: self.velocities[index],
                age,
                lifetime: motion.lifetime,
                size: shade.size,
                growth: block.size_curve.at(life),
                opacity: block.opacity_curve.at(life),
                rotation: self.rotations[index] + motion.spin * age,
                color: std::array::from_fn(|c| shade.color[c] * color[c]),
                emissive: shade.emissive * block.emissive_curve.at(life),
                frames: block.frames,
                frame_draw: shade.frame,
                stretch: block.stretch,
                scatter_bias: block.scatter_bias,
                pixel_look: block.pixel_look,
                collection: block.collection,
                blend: block.blend,
                emitter: block.spin_slot().map(|slot| self.spins.emitter(slot)),
            }
        })
    }

    /// Make room for one more particle of `blend`. A full cutout budget gives
    /// up the piece longest at rest; otherwise the newcomer is turned away.
    fn admit(&mut self, blend: ParticleBlend) -> bool {
        if self.budget.has_room(blend) {
            return true;
        }
        let limit = match blend {
            ParticleBlend::Additive => Limit::Additive,
            ParticleBlend::Cutout => {
                if let Some(oldest) = self.settled.oldest() {
                    self.remove(oldest);
                    return true;
                }
                Limit::Cutout
            }
        };
        self.budget.warn(limit);
        false
    }

    /// The block for one more of a layer's particles: the `held` one while any
    /// of it lives, else a new one. Ask only once the particle is admitted.
    fn block_for(
        &mut self,
        held: &mut Option<BlockRef>,
        layer: &ParticleLayer,
        collection: usize,
    ) -> usize {
        if let Some(block) = held.filter(|&block| self.blocks.live_in(block) > 0) {
            return block.index;
        }
        let minted = self.blocks.mint(ParameterBlock::of(layer, collection));
        *held = Some(minted);
        minted.index
    }

    /// Add a particle that [`Self::admit`] has made room for.
    fn push(&mut self, block_index: usize, birth: Birth) {
        let block = self.blocks.get_mut(block_index);
        block.live += 1;
        self.budget.enter(block.blend);
        if let Some(slot) = block.spin_slot() {
            self.spins.enter(slot);
        }
        self.flights.push(match block.collide {
            Some(_) => Flight::Flying,
            None => Flight::New,
        });
        self.stretches
            .push(Stretch::launched(birth.position, birth.velocity));
        self.positions.push(birth.position);
        self.velocities.push(birth.velocity);
        self.ages.push(birth.age);
        self.rotations.push(birth.rotation);
        self.motions.push(birth.motion);
        self.shades.push(birth.shade);
        self.block_indices.push(block_index as u32);
        self.settled.push();
    }

    fn remove(&mut self, index: usize) {
        self.positions.swap_remove(index);
        self.velocities.swap_remove(index);
        self.ages.swap_remove(index);
        self.rotations.swap_remove(index);
        self.motions.swap_remove(index);
        self.shades.swap_remove(index);
        self.flights.swap_remove(index);
        self.stretches.swap_remove(index);
        self.settled.swap_remove(index);
        let block_index = self.block_indices.swap_remove(index) as usize;
        let block = self.blocks.get_mut(block_index);
        block.live -= 1;
        self.budget.leave(block.blend);
        let retires = block.live == 0 && !block.is_permanent();
        if let Some(slot) = block.spin_slot() {
            self.spins.leave(slot, retires.then_some(block_index));
        }
        if retires {
            self.blocks.retire(block_index);
        }
    }

    /// Drop every particle and every thrown layer still to run. Retains all
    /// reserved storage and the permanent impact blocks across levels.
    pub fn clear(&mut self) {
        self.positions.clear();
        self.velocities.clear();
        self.ages.clear();
        self.rotations.clear();
        self.motions.clear();
        self.shades.clear();
        self.flights.clear();
        self.stretches.clear();
        self.block_indices.clear();
        self.settled.clear();
        self.blocks.clear(IMPACT_PARTICLE_COUNT);
        self.budget = Budget::default();
        self.thrown.clear();
        self.spins.clear();
    }
}

#[cfg(test)]
mod budget_tests;
#[cfg(test)]
mod environment_tests;
#[cfg(test)]
mod flight_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod throw_tests;
