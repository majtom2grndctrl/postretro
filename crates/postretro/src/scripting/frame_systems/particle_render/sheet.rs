// What the collector knows of each collection's art: its size in the world, and
// the frame a particle or projectile body shows of it.
// See: context/lib/rendering_pipeline.md §7.4

use postretro_foundation::ParticleFrames;
use postretro_sim::particle_pool::ParticleView;

use super::ParticleRenderCollector;

/// Pixels of a sprite's art to a metre of the world.
const ART_PIXELS_PER_METER: f32 = 32.0;

/// One registered collection's art, and how a projectile body plays it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SpriteArt {
    /// Frames in the sheet, at least one.
    pub(crate) frame_count: u32,
    /// Pixels across one frame.
    pub(crate) width: u32,
    /// Seconds a body takes to play every frame once.
    pub(crate) body_loop: f32,
    /// A body's emissive strength.
    pub(crate) body_emissive: f32,
}

impl Default for SpriteArt {
    fn default() -> Self {
        Self {
            frame_count: 1,
            width: 1,
            body_loop: 1.0,
            body_emissive: 0.0,
        }
    }
}

impl SpriteArt {
    /// Metres across at the art's own size.
    pub(super) fn size(&self) -> f32 {
        self.width as f32 / ART_PIXELS_PER_METER
    }

    /// The frame `particle` shows now.
    pub(super) fn particle_frame(&self, particle: &ParticleView) -> u32 {
        // A share of the sheet holds its last frame from 1 on.
        let at_share =
            |share: f32| ((share * self.frame_count as f32) as u32).min(self.frame_count - 1);
        match particle.frames {
            ParticleFrames::OverLifetime => at_share(particle.age / particle.lifetime),
            ParticleFrames::Random => at_share(particle.frame_draw),
            ParticleFrames::PerSecond(rate) => (particle.age * rate) as u32 % self.frame_count,
        }
    }

    /// The frame a projectile body shows at flipbook age `age`.
    pub(super) fn body_frame(&self, age: f32) -> u32 {
        let step = (self.body_loop / self.frame_count as f32).max(1.0e-6);
        (age / step) as u32 % self.frame_count
    }
}

impl ParticleRenderCollector {
    /// Tell the collector what a registered collection draws. Until told, it
    /// takes the art for one frame a pixel wide.
    pub(crate) fn set_sprite_art(&mut self, collection: usize, art: SpriteArt) {
        self.buffers[collection].art = art;
    }

    /// The frame a projectile body drawn from `collection` shows at flipbook age
    /// `age`, for a draw that packs its own copy of the body.
    pub(crate) fn body_frame(&self, collection: usize, age: f32) -> u32 {
        self.buffers[collection].art.body_frame(age)
    }
}
