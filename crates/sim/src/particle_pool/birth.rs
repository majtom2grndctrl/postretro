// One particle's own values, drawn once as it is born.
// See: context/lib/entity_model.md §8.

use glam::Vec3;
use postretro_foundation::ParticleLayer;

use super::draws::Draws;
use super::flight::MIN_STANDOFF;
use super::source::EffectSource;
use crate::weapon::spread::sample_cone_direction;

/// What moves and ages a particle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Motion {
    /// Seconds.
    pub(super) lifetime: f32,
    /// Multiplies the gravity where the particle is.
    pub(super) gravity_scale: f32,
    /// How fast it slows, per second.
    pub(super) drag: f32,
    /// Radians a second.
    pub(super) spin: f32,
}

/// How a particle draws, before its layer's curves.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Shade {
    /// Metres across, which the size curve multiplies. `None` keeps the art's.
    pub(super) size: Option<f32>,
    pub(super) color: [f32; 3],
    pub(super) emissive: f32,
    /// Picks the frame of a layer that holds one, in `[0, 1)`.
    pub(super) frame: f32,
}

/// A particle about to enter the pool.
pub(super) struct Birth {
    /// Where its source was, from which a colliding particle's path runs.
    pub(super) source: Vec3,
    pub(super) position: Vec3,
    pub(super) velocity: Vec3,
    /// Radians.
    pub(super) rotation: f32,
    /// Seconds old at the start of the coming step; negative for one born
    /// inside it.
    pub(super) age: f32,
    pub(super) motion: Motion,
    pub(super) shade: Shade,
}

impl Birth {
    /// Draw one of `layer`'s particles as it leaves `source`.
    pub(super) fn draw(
        layer: &ParticleLayer,
        source: &EffectSource,
        age: f32,
        mut draws: Draws,
    ) -> Self {
        let mut unit = || draws.unit();
        let way = sample_cone_direction(
            source.way(layer.direction),
            layer.spread_degrees.to_radians(),
            unit(),
            unit(),
        );
        let speed = layer.speed.at(unit());
        let motion = Motion {
            lifetime: layer.lifetime_ms.at(unit()) / 1000.0,
            gravity_scale: layer.gravity_scale.at(unit()),
            drag: layer.drag.at(unit()),
            spin: layer.spin_degrees_per_second.at(unit()).to_radians(),
        };
        let size = unit();
        let shade = unit();
        let [from, to] = layer.color;
        let shade = Shade {
            size: layer.size.map(|range| range.at(size)),
            color: std::array::from_fn(|c| from[c] + (to[c] - from[c]) * shade),
            emissive: layer.emissive.at(unit()),
            frame: unit(),
        };
        let rotation = layer.rotation_degrees.at(unit()).to_radians();
        let off = if layer.collide.is_some() && !source.struck {
            source.normal.normalize_or(Vec3::Y) * MIN_STANDOFF
        } else {
            Vec3::ZERO
        };
        Self {
            source: source.point + off,
            position: source.start(layer.spawn_area, [unit(), unit(), unit()]) + off,
            velocity: way * speed + source.velocity * layer.inherit_velocity,
            rotation,
            age,
            motion,
            shade,
        }
    }
}
