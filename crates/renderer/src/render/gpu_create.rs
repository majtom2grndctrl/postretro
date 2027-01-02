// GPU creation chokepoint: every renderer buffer, texture, query set, bind group and pipeline;
// counted per thread, buffers, textures and query sets recorded in the device's memory ledger,
// initial data staged by the upload thread's own writer there.
// See: context/plans/done/level-load-pipeline/index.md (Acceptance, Off the main thread)
//      context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::cell::{Cell, RefCell};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use wgpu::util::DeviceExt;

use postretro_memory::{Allocation, Claim, Family, Lifetime, ResourceKind, current_claim};

use super::gpu_device::GpuDevice;
use super::gpu_tracked::{GpuBuffer, GpuQuerySet, GpuTexture, Tracked};
use super::queue_writes::QueueWrites;
use super::texture_bytes::texture_bytes;
use super::upload_writes::thread_writer;

/// Bytes one query occupies in a query set: a 64-bit timestamp or occlusion
/// count.
const QUERY_BYTES: u64 = 8;

/// Running totals of GPU objects created through [`GpuCreate`] on one thread.
/// Render and compute pipelines share `pipelines`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuCreationCounts {
    pub buffers: u64,
    pub textures: u64,
    pub bind_groups: u64,
    pub pipelines: u64,
}

impl GpuCreationCounts {
    pub fn total(&self) -> u64 {
        self.buffers + self.textures + self.bind_groups + self.pipelines
    }

    /// What was created between `earlier` and `self`.
    pub fn since(&self, earlier: GpuCreationCounts) -> GpuCreationCounts {
        GpuCreationCounts {
            buffers: self.buffers.saturating_sub(earlier.buffers),
            textures: self.textures.saturating_sub(earlier.textures),
            bind_groups: self.bind_groups.saturating_sub(earlier.bind_groups),
            pipelines: self.pipelines.saturating_sub(earlier.pipelines),
        }
    }
}

// Per thread, not global: a question about one thread's work (the commit
// frame's, say) must not see the upload thread's creations or a parallel
// test's.
thread_local! {
    static COUNTS: Cell<GpuCreationCounts> = const {
        Cell::new(GpuCreationCounts {
            buffers: 0,
            textures: 0,
            bind_groups: 0,
            pipelines: 0,
        })
    };
    static METER: RefCell<Option<Arc<AtomicU64>>> = const { RefCell::new(None) };
}

/// Run `build`, adding to `meter` the bytes of each buffer and texture it makes
/// on this thread, as soon as the ledger holds it: another thread that reads
/// `meter` and then the ledger finds nothing metered that is not held. Staging
/// is left out: an upload that finds no block free makes one, which is not its
/// content's.
pub(crate) fn metered<T>(meter: &Arc<AtomicU64>, build: impl FnOnce() -> T) -> T {
    /// Puts the outer meter back, should `build` panic too.
    struct Outer(Option<Arc<AtomicU64>>);
    impl Drop for Outer {
        fn drop(&mut self) {
            METER.set(self.0.take());
        }
    }
    let _outer = Outer(METER.replace(Some(Arc::clone(meter))));
    build()
}

/// The calling thread's running totals. Counts only creations routed through
/// [`GpuCreate`] on this thread; a grep gate proves every non-test renderer
/// creation of these kinds is.
pub fn gpu_creation_counts() -> GpuCreationCounts {
    COUNTS.with(Cell::get)
}

fn meter_bytes(bytes: u64) {
    if current_claim().is_some_and(|claim| claim.family == Family::Staging) {
        return;
    }
    METER.with_borrow(|meter| {
        if let Some(meter) = meter {
            meter.fetch_add(bytes, Ordering::Release);
        }
    });
}

fn count(bump: impl FnOnce(&mut GpuCreationCounts)) {
    COUNTS.with(|counts| {
        let mut next = counts.get();
        bump(&mut next);
        counts.set(next);
    });
}

/// The renderer's only way to create the counted kinds. Each method counts on
/// the calling thread, then calls the matching `wgpu` method. Only initial
/// data differs: a buffer's contents go through the upload thread's writer
/// there, and a texture's data through the caller's writer.
///
/// Buffers, textures and query sets come back tracked: each enters its
/// device's memory ledger with no action by its owner, under the family scope
/// open on the creating thread, or `unclaimed` with none open. Query sets are
/// ledger rows only; they do not count in [`GpuCreationCounts`], whose kinds
/// the level-load pipeline's commit-frame gates read.
///
/// Each tells its caller's line to the device's call log.
pub(crate) trait GpuCreate {
    #[track_caller]
    fn new_buffer(&self, desc: &wgpu::BufferDescriptor) -> GpuBuffer;
    /// On the upload thread its contents are staged like any of the thread's
    /// writes, which adds `COPY_DST`, and go out with the job's own flush: a
    /// buffer made after it, as the result is delivered, reads zero.
    /// Elsewhere wgpu stages them, they ride the next submit like a queued
    /// write, and a later submit frees that staging.
    #[track_caller]
    fn new_buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor) -> GpuBuffer;
    #[track_caller]
    fn new_texture(&self, desc: &wgpu::TextureDescriptor) -> GpuTexture;
    /// Its initial data is written through `queue`, a mip of a layer at a
    /// time, so the upload thread stages it like any texture write. Adds
    /// `COPY_DST`, as `wgpu`'s `create_texture_with_data` does.
    #[track_caller]
    fn new_texture_with_data(
        &self,
        queue: &dyn QueueWrites,
        desc: &wgpu::TextureDescriptor,
        order: wgpu::util::TextureDataOrder,
        data: &[u8],
    ) -> GpuTexture;
    /// Always in the `query_sets` family, whatever scope is open.
    #[track_caller]
    fn new_query_set(&self, desc: &wgpu::QuerySetDescriptor) -> GpuQuerySet;
    #[track_caller]
    fn new_bind_group(&self, desc: &wgpu::BindGroupDescriptor) -> wgpu::BindGroup;
    #[track_caller]
    fn new_render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor) -> wgpu::RenderPipeline;
    #[track_caller]
    fn new_compute_pipeline(&self, desc: &wgpu::ComputePipelineDescriptor)
    -> wgpu::ComputePipeline;
}

/// Runs `build` with `family` open over the open lifetime (`device` with
/// none): every buffer and texture it creates on this thread reads in that
/// family. Owners wrap their construction in it rather than naming a family
/// at each creation.
pub(crate) fn in_family<T>(family: Family, build: impl FnOnce() -> T) -> T {
    let _claim = postretro_memory::family(family);
    build()
}

fn track_buffer(device: &GpuDevice, buffer: wgpu::Buffer, label: Option<&str>) -> GpuBuffer {
    // The created size, not the request: `create_buffer_init` pads its
    // contents to the copy alignment.
    let entry = device.ledger().record(Allocation {
        kind: ResourceKind::Buffer,
        bytes: buffer.size(),
        bytes_assumed: false,
        label,
    });
    meter_bytes(buffer.size());
    Tracked::new(buffer, entry)
}

fn track_texture(
    device: &GpuDevice,
    texture: wgpu::Texture,
    desc: &wgpu::TextureDescriptor,
) -> GpuTexture {
    let bytes = texture_bytes(desc);
    let entry = device.ledger().record(Allocation {
        kind: ResourceKind::Texture,
        bytes: bytes.bytes,
        bytes_assumed: bytes.assumed,
        label: desc.label,
    });
    meter_bytes(bytes.bytes);
    Tracked::new(texture, entry)
}

/// Write `data`, every mip of every layer tightly packed in `order`, to a new
/// texture. A mip smaller than a texel block holds one whole block.
fn write_initial_data(
    writes: &dyn QueueWrites,
    texture: &wgpu::Texture,
    order: wgpu::util::TextureDataOrder,
    data: &[u8],
) {
    let format = texture.format();
    let (block_width, block_height) = format.block_dimensions();
    let block_bytes = format
        .block_copy_size(None)
        .expect("a texture created with data has one aspect");
    let layers = match texture.dimension() {
        wgpu::TextureDimension::D3 => 1,
        _ => texture.depth_or_array_layers(),
    };
    let mips = texture.mip_level_count();
    let mut start = 0;
    for index in 0..layers * mips {
        let (layer, mip) = match order {
            wgpu::util::TextureDataOrder::LayerMajor => (index / mips, index % mips),
            wgpu::util::TextureDataOrder::MipMajor => (index % layers, index / layers),
        };
        let mut size = texture.size().mip_level_size(mip, texture.dimension());
        if texture.dimension() != wgpu::TextureDimension::D3 {
            size.depth_or_array_layers = 1;
        }
        let size = size.physical_size(format);
        let bytes_per_row = size.width / block_width * block_bytes;
        let rows = size.height / block_height;
        let bytes = bytes_per_row as usize * rows as usize * size.depth_or_array_layers as usize;
        writes.write_texture(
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
            &data[start..start + bytes],
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(bytes_per_row),
                rows_per_image: Some(rows),
            },
            size,
        );
        start += bytes;
    }
}

impl GpuCreate for GpuDevice {
    fn new_buffer(&self, desc: &wgpu::BufferDescriptor) -> GpuBuffer {
        count(|counts| counts.buffers += 1);
        track_buffer(self, self.create_buffer(desc), desc.label)
    }

    fn new_buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor) -> GpuBuffer {
        count(|counts| counts.buffers += 1);
        let Some(writes) = thread_writer() else {
            let calls = self.calls();
            let buffer = calls.time("create_buffer_init", || self.create_buffer_init(desc));
            return track_buffer(self, buffer, desc.label);
        };
        let buffer = self.create_buffer(&wgpu::BufferDescriptor {
            label: desc.label,
            size: (desc.contents.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT),
            usage: desc.usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        writes.write_contents(&buffer, desc.contents);
        track_buffer(self, buffer, desc.label)
    }

    fn new_texture(&self, desc: &wgpu::TextureDescriptor) -> GpuTexture {
        count(|counts| counts.textures += 1);
        track_texture(self, self.create_texture(desc), desc)
    }

    fn new_texture_with_data(
        &self,
        queue: &dyn QueueWrites,
        desc: &wgpu::TextureDescriptor,
        order: wgpu::util::TextureDataOrder,
        data: &[u8],
    ) -> GpuTexture {
        let texture = self.new_texture(&wgpu::TextureDescriptor {
            usage: desc.usage | wgpu::TextureUsages::COPY_DST,
            ..desc.clone()
        });
        write_initial_data(queue.initial_data_writes(), &texture, order, data);
        texture
    }

    fn new_query_set(&self, desc: &wgpu::QuerySetDescriptor) -> GpuQuerySet {
        let query_set = self.create_query_set(desc);
        let entry = self.ledger().record_claimed(
            Claim {
                family: Family::QuerySets,
                lifetime: Lifetime::Device,
            },
            Allocation {
                kind: ResourceKind::QuerySet,
                bytes: u64::from(desc.count) * QUERY_BYTES,
                bytes_assumed: false,
                label: desc.label,
            },
        );
        Tracked::new(query_set, entry)
    }

    fn new_bind_group(&self, desc: &wgpu::BindGroupDescriptor) -> wgpu::BindGroup {
        count(|counts| counts.bind_groups += 1);
        self.create_bind_group(desc)
    }

    fn new_render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor) -> wgpu::RenderPipeline {
        count(|counts| counts.pipelines += 1);
        self.create_render_pipeline(desc)
    }

    fn new_compute_pipeline(
        &self,
        desc: &wgpu::ComputePipelineDescriptor,
    ) -> wgpu::ComputePipeline {
        count(|counts| counts.pipelines += 1);
        self.create_compute_pipeline(desc)
    }
}

#[cfg(test)]
#[path = "gpu_create_tests.rs"]
mod tests;
