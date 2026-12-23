// Level resource queue writes: direct on the main thread at install, metered into bounded submits on the upload thread, staged into the frame batch in play.
// See: context/plans/done/level-load-pipeline/index.md (Off-main GPU creation) · context/plans/done/per-frame-upload-batching

use std::ops::Range;

use super::uploads::UploadQueue;

/// The queue writes a level build issues. The raw queue implements it
/// directly (main-thread installs and in-play growth); the upload thread's
/// [`ChunkedWrites`](super::upload_writes::ChunkedWrites) meters every write,
/// copies texture writes through its own staging blocks, and submits in
/// batches of at most
/// [`UPLOAD_SUBMIT_CHUNK_BYTES`](super::upload_writes::UPLOAD_SUBMIT_CHUNK_BYTES);
/// the frame writer ([`UploadQueue`]) stages in-play writes, as a landed
/// probe's map entry, into the frame's one batch.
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

    /// The writer a new texture's initial data goes through. Only the
    /// creation chokepoint (`GpuCreate::new_texture_with_data`) calls it.
    fn initial_data_writes(&self) -> &dyn QueueWrites;

    /// Have every mip of `layers` read zero by the time the writer's work is
    /// submitted, so the first frame to bind them clears nothing. Only for
    /// layers nothing has written, of a texture with `COPY_DST`; a 3D texture
    /// has one, its whole volume. Off the upload thread this does nothing:
    /// they read zero there too, cleared by wgpu at their first use.
    fn zero_new_layers(&self, _texture: &wgpu::Texture, _layers: Range<u32>) {}

    /// [`Self::zero_new_layers`] for `range` of a buffer with `COPY_DST`, its
    /// ends on the copy alignment.
    fn zero_new_buffer(&self, _buffer: &wgpu::Buffer, _range: Range<u64>) {}
}

/// The raw queue holds a lock every submit takes, and an upload job's writes
/// through it would skip the metering: the upload thread has its own writer.
#[cfg(debug_assertions)]
fn assert_off_the_upload_thread() {
    assert!(
        !super::upload_writes::installed_on_this_thread(),
        "the upload thread writes through its own writer, never the raw queue"
    );
}

impl QueueWrites for wgpu::Queue {
    fn write_buffer(&self, buffer: &wgpu::Buffer, offset: wgpu::BufferAddress, data: &[u8]) {
        #[cfg(debug_assertions)]
        assert_off_the_upload_thread();
        wgpu::Queue::write_buffer(self, buffer, offset, data);
    }

    fn write_texture(
        &self,
        texture: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        data_layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        #[cfg(debug_assertions)]
        assert_off_the_upload_thread();
        wgpu::Queue::write_texture(self, texture, data, data_layout, size);
    }

    fn initial_data_writes(&self) -> &dyn QueueWrites {
        self
    }
}

/// In-play writes through the frame writer: staged into the frame's batch,
/// counted and copied in call order ahead of the next submission; direct
/// while staging is disabled. Texture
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
    fn initial_data_writes(&self) -> &dyn QueueWrites {
        self.raw()
    }
}
