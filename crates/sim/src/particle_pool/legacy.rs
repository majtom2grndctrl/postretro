// The single-layer emitter and the built-in impact burst, which named effects
// replace.
// See: context/lib/entity_model.md §8.

use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use postretro_entities::components::billboard_emitter::BillboardEmitterComponent;
use postretro_entities::{EntityId, EntityRegistry};
use postretro_foundation::{ParticleBlend, ParticleFrames};

use super::ParticlePool;
use super::birth::{Birth, Motion, Shade};
use super::block::{Blocks, Curve, ParameterBlock};
use super::budget::MAX_LIVE_PARTICLES;

pub const IMPACT_PARTICLE_COUNT: usize = 9;

/// Immutable values sampled at a successful spawn. Spin is deliberately absent:
/// it follows the live emitter, while all these values belong to the particle.
#[derive(Clone, Debug, PartialEq)]
pub struct ParticleParameters {
    pub lifetime: f32,
    pub buoyancy: f32,
    pub drag: f32,
    pub size_curve: Arc<[f32]>,
    pub opacity_curve: Arc<[f32]>,
    pub collection: usize,
    pub tint: [f32; 3],
}

impl ParticleParameters {
    fn birth(&self, position: Vec3, velocity: Vec3, rotation: f32) -> Birth {
        Birth {
            position,
            velocity,
            rotation,
            age: 0.0,
            motion: Motion {
                lifetime: self.lifetime,
                gravity_scale: -self.buoyancy,
                drag: self.drag,
                spin: 0.0,
            },
            shade: Shade {
                // The curve is the size itself.
                size: Some(1.0),
                color: self.tint,
                emissive: 0.0,
                frame: 0.0,
            },
        }
    }

    fn block(&self, spin_slot: Option<usize>) -> ParameterBlock {
        ParameterBlock {
            size_curve: Curve::of(&self.size_curve),
            opacity_curve: Curve::of(&self.opacity_curve),
            color_curve: Curve::Flat([1.0; 3]),
            emissive_curve: Curve::Flat(1.0),
            frames: ParticleFrames::OverLifetime,
            stretch: 0.0,
            scatter_bias: 0.0,
            pixel_look: false,
            collection: self.collection,
            blend: ParticleBlend::Additive,
            collide: None,
            live: 0,
            legacy: Some(LegacyBlock {
                parameters: self.clone(),
                spin_slot,
            }),
        }
    }
}

/// What a legacy block remembers: the values it was minted from, and its
/// emitter's spin. An impact block has no emitter and is never retired.
pub(super) struct LegacyBlock {
    parameters: ParticleParameters,
    pub(super) spin_slot: Option<usize>,
}

impl LegacyBlock {
    pub(super) fn is_permanent(&self) -> bool {
        self.spin_slot.is_none()
    }
}

/// Mint the impact burst's blocks, the first in the pool.
pub(super) fn mint_impact_blocks(blocks: &mut Blocks) {
    let size_curve: Arc<[f32]> = Arc::from([0.18, 0.12, 0.0]);
    let opacity_curve: Arc<[f32]> = Arc::from([1.0, 0.7, 0.0]);
    for index in 0..IMPACT_PARTICLE_COUNT {
        let parameters = ParticleParameters {
            lifetime: 0.18 * (0.8 + index as f32 * 0.025),
            buoyancy: 0.0,
            drag: 4.0,
            size_curve: Arc::clone(&size_curve),
            opacity_curve: Arc::clone(&opacity_curve),
            collection: 0,
            tint: [1.0, 0.88, 0.45],
        };
        blocks.mint(parameters.block(None));
    }
}

struct SpinSlot {
    emitter: EntityId,
    rate: f32,
    live: usize,
    current_block: Option<usize>,
    active_index: usize,
}

/// The spin and live count of each emitter with particles alive.
pub(super) struct EmitterSpins {
    slots: Vec<Option<SpinSlot>>,
    free: Vec<usize>,
    active: Vec<usize>,
    by_emitter: HashMap<EntityId, usize>,
}

impl EmitterSpins {
    pub(super) fn new() -> Self {
        Self {
            slots: Vec::with_capacity(MAX_LIVE_PARTICLES),
            free: Vec::with_capacity(MAX_LIVE_PARTICLES),
            active: Vec::with_capacity(MAX_LIVE_PARTICLES),
            by_emitter: HashMap::with_capacity(MAX_LIVE_PARTICLES),
        }
    }

    pub(super) fn clear(&mut self) {
        self.slots.clear();
        self.free.clear();
        self.active.clear();
        self.by_emitter.clear();
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.slots.capacity()
    }

    fn slot(&self, index: usize) -> &SpinSlot {
        self.slots[index].as_ref().expect("live spin slot")
    }

    fn slot_mut(&mut self, index: usize) -> &mut SpinSlot {
        self.slots[index].as_mut().expect("live spin slot")
    }

    pub(super) fn emitter(&self, index: usize) -> EntityId {
        self.slot(index).emitter
    }

    fn slot_for(&mut self, emitter: EntityId, rate: f32) -> usize {
        if let Some(&index) = self.by_emitter.get(&emitter) {
            self.slot_mut(index).rate = rate;
            return index;
        }
        let slot = SpinSlot {
            emitter,
            rate,
            live: 0,
            current_block: None,
            active_index: self.active.len(),
        };
        let index = if let Some(index) = self.free.pop() {
            self.slots[index] = Some(slot);
            index
        } else {
            self.slots.push(Some(slot));
            self.slots.len() - 1
        };
        self.active.push(index);
        self.by_emitter.insert(emitter, index);
        index
    }

    pub(super) fn enter(&mut self, index: usize) {
        self.slot_mut(index).live += 1;
    }

    /// One of the slot's particles left, and `retired`, its block, with it.
    pub(super) fn leave(&mut self, index: usize, retired: Option<usize>) {
        let slot = self.slot_mut(index);
        slot.live -= 1;
        // Forgotten before it is reused: the emitter must never take a later
        // tenant of this block for its own parameters.
        if retired.is_some() && slot.current_block == retired {
            slot.current_block = None;
        }
        if slot.live > 0 {
            return;
        }
        let slot = self.slots[index].take().expect("empty spin slot");
        self.by_emitter.remove(&slot.emitter);
        self.active.swap_remove(slot.active_index);
        if let Some(&moved) = self.active.get(slot.active_index) {
            self.slot_mut(moved).active_index = slot.active_index;
        }
        self.free.push(index);
    }
}

impl ParticlePool {
    /// Level setup supplies the resolved collection before any particle exists.
    pub fn configure_impact_collection(&mut self, collection: usize) {
        if self.blocks.get(0).collection == collection {
            return;
        }
        assert!(
            self.is_empty(),
            "impact collection changes require an empty pool"
        );
        for index in 0..IMPACT_PARTICLE_COUNT {
            self.blocks.get_mut(index).collection = collection;
        }
    }

    pub fn live_count(&self, emitter: EntityId) -> usize {
        self.spins
            .by_emitter
            .get(&emitter)
            .map_or(0, |&slot| self.spins.slot(slot).live)
    }

    pub fn spin_slot_count(&self) -> usize {
        self.spins.active.len()
    }

    /// Drops the newest spawn at the additive budget; existing particles
    /// survive. Producers enforce their per-emitter headroom using
    /// `live_count` first.
    pub fn spawn_emitter(
        &mut self,
        emitter: EntityId,
        parameters: &ParticleParameters,
        position: Vec3,
        velocity: Vec3,
        spin: f32,
    ) -> bool {
        if !self.admit(ParticleBlend::Additive) {
            return false;
        }
        let slot = self.spins.slot_for(emitter, spin);
        let current = self.spins.slot(slot).current_block.filter(|&index| {
            let legacy = self.blocks.get(index).legacy.as_ref();
            legacy.is_some_and(|legacy| legacy.parameters == *parameters)
        });
        let block = current.unwrap_or_else(|| {
            let minted = self.blocks.mint(parameters.block(Some(slot))).index;
            self.spins.slot_mut(slot).current_block = Some(minted);
            minted
        });
        self.push(block, parameters.birth(position, velocity, 0.0));
        true
    }

    /// Impacts use permanent blocks and therefore never mint or clone curves.
    pub fn spawn_impact(&mut self, position: Vec3, velocity: Vec3, index: usize) -> bool {
        assert!(
            index < IMPACT_PARTICLE_COUNT,
            "impact particle index out of range"
        );
        if !self.admit(ParticleBlend::Additive) {
            return false;
        }
        let legacy = self.blocks.get(index).legacy.as_ref();
        let birth =
            legacy
                .expect("impact block")
                .parameters
                .birth(position, velocity, index as f32 * 0.73);
        self.push(index, birth);
        true
    }

    /// Turn every emitter's particles by its live spin. One generational lookup
    /// per emitter; orphans keep the last rate.
    pub(super) fn turn_with_emitters(&mut self, registry: &EntityRegistry, delta: f32) {
        if self.spins.active.is_empty() {
            return;
        }
        for &index in &self.spins.active {
            let slot = self.spins.slots[index].as_mut().expect("live spin slot");
            if let Ok(emitter) = registry.get_component::<BillboardEmitterComponent>(slot.emitter) {
                slot.rate = emitter.spin_rate;
            }
        }
        for (rotation, &block) in self.rotations.iter_mut().zip(&self.block_indices) {
            if let Some(slot) = self.blocks.get(block as usize).spin_slot() {
                *rotation += self.spins.slot(slot).rate * delta;
            }
        }
    }
}

impl ParameterBlock {
    pub(super) fn spin_slot(&self) -> Option<usize> {
        self.legacy.as_ref().and_then(|legacy| legacy.spin_slot)
    }

    pub(super) fn is_permanent(&self) -> bool {
        self.legacy.as_ref().is_some_and(LegacyBlock::is_permanent)
    }
}
