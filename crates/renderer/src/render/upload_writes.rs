// The upload thread's writer: every write copied through reused staging blocks, in call order, submitted in bounded batches.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §1 (Per-frame uploads)

mod copy_plan;
#[cfg(feature = "test-seams")]
mod ledger;
mod staging_blocks;
mod zeroing;

use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;

#[cfg(feature = "test-seams")]
pub(super) use ledger::UploadWriteLedger;
#[cfg(feature = "test-seams")]
pub use ledger::UploadWrites;

use copy_plan::{Piece, SourceLayout, WriteShape};
pub(crate) use staging_blocks::STAGING_BLOCK_BYTES;
use staging_blocks::StagingBlocks;
pub(in crate::render) use zeroing::ZERO_SOURCE_BYTES;
#[cfg(test)]
pub(crate) use zeroing::Zeroed;
use zeroing::Zeroing;

use super::GpuDevice;
use super::copy_encoders::CopyEncoders;
use super::gpu_calls::CallLog;
use super::queue_writes::QueueWrites;

/// The most staged bytes one upload-thread submit carries. Every byte a job
/// stages counts, at the padded size its copy takes: its [`QueueWrites`]
/// writes, a new texture's initial data, and the contents of a buffer created
/// through `GpuCreate::new_buffer_init`. A write splits into pieces of at most
/// one block, and a piece that would push the pending batch past this submits
/// the batch first, so no batch passes it. Bounds the flush any one submit
/// (and the frame after it) pays.
pub const UPLOAD_SUBMIT_CHUNK_BYTES: u64 = 32 * 1024 * 1024;

/// The most copies one upload-thread submit carries, a new layer's zeroing
/// included. The byte bound alone would let a level's thousands of single-row
/// spans through in one go. [`CopyEncoders`] cuts them finer still, where
/// wgpu encodes them under a lock that presenting a frame waits for.
const UPLOAD_SUBMIT_COPIES: u32 = 128;

/// The upload thread's byte-counting writer: submits the pending batch
/// before a write would carry it past [`UPLOAD_SUBMIT_CHUNK_BYTES`] or
/// [`UPLOAD_SUBMIT_COPIES`]. Every job ends with [`Self::flush`], so a job's
/// writes are submitted before its result is delivered (pin P13). Clones
/// share one pending batch: the creation chokepoint reaches the thread's own
/// through [`thread_writer`], so a buffer's contents join the same batch as
/// the job's writes.
///
/// Nothing writes through the queue. `Queue::write_texture` holds wgpu's
/// pending-writes lock, which every submit takes, while it allocates and
/// copies; and any staging wgpu makes for a write or a buffer's contents is
/// freed inside whichever submit next sees it done, often the frame's, at a
/// cost by its size. All copy from [`StagingBlocks`] through [`CopyEncoders`]
/// instead, so they land in call order, and when the blocks run out this
/// thread waits, never the frame.
#[derive(Clone)]
pub(crate) struct ChunkedWrites {
    device: GpuDevice,
    queue: wgpu::Queue,
    chunk_bytes: u64,
    pending: Rc<Cell<u64>>,
    batch: Rc<RefCell<Batch>>,
    /// Every staged and submitted byte, shared with the owning renderer so
    /// the app's tests can read the writer's state against a frame (P13).
    #[cfg(feature = "test-seams")]
    ledger: std::sync::Arc<UploadWriteLedger>,
    /// Each submitted batch's bytes, oldest first; tests read and clear it.
    #[cfg(test)]
    batches: Rc<RefCell<Vec<u64>>>,
    /// Each idle release: its thread, and the blocks still held after it.
    #[cfg(test)]
    releases: Releases,
}

#[cfg(test)]
type Releases = std::sync::Arc<std::sync::Mutex<Vec<(std::thread::ThreadId, usize)>>>;

/// What the next submit carries.
struct Batch {
    encoders: CopyEncoders,
    /// Copies and clears in the encoders, against [`UPLOAD_SUBMIT_COPIES`].
    copies: u32,
    blocks: StagingBlocks,
    zeroing: Zeroing,
    /// The job's first staging failure; its later writes do nothing.
    failure: Option<String>,
}

// The upload thread's writer, installed when the thread starts: what the
// creation chokepoint stages a buffer's initial contents through. Unset on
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

/// The calling thread's upload writer: `None` off the upload thread. Only the
/// creation chokepoint (`GpuCreate::new_buffer_init`) writes through it.
pub(super) fn thread_writer() -> Option<ChunkedWrites> {
    THREAD_WRITES.with(|writes| writes.borrow().clone())
}

impl ChunkedWrites {
    pub(super) fn new(
        device: GpuDevice,
        queue: wgpu::Queue,
        #[cfg(feature = "test-seams")] ledger: std::sync::Arc<UploadWriteLedger>,
    ) -> Self {
        let calls = device.calls().clone();
        Self {
            device,
            queue,
            chunk_bytes: UPLOAD_SUBMIT_CHUNK_BYTES,
            pending: Rc::new(Cell::new(0)),
            batch: Rc::new(RefCell::new(Batch::new(calls))),
            #[cfg(feature = "test-seams")]
            ledger,
            #[cfg(test)]
            batches: Default::default(),
            #[cfg(test)]
            releases: Default::default(),
        }
    }

    /// Make this writer the one the calling thread's buffer contents stage
    /// through, until the guard drops.
    pub(super) fn install_on_thread(&self) -> ThreadWritesGuard {
        THREAD_WRITES.with(|writes| *writes.borrow_mut() = Some(self.clone()));
        ThreadWritesGuard
    }

    /// Submit the pending batch first when one more copy, of `bytes`, would
    /// carry it past either bound.
    fn submit_before(&self, bytes: u64) {
        let pending = self.pending.get();
        let past_bytes = pending > 0 && pending.saturating_add(bytes) > self.chunk_bytes;
        if past_bytes || self.batch.borrow().copies == UPLOAD_SUBMIT_COPIES {
            self.flush();
        }
    }

    fn count(&self, bytes: u64) {
        self.pending.set(self.pending.get().saturating_add(bytes));
        self.note_unsubmitted(bytes);
    }

    /// Tell the tests' P13 checks of `bytes` staged or zeroed, which only a
    /// submit clears.
    fn note_unsubmitted(&self, bytes: u64) {
        #[cfg(feature = "test-seams")]
        self.ledger.staged(bytes);
        #[cfg(test)]
        UNSUBMITTED.with(|unsubmitted| unsubmitted.set(unsubmitted.get() + bytes));
        #[cfg(not(any(test, feature = "test-seams")))]
        let _ = bytes;
    }

    /// Submit every staged write and clear, waiting for the GPU's room first
    /// where it zeroes (`Zeroing::wait_for_room`). An empty batch still submits: the
    /// ledger counts one a job, and wgpu frees, inside a submit, what the GPU
    /// has finished with, better here than in a frame's.
    pub(crate) fn flush(&self) {
        let (commands, zeroed) = {
            let mut batch = self.batch.borrow_mut();
            if let Err(error) = batch.zeroing.wait_for_room(&self.device) {
                batch.fail(error);
            }
            batch.blocks.close();
            let copies = std::mem::take(&mut batch.copies);
            let zeroed = batch.zeroing.submitted(copies);
            let commands = batch.encoders.finish(&self.device);
            (commands, zeroed)
        };
        flush_staged_writes(&self.device, &self.queue, commands);
        {
            let mut batch = self.batch.borrow_mut();
            if zeroed > 0 {
                let calls = self.device.calls();
                calls.time("on_submitted_work_done", || {
                    batch.zeroing.track(&self.queue);
                });
            }
            batch.blocks.submitted(&self.device);
            // A lost device refuses the maps at once, and that fails the job.
            if let Err(error) = batch.blocks.reclaim() {
                batch.fail(error);
            }
        }
        let bytes = self.pending.replace(0);
        #[cfg(feature = "test-seams")]
        self.ledger.submitted(bytes + zeroed);
        #[cfg(test)]
        UNSUBMITTED.with(|unsubmitted| unsubmitted.set(0));
        #[cfg(test)]
        if bytes > 0 {
            self.batches.borrow_mut().push(bytes);
        }
        #[cfg(not(any(test, feature = "test-seams")))]
        let _ = bytes;
        #[cfg(not(feature = "test-seams"))]
        let _ = zeroed;
    }

    /// Why the job's staging failed, if it did: the job's failure, taken once
    /// at its end.
    pub(super) fn take_failure(&self) -> Option<String> {
        self.batch.borrow_mut().failure.take()
    }

    /// Drop everything staged and not submitted, and all that staged it. A
    /// flush that panicked leaves the batch part taken: a lost device's poll
    /// did, so nothing of it can land.
    pub(super) fn abandon(&self) {
        *self.batch.borrow_mut() = Batch::new(self.device.calls().clone());
        self.pending.set(0);
        #[cfg(feature = "test-seams")]
        self.ledger.abandoned();
        #[cfg(test)]
        UNSUBMITTED.with(|unsubmitted| unsubmitted.set(0));
    }

    /// Whether any staging block or the zero source exists, to release once
    /// the thread idles.
    pub(super) fn holds_staging(&self) -> bool {
        let batch = self.batch.borrow();
        batch.blocks.held() > 0 || batch.zeroing.holds_source()
    }

    /// Between jobs, the thread idle: drop every staging block the GPU is
    /// done with, and the zero source. Any block it still reads stays, for
    /// the next idle spell.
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
        self.release_zero_source();
        #[cfg(test)]
        self.releases.lock().unwrap().push((
            std::thread::current().id(),
            self.batch.borrow().blocks.held(),
        ));
    }

    /// Drop the zero source, for the next zeroing to make again. A failed job
    /// drops it too: one that ran out of memory left a buffer wgpu refuses.
    pub(super) fn release_zero_source(&self) {
        let batch = &mut *self.batch.borrow_mut();
        let calls = self.device.calls();
        calls.time("free", || batch.zeroing.release_source());
    }

    /// Stage one texture write; a failure is the job's, which its end reports.
    fn stage_texture(
        &self,
        texture: &wgpu::TexelCopyTextureInfo<'_>,
        data: &[u8],
        layout: &wgpu::TexelCopyBufferLayout,
        size: wgpu::Extent3d,
    ) {
        if self.batch.borrow().failure.is_some() {
            return;
        }
        let staged =
            WriteShape::of(texture.texture.format(), texture.aspect, size).and_then(|shape| {
                match shape {
                    Some(shape) => {
                        let source = SourceLayout::of(layout, shape)?;
                        self.stage_pieces(texture, data, source, shape, size)
                    }
                    None => Ok(()),
                }
            });
        if let Err(error) = staged {
            self.batch.borrow_mut().fail(error);
        }
    }

    /// Stage a new buffer's whole `contents`, the bytes past them up to the
    /// copy alignment zero.
    pub(super) fn write_contents(&self, buffer: &wgpu::Buffer, contents: &[u8]) {
        self.stage_buffer(buffer, 0, contents);
    }

    /// Stage one buffer write; a failure is the job's, which its end reports.
    fn stage_buffer(&self, buffer: &wgpu::Buffer, offset: u64, data: &[u8]) {
        if self.batch.borrow().failure.is_some() {
            return;
        }
        let mut target = offset;
        for piece in data.chunks(STAGING_BLOCK_BYTES as usize) {
            if let Err(error) = self.stage_buffer_piece(buffer, target, piece) {
                self.batch.borrow_mut().fail(error);
                return;
            }
            target += piece.len() as u64;
        }
    }

    fn stage_buffer_piece(
        &self,
        buffer: &wgpu::Buffer,
        target: u64,
        piece: &[u8],
    ) -> Result<(), String> {
        let bytes = (piece.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        self.submit_before(bytes);
        self.make_room(bytes)?;
        let batch = &mut *self.batch.borrow_mut();
        let (staging, start) = batch.blocks.stage(bytes, |view| {
            view.slice(..piece.len()).copy_from_slice(piece);
            // A reused block still holds what it last carried.
            view.slice(piece.len()..).fill(0);
        })?;
        batch
            .encoders
            .with_room(&self.device, 1)
            .copy_buffer_to_buffer(staging, start, buffer, target, bytes);
        batch.copies += 1;
        self.count(bytes);
        Ok(())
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
                .encoders
                .with_room(&self.device, 1)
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
            batch.copies += 1;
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

    /// The batches submitted so far, emptied.
    #[cfg(test)]
    pub(crate) fn take_batches(&self) -> Vec<u64> {
        std::mem::take(&mut *self.batches.borrow_mut())
    }
}

impl Batch {
    fn new(calls: CallLog) -> Self {
        Self {
            encoders: CopyEncoders::new("Upload Thread Copies"),
            copies: 0,
            blocks: StagingBlocks::new(calls),
            zeroing: Zeroing::new(),
            failure: None,
        }
    }

    fn fail(&mut self, error: String) {
        self.failure.get_or_insert(error);
    }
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

/// Submit `commands`, after anything wgpu has pending on the queue.
fn flush_staged_writes(
    device: &GpuDevice,
    queue: &wgpu::Queue,
    commands: Vec<wgpu::CommandBuffer>,
) {
    let submit = || device.calls().time("submit", || queue.submit(commands));
    device.callbacks().submit_beside(submit);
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
        // The queue's own rule, which padding would otherwise hide.
        if !(data.len() as u64).is_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT) {
            self.batch.borrow_mut().fail(format!(
                "a buffer write of {} bytes is off the copy alignment",
                data.len()
            ));
            return;
        }
        self.stage_buffer(buffer, offset, data);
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

    fn zero_new_layers(&self, texture: &wgpu::Texture, layers: Range<u32>) {
        self.zero_layers(texture, layers);
    }

    fn zero_new_buffer(&self, buffer: &wgpu::Buffer, range: Range<u64>) {
        self.zero_buffer(buffer, range);
    }
}

#[cfg(test)]
#[path = "upload_writes_tests.rs"]
pub(super) mod tests;
