// The upload thread's writer: buffer writes on its queue, texture writes copied through reused staging blocks, a new pool's zeroing, all submitted in bounded batches.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §1 (Per-frame uploads)

mod copy_plan;
#[cfg(feature = "test-seams")]
mod ledger;
mod staging_blocks;

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

#[cfg(feature = "test-seams")]
pub(super) use ledger::UploadWriteLedger;
#[cfg(feature = "test-seams")]
pub use ledger::UploadWrites;

use copy_plan::{Piece, SourceLayout, WriteShape};
use staging_blocks::{STAGING_BLOCK_BYTES, StagingBlocks};

use super::GpuDevice;
use super::queue_writes::QueueWrites;
use super::texture_bytes::texture_bytes;

/// The most staged bytes one upload-thread submit carries. Every byte a job
/// stages is metered as it is staged: its [`QueueWrites`] buffer writes, its
/// texture writes and a new texture's initial data at the padded size their
/// staged copies take, and the contents of a buffer created through
/// `GpuCreate::new_buffer_init` at the size wgpu pads them to (it stages them
/// on the queue's pending writes when it unmaps the buffer). One that would
/// push the pending batch past this submits the batch first, so every batch
/// stays within it except a single buffer write larger than the chunk, which
/// is its own batch. Bounds the flush any one submit (and the frame after it)
/// pays.
pub const UPLOAD_SUBMIT_CHUNK_BYTES: u64 = 32 * 1024 * 1024;

/// The most bytes of new pools' zeroing one upload-thread submit carries,
/// except a single layer or buffer larger than it. wgpu records the clears
/// inside the submit, which holds off the frame thread's submit throughout.
const ZERO_SUBMIT_BYTES: u64 = 16 * 1024 * 1024;

/// Bytes of the largest texel block a copyable format has.
const MAX_BLOCK_BYTES: usize = 16;

/// The upload thread's byte-counting writer: submits the pending batch
/// before a write would carry it past [`UPLOAD_SUBMIT_CHUNK_BYTES`]. Every
/// job ends with [`Self::flush`], so a job's writes are submitted before its
/// result is delivered (pin P13). Clones share one pending batch: the
/// thread's creation meter ([`meter_initial_buffer_data`]) holds one, so
/// buffer contents count into the same batch as the job's writes.
///
/// Buffer writes go through `Queue::write_buffer`, which allocates its
/// staging before it takes wgpu's pending-writes lock. Texture writes never
/// touch the queue: `Queue::write_texture` holds that lock, which every
/// submit takes, while it allocates and copies. They copy from
/// [`StagingBlocks`] in one encoder instead, and when the blocks run out this
/// thread waits, never the frame.
#[derive(Clone)]
pub(crate) struct ChunkedWrites {
    device: GpuDevice,
    queue: wgpu::Queue,
    chunk_bytes: u64,
    pending: Rc<Cell<u64>>,
    batch: Rc<RefCell<Batch>>,
    /// Every metered and submitted byte, shared with the owning renderer so
    /// the app's tests can read the writer's state against a frame (P13).
    #[cfg(feature = "test-seams")]
    ledger: std::sync::Arc<UploadWriteLedger>,
    /// Each submitted batch's bytes, oldest first; tests read and clear it.
    #[cfg(test)]
    batches: Rc<RefCell<Vec<u64>>>,
    /// Every subresource and buffer range zeroed; tests read and clear it.
    #[cfg(test)]
    zeroed: Rc<RefCell<Vec<Zeroed>>>,
    /// Each idle release: its thread, and the blocks still held after it.
    #[cfg(test)]
    releases: Releases,
}

#[cfg(test)]
type Releases = std::sync::Arc<std::sync::Mutex<Vec<(std::thread::ThreadId, usize)>>>;

/// What the next submit carries beside the queue's own writes.
struct Batch {
    encoder: Option<wgpu::CommandEncoder>,
    blocks: StagingBlocks,
    /// Buffers the encoder clears. The queue's writes run ahead of the
    /// encoder in the submit that carries both, so a write to one of these
    /// submits the clear first, or the clear would erase it.
    cleared_buffers: Vec<wgpu::Buffer>,
    /// Bytes this batch zeroes, against [`ZERO_SUBMIT_BYTES`].
    zeroed_bytes: u64,
    /// The job's first staging failure; its later texture writes do nothing.
    failure: Option<String>,
}

/// One [`QueueWrites::zero_new_layers`] mip layer or
/// [`QueueWrites::zero_new_buffer`] range, as the writer recorded it.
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

// The upload thread's writer, installed when the thread starts: what the
// creation chokepoint meters a buffer's initial contents through. Unset on
// every other thread.
thread_local! {
    static THREAD_WRITES: RefCell<Option<ChunkedWrites>> = const { RefCell::new(None) };
}

/// Drops the upload thread's writer while thread-locals are still alive, on a
/// normal exit or an unwind. Left to the thread-local destructor, dropping
/// its queue would reach wgpu's own thread-locals, which may already be
/// destroyed by then: a panic in a thread-local destructor aborts the process.
/// Observed: without this guard the test binaries aborted with `0xc0000409`
/// (`STATUS_STACK_BUFFER_OVERRUN`) as the upload thread exited, from a
/// wgpu-core thread-local `AccessError` panic while the destructor dropped
/// the queue.
pub(super) struct ThreadWritesGuard;

impl Drop for ThreadWritesGuard {
    fn drop(&mut self) {
        let _ = THREAD_WRITES.try_with(|writes| writes.borrow_mut().take());
    }
}

/// Meter `bytes` of a buffer's initial contents through the calling thread's
/// upload writer, before the buffer is created: on the upload thread they
/// count toward its submit chunk like any queued write (the pending batch
/// submits first when they would carry it past the chunk); on any other
/// thread this does nothing, and the contents ride that thread's next
/// submit. Only the creation chokepoint (`GpuCreate::new_buffer_init`)
/// calls it, with the contents' length.
pub(super) fn meter_initial_buffer_data(bytes: u64) {
    // wgpu sizes the buffer, and so the staged copy, up to the copy alignment
    // (empty contents stay zero).
    let staged = bytes.next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
    THREAD_WRITES.with(|writes| {
        if let Some(writes) = writes.borrow().as_ref() {
            writes.meter(staged);
        }
    });
}

impl ChunkedWrites {
    pub(super) fn new(
        device: GpuDevice,
        queue: wgpu::Queue,
        #[cfg(feature = "test-seams")] ledger: std::sync::Arc<UploadWriteLedger>,
    ) -> Self {
        Self {
            device,
            queue,
            chunk_bytes: UPLOAD_SUBMIT_CHUNK_BYTES,
            pending: Rc::new(Cell::new(0)),
            batch: Rc::new(RefCell::new(Batch {
                encoder: None,
                blocks: StagingBlocks::new(),
                cleared_buffers: Vec::new(),
                zeroed_bytes: 0,
                failure: None,
            })),
            #[cfg(feature = "test-seams")]
            ledger,
            #[cfg(test)]
            batches: Default::default(),
            #[cfg(test)]
            zeroed: Default::default(),
            #[cfg(test)]
            releases: Default::default(),
        }
    }

    /// Make this writer the one the calling thread's buffer contents meter
    /// through, until the guard drops.
    pub(super) fn install_on_thread(&self) -> ThreadWritesGuard {
        THREAD_WRITES.with(|writes| *writes.borrow_mut() = Some(self.clone()));
        ThreadWritesGuard
    }

    /// Submit the pending batch first when `bytes` more would carry it past
    /// the chunk; then count them in.
    fn meter(&self, bytes: u64) {
        self.submit_before(bytes);
        self.count(bytes);
    }

    fn submit_before(&self, bytes: u64) {
        let pending = self.pending.get();
        if pending > 0 && pending.saturating_add(bytes) > self.chunk_bytes {
            self.flush();
        }
    }

    fn count(&self, bytes: u64) {
        self.pending.set(self.pending.get().saturating_add(bytes));
        #[cfg(feature = "test-seams")]
        self.ledger.staged(bytes);
        #[cfg(test)]
        UNSUBMITTED.with(|unsubmitted| unsubmitted.set(self.pending.get()));
    }

    /// Submit every staged write and recorded copy. A batch with no bytes
    /// still submits, so a job's writes staged outside this writer flush too.
    pub(crate) fn flush(&self) {
        let commands = {
            let mut batch = self.batch.borrow_mut();
            batch.blocks.close();
            batch.cleared_buffers.clear();
            batch.zeroed_bytes = 0;
            batch.encoder.take().map(wgpu::CommandEncoder::finish)
        };
        flush_staged_writes(&self.queue, commands);
        {
            let mut batch = self.batch.borrow_mut();
            batch.blocks.submitted();
            // A lost device refuses the maps at once, and that fails the job.
            if let Err(error) = batch.blocks.reclaim() {
                batch.fail(error);
            }
        }
        let bytes = self.pending.replace(0);
        #[cfg(feature = "test-seams")]
        self.ledger.submitted(bytes);
        #[cfg(test)]
        UNSUBMITTED.with(|unsubmitted| unsubmitted.set(0));
        #[cfg(test)]
        if bytes > 0 {
            self.batches.borrow_mut().push(bytes);
        }
        #[cfg(not(any(test, feature = "test-seams")))]
        let _ = bytes;
    }

    /// Why the job's staging failed, if it did: the job's failure, taken once
    /// at its end.
    pub(super) fn take_failure(&self) -> Option<String> {
        self.batch.borrow_mut().failure.take()
    }

    /// Whether any staging block exists, to release once the thread idles.
    pub(super) fn holds_staging(&self) -> bool {
        self.batch.borrow().blocks.held() > 0
    }

    /// Between jobs, the thread idle: drop every staging block the GPU is
    /// done with. Any it still reads stay, for the next idle spell.
    pub(super) fn release_staging(&self) {
        let released = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            self.batch
                .borrow_mut()
                .blocks
                .release_returned(&self.device);
        }));
        if released.is_err() {
            // A lost device's poll panics; the thread still answers jobs.
            log::warn!("[Renderer] the upload thread's staging was dropped with its device");
            self.batch.borrow_mut().blocks.abandon();
        }
        #[cfg(test)]
        self.releases.lock().unwrap().push((
            std::thread::current().id(),
            self.batch.borrow().blocks.held(),
        ));
    }

    /// Stage one texture write; a failure is the job's, which its end reports.
    fn stage_texture(
        &self,
        texture: &wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        layout: &wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        let Some(shape) = WriteShape::of(texture.texture.format(), texture.aspect, size) else {
            return;
        };
        if self.batch.borrow().failure.is_some() {
            return;
        }
        let source = SourceLayout::of(layout, shape);
        if let Err(error) = self.stage_pieces(texture, data, source, shape, size) {
            self.batch.borrow_mut().fail(error);
        }
    }

    /// Copy the write's rows into staging and record the copies, a piece at a
    /// time, submitting and waiting for a block whenever none is free.
    fn stage_pieces(
        &self,
        texture: &wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        source: SourceLayout,
        shape: WriteShape,
        size: wgpu::Extent3d,
    ) -> Result<(), String> {
        let needed = shape.source_bytes(source);
        if needed > data.len() as u64 {
            return Err(format!(
                "a texture write reads {needed} bytes of a {}-byte source",
                data.len()
            ));
        }
        for piece in shape.pieces(STAGING_BLOCK_BYTES) {
            let bytes = shape.staged_bytes(piece);
            self.submit_before(bytes);
            self.make_room(bytes)?;
            let batch = &mut *self.batch.borrow_mut();
            let (buffer, offset) = batch.blocks.stage(bytes, |view| {
                for (at, from) in shape.runs(source, piece) {
                    view.slice(at..at + from.len()).copy_from_slice(&data[from]);
                }
            })?;
            let (target, extent) = piece_target(texture, piece, size);
            batch
                .encoder
                .get_or_insert_with(|| new_encoder(&self.device))
                .copy_buffer_to_texture(
                    wgpu::TexelCopyBufferInfo {
                        buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset,
                            bytes_per_row: Some(shape.staged_row_bytes() as u32),
                            rows_per_image: Some(piece.rows),
                        },
                    },
                    target,
                    extent,
                );
            self.count(bytes);
        }
        Ok(())
    }

    fn make_room(&self, bytes: u64) -> Result<(), String> {
        while !self
            .batch
            .borrow_mut()
            .blocks
            .make_room(&self.device, bytes)?
        {
            self.flush();
            self.batch
                .borrow_mut()
                .blocks
                .wait_for_return(&self.device)?;
        }
        Ok(())
    }

    /// Submit the pending batch first when it zeroes `bytes` more than one
    /// submit may.
    fn submit_before_zeroing(&self, bytes: u64) {
        let zeroed = self.batch.borrow().zeroed_bytes;
        if zeroed > 0 && zeroed + bytes > ZERO_SUBMIT_BYTES {
            self.flush();
        }
    }

    /// The batches submitted so far, emptied.
    #[cfg(test)]
    pub(crate) fn take_batches(&self) -> Vec<u64> {
        std::mem::take(&mut *self.batches.borrow_mut())
    }

    /// Everything zeroed so far, emptied.
    #[cfg(test)]
    pub(crate) fn take_zeroed(&self) -> Vec<Zeroed> {
        std::mem::take(&mut *self.zeroed.borrow_mut())
    }
}

impl Batch {
    fn fail(&mut self, error: String) {
        self.failure.get_or_insert(error);
    }
}

fn new_encoder(device: &GpuDevice) -> wgpu::CommandEncoder {
    device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("Upload Thread Copies"),
    })
}

/// Where `piece` of a `size` write at `texture` lands, and its extent.
fn piece_target<'a>(
    texture: &wgpu::TexelCopyTextureInfo<'a>,
    piece: Piece,
    size: wgpu::Extent3d,
) -> (wgpu::TexelCopyTextureInfo<'a>, wgpu::Extent3d) {
    let (_, block_height) = texture.texture.format().block_dimensions();
    let above = piece.first_row * block_height;
    let target = wgpu::TexelCopyTextureInfo {
        origin: wgpu::Origin3d {
            x: texture.origin.x,
            y: texture.origin.y + above,
            z: texture.origin.z + piece.first_image,
        },
        ..*texture
    };
    let extent = wgpu::Extent3d {
        width: size.width,
        height: (piece.rows * block_height).min(size.height - above),
        depth_or_array_layers: piece.images,
    };
    (target, extent)
}

/// Submit the queue's staged writes, and after them `commands`.
fn flush_staged_writes(queue: &wgpu::Queue, commands: Option<wgpu::CommandBuffer>) {
    queue.submit(commands);
}

// The upload thread's writer's unsubmitted bytes, mirrored where a job's
// delivery (on the same thread) can read them.
#[cfg(test)]
thread_local! {
    static UNSUBMITTED: Cell<u64> = const { Cell::new(0) };
}

/// The calling thread's upload writer's unsubmitted bytes (zero off the
/// upload thread).
#[cfg(test)]
pub(crate) fn unsubmitted_bytes_on_this_thread() -> u64 {
    UNSUBMITTED.with(Cell::get)
}

impl QueueWrites for ChunkedWrites {
    fn write_buffer(&self, buffer: &wgpu::Buffer, offset: wgpu::BufferAddress, data: &[u8]) {
        let clear_pending = self.batch.borrow().cleared_buffers.contains(buffer);
        if clear_pending {
            self.flush();
        }
        self.meter(data.len() as u64);
        self.queue.write_buffer(buffer, offset, data);
    }

    fn write_texture(
        &self,
        texture: wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        data_layout: wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        self.stage_texture(&texture, data, &data_layout, size);
    }

    fn initial_data_writes(&self) -> &dyn QueueWrites {
        self
    }

    /// One zero block into each mip layer: wgpu tracks whole mip layers, so
    /// a copy that covers part of one nothing wrote makes it clear all of it
    /// first, in the submit that carries the copy. The clear reads wgpu's own
    /// zero buffer: no zeros the size of the pool cross the bus.
    fn zero_new_layers(&self, texture: &wgpu::Texture, layers: Range<u32>) {
        let format = texture.format();
        let (block_width, block_height) = format.block_dimensions();
        let block_bytes = format
            .block_copy_size(None)
            .expect("a zeroed pool's format has one aspect");
        for layer in layers {
            for mip in 0..texture.mip_level_count() {
                let bytes = mip_layer_bytes(texture, mip);
                self.submit_before_zeroing(bytes);
                self.stage_texture(
                    &wgpu::TexelCopyTextureInfo {
                        texture,
                        mip_level: mip,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: layer,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &[0u8; MAX_BLOCK_BYTES][..block_bytes as usize],
                    &wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(block_bytes),
                        rows_per_image: Some(1),
                    },
                    wgpu::Extent3d {
                        width: block_width,
                        height: block_height,
                        depth_or_array_layers: 1,
                    },
                );
                self.batch.borrow_mut().zeroed_bytes += bytes;
                #[cfg(test)]
                self.zeroed.borrow_mut().push(Zeroed::Layer {
                    texture: texture.clone(),
                    mip,
                    layer,
                });
            }
        }
    }

    fn zero_new_buffer(&self, buffer: &wgpu::Buffer, range: Range<u64>) {
        let bytes = range.end - range.start;
        self.submit_before_zeroing(bytes);
        let mut batch = self.batch.borrow_mut();
        batch
            .encoder
            .get_or_insert_with(|| new_encoder(&self.device))
            .clear_buffer(buffer, range.start, Some(bytes));
        batch.zeroed_bytes += bytes;
        if !batch.cleared_buffers.contains(buffer) {
            batch.cleared_buffers.push(buffer.clone());
        }
        #[cfg(test)]
        self.zeroed.borrow_mut().push(Zeroed::Buffer {
            buffer: buffer.clone(),
            range,
        });
    }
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

#[cfg(test)]
#[path = "upload_writes_tests.rs"]
pub(super) mod tests;
