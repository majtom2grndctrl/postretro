// The `SpriteGrid` uniform: how fine the grid is that sprites with the pixel look
// are redrawn on.
// See: context/lib/rendering_pipeline.md §7.4

use super::SmokePass;
use crate::render::gpu_create::GpuCreate;
use crate::render::uploads::UploadQueue;
use crate::render::{GpuBuffer, GpuDevice};

/// Byte size of `SpriteGrid` in `billboard.wgsl`: one value, padded to 16.
pub(super) const SPRITE_GRID_SIZE: usize = 16;

fn pack(pixels_per_meter: f32) -> [u8; SPRITE_GRID_SIZE] {
    let mut bytes = [0; SPRITE_GRID_SIZE];
    bytes[..4].copy_from_slice(&pixels_per_meter.to_ne_bytes());
    bytes
}

/// The one grid, which every collection's group-1 bind group binds: a change
/// reaches all of them, in both views, with no rebuild.
pub(super) struct SpriteGrid {
    pub(super) buffer: GpuBuffer,
    /// What `buffer` holds, or will once this frame's uploads land.
    pixels_per_meter: f32,
}

impl SpriteGrid {
    pub(super) fn new(device: &GpuDevice, pixels_per_meter: f32) -> Self {
        let buffer = device.new_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Sprite Grid"),
            contents: &pack(pixels_per_meter),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            buffer,
            pixels_per_meter,
        }
    }
}

impl SmokePass {
    /// Draw this frame's sprites on a grid of `pixels_per_meter`. Writes only
    /// what changed.
    pub(in crate::render) fn upload_grid(&mut self, queue: &UploadQueue, pixels_per_meter: f32) {
        if self.grid.pixels_per_meter != pixels_per_meter {
            self.grid.pixels_per_meter = pixels_per_meter;
            queue.write_buffer(&self.grid.buffer, 0, &pack(pixels_per_meter));
        }
    }
}
