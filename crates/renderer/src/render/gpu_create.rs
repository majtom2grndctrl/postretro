// GPU creation chokepoint: every renderer buffer, texture, query set, bind group and pipeline;
// counted per thread, buffers, textures and query sets recorded in the device's memory ledger,
// initial data metered on the upload thread.
// See: context/plans/done/level-load-pipeline/index.md (Acceptance, Off the main thread)
//      context/lib/rendering_pipeline.md §12 (Memory Accounting)

use std::cell::Cell;
use wgpu::util::DeviceExt;

use postretro_memory::{Allocation, Claim, Family, Lifetime, ResourceKind};

use super::gpu_device::GpuDevice;
use super::gpu_tracked::{GpuBuffer, GpuQuerySet, GpuTexture, Tracked};
use super::queue_writes::QueueWrites;
use super::texture_bytes::texture_bytes;
use super::upload_thread::meter_initial_buffer_data;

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
}

/// The calling thread's running totals. Counts only creations routed through
/// [`GpuCreate`] on this thread; a grep gate proves every non-test renderer
/// creation of these kinds is.
pub fn gpu_creation_counts() -> GpuCreationCounts {
    COUNTS.with(Cell::get)
}

fn count(bump: impl FnOnce(&mut GpuCreationCounts)) {
    COUNTS.with(|counts| {
        let mut next = counts.get();
        bump(&mut next);
        counts.set(next);
    });
}

/// The renderer's only way to create the counted kinds. Each method counts on
/// the calling thread, meters any initial data it stages on the queue (see
/// [`super::upload_thread::UPLOAD_SUBMIT_CHUNK_BYTES`] for what the upload
/// thread meters), then calls the matching `wgpu` method unchanged.
///
/// Buffers, textures and query sets come back tracked: each enters its
/// device's memory ledger with no action by its owner, under the family scope
/// open on the creating thread, or `unclaimed` with none open. Query sets are
/// ledger rows only; they do not count in [`GpuCreationCounts`], whose kinds
/// the level-load pipeline's commit-frame gates read.
pub(crate) trait GpuCreate {
    fn new_buffer(&self, desc: &wgpu::BufferDescriptor) -> GpuBuffer;
    /// Its contents are staged on the queue's pending writes, so they ride
    /// the next submit like a queued write. On the upload thread they are
    /// metered into its submit chunk first (`meter_initial_buffer_data`);
    /// elsewhere they are not metered.
    fn new_buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor) -> GpuBuffer;
    fn new_texture(&self, desc: &wgpu::TextureDescriptor) -> GpuTexture;
    /// Its initial data is a queued write, metered through `queue`.
    fn new_texture_with_data(
        &self,
        queue: &dyn QueueWrites,
        desc: &wgpu::TextureDescriptor,
        order: wgpu::util::TextureDataOrder,
        data: &[u8],
    ) -> GpuTexture;
    /// Always in the `query_sets` family, whatever scope is open.
    fn new_query_set(&self, desc: &wgpu::QuerySetDescriptor) -> GpuQuerySet;
    fn new_bind_group(&self, desc: &wgpu::BindGroupDescriptor) -> wgpu::BindGroup;
    fn new_render_pipeline(&self, desc: &wgpu::RenderPipelineDescriptor) -> wgpu::RenderPipeline;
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
    Tracked::new(texture, entry)
}

impl GpuCreate for GpuDevice {
    fn new_buffer(&self, desc: &wgpu::BufferDescriptor) -> GpuBuffer {
        count(|counts| counts.buffers += 1);
        track_buffer(self, self.create_buffer(desc), desc.label)
    }

    fn new_buffer_init(&self, desc: &wgpu::util::BufferInitDescriptor) -> GpuBuffer {
        count(|counts| counts.buffers += 1);
        // wgpu maps the buffer at creation, copies the contents and, for a
        // usage that cannot map, stages them on the queue's pending writes at
        // unmap: queue-write bytes the upload thread's chunk must count.
        meter_initial_buffer_data(desc.contents.len() as u64);
        track_buffer(self, self.create_buffer_init(desc), desc.label)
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
        count(|counts| counts.textures += 1);
        let queue = queue.queue_for_initial_data(data.len() as u64);
        track_texture(
            self,
            self.create_texture_with_data(queue, desc, order, data),
            desc,
        )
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
