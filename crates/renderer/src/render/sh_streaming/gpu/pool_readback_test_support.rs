//! A composed SH pool's texels, read back for the tests that compare them.
//! See: context/lib/testing_guide.md

use super::AtlasShapeGpu;
use crate::render::gpu_create::GpuCreate;
use crate::{GpuDevice, UploadQueue};
use postretro_level_format::cluster_sh_payloads::CLUSTER_SH_LOGICAL_TILE_DIMENSION;
use postretro_level_format::sh_pool_size::{AtlasShape, PHYSICAL_TILE_DIMENSION};

/// Every layer of a pool, or of a volume, of eight-byte texels, de-padded.
pub(in crate::render::sh_streaming) fn read_pool(
    device: &GpuDevice,
    queue: &UploadQueue,
    texture: &wgpu::Texture,
) -> Vec<u8> {
    let size = texture.size();
    let row = size.width * 8;
    let padded =
        row.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT) * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
    let buffer = device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("streamed SH pool readback"),
        size: u64::from(padded * size.height * size.depth_or_array_layers),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(size.height),
            },
        },
        size,
    );
    queue.submit([encoder.finish()]);
    let (send, receive) = std::sync::mpsc::channel();
    buffer
        .slice(..)
        .map_async(wgpu::MapMode::Read, move |result| {
            send.send(result).unwrap();
        });
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    receive.recv().unwrap().unwrap();
    let bytes = buffer
        .slice(..)
        .get_mapped_range()
        .unwrap()
        .chunks(padded as usize)
        .flat_map(|line| line[..row as usize].to_vec())
        .collect();
    buffer.unmap();
    bytes
}

/// The irradiance texels of `slot`'s tile in [`read_pool`]'s bytes of a pool
/// of `shape`.
pub(in crate::render::sh_streaming) fn tile_texels(
    pool: &[u8],
    shape: AtlasShape,
    slot: u32,
) -> Vec<u8> {
    let extent = shape.extent();
    let within = slot % shape.tiles_per_layer;
    let x = within % shape.tiles_per_row * PHYSICAL_TILE_DIMENSION;
    let y = within / shape.tiles_per_row * PHYSICAL_TILE_DIMENSION;
    let top = slot / shape.tiles_per_layer * extent.height + y;
    (top..top + CLUSTER_SH_LOGICAL_TILE_DIMENSION)
        .flat_map(|line| {
            let from = ((line * extent.width + x) * 8) as usize;
            &pool[from..from + (CLUSTER_SH_LOGICAL_TILE_DIMENSION * 8) as usize]
        })
        .copied()
        .collect()
}
