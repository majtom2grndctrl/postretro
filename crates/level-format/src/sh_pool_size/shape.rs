//! The dense atlas's geometry: one layer size for the session, whole layers.
//! See: context/lib/rendering_pipeline.md §4 (Pool growth at device limits)

use super::{ShPoolLimits, ShPoolSizeError};

pub const PHYSICAL_TILE_DIMENSION: u32 = 8;
// Fixes the session's layer size only: growth stops at the whole map, so this
// no longer buys room past it.
// The renderer's `fixture_churn_fits_fragmentation_headroom` test pins the
// seeded whole-demand churn measurement and the additional lifetime margin.
pub const DENSE_FRAGMENTATION_HEADROOM_NUMERATOR: u64 = 9;
pub const DENSE_FRAGMENTATION_HEADROOM_DENOMINATOR: u64 = 4;
/// How many layers a pool spans at its initial size. Growth adds whole layers
/// and copies the rest, so this sets the smallest step it can take.
const POOL_LAYERS: u64 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AtlasShape {
    pub tiles_per_row: u32,
    pub tiles_per_layer: u32,
    pub layers: u32,
    pub slots: u32,
}

impl AtlasShape {
    /// The most slots any shape can hold on this device: every layer full.
    pub fn device_slot_limit(limits: &ShPoolLimits) -> u32 {
        let maximum = u64::from(limits.max_texture_dimension_2d / PHYSICAL_TILE_DIMENSION);
        let slots = maximum * maximum * u64::from(limits.max_texture_array_layers);
        u32::try_from(slots).unwrap_or(u32::MAX)
    }

    pub fn for_slots(
        slots: u32,
        whole_slots: u32,
        limits: &ShPoolLimits,
    ) -> Result<Self, ShPoolSizeError> {
        Self::for_slots_with_headroom(
            slots,
            whole_slots,
            limits,
            DENSE_FRAGMENTATION_HEADROOM_NUMERATOR,
            DENSE_FRAGMENTATION_HEADROOM_DENOMINATOR,
        )
    }

    pub fn for_slots_with_headroom(
        slots: u32,
        whole_slots: u32,
        limits: &ShPoolLimits,
        headroom_numerator: u64,
        headroom_denominator: u64,
    ) -> Result<Self, ShPoolSizeError> {
        let maximum = limits.max_texture_dimension_2d / PHYSICAL_TILE_DIMENSION;
        if maximum == 0 || slots == 0 || limits.max_texture_array_layers == 0 {
            return Err(ShPoolSizeError::Device {
                reason: "adapter cannot allocate an 8x8 streamed SH cell",
            });
        }
        let whole_with_headroom = u64::from(whole_slots)
            .checked_mul(headroom_numerator)
            .ok_or(ShPoolSizeError::Overflow)?
            .div_ceil(headroom_denominator);
        let whole_minimum =
            whole_with_headroom.div_ceil(u64::from(limits.max_texture_array_layers));
        let full_layer = u64::from(maximum) * u64::from(maximum);
        // Equal layers, so a target past `POOL_LAYERS` full layers takes as many
        // as it needs and no nearly empty last one.
        let pool_layers = POOL_LAYERS
            .min(u64::from(limits.max_texture_array_layers))
            .max(u64::from(slots).div_ceil(full_layer));
        let layer_target = u64::from(slots)
            .div_ceil(pool_layers)
            .max(whole_minimum)
            .min(full_layer)
            .max(1);
        let layer_target = u32::try_from(layer_target).map_err(|_| ShPoolSizeError::Overflow)?;
        let tiles_per_row = integer_sqrt_ceil(layer_target).min(maximum).max(1);
        // Width/height are fixed for a session. Once a layer is full, capacity
        // grows only by appending array layers, never by changing slot geometry.
        let rows = layer_target.div_ceil(tiles_per_row).min(maximum).max(1);
        let tiles_per_layer = tiles_per_row
            .checked_mul(rows)
            .ok_or(ShPoolSizeError::Overflow)?;
        Self {
            tiles_per_row,
            tiles_per_layer,
            layers: 0,
            slots: 0,
        }
        .with_slots(slots, limits)
    }

    /// This layer size, in as many whole layers as hold `slots`.
    pub fn with_slots(self, slots: u32, limits: &ShPoolLimits) -> Result<Self, ShPoolSizeError> {
        let layers = slots.div_ceil(self.tiles_per_layer);
        if layers == 0 || layers > limits.max_texture_array_layers {
            return Err(ShPoolSizeError::Device {
                reason: "streamed SH pool needs unsupported array layers",
            });
        }
        Ok(Self {
            layers,
            // The texture has a complete final layer. Treat its padding as
            // allocatable capacity rather than stranding it behind the
            // requested minimum, while preserving width/height geometry.
            slots: self
                .tiles_per_layer
                .checked_mul(layers)
                .ok_or(ShPoolSizeError::Overflow)?,
            ..self
        })
    }
}

fn integer_sqrt_ceil(value: u32) -> u32 {
    let root = (value as f64).sqrt() as u32;
    if root.saturating_mul(root) == value {
        root
    } else {
        root + 1
    }
}
