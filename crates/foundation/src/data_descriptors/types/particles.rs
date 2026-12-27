// Named, layered particle effects and the registry that resolves them.
// See: context/lib/entity_model.md §8 · context/lib/scripting.md §2

use std::sync::Arc;

/// A value drawn evenly between two ends for each particle. A single authored
/// value has equal ends.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawRange {
    pub min: f32,
    pub max: f32,
}

impl DrawRange {
    pub const ZERO: Self = Self::fixed(0.0);

    pub const fn new(min: f32, max: f32) -> Self {
        Self { min, max }
    }

    pub const fn fixed(value: f32) -> Self {
        Self {
            min: value,
            max: value,
        }
    }

    /// The value at `unit`, a draw in `[0, 1)`. Equal ends return exactly that
    /// value.
    pub fn at(self, unit: f32) -> f32 {
        self.min + (self.max - self.min) * unit
    }
}

/// How a layer's sprites meet what is behind them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ParticleBlend {
    /// Adds its light. Writes no depth.
    Additive,
    /// Covers: cut at half alpha, opaque, writes depth.
    Cutout,
}

/// What a colliding particle does where it meets the world. A layer without one
/// passes through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParticleCollide {
    /// It comes to rest there for the remainder of its life.
    Stick,
}

/// One layer of an effect: the particles it throws and how they move and draw.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleLayer {
    pub blend: ParticleBlend,
    /// A sprite collection's name.
    pub sprite: String,
    /// How many particles one throw makes, both ends included.
    pub burst: [u32; 2],
    pub lifetime_ms: DrawRange,
    /// Metres per second.
    pub speed: DrawRange,
    /// Half-angle of the cone the particles leave in, about the surface normal.
    pub spread_degrees: f32,
    /// Multiplies the gravity where the particle is.
    pub gravity_scale: DrawRange,
    /// Share of its speed a particle loses each second.
    pub drag: DrawRange,
    /// Metres across.
    pub size: DrawRange,
    pub collide: Option<ParticleCollide>,
}

/// A named effect. A throw holds its layers for as long as it runs, so a reload
/// that replaces the effect never changes one in flight.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleEffect {
    pub name: String,
    pub layers: Arc<[ParticleLayer]>,
}

/// The effects this machine knows, by name. Each peer resolves them from its own
/// content: they never ride the wire and stay out of every digest.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParticleEffectRegistry {
    effects: Vec<ParticleEffect>,
}

impl ParticleEffectRegistry {
    pub fn new(effects: Vec<ParticleEffect>) -> Self {
        Self { effects }
    }

    pub fn get(&self, name: &str) -> Option<&ParticleEffect> {
        self.effects.iter().find(|effect| effect.name == name)
    }

    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }
}
