// A new pool's zeroing on the upload thread: a texel block copied into each mip layer, and buffer clears, a bounded share a submit.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use std::ops::Range;

use postretro_memory::{Family, Lifetime};

use super::{ChunkedWrites, new_encoder};
use crate::render::gpu_create::GpuCreate;
use crate::render::texture_bytes::texture_bytes;
use crate::render::{GpuBuffer, GpuDevice};

/// The most bytes of new pools' zeroing one upload-thread submit carries,
/// except a single layer or buffer larger than it. wgpu records the clears
/// inside the submit, which holds off the frame thread's submit throughout.
const ZERO_SUBMIT_BYTES: u64 = 16 * 1024 * 1024;

/// The zero source's bytes: one row at the copy pitch, which holds one texel
/// block of any format.
const ZERO_SOURCE_BYTES: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

/// The zeroing the next submit carries, and what its copies read.
#[derive(Default)]
pub(super) struct Zeroing {
    /// Never written and never mapped: wgpu clears it once, inside the submit
    /// that first reads it, so zeroing takes no staging block.
    source: Option<GpuBuffer>,
    /// Bytes this batch zeroes, against [`ZERO_SUBMIT_BYTES`].
    bytes: u64,
    /// Buffers the encoder clears. The queue's writes run ahead of the
    /// encoder in the submit that carries both, so a write to one of these
    /// submits the clear first, or the clear would erase it.
    cleared: Vec<wgpu::Buffer>,
    /// Every subresource and buffer range zeroed; tests read and clear it.
    #[cfg(test)]
    pub(super) log: Vec<Zeroed>,
    /// Each submit's zeroed bytes, oldest first; tests read and clear it.
    #[cfg(test)]
    pub(super) submits: Vec<u64>,
}

/// One zeroed mip layer or buffer range, as the writer recorded it.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Zeroed {
    Layer {
        texture: wgpu::Texture,
        mip: u32,
        layer: u32,
    },
    Buffer {
        buffer: wgpu::Buffer,
        range: Range<u64>,
    },
}

impl Zeroing {
    pub(super) fn clears(&self, buffer: &wgpu::Buffer) -> bool {
        self.cleared.contains(buffer)
    }

    /// The batch is on its way: returns the bytes it zeroes.
    pub(super) fn submitted(&mut self) -> u64 {
        self.cleared.clear();
        let bytes = std::mem::take(&mut self.bytes);
        #[cfg(test)]
        if bytes > 0 {
            self.submits.push(bytes);
        }
        bytes
    }

    pub(super) fn holds_source(&self) -> bool {
        self.source.is_some()
    }

    pub(super) fn release_source(&mut self) {
        self.source = None;
    }

    /// Copy one zero block into `layer` of `mip`: wgpu tracks whole mip
    /// layers, so a copy that covers part of one nothing wrote makes it clear
    /// all of it first, in the submit that carries the copy.
    fn record_layer(
        &mut self,
        device: &GpuDevice,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        mip: u32,
        layer: u32,
    ) {
        let (width, height) = texture.format().block_dimensions();
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: self.source.get_or_insert_with(|| zero_source(device)),
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(ZERO_SOURCE_BYTES),
                    rows_per_image: Some(1),
                },
            },
            wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: mip,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        #[cfg(test)]
        self.log.push(Zeroed::Layer {
            texture: texture.clone(),
            mip,
            layer,
        });
    }

    fn record_buffer(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        buffer: &wgpu::Buffer,
        range: Range<u64>,
    ) {
        encoder.clear_buffer(buffer, range.start, Some(range.end - range.start));
        if !self.clears(buffer) {
            self.cleared.push(buffer.clone());
        }
        #[cfg(test)]
        self.log.push(Zeroed::Buffer {
            buffer: buffer.clone(),
            range,
        });
    }
}

impl ChunkedWrites {
    pub(super) fn zero_layers(&self, texture: &wgpu::Texture, layers: Range<u32>) {
        for layer in layers {
            for mip in 0..texture.mip_level_count() {
                self.zero(mip_layer_bytes(texture, mip), |zeroing, device, encoder| {
                    zeroing.record_layer(device, encoder, texture, mip, layer);
                });
            }
        }
    }

    pub(super) fn zero_buffer(&self, buffer: &wgpu::Buffer, range: Range<u64>) {
        self.zero(range.end - range.start, |zeroing, _, encoder| {
            zeroing.record_buffer(encoder, buffer, range);
        });
    }

    /// Record `bytes` of zeroing into the pending batch, submitted first when
    /// one submit may not carry both.
    fn zero(
        &self,
        bytes: u64,
        record: impl FnOnce(&mut Zeroing, &GpuDevice, &mut wgpu::CommandEncoder),
    ) {
        let zeroed = self.batch.borrow().zeroing.bytes;
        if zeroed > 0 && zeroed + bytes > ZERO_SUBMIT_BYTES {
            self.flush();
        }
        let batch = &mut *self.batch.borrow_mut();
        let encoder = batch
            .encoder
            .get_or_insert_with(|| new_encoder(&self.device));
        record(&mut batch.zeroing, &self.device, encoder);
        batch.zeroing.bytes += bytes;
        self.note_unsubmitted(bytes);
    }

    /// Everything zeroed so far, emptied.
    #[cfg(test)]
    pub(crate) fn take_zeroed(&self) -> Vec<Zeroed> {
        std::mem::take(&mut self.batch.borrow_mut().zeroing.log)
    }
}

fn zero_source(device: &GpuDevice) -> GpuBuffer {
    // It outlives the job that first zeroes, so it reads in no set's lifetime.
    let _claim = postretro_memory::scope(Family::Staging, Lifetime::Device);
    device.new_buffer(&wgpu::BufferDescriptor {
        label: Some("Upload Thread Zero Source"),
        size: u64::from(ZERO_SOURCE_BYTES),
        usage: wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// Bytes of one array layer of `mip`, or of a 3D texture's whole mip.
fn mip_layer_bytes(texture: &wgpu::Texture, mip: u32) -> u64 {
    let size = texture.size().mip_level_size(mip, texture.dimension());
    texture_bytes(&wgpu::TextureDescriptor {
        label: None,
        size: match texture.dimension() {
            wgpu::TextureDimension::D3 => size,
            _ => wgpu::Extent3d {
                depth_or_array_layers: 1,
                ..size
            },
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: texture.dimension(),
        format: texture.format(),
        usage: texture.usage(),
        view_formats: &[],
    })
    .bytes
}
