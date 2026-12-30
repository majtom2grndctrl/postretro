// Recycled mapped staging buffers shared by frame and residency uploads.
// See: context/lib/rendering_pipeline.md §1, §4

use super::surplus_staging::SurplusStaging;
use crate::render::level_work::LevelWorkGuard;
use crate::render::mapped_staging::{FirstFill, is_mapped, new_mapped_staging};
use crate::render::{GpuBuffer, GpuDevice};
use postretro_memory::{Family, Lifetime};
use std::sync::{
    Arc, Mutex, PoisonError,
    atomic::{AtomicU64, Ordering},
};

const MIN_STAGING_BYTES: u64 = 1024 * 1024;
const LARGE_STAGING_STEP_BYTES: u64 = 4 * 1024 * 1024;
pub(crate) const MAX_POOLED_STAGING_BYTES: u64 = 64 * 1024 * 1024;

struct FreeBuffers {
    buffers: Vec<GpuBuffer>,
    bytes: u64,
    /// The pool is gone: a buffer still to return is surplus.
    closed: bool,
}
struct PoolState {
    free: Mutex<FreeBuffers>,
    /// Where every buffer the pool gives up goes to be freed.
    surplus: Arc<SurplusStaging>,
    live: AtomicU64,
    created: AtomicU64,
    acquired: AtomicU64,
    max_bytes: u64,
    max_buffers: usize,
    #[cfg(test)]
    allocation_proof: AllocationProof,
}

#[cfg(test)]
#[derive(Default)]
struct AllocationProof {
    acquire_windows: AtomicU64,
    acquire_allocs: AtomicU64,
    recycle_windows: AtomicU64,
    recycle_allocs: AtomicU64,
    callback_windows: AtomicU64,
    callback_allocs: AtomicU64,
}

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct PoolAllocationCounts {
    pub acquire_windows: u64,
    pub acquire_allocs: u64,
    pub recycle_windows: u64,
    pub recycle_allocs: u64,
    pub callback_windows: u64,
    pub callback_allocs: u64,
}

// Test builds count renderer logic around GPU calls, excluding allocations
// owned by wgpu (especially map_async's boxed callback).
#[inline]
pub(super) fn gpu_call<T>(call: impl FnOnce() -> T) -> T {
    #[cfg(test)]
    {
        super::allocation_tests::exclude_wgpu(call)
    }
    #[cfg(not(test))]
    {
        call()
    }
}

pub(crate) struct StagingPool {
    state: Arc<PoolState>,
    minimum: u64,
    fill: FirstFill,
    /// The lifetime open where the pool was made: its buffers, created on
    /// later frames with no scope open, read in `staging` under it.
    lifetime: Lifetime,
    /// The pool can create until it drops, on whichever thread holds it.
    _level_work: Option<LevelWorkGuard>,
}

impl StagingPool {
    /// A stream's pool, whose surplus `device`'s stream thread frees.
    pub(crate) fn new(device: &GpuDevice) -> Self {
        Self::bounded(device, MIN_STAGING_BYTES, MAX_POOLED_STAGING_BYTES, 64)
    }

    pub(crate) fn bounded(
        device: &GpuDevice,
        minimum: u64,
        max_bytes: u64,
        max_buffers: usize,
    ) -> Self {
        let lifetime =
            postretro_memory::current_claim().map_or(Lifetime::Device, |claim| claim.lifetime);
        Self {
            state: Arc::new(PoolState {
                free: Mutex::new(FreeBuffers {
                    buffers: Vec::with_capacity(max_buffers),
                    bytes: 0,
                    closed: false,
                }),
                surplus: Arc::clone(device.surplus_staging()),
                live: AtomicU64::new(0),
                created: AtomicU64::new(0),
                acquired: AtomicU64::new(0),
                max_bytes,
                max_buffers,
                #[cfg(test)]
                allocation_proof: AllocationProof::default(),
            }),
            minimum,
            fill: FirstFill::InPieces,
            lifetime,
            _level_work: device.level_work().begin(lifetime),
        }
    }

    /// This pool, for the frame thread's own uploads and no other thread's: a
    /// buffer it creates is ready in one call, which polls nothing.
    pub(super) fn on_the_frame_thread(mut self) -> Self {
        self.fill = FirstFill::AtOnceOnTheFrameThread;
        self
    }

    pub(crate) fn acquire(&mut self, device: &GpuDevice, len: u64) -> GpuBuffer {
        #[cfg(test)]
        {
            let (result, allocs) =
                super::allocation_tests::measure_storage(|| self.acquire_inner(device, len));
            self.state
                .allocation_proof
                .acquire_windows
                .fetch_add(1, Ordering::Relaxed);
            self.state
                .allocation_proof
                .acquire_allocs
                .fetch_add(allocs as u64, Ordering::Relaxed);
            result
        }
        #[cfg(not(test))]
        {
            self.acquire_inner(device, len)
        }
    }

    #[inline]
    fn acquire_inner(&mut self, device: &GpuDevice, len: u64) -> GpuBuffer {
        self.state.acquired.fetch_add(1, Ordering::Relaxed);
        let requested_class = staging_buffer_size_with_minimum(len, self.minimum);
        let mut free = self
            .state
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        loop {
            let index = free
                .buffers
                .iter()
                .enumerate()
                .filter(|(_, buffer)| gpu_call(|| buffer.size()) >= len)
                .min_by_key(|(_, buffer)| gpu_call(|| buffer.size()))
                .map(|(index, _)| index);
            let Some(index) = index else {
                break;
            };
            let buffer = free.buffers.swap_remove(index);
            let size = gpu_call(|| buffer.size());
            free.bytes -= size;
            // A transient must leave room for two buffers of the current class.
            // Otherwise its returns crowd out the second buffer on every frame pair.
            if size > requested_class
                && requested_class <= self.state.max_bytes / 2
                && size > self.state.max_bytes.saturating_sub(requested_class)
            {
                self.state.give_up(buffer);
                continue;
            }
            self.state.surplus.release_place();
            return buffer;
        }
        drop(free);
        self.create(device, requested_class)
    }

    /// Create `count` buffers that each stage up to `len` bytes, into the
    /// free list now. Acquires of up to `len` bytes then reuse a pooled buffer
    /// at least that large, and create only when none is free. A larger class
    /// returning to a full pool may evict warmed buffers (`return_mapped`).
    /// For a stream's level install: creating a mapped buffer costs about
    /// 1.4 ms a MiB on Metal and 0.2 ms on a GTX 1660, which a drain's build
    /// would wait for. Stops at the pool's bounds, or at a buffer that could
    /// not be made or mapped: kept, it would fail the batch that took it.
    pub(crate) fn warm(&mut self, device: &GpuDevice, len: u64, count: usize) {
        let class = staging_buffer_size_with_minimum(len, self.minimum);
        for _ in 0..count {
            let room = {
                let free = self
                    .state
                    .free
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                free.buffers.len() < self.state.max_buffers
                    && class <= self.state.max_bytes.saturating_sub(free.bytes)
            };
            if !room {
                break;
            }
            let buffer = self.create(device, class);
            self.state.surplus.hold_place();
            if !is_mapped(device, &buffer) {
                self.state.give_up(buffer);
                break;
            }
            let mut free = self
                .state
                .free
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            // Returns may have filled the pool while the buffer was created.
            if free.buffers.len() >= self.state.max_buffers
                || class > self.state.max_bytes.saturating_sub(free.bytes)
            {
                self.state.give_up(buffer);
                break;
            }
            free.bytes += class;
            free.buffers.push(buffer);
        }
    }

    fn create(&self, device: &GpuDevice, class: u64) -> GpuBuffer {
        self.state.created.fetch_add(1, Ordering::Relaxed);
        #[cfg(test)]
        super::work_counters::created();
        self.state.live.fetch_add(1, Ordering::Relaxed);
        gpu_call(|| {
            let _claim = postretro_memory::scope(Family::Staging, self.lifetime);
            new_mapped_staging(device, "Renderer Upload Staging", class, self.fill)
        })
    }

    /// `buffer`, acquired here, goes out in a batch that may never be submitted.
    pub(crate) fn lend(&self, buffer: GpuBuffer) -> LentStaging {
        LentStaging {
            buffer: Some(buffer),
            pool: Arc::clone(&self.state),
        }
    }

    /// wgpu fires this callback after the submission reading the buffer completes.
    /// The free vector is preallocated, including callbacks' return storage.
    pub(crate) fn recycle(&self, buffer: GpuBuffer) {
        #[cfg(test)]
        {
            let (_, allocs) =
                super::allocation_tests::measure_storage(|| self.recycle_inner(buffer));
            self.state
                .allocation_proof
                .recycle_windows
                .fetch_add(1, Ordering::Relaxed);
            self.state
                .allocation_proof
                .recycle_allocs
                .fetch_add(allocs as u64, Ordering::Relaxed);
        }
        #[cfg(not(test))]
        self.recycle_inner(buffer);
    }

    #[inline]
    fn recycle_inner(&self, buffer: GpuBuffer) {
        self.state.surplus.hold_place();
        let state = Arc::clone(&self.state);
        // Another thread's poll may run the callback, and the stream thread
        // free the clone, before this returns: the last handle then drops
        // here. Too rare and too small to guard against.
        let remapped = gpu_call(|| buffer.clone());
        gpu_call(|| {
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Write, move |result| {
                    #[cfg(test)]
                    {
                        let (_, allocs) = super::allocation_tests::measure_storage(|| {
                            return_mapped(&state, remapped, result)
                        });
                        state
                            .allocation_proof
                            .callback_windows
                            .fetch_add(1, Ordering::Relaxed);
                        state
                            .allocation_proof
                            .callback_allocs
                            .fetch_add(allocs as u64, Ordering::Relaxed);
                    }
                    #[cfg(not(test))]
                    return_mapped(&state, remapped, result);
                })
        });
    }

    #[cfg(test)]
    pub(super) fn allocation_counts(&self) -> PoolAllocationCounts {
        let proof = &self.state.allocation_proof;
        PoolAllocationCounts {
            acquire_windows: proof.acquire_windows.load(Ordering::Relaxed),
            acquire_allocs: proof.acquire_allocs.load(Ordering::Relaxed),
            recycle_windows: proof.recycle_windows.load(Ordering::Relaxed),
            recycle_allocs: proof.recycle_allocs.load(Ordering::Relaxed),
            callback_windows: proof.callback_windows.load(Ordering::Relaxed),
            callback_allocs: proof.callback_allocs.load(Ordering::Relaxed),
        }
    }

    #[cfg(test)]
    pub(super) fn free_storage(&self) -> (usize, usize, u64) {
        let free = self
            .state
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        (free.buffers.len(), free.buffers.capacity(), free.bytes)
    }

    /// A reader of this pool's counts that another thread may hold: the
    /// stream thread owns the pool, the drain reads whether it created.
    pub(crate) fn counts_reader(&self) -> StagingCounts {
        StagingCounts(Arc::clone(&self.state))
    }

    pub(crate) fn counts(&self) -> (u64, u64, u64) {
        (
            self.state.acquired.load(Ordering::Relaxed),
            self.state.created.load(Ordering::Relaxed),
            self.state.live.load(Ordering::Relaxed),
        )
    }
}

/// A buffer out in a batch not yet submitted. One dropped with its batch never
/// returns to the pool, and leaves its live count here.
pub(crate) struct LentStaging {
    /// `None` once submitted.
    buffer: Option<GpuBuffer>,
    pool: Arc<PoolState>,
}

impl LentStaging {
    /// Its batch was submitted: the buffer, for [`StagingPool::recycle`].
    pub(crate) fn submitted(mut self) -> Option<GpuBuffer> {
        self.buffer.take()
    }
}

impl Drop for LentStaging {
    fn drop(&mut self) {
        if self.buffer.is_some() {
            self.pool.live.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

impl Drop for StagingPool {
    /// Give up every free buffer now, and each one out as it returns: the
    /// callback that returns the last would otherwise free them all.
    fn drop(&mut self) {
        let buffers = {
            let mut free = self
                .state
                .free
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            free.closed = true;
            free.bytes = 0;
            std::mem::take(&mut free.buffers)
        };
        for buffer in buffers {
            self.state.give_up(buffer);
        }
    }
}

impl PoolState {
    /// Hand a buffer that is free or returning to the thread that frees it.
    #[inline]
    fn give_up(&self, buffer: GpuBuffer) {
        self.live.fetch_sub(1, Ordering::Relaxed);
        self.surplus.hand_over(buffer);
    }
}

/// [`StagingPool::counts`] from anywhere: acquired, created and live.
#[derive(Clone)]
#[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
pub(crate) struct StagingCounts(Arc<PoolState>);

impl StagingCounts {
    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(crate) fn counts(&self) -> (u64, u64, u64) {
        (
            self.0.acquired.load(Ordering::Relaxed),
            self.0.created.load(Ordering::Relaxed),
            self.0.live.load(Ordering::Relaxed),
        )
    }

    /// Bytes of the pool's recycled buffers, free for the next acquire.
    #[cfg(test)]
    pub(crate) fn free_bytes(&self) -> u64 {
        self.0
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .bytes
    }
}

#[inline]
fn return_mapped(
    state: &PoolState,
    remapped: GpuBuffer,
    result: Result<(), wgpu::BufferAsyncError>,
) {
    let mut free = state.free.lock().unwrap_or_else(PoisonError::into_inner);
    let size = gpu_call(|| remapped.size());
    let keepable = result.is_ok() && !free.closed;
    if keepable && size <= state.max_bytes {
        // Small retained classes must not permanently exclude a larger steady workload.
        // Keep equal/larger classes: they can already serve this returning buffer's batch.
        while free.buffers.len() >= state.max_buffers
            || size > state.max_bytes.saturating_sub(free.bytes)
        {
            let smaller = free
                .buffers
                .iter()
                .enumerate()
                .filter(|(_, buffer)| gpu_call(|| buffer.size()) < size)
                .min_by_key(|(_, buffer)| gpu_call(|| buffer.size()))
                .map(|(index, _)| index);
            let Some(index) = smaller else {
                break;
            };
            let evicted = free.buffers.swap_remove(index);
            free.bytes -= gpu_call(|| evicted.size());
            state.give_up(evicted);
        }
    }
    if keepable
        && free.buffers.len() < state.max_buffers
        && size <= state.max_bytes.saturating_sub(free.bytes)
    {
        free.bytes += size;
        free.buffers.push(remapped);
    } else {
        state.give_up(remapped);
    }
}

#[cfg(test)]
fn staging_buffer_size(len: u64) -> u64 {
    staging_buffer_size_with_minimum(len, MIN_STAGING_BYTES)
}
fn staging_buffer_size_with_minimum(len: u64, minimum: u64) -> u64 {
    if len <= LARGE_STAGING_STEP_BYTES {
        len.max(minimum).next_power_of_two()
    } else {
        len.next_multiple_of(LARGE_STAGING_STEP_BYTES)
    }
}

#[cfg(test)]
fn best_fit(sizes: &[u64], len: u64) -> Option<usize> {
    sizes
        .iter()
        .enumerate()
        .filter(|&(_, &size)| size >= len)
        .min_by_key(|&(_, &size)| size)
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_buffers_round_to_reusable_size_classes() {
        const MIB: u64 = 1024 * 1024;
        assert_eq!(staging_buffer_size(4), MIB);
        assert_eq!(staging_buffer_size(MIB), MIB);
        assert_eq!(staging_buffer_size(MIB + 1), 2 * MIB);
        assert_eq!(staging_buffer_size(3 * MIB), 4 * MIB);
        // An 18 MB cluster batch takes 20 MiB, not the next power of two.
        assert_eq!(staging_buffer_size(18_000_000), 20 * MIB);
    }

    #[test]
    fn a_small_batch_takes_the_smallest_buffer_that_fits() {
        // Regression: first fit let a promotion batch occupy the large buffer
        // an oversized install needed, forcing a fresh zero-filled allocation.
        let sizes = [32 << 20, 1 << 20, 8 << 20];
        assert_eq!(best_fit(&sizes, 200_000), Some(1));
        assert_eq!(best_fit(&sizes, 5 << 20), Some(2));
        assert_eq!(best_fit(&sizes, 20 << 20), Some(0));
        assert_eq!(best_fit(&sizes, 40 << 20), None);
    }
}
