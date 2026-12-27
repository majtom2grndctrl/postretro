// Throwing one layer of an effect into the pool.
// See: context/lib/entity_model.md §8.

use std::sync::Arc;

use glam::Vec3;
use postretro_foundation::ParticleLayer;

use super::{Look, ParameterBlock, ParticleDraws, ParticlePool};
use crate::trigger_pools::SplitMix64;
use crate::weapon::spread::sample_cone_direction;

/// One layer thrown at one point.
pub struct LayerThrow<'a> {
    pub layer: &'a ParticleLayer,
    /// The layer's sprite collection, as the collector numbers it.
    pub collection: usize,
    pub origin: Vec3,
    /// The way out: the middle of the cone the particles leave in.
    pub normal: Vec3,
    /// Every draw of the throw comes from this, so equal seeds throw alike.
    pub seed: u64,
}

/// A throw's draws, in a fixed order.
struct Draws(SplitMix64);

impl Draws {
    /// The next draw in `[0, 1)`.
    fn unit(&mut self) -> f32 {
        (self.0.next_u64() >> 40) as f32 / (1 << 24) as f32
    }

    /// A whole number from `min` to `max`, both included.
    fn count(&mut self, [min, max]: [u32; 2]) -> u32 {
        let span = max.saturating_sub(min);
        let step = (f64::from(self.unit()) * (f64::from(span) + 1.0)) as u32;
        min + step.min(span)
    }
}

impl ParticlePool {
    /// Throw the layer's burst. Past the live budget the rest is dropped, and
    /// those already thrown are unchanged. Returns how many were thrown.
    pub fn throw_layer(&mut self, throw: &LayerThrow<'_>) -> usize {
        let layer = throw.layer;
        let mut draws = Draws(SplitMix64::new(throw.seed));
        let count = draws.count(layer.burst) as usize;
        let mut block = None;
        for thrown in 0..count {
            if !self.admit() {
                return thrown;
            }
            // Minted with its first particle, so a refused throw leaves none.
            let block = *block.get_or_insert_with(|| {
                self.mint_block(ParameterBlock {
                    size_curve: Arc::clone(&layer.size_over_lifetime),
                    opacity_curve: Arc::clone(&layer.opacity_over_lifetime),
                    look: Look {
                        color_curve: Arc::clone(&layer.color_over_lifetime),
                        emissive_curve: Arc::clone(&layer.emissive_over_lifetime),
                        frames: layer.frames,
                        stretch: layer.stretch_ms / 1000.0,
                        scatter_bias: layer.scatter_bias,
                        pixel_look: layer.pixel_look,
                    },
                    collection: throw.collection,
                    blend: layer.blend,
                    collide: layer.collide,
                    draws: None,
                    live: 0,
                    spin_slot: None,
                })
            });
            let direction = sample_cone_direction(
                throw.normal,
                layer.spread_degrees.to_radians(),
                draws.unit(),
                draws.unit(),
            );
            let speed = layer.speed.at(draws.unit());
            let own = ParticleDraws {
                lifetime: layer.lifetime_ms.at(draws.unit()) / 1000.0,
                gravity_scale: layer.gravity_scale.at(draws.unit()),
                drag: layer.drag.at(draws.unit()),
                size: {
                    let size = draws.unit();
                    layer.size.map(|range| range.at(size))
                },
                color: {
                    let shade = draws.unit();
                    let [from, to] = layer.color;
                    std::array::from_fn(|c| from[c] + (to[c] - from[c]) * shade)
                },
                emissive: layer.emissive.at(draws.unit()),
                frame: draws.unit(),
            };
            let rotation = layer.rotation_degrees.at(draws.unit()).to_radians();
            self.push(block, own, throw.origin, direction * speed, rotation);
        }
        count
    }
}
