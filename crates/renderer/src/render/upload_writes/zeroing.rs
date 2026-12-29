// A new pool's zeroing on the upload thread: a texel block copied into each mip layer, and buffer clears, a bounded share a submit and few of those at a time.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use std::collections::VecDeque;
use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use postretro_memory::{Family, Lifetime};

use super::staging_blocks::{RETURN_LIMIT, wait_for_gpu};
use super::{ChunkedWrites, new_encoder};
use crate::render::gpu_create::GpuCreate;
use crate::render::texture_bytes::texture_bytes;
use crate::render::{GpuBuffer, GpuDevice};

/// The most bytes of new pools' zeroing one upload-thread submit carries. A
/// single layer or buffer larger than it is a submit of its own. wgpu records
/// the clears inside the submit, which holds off the frame thread's submit
/// throughout.
const ZERO_SUBMIT_BYTES: u64 = 16 * 1024 * 1024;

/// The most zeroing submits the GPU has yet to finish. Zeroing reads no staging
/// block, so nothing else holds this thread to the GPU's pace: sent at once, a
/// large level's half GiB of pools would run ahead of one frame's draw, about
/// 16 ms of it on the Mac. Two keep the GPU fed between this thread's looks.
const ZERO_SUBMITS_IN_FLIGHT: usize = 2;

/// The zero source's bytes: one row at the copy pitch, which holds one texel
/// block of any format.
pub(in crate::render) const ZERO_SOURCE_BYTES: u32 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;

/// The zeroing the next submit carries, and what its copies read.
pub(super) struct Zeroing {
    /// Never written and never mapped: wgpu clears it once, inside the submit
    /// that first reads it, so zeroing takes no staging block.
    pub(super) source: Option<GpuBuffer>,
    /// Bytes this batch zeroes, against [`ZERO_SUBMIT_BYTES`].
    bytes: u64,
    /// One a zeroing submit the GPU may still have to run, oldest first; true
    /// once it has.
    in_flight: VecDeque<Arc<AtomicBool>>,
    /// How long a wait for the oldest lasts before the job fails.
    pub(super) limit: Duration,
    /// Every subresource and buffer range zeroed; tests read and clear it.
    #[cfg(test)]
    pub(super) log: Vec<Zeroed>,
    /// Each zeroing submit's zeroed bytes and its copies of every kind,
    /// oldest first; tests read and clear it.
    #[cfg(test)]
    pub(super) submits: Vec<(u64, u32)>,
    /// The most ever in flight at once.
    #[cfg(test)]
    pub(super) most_in_flight: usize,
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
    pub(super) fn new() -> Self {
        Self {
            source: None,
            bytes: 0,
            in_flight: VecDeque::with_capacity(ZERO_SUBMITS_IN_FLIGHT),
            limit: RETURN_LIMIT,
            #[cfg(test)]
            log: Vec::new(),
            #[cfg(test)]
            submits: Vec::new(),
            #[cfg(test)]
            most_in_flight: 0,
        }
    }

    /// Ahead of the batch's submit: where it zeroes, wait until the GPU has
    /// room for it. After a failed wait the thread waits for no submit before
    /// this one again.
    pub(super) fn wait_for_room(&mut self, device: &GpuDevice) -> Result<(), String> {
        if self.bytes == 0 || self.in_flight.len() < ZERO_SUBMITS_IN_FLIGHT {
            return Ok(());
        }
        let in_flight = &mut self.in_flight;
        let waited = wait_for_gpu(device, self.limit, "zeroing submit", || {
            in_flight.retain(|done| !done.load(Ordering::Acquire));
            Ok(in_flight.len() < ZERO_SUBMITS_IN_FLIGHT)
        });
        if waited.is_err() {
            self.in_flight.clear();
        }
        waited
    }

    /// A submit that zeroes was just made on `queue`.
    pub(super) fn track(&mut self, queue: &wgpu::Queue) {
        let done = Arc::new(AtomicBool::new(false));
        self.in_flight.push_back(Arc::clone(&done));
        queue.on_submitted_work_done(move || done.store(true, Ordering::Release));
        #[cfg(test)]
        {
            self.most_in_flight = self.most_in_flight.max(self.in_flight.len());
        }
    }

    /// The batch, of `copies` in all, is on its way: returns the bytes it
    /// zeroes.
    pub(super) fn submitted(&mut self, copies: u32) -> u64 {
        let bytes = std::mem::take(&mut self.bytes);
        #[cfg(test)]
        if bytes > 0 {
            self.submits.push((bytes, copies));
        }
        #[cfg(not(test))]
        let _ = copies;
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
        #[cfg(test)]
        self.log.push(Zeroed::Buffer {
            buffer: buffer.clone(),
            range,
        });
    }
}

#[cfg(test)]
impl Zeroing {
    /// Fill the GPU's room with submits that never report back, and give up on
    /// one after `limit`.
    pub(super) fn strand(&mut self, limit: Duration) {
        self.limit = limit;
        self.in_flight.clear();
        self.in_flight
            .resize_with(ZERO_SUBMITS_IN_FLIGHT, Arc::default);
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
    /// one submit may not carry both, and again after when it goes alone.
    fn zero(
        &self,
        bytes: u64,
        record: impl FnOnce(&mut Zeroing, &GpuDevice, &mut wgpu::CommandEncoder),
    ) {
        let alone = bytes > ZERO_SUBMIT_BYTES;
        self.submit_before(0);
        let (started, zeroed) = {
            let batch = self.batch.borrow();
            (batch.encoder.is_some(), batch.zeroing.bytes)
        };
        if started && (alone || zeroed + bytes > ZERO_SUBMIT_BYTES) {
            self.flush();
        }
        let mut pending = self.batch.borrow_mut();
        let batch = &mut *pending;
        let encoder = batch
            .encoder
            .get_or_insert_with(|| new_encoder(&self.device));
        record(&mut batch.zeroing, &self.device, encoder);
        batch.copies += 1;
        batch.zeroing.bytes += bytes;
        drop(pending);
        self.note_unsubmitted(bytes);
        if alone {
            self.flush();
        }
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
