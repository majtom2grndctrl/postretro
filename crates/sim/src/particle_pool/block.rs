// What many particles share, held once and named by index.
// See: context/lib/entity_model.md §8.

use std::sync::Arc;

use postretro_foundation::{
    LifetimeCurve, ParticleBlend, ParticleCollide, ParticleFrames, ParticleLayer,
};

use super::legacy::LegacyBlock;
use crate::scripting_systems::{eval_color_curve, eval_curve};

/// A lifetime curve. Most hold one value, read without following a pointer.
#[derive(Clone, Debug)]
pub(super) enum Curve<T> {
    Flat(T),
    Keys(LifetimeCurve<T>),
}

impl<T: Copy> Curve<T> {
    pub(super) fn of(curve: &LifetimeCurve<T>) -> Self {
        match **curve {
            [only] => Self::Flat(only),
            _ => Self::Keys(Arc::clone(curve)),
        }
    }
}

impl Curve<f32> {
    /// The curve `life` of the way through, from 0 to 1.
    pub(super) fn at(&self, life: f32) -> f32 {
        match self {
            Self::Flat(value) => *value,
            Self::Keys(curve) => eval_curve(curve, life),
        }
    }
}

impl Curve<[f32; 3]> {
    pub(super) fn at(&self, life: f32) -> [f32; 3] {
        match self {
            Self::Flat(value) => *value,
            Self::Keys(curve) => eval_color_curve(curve, life),
        }
    }
}

/// What every particle of a block shares.
pub(super) struct ParameterBlock {
    pub(super) size_curve: Curve<f32>,
    pub(super) opacity_curve: Curve<f32>,
    pub(super) color_curve: Curve<[f32; 3]>,
    pub(super) emissive_curve: Curve<f32>,
    pub(super) frames: ParticleFrames,
    /// Seconds.
    pub(super) stretch: f32,
    pub(super) scatter_bias: f32,
    pub(super) pixel_look: bool,
    pub(super) collection: usize,
    pub(super) blend: ParticleBlend,
    pub(super) collide: Option<ParticleCollide>,
    pub(super) live: usize,
    pub(super) legacy: Option<LegacyBlock>,
}

impl ParameterBlock {
    pub(super) fn of(layer: &ParticleLayer, collection: usize) -> Self {
        Self {
            size_curve: Curve::of(&layer.size_over_lifetime),
            opacity_curve: Curve::of(&layer.opacity_over_lifetime),
            color_curve: Curve::of(&layer.color_over_lifetime),
            emissive_curve: Curve::of(&layer.emissive_over_lifetime),
            frames: layer.frames,
            stretch: layer.stretch_ms / 1000.0,
            scatter_bias: layer.scatter_bias,
            pixel_look: layer.pixel_look,
            collection,
            blend: layer.blend,
            collide: layer.collide,
            live: 0,
            legacy: None,
        }
    }
}

/// A block as its minter remembers it. The block goes with its last particle,
/// and `id` tells it from a later tenant of its slot.
#[derive(Clone, Copy)]
pub(super) struct BlockRef {
    pub(super) index: usize,
    id: u64,
}

struct Slot {
    id: u64,
    block: Option<ParameterBlock>,
}

/// Every block, in slots that are reused.
pub(super) struct Blocks {
    slots: Vec<Slot>,
    free: Vec<usize>,
    /// Never reset, so a reference held across a clear names nothing.
    minted: u64,
}

impl Blocks {
    pub(super) fn with_capacity(capacity: usize) -> Self {
        Self {
            slots: Vec::with_capacity(capacity),
            free: Vec::with_capacity(capacity),
            minted: 0,
        }
    }

    pub(super) fn get(&self, index: usize) -> &ParameterBlock {
        self.slots[index].block.as_ref().expect("live block")
    }

    pub(super) fn get_mut(&mut self, index: usize) -> &mut ParameterBlock {
        self.slots[index].block.as_mut().expect("live block")
    }

    pub(super) fn count(&self) -> usize {
        self.slots.len() - self.free.len()
    }

    /// Particles alive in the block `held` names; none once it is gone.
    pub(super) fn live_in(&self, held: BlockRef) -> usize {
        self.slots
            .get(held.index)
            .filter(|slot| slot.id == held.id)
            .and_then(|slot| slot.block.as_ref())
            .map_or(0, |block| block.live)
    }

    /// The caller adds its first particle at once: an empty block is never
    /// retired.
    pub(super) fn mint(&mut self, block: ParameterBlock) -> BlockRef {
        self.minted += 1;
        let slot = Slot {
            id: self.minted,
            block: Some(block),
        };
        let index = if let Some(index) = self.free.pop() {
            self.slots[index] = slot;
            index
        } else {
            self.slots.push(slot);
            self.slots.len() - 1
        };
        BlockRef {
            index,
            id: self.minted,
        }
    }

    pub(super) fn retire(&mut self, index: usize) {
        self.slots[index].block = None;
        self.free.push(index);
    }

    /// Drop all but the first `kept` blocks, which are left with no particles.
    pub(super) fn clear(&mut self, kept: usize) {
        self.slots.truncate(kept);
        for index in 0..kept {
            self.get_mut(index).live = 0;
        }
        self.free.clear();
    }

    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.slots.capacity()
    }
}
