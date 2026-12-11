// Level resource queue writes: direct on the main thread at install, metered into bounded submits on the upload thread, staged into the frame batch in play.
// See: context/plans/done/level-load-pipeline/index.md (Off-main GPU creation) · context/plans/done/per-frame-upload-batching

use super::uploads::UploadQueue;

/// The queue writes a level build issues. The raw queue implements it
/// directly (main-thread installs and in-play growth); the upload thread's
/// [`ChunkedWrites`](super::upload_thread::ChunkedWrites) meters every write
/// and submits them in batches of at most
/// [`UPLOAD_SUBMIT_CHUNK_BYTES`](super::upload_thread::UPLOAD_SUBMIT_CHUNK_BYTES);
/// the frame writer ([`UploadQueue`]) stages in-play writes, as the probe
/// drain's, into the frame's one batch.
/// Every caller still needs a lifecycle class in the upload drift guard: the
/// trait routes writes, it never exempts them.
pub(crate) trait QueueWrites {
    fn write_buffer(&self, buffer: &wgpu::Buffer, offset: wgpu::BufferAddress, data: &[u8]);

    fn write_texture(
        &self,
        texture: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        data_layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    );

    /// The queue a `create_texture_with_data` stages its `bytes` of initial
    /// data on, metered as one write. Only the creation chokepoint
    /// (`GpuCreate::new_texture_with_data`) calls it.
    fn queue_for_initial_data(&self, bytes: u64) -> &wgpu::Queue;
}

impl QueueWrites for wgpu::Queue {
    fn write_buffer(&self, buffer: &wgpu::Buffer, offset: wgpu::BufferAddress, data: &[u8]) {
        wgpu::Queue::write_buffer(self, buffer, offset, data);
    }

    fn write_texture(
        &self,
        texture: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        data_layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        wgpu::Queue::write_texture(self, texture, data, data_layout, size);
    }

    fn queue_for_initial_data(&self, _bytes: u64) -> &wgpu::Queue {
        self
    }
}

/// In-play writes through the frame writer: staged into the frame's batch,
/// counted and copied in call order ahead of the frame's own commands, as
/// the lightmap drain's are; direct while staging is disabled. Texture
/// writes take the whole aspect and tight rows from offset 0, as
/// `Queue::write_texture` packs them.
impl QueueWrites for UploadQueue {
    #[track_caller]
    fn write_buffer(&self, buffer: &wgpu::Buffer, offset: wgpu::BufferAddress, data: &[u8]) {
        UploadQueue::write_buffer(self, buffer, offset, data);
    }

    #[track_caller]
    fn write_texture(
        &self,
        texture: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        data_layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        debug_assert!(
            texture.aspect == wgpu::TextureAspect::All && data_layout.offset == 0,
            "the frame writer stages whole-aspect writes from the data's start"
        );
        let bytes_per_row = data_layout
            .bytes_per_row
            .expect("a staged texture write names its row size");
        UploadQueue::write_texture_mip(
            self,
            texture.texture,
            texture.mip_level,
            texture.origin,
            data,
            bytes_per_row,
            data_layout
                .rows_per_image
                .unwrap_or(data.len() as u32 / bytes_per_row.max(1)),
            size,
        );
    }

    /// Creation with initial data is an install's, never the frame's: it
    /// stays on the raw queue's timeline.
    fn queue_for_initial_data(&self, _bytes: u64) -> &wgpu::Queue {
        self.raw()
    }
}
