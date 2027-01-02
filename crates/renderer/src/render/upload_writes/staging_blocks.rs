// The upload thread's staging: a fixed set of mapped blocks, reused as the GPU finishes with them and dropped, on this thread, once the thread idles.
// See: context/lib/boot_sequence.md §2 (Upload thread) · context/lib/rendering_pipeline.md §1 (Per-frame uploads)

use std::time::Duration;

use postretro_memory::{Family, Lifetime};

use crate::render::gpu_calls::CallLog;
use crate::render::gpu_wait::{RETURN_LIMIT, wait_for_gpu};
use crate::render::mapped_staging::{FirstFill, MapState, Mapping, new_mapped_staging};
use crate::render::{GpuBuffer, GpuDevice};

/// One block's bytes: the most one staged copy carries.
pub(crate) const STAGING_BLOCK_BYTES: u64 = 4 * 1024 * 1024;
/// Blocks in the set: the whole of it is 32 MiB, never more.
pub(super) const STAGING_BLOCKS: usize = 8;

/// Where a staged write may start: a multiple of every format's block size,
/// and of the alignment a mapped range takes.
const STAGED_ALIGNMENT: u64 = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as u64;

struct Block {
    buffer: GpuBuffer,
    used: u64,
}

struct Returning {
    buffer: GpuBuffer,
    mapping: Mapping,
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

    /// Mapped whole, so no later map zero-fills any of it.
    fn create(&mut self, device: &GpuDevice) -> GpuBuffer {
        #[cfg(test)]
        {
            self.created += 1;
        }
        // Blocks outlive the job that first needs them, so they read in no
        // set's lifetime.
        let _claim = postretro_memory::scope(Family::Staging, Lifetime::Device);
        new_mapped_staging(
            device,
            "Upload Thread Staging Block",
            STAGING_BLOCK_BYTES,
            FirstFill::InPieces,
        )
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
    pub(super) fn submitted(&mut self, device: &GpuDevice) {
        #[cfg(test)]
        self.inject_fault();
        for block in self.filled.drain(..) {
            let mapping = Mapping::ask(device, &block.buffer, 0..STAGING_BLOCK_BYTES);
            self.returning.push(Returning {
                buffer: block.buffer,
                mapping,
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
            match block.mapping.state() {
                MapState::Waiting => return true,
                MapState::Mapped => free.push(block.buffer.clone()),
                MapState::Failed => failed += 1,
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
                block.mapping = Mapping::stranded();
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
}
