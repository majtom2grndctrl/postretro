//! What a level loaded beside the running one will hold, priced before its
//! first pool exists.
//! See: context/lib/rendering_pipeline.md §4 (Seam windows, Fit guard)

use postretro_level_format::level_load_cost::{LevelLoadCost, LoadTerm};
use postretro_level_format::memory_target::{
    SHARED_FRAME_STAGING_BYTES, SHARED_UPLOAD_BLOCK_BYTES,
};
use postretro_level_format::pool_window_cost::WindowRoleBytes;
use postretro_memory::{Family, Ledger, Lifetime};
use postretro_render_cpu::planar_reflection::planar_preset;

use super::super::Renderer;
use super::super::fog_pass::scatter_dims_for;
use crate::lighting::lightmap::WARM_STAGING_TOTAL_BYTES;

/// Bytes a texel of a scene-colour target takes, and one of its depth.
const COLOUR_TEXEL_BYTES: u64 = 8;
const DEPTH_TEXEL_BYTES: u64 = 4;

/// The small buffers of a set that its sections do not price: lights and their
/// descriptors, uniforms and stand-ins, the readbacks a developer build adds.
/// Provisional.
const UNPRICED_BYTES: u64 = 4 << 20;

/// What a load's sections and its scene say of its size.
#[derive(Debug, Clone, Copy)]
pub struct LoadPrice<'a> {
    /// Its own bytes, a family that does not stream whole among them.
    pub own: &'a LevelLoadCost,
    /// Its streamed pools at the sizes they are first made at.
    pub first_pools: WindowRoleBytes,
    pub streams_lightmap: bool,
    /// Worldspawn's fog pixel scale.
    pub fog_pixel_scale: u32,
    /// Whether it draws a fluid that may reflect.
    pub draws_fluid: bool,
}

/// What a load beside the running level will hold once it is built.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoadBytes {
    /// All of it but its shadow maps, which it shares with other levels.
    pub total: u64,
    /// The part of it a build makes while its geometry is parked: textures
    /// and models.
    pub parked: u64,
}

impl Renderer {
    /// Price a load for [`Self::price_load_beside`], at the scene's extent and
    /// the kept reflection tier now.
    pub fn load_bytes(&self, load: LoadPrice<'_>) -> LoadBytes {
        let extent = self.scene_extent();
        let scene = (extent.width, extent.height);
        let sum = |bytes: &[u64]| bytes.iter().copied().fold(0, u64::saturating_add);
        let texels =
            |(width, height): (u32, u32)| u64::from(width).saturating_mul(u64::from(height));
        let fog = scatter_dims_for(scene.0, scene.1, load.fog_pixel_scale);
        let mut targets = texels(fog).saturating_mul(COLOUR_TEXEL_BYTES);
        if load.draws_fluid {
            let quality = self.reflection_quality();
            let reflection = quality.target_extent(scene).map_or(0, texels);
            let mirror =
                planar_preset(quality).map_or(0, |preset| texels(preset.target_extent(scene)));
            let fluid =
                sum(&[reflection, mirror]).saturating_mul(COLOUR_TEXEL_BYTES + DEPTH_TEXEL_BYTES);
            targets = sum(&[targets, fluid]);
        }
        let staging = match load.streams_lightmap {
            true => WARM_STAGING_TOTAL_BYTES,
            false => 0,
        };
        let pools = load.first_pools;
        let [textures, models] =
            [LoadTerm::WorldTextures, LoadTerm::Models].map(|term| load.own.bytes(term));
        // Summed so that a damaged file's figures refuse the load, never wrap
        // to a small one.
        LoadBytes {
            total: sum(&[
                load.own.total(),
                pools.sh,
                pools.lightmap.lightmap,
                pools.lightmap.mask,
                targets,
                staging,
                UNPRICED_BYTES,
            ]),
            parked: sum(&[textures, models]),
        }
    }
}

/// The staging a build or a resize may add to what the device keeps now: the
/// upload thread's blocks and the frame's.
pub(super) fn staging_to_come(ledger: &Ledger) -> u64 {
    (SHARED_UPLOAD_BLOCK_BYTES + SHARED_FRAME_STAGING_BYTES)
        .saturating_sub(ledger.bytes_of(Family::Staging, Lifetime::Device))
}
