// Named, layered particle effects and the registry that resolves them.
// See: context/lib/entity_model.md §8 · context/lib/scripting.md §2

mod defaults;
mod validate;

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::sync::Arc;

use super::named_declarations::keep_named;
use crate::data_descriptors::DescriptorError;

pub use defaults::{ENGINE_BLOOD, ENGINE_CHIPS, ENGINE_DUST, ENGINE_SPARKS, engine_particles};
pub use validate::ParticleFieldError;

/// Starts every name the engine registers. A mod's own is refused.
pub const ENGINE_NAME_PREFIX: &str = "@postretro.";

/// The longest effect or surface name, so any of them fits the wire.
pub const MAX_PARTICLE_NAME_BYTES: usize = 256;

/// Scatter bias of a layer that authors none. Provisional: tuned in-engine.
pub const DEFAULT_SCATTER_BIAS: f32 = 60.0;

/// The `kind` an effect's handle carries.
pub const PARTICLES_KIND: &str = "particles";

/// Names one registry warns about, so a host's cues cannot grow it for ever.
const MAX_WARNED_NAMES: usize = 256;

/// The name of the effect a script's handle refers to, or `None` for a value
/// that is no handle. Only a manifest's own list declares an effect, so whatever
/// else the handle holds is ignored.
pub fn effect_handle_name(handle: &serde_json::Value) -> Option<&str> {
    if handle.get("kind")?.as_str()? != PARTICLES_KIND {
        return None;
    }
    handle.get("name")?.as_str().filter(|name| !name.is_empty())
}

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

/// Which way the cone a layer's particles leave in points.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ParticleDirection {
    /// The source's way out: a surface's normal, the top of an emitter's
    /// entity, the back of a projectile in flight. Up for a throw with none.
    #[default]
    Normal,
    /// The world's up, whatever the source.
    Up,
    /// On along the shot. `Normal` where no shot was fired.
    Shot,
    /// As the shot would bounce. `Normal` where no shot was fired.
    Reflect,
    /// Along the axes of the emitter's entity; the world's on a trail or a
    /// throw. Only its direction counts, and it is never zero.
    Along([f32; 3]),
}

/// Where particles start, filled evenly about the source.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpawnArea {
    /// Radius in metres.
    Sphere(f32),
    /// Full side lengths in metres. Turns with an emitter's entity.
    Box([f32; 3]),
}

/// Which of its sprite's frames a particle shows.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum ParticleFrames {
    /// Once through over its own life.
    #[default]
    OverLifetime,
    /// One, drawn at spawn.
    Random,
    /// In turn at this many a second, looping.
    PerSecond(f32),
}

/// What a colliding particle does where it meets the world. A layer without one
/// passes through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ParticleCollide {
    /// It ends there.
    Die,
    /// It comes to rest there for the remainder of its life.
    Stick,
    /// It bounces, keeping this share of its speed.
    Bounce(f32),
}

/// Multiplies the field it is named for, sampled evenly from birth to death.
/// Never empty; a single value holds throughout.
pub type LifetimeCurve<T = f32> = Arc<[T]>;

/// One layer of an effect: the particles it throws and how they move and draw.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleLayer {
    pub blend: ParticleBlend,
    /// A sprite collection's name.
    pub sprite: String,

    /// Holds the layer back. Drawn once a throw or emitter.
    pub delay_ms: DrawRange,
    /// How many particles leave at once when the delay ends, both ends
    /// included. Drawn once a throw or emitter; zeros throw none.
    pub burst: [u32; 2],
    /// Particles a second from the end of the delay; 0 emits none.
    pub rate: f32,
    /// How long `rate` runs. `None` has no end, which only an emitter allows.
    pub duration_ms: Option<f32>,
    pub lifetime_ms: DrawRange,

    /// `None` starts every particle at the source's point.
    pub spawn_area: Option<SpawnArea>,
    pub direction: ParticleDirection,
    /// Half-angle of the cone the particles leave in; 180 is every way.
    pub spread_degrees: f32,
    /// Metres per second.
    pub speed: DrawRange,
    /// Share of the source's velocity a particle leaves with.
    pub inherit_velocity: f32,
    /// Multiplies the gravity where the particle is.
    pub gravity_scale: DrawRange,
    /// How fast it slows, per second: 1 leaves about a third of its speed after
    /// a second.
    pub drag: DrawRange,
    pub collide: Option<ParticleCollide>,

    /// Metres across. `None` keeps the art's own size.
    pub size: Option<DrawRange>,
    pub size_over_lifetime: LifetimeCurve,
    pub rotation_degrees: DrawRange,
    pub spin_degrees_per_second: DrawRange,
    /// Draws a particle as a streak this much of its travel long, the top of its
    /// art leading; 0 does not.
    pub stretch_ms: f32,
    pub frames: ParticleFrames,
    /// A particle takes one shade between the two.
    pub color: [[f32; 3]; 2],
    pub color_over_lifetime: LifetimeCurve<[f32; 3]>,
    /// Share of the sprite drawn. With no opacity field to multiply, it is
    /// the whole of it.
    pub opacity_over_lifetime: LifetimeCurve,
    pub emissive: DrawRange,
    pub emissive_over_lifetime: LifetimeCurve,
    /// How far an additive layer's glow leans toward a light behind it, on
    /// fog's scale from 0 to 100.
    pub scatter_bias: f32,
    /// Whether it is drawn on the world's pixel grid.
    pub pixel_look: bool,
}

impl ParticleLayer {
    /// A layer with every optional field as an author who omits it gets it. It
    /// throws nothing until `burst` or `rate` is set.
    pub fn new(blend: ParticleBlend, sprite: &str, lifetime_ms: DrawRange) -> Self {
        let flat: LifetimeCurve = Arc::new([1.0]);
        Self {
            blend,
            sprite: sprite.to_owned(),
            delay_ms: DrawRange::ZERO,
            burst: [0, 0],
            rate: 0.0,
            duration_ms: None,
            lifetime_ms,
            spawn_area: None,
            direction: ParticleDirection::Normal,
            spread_degrees: 0.0,
            speed: DrawRange::ZERO,
            inherit_velocity: 0.0,
            gravity_scale: DrawRange::ZERO,
            drag: DrawRange::ZERO,
            collide: None,
            size: None,
            size_over_lifetime: Arc::clone(&flat),
            rotation_degrees: DrawRange::ZERO,
            spin_degrees_per_second: DrawRange::ZERO,
            stretch_ms: 0.0,
            frames: ParticleFrames::OverLifetime,
            color: [[1.0; 3]; 2],
            color_over_lifetime: Arc::new([[1.0; 3]]),
            opacity_over_lifetime: Arc::clone(&flat),
            emissive: DrawRange::ZERO,
            emissive_over_lifetime: flat,
            scatter_bias: DEFAULT_SCATTER_BIAS,
            pixel_look: true,
        }
    }
}

/// A named effect. A throw holds its layers for as long as it runs, so a reload
/// that replaces the effect never changes one in flight.
#[derive(Debug, Clone, PartialEq)]
pub struct ParticleEffect {
    pub name: String,
    pub layers: Arc<[ParticleLayer]>,
}

/// The effects this machine knows, by name: the mod's own and the engine's.
/// Each peer resolves them from its own content: they never ride the wire and
/// stay out of every digest.
#[derive(Debug, Clone, Default)]
pub struct ParticleEffectRegistry {
    effects: Vec<ParticleEffect>,
    /// Names already reported missing.
    warned: RefCell<BTreeSet<String>>,
}

impl PartialEq for ParticleEffectRegistry {
    fn eq(&self, other: &Self) -> bool {
        self.effects == other.effects
    }
}

impl ParticleEffectRegistry {
    pub fn new(effects: Vec<ParticleEffect>) -> Self {
        Self {
            effects,
            warned: RefCell::default(),
        }
    }

    /// Keep a manifest's `particles` in authored order. An entry that is
    /// malformed, out of range or a later duplicate is dropped whole with a
    /// warning naming its key path, and the others stand.
    pub fn from_declarations(
        scope: &str,
        entries: impl IntoIterator<Item = Result<ParticleEffect, DescriptorError>>,
    ) -> Self {
        Self::new(keep_named(
            scope,
            "particles",
            "particle effect",
            entries,
            |effect| &effect.name,
            |effect| effect.validate().map_err(|error| error.to_string()),
        ))
    }

    /// The effect registered as `name`, the engine's included.
    pub fn get(&self, name: &str) -> Option<&ParticleEffect> {
        self.effects
            .iter()
            .chain(engine_particles())
            .find(|effect| effect.name == name)
    }

    /// [`Self::get`] for a throw or an emitter: a name this machine lacks warns
    /// the first time, however often it is thrown.
    pub fn resolve(&self, name: &str) -> Option<&ParticleEffect> {
        let effect = self.get(name);
        if effect.is_none() && self.first_miss(name) {
            log::warn!("[Particles] no effect named `{name}` is registered; it draws nothing");
        }
        effect
    }

    fn first_miss(&self, name: &str) -> bool {
        let mut warned = self.warned.borrow_mut();
        warned.len() < MAX_WARNED_NAMES && !warned.contains(name) && warned.insert(name.to_owned())
    }

    /// Every effect, the mod's first and then the engine's.
    pub fn iter(&self) -> impl Iterator<Item = &ParticleEffect> {
        self.effects.iter().chain(engine_particles())
    }

    /// Whether the mod declares none. The engine's are always there.
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }
}

#[cfg(test)]
mod tests;
