// The upload thread's staging: a fixed set of mapped blocks, reused as the GPU finishes with them and dropped, on this thread, once the thread idles.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::{Duration, Instant};

use postretro_memory::{Family, Lifetime};

use crate::render::gpu_calls::CallLog;
use crate::render::gpu_create::GpuCreate;
use crate::render::{GpuBuffer, GpuDevice};

/// One block's bytes: the most one staged copy carries.
pub(crate) const STAGING_BLOCK_BYTES: u64 = 4 * 1024 * 1024;
/// Blocks in the set: the whole of it is 32 MiB, never more.
pub(super) const STAGING_BLOCKS: usize = 8;

/// Where a staged write may start: a multiple of every format's block size,
/// and of the alignment a mapped range takes.
const STAGED_ALIGNMENT: u64 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64;

/// How long a wait for the GPU sleeps between polls.
const RETURN_POLL: Duration = Duration::from_micros(200);
/// How long a wait for the GPU lasts before the job fails: past any copy's
/// time, so only a GPU that stopped answering reaches it.
pub(super) const RETURN_LIMIT: Duration = Duration::from_secs(10);
/// The most one poll and its sleep count against the limit. A machine asleep
/// mid-wait wakes to one long step, which says nothing of the GPU.
const RETURN_STEP_LIMIT: Duration = Duration::from_millis(100);

/// What is left of one wait.
struct Patience(Duration);

impl Patience {
    /// Count `step` of waiting, and say whether the wait may go on.
    fn outlasts(&mut self, step: Duration) -> bool {
        self.0 = self.0.saturating_sub(step.min(RETURN_STEP_LIMIT));
        !self.0.is_zero()
    }
}

/// Wait, on the upload thread alone, until `arrived`: the frame thread need not
/// submit or poll for the GPU's progress to be seen here. An error of
/// `arrived`'s or a GPU that stopped answering ends the wait with an error,
/// never a hang; a lost device's poll panics into the job's `catch_unwind`.
/// `awaited` names it in an error.
pub(super) fn wait_for_gpu(
    device: &GpuDevice,
    limit: Duration,
    awaited: &str,
    mut arrived: impl FnMut() -> Result<bool, String>,
) -> Result<(), String> {
    let mut patience = Patience(limit);
    let mut last = Instant::now();
    loop {
        device
            .poll(wgpu::PollType::Poll)
            .map_err(|error| format!("polling for a {awaited} failed: {error}"))?;
        if arrived()? {
            return Ok(());
        }
        let now = Instant::now();
        if !patience.outlasts(now - std::mem::replace(&mut last, now)) {
            return Err(format!("no {awaited} came back within {limit:?}"));
        }
        std::thread::sleep(RETURN_POLL);
    }
}

struct Block {
    buffer: GpuBuffer,
    used: u64,
}

/// What a block's map callback, which any thread's submit or poll may fire,
/// leaves for the upload thread to act on: the callback drops nothing.
const MAPPING: u8 = 0;
const MAPPED: u8 = 1;
const MAP_FAILED: u8 = 2;

struct Returning {
    buffer: GpuBuffer,
    state: Arc<AtomicU8>,
}

/// The set. A block is in one place at a time: `open` while writes fill it,
/// `filled` until the submit that carries its copies, `returning` until the
/// GPU is done and it maps again, `free` until the next write takes it.
pub(super) struct StagingBlocks {
    open: Option<Block>,
    filled: Vec<Block>,
    returning: Vec<Returning>,
    free: Vec<GpuBuffer>,
    return_limit: Duration,
    /// Its device's.
    calls: CallLog,
    #[cfg(test)]
    pub(super) fault: Option<BlockFault>,
    #[cfg(test)]
    pub(super) created: usize,
    #[cfg(test)]
    pub(super) most_held: usize,
}

impl StagingBlocks {
    pub(super) fn new(calls: CallLog) -> Self {
        Self {
            open: None,
            filled: Vec::with_capacity(STAGING_BLOCKS),
            returning: Vec::with_capacity(STAGING_BLOCKS),
            free: Vec::with_capacity(STAGING_BLOCKS),
            return_limit: RETURN_LIMIT,
            calls,
            #[cfg(test)]
            fault: None,
            #[cfg(test)]
            created: 0,
            #[cfg(test)]
            most_held: 0,
        }
    }

    /// Blocks that exist, wherever they are.
    pub(super) fn held(&self) -> usize {
        usize::from(self.open.is_some())
            + self.filled.len()
            + self.returning.len()
            + self.free.len()
    }

    /// Open a block with room for `bytes`. `false` when every block is
    /// filled or returning: submit, then [`Self::wait_for_return`].
    pub(super) fn make_room(&mut self, device: &GpuDevice, bytes: u64) -> Result<bool, String> {
        if bytes > STAGING_BLOCK_BYTES {
            return Err(format!(
                "one staged copy of {bytes} bytes passes the {STAGING_BLOCK_BYTES}-byte block"
            ));
        }
        if let Some(open) = &self.open {
            if bytes <= STAGING_BLOCK_BYTES - open.used {
                return Ok(true);
            }
            self.filled.extend(self.open.take());
        }
        self.reclaim()?;
        let buffer = match self.free.pop() {
            Some(buffer) => buffer,
            None if self.held() < STAGING_BLOCKS => self.create(device),
            None => return Ok(false),
        };
        self.open = Some(Block { buffer, used: 0 });
        #[cfg(test)]
        {
            self.most_held = self.most_held.max(self.held());
        }
        Ok(true)
    }

    /// Mapped at creation, so wgpu's first zero fill of its memory runs here.
    fn create(&mut self, device: &GpuDevice) -> GpuBuffer {
        #[cfg(test)]
        {
            self.created += 1;
        }
        // Blocks outlive the job that first needs them, so they read in no
        // set's lifetime.
        let _claim = postretro_memory::scope(Family::Staging, Lifetime::Device);
        device.new_buffer(&wgpu::BufferDescriptor {
            label: Some("Upload Thread Staging Block"),
            size: STAGING_BLOCK_BYTES,
            usage: wgpu::BufferUsages::MAP_WRITE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: true,
        })
    }

    /// Fill the open block's next `bytes` through `write`. Returns the block
    /// and the offset they start at, for the copy that reads them.
    pub(super) fn stage(
        &mut self,
        bytes: u64,
        write: impl FnOnce(&mut wgpu::BufferViewMut),
    ) -> Result<(&wgpu::Buffer, u64), String> {
        let Some(mut block) = self.open.take() else {
            return Err("no staging block is open".into());
        };
        let start = block.used;
        // A block that cannot be written (its creation failed) drops here.
        let range = start..start + bytes;
        let mapped = self.calls.time("get_mapped_range", || {
            block.buffer.get_mapped_range_mut(range)
        });
        let mut view = mapped.map_err(|error| format!("a staging block is not mapped: {error}"))?;
        write(&mut view);
        drop(view);
        // Every texture copy's offset rule, whatever the write before it left.
        block.used = (start + bytes).next_multiple_of(STAGED_ALIGNMENT);
        let block = self.open.insert(block);
        Ok((&block.buffer, start))
    }

    /// Unmap every block written since the last submit, before the next.
    pub(super) fn close(&mut self) {
        self.filled.extend(self.open.take());
        for block in &self.filled {
            self.calls.time("unmap", || block.buffer.unmap());
        }
    }

    /// The submit that carries the closed blocks' copies was made: ask for
    /// each back once the GPU has read it.
    pub(super) fn submitted(&mut self) {
        #[cfg(test)]
        self.inject_fault();
        for block in self.filled.drain(..) {
            let state = Arc::new(AtomicU8::new(MAPPING));
            let returned = Arc::clone(&state);
            let mapped = move |result: Result<(), wgpu::BufferAsyncError>| {
                let state = if result.is_ok() { MAPPED } else { MAP_FAILED };
                returned.store(state, Ordering::Release);
            };
            self.calls.time("map_async", || {
                let whole = block.buffer.slice(..);
                whole.map_async(wgpu::MapMode::Write, mapped);
            });
            self.returning.push(Returning {
                buffer: block.buffer,
                state,
            });
        }
        #[cfg(test)]
        self.strand();
    }

    /// Take back every block that has mapped, without waiting. One that
    /// failed to map drops, and is the error.
    pub(super) fn reclaim(&mut self) -> Result<(), String> {
        let mut failed = 0u32;
        let free = &mut self.free;
        self.returning.retain(|block| {
            match block.state.load(Ordering::Acquire) {
                MAPPING => return true,
                MAPPED => free.push(block.buffer.clone()),
                _ => failed += 1,
            }
            false
        });
        match failed {
            0 => Ok(()),
            failed => Err(format!("{failed} staging block(s) failed to map again")),
        }
    }

    /// Wait until a block is free, or one fails to map ([`wait_for_gpu`]).
    pub(super) fn wait_for_return(&mut self, device: &GpuDevice) -> Result<(), String> {
        wait_for_gpu(device, self.return_limit, "staging block", || {
            self.reclaim()?;
            Ok(!self.free.is_empty() || self.held() < STAGING_BLOCKS)
        })
    }

    /// Drop every block the GPU is done with; the rest wait for the next
    /// call. A block dropped while its copies run would be freed by whichever
    /// submit next sees them done, often the frame's.
    pub(super) fn release_returned(&mut self, device: &GpuDevice) {
        if let Err(error) = device.poll(wgpu::PollType::Poll) {
            log::warn!("[Renderer] polling for the upload thread's staging failed: {error}");
        }
        if let Err(error) = self.reclaim() {
            log::warn!("[Renderer] releasing the upload thread's staging: {error}");
        }
        self.calls.time("free", || self.free.clear());
    }

    /// Drop every block at once: the device is gone, so no frame follows.
    pub(super) fn abandon(&mut self) {
        *self = Self::new(self.calls.clone());
    }
}

/// What a test does to the blocks of the next submit.
#[cfg(test)]
#[derive(Clone, Copy, Debug)]
pub(super) enum BlockFault {
    /// Break them, so each fails to map as a lost device's would.
    FailToMap,
    /// None ever reports back, and a wait for one gives up after this long.
    NeverReturn(Duration),
}

#[cfg(test)]
impl StagingBlocks {
    fn inject_fault(&mut self) {
        match self.fault {
            Some(BlockFault::FailToMap) => {
                self.fault = None;
                for block in &self.filled {
                    block.buffer.destroy();
                }
            }
            Some(BlockFault::NeverReturn(limit)) => self.return_limit = limit,
            None => {}
        }
    }

    /// Forget the callbacks of the blocks just submitted.
    fn strand(&mut self) {
        if let Some(BlockFault::NeverReturn(_)) = self.fault.take() {
            for block in &mut self.returning {
                block.state = Arc::new(AtomicU8::new(MAPPING));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use postretro_level_format::memory_target::SHARED_UPLOAD_BLOCK_BYTES;

    use super::*;

    #[test]
    fn the_shared_cost_counts_every_block_the_thread_may_hold() {
        assert_eq!(
            STAGING_BLOCKS as u64 * STAGING_BLOCK_BYTES,
            SHARED_UPLOAD_BLOCK_BYTES
        );
    }

    // Regression: a machine asleep mid-wait failed a healthy load on waking.
    #[test]
    fn a_wait_survives_one_long_step_and_ends_after_enough_short_ones() {
        let mut patience = Patience(RETURN_LIMIT);
        assert!(patience.outlasts(Duration::from_secs(3600)));
        let steps = (1..)
            .find(|_| !patience.outlasts(RETURN_STEP_LIMIT))
            .unwrap();
        assert_eq!(steps, 99, "the long step counted as one");
    }
}
