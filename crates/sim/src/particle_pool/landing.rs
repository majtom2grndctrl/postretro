// What a step's landings struck, for whatever marks a surface.
// See: context/lib/entity_model.md §8.

use glam::Vec3;
use postretro_foundation::SurfaceId;

use super::block::BlockRef;
use super::{ParticlePool, ParticleWorld};

/// Landings one step reports. A frame's casts are far fewer, so only a frame
/// with no limit on them can pass it, and what comes after goes unreported.
pub const MAX_LANDINGS: usize = 1_024;

/// Where a piece met a surface that ends its flight or holds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Contact {
    pub(super) point: Vec3,
    pub(super) normal: Vec3,
    /// The texture there, which outlives a reload of the surfaces where the
    /// surface itself might not.
    pub(super) texture: Option<u16>,
    pub(super) mover: Option<u32>,
}

/// One piece's landing: it stuck, came to rest after its bounces, or died
/// where it hit. A bounce that flies on is none, and the sky takes none.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    /// On the surface itself, which the piece stops short of.
    pub point: Vec3,
    pub normal: Vec3,
    /// The surface that claims the texture there. `None` where none does.
    pub surface: Option<SurfaceId>,
    /// The mover it met, whose surface moves on; `None` on static geometry.
    pub mover: Option<u32>,
    /// What the pieces of its layer share, which may be gone by now.
    pub block: BlockRef,
}

impl ParticlePool {
    /// The latest step's landings, in no order that means anything. A piece
    /// whose whole life passes inside one stalled frame reports none.
    pub fn landings(&self) -> &[Landing] {
        &self.landings
    }

    pub(super) fn land(&mut self, index: usize, contact: Contact, world: &impl ParticleWorld) {
        if self.landings.len() >= MAX_LANDINGS {
            return;
        }
        let Contact {
            point,
            normal,
            texture,
            mover,
        } = contact;
        self.landings.push(Landing {
            point,
            normal,
            surface: texture.and_then(|texture| world.surface_of(texture)),
            mover,
            block: self.blocks.named(self.block_indices[index] as usize),
        });
    }
}
