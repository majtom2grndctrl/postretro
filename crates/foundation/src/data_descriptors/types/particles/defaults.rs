// The engine's own effects: what a hit throws until a mod says otherwise.
// `sdk/lib/data_script/particles.{ts,luau}` hand authors the same layers.
// See: context/lib/entity_model.md §8

use std::sync::{Arc, LazyLock};

use super::{
    DrawRange, ParticleBlend, ParticleCollide, ParticleDirection, ParticleEffect, ParticleFrames,
    ParticleLayer,
};

pub const ENGINE_SPARKS: &str = "@postretro.sparks";
pub const ENGINE_DUST: &str = "@postretro.dust";
pub const ENGINE_CHIPS: &str = "@postretro.chips";
pub const ENGINE_BLOOD: &str = "@postretro.blood";

static ENGINE_PARTICLES: LazyLock<[ParticleEffect; 4]> = LazyLock::new(|| {
    [
        effect(ENGINE_SPARKS, [sparks()]),
        effect(ENGINE_DUST, [puff()]),
        effect(ENGINE_CHIPS, [chips(), puff()]),
        effect(ENGINE_BLOOD, [drops(), spray()]),
    ]
});

/// Every effect the engine registers.
pub fn engine_particles() -> &'static [ParticleEffect] {
    ENGINE_PARTICLES.as_slice()
}

fn effect<const LAYERS: usize>(name: &str, layers: [ParticleLayer; LAYERS]) -> ParticleEffect {
    ParticleEffect {
        name: name.to_owned(),
        layers: Arc::new(layers),
    }
}

/// Hot metal off a hard surface.
fn sparks() -> ParticleLayer {
    ParticleLayer {
        burst: [8, 14],
        direction: ParticleDirection::Reflect,
        spread_degrees: 55.0,
        speed: DrawRange::new(5.0, 11.0),
        gravity_scale: DrawRange::fixed(1.0),
        stretch_ms: 30.0,
        color_over_lifetime: Arc::new([[1.0, 0.9, 0.5], [1.0, 0.3, 0.05]]),
        emissive: DrawRange::fixed(3.0),
        ..ParticleLayer::new(
            ParticleBlend::Additive,
            "impact/spark",
            DrawRange::new(140.0, 320.0),
        )
    }
}

/// A little powder hanging where the shot struck.
fn puff() -> ParticleLayer {
    ParticleLayer {
        burst: [3, 5],
        spread_degrees: 50.0,
        speed: DrawRange::new(0.3, 1.2),
        gravity_scale: DrawRange::fixed(-0.05),
        drag: DrawRange::fixed(2.0),
        size: Some(DrawRange::new(0.25, 0.4)),
        size_over_lifetime: Arc::new([0.5, 1.0, 1.4]),
        rotation_degrees: DrawRange::new(0.0, 360.0),
        color: [[0.6, 0.57, 0.52], [0.8, 0.77, 0.72]],
        opacity_over_lifetime: Arc::new([0.7, 0.4, 0.0]),
        ..ParticleLayer::new(
            ParticleBlend::Additive,
            "impact/dust",
            DrawRange::new(500.0, 900.0),
        )
    }
}

/// Bits of the wall, which fall and settle. Paler than most stone, to show against it.
fn chips() -> ParticleLayer {
    ParticleLayer {
        burst: [4, 7],
        direction: ParticleDirection::Reflect,
        spread_degrees: 45.0,
        speed: DrawRange::new(2.0, 5.0),
        gravity_scale: DrawRange::fixed(1.0),
        drag: DrawRange::fixed(0.2),
        collide: Some(ParticleCollide::Bounce(0.3)),
        rotation_degrees: DrawRange::new(0.0, 360.0),
        spin_degrees_per_second: DrawRange::new(-540.0, 540.0),
        frames: ParticleFrames::Random,
        color: [[0.7, 0.68, 0.63], [1.2, 1.16, 1.08]],
        ..ParticleLayer::new(
            ParticleBlend::Cutout,
            "impact/chip",
            DrawRange::new(900.0, 1600.0),
        )
    }
}

/// Heavy drops, which stay where they fall.
fn drops() -> ParticleLayer {
    ParticleLayer {
        burst: [6, 10],
        spread_degrees: 45.0,
        speed: DrawRange::new(1.5, 4.0),
        gravity_scale: DrawRange::fixed(1.0),
        drag: DrawRange::fixed(0.3),
        collide: Some(ParticleCollide::Stick),
        rotation_degrees: DrawRange::new(0.0, 360.0),
        frames: ParticleFrames::Random,
        color: [[0.32, 0.01, 0.01], [0.6, 0.04, 0.03]],
        ..ParticleLayer::new(
            ParticleBlend::Cutout,
            "impact/blood",
            DrawRange::new(900.0, 1500.0),
        )
    }
}

/// Fine drops carried on by the shot.
fn spray() -> ParticleLayer {
    ParticleLayer {
        burst: [5, 9],
        direction: ParticleDirection::Shot,
        spread_degrees: 25.0,
        speed: DrawRange::new(3.0, 7.0),
        gravity_scale: DrawRange::fixed(1.0),
        drag: DrawRange::fixed(1.0),
        size: Some(DrawRange::new(0.04, 0.08)),
        stretch_ms: 25.0,
        frames: ParticleFrames::Random,
        color: [[0.32, 0.01, 0.01], [0.6, 0.04, 0.03]],
        ..ParticleLayer::new(
            ParticleBlend::Cutout,
            "impact/blood",
            DrawRange::new(250.0, 450.0),
        )
    }
}
