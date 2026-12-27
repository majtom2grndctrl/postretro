//! What a device allows a pool: the limits its size reads, and the dense atlas's
//! shape there, its texture extent and growth in whole layers.
//! See: context/lib/rendering_pipeline.md §4 (Pool growth at device limits)

use postretro_level_format::sh_pool_size::{AtlasShape, PHYSICAL_TILE_DIMENSION, ShPoolLimits};

use super::ShResidencyDrainError;

/// The device limits a pool's size reads.
pub(in crate::render::sh_streaming) fn sh_pool_limits(limits: &wgpu::Limits) -> ShPoolLimits {
    ShPoolLimits {
        max_texture_dimension_2d: limits.max_texture_dimension_2d,
        max_texture_array_layers: limits.max_texture_array_layers,
        max_buffer_size: limits.max_buffer_size,
        max_storage_buffer_binding_size: limits.max_storage_buffer_binding_size,
    }
}

/// What the renderer asks of a shape beyond the shared sizing.
pub(in crate::render::sh_streaming) trait AtlasShapeGpu:
    Sized
{
    fn extent(self) -> wgpu::Extent3d;

    /// The shape holding `needed_slots`, which must fit the device and the
    /// whole map, sized up to `wanted_slots` as far as both allow.
    fn grown_for_slots(
        self,
        needed_slots: u32,
        wanted_slots: u32,
        whole_slots: u32,
        limits: &wgpu::Limits,
    ) -> Result<Self, ShResidencyDrainError>;
}

impl AtlasShapeGpu for AtlasShape {
    fn extent(self) -> wgpu::Extent3d {
        wgpu::Extent3d {
            width: self.tiles_per_row * PHYSICAL_TILE_DIMENSION,
            height: (self.tiles_per_layer / self.tiles_per_row) * PHYSICAL_TILE_DIMENSION,
            depth_or_array_layers: self.layers,
        }
    }

    fn grown_for_slots(
        self,
        needed_slots: u32,
        wanted_slots: u32,
        whole_slots: u32,
        limits: &wgpu::Limits,
    ) -> Result<Self, ShResidencyDrainError> {
        if needed_slots <= self.slots {
            return Ok(self);
        }
        let minimum_layers = needed_slots.div_ceil(self.tiles_per_layer);
        if minimum_layers > limits.max_texture_array_layers {
            return Err(ShResidencyDrainError::GpuDeviceLimit {
                reason: "streamed dense pool cannot append enough texture-array layers",
            });
        }
        let whole_layers = whole_slots.div_ceil(self.tiles_per_layer);
        if minimum_layers > whole_layers {
            return Err(ShResidencyDrainError::PoolAtWholeMap {
                family: "dense atlas",
            });
        }
        let layers = wanted_slots
            .div_ceil(self.tiles_per_layer)
            .max(minimum_layers)
            .min(limits.max_texture_array_layers)
            .min(whole_layers);
        let slots = self
            .tiles_per_layer
            .checked_mul(layers)
            .ok_or(ShResidencyDrainError::SlotOverflow)?;
        Ok(Self {
            layers,
            slots,
            ..self
        })
    }
}
