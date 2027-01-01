// Staging buffers no pool keeps, waiting for the stream thread to free them.
// See: context/lib/rendering_pipeline.md §1 (Per-frame uploads) · context/lib/boot_sequence.md §2 (Stream thread)

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::Thread;

use super::staging_pool::gpu_call;
use crate::render::GpuBuffer;
use crate::render::gpu_calls::CallLog;

/// The device's surplus staging. Freeing CPU-visible memory costs Metal 0.07
/// to 0.1 ms a MiB, and a pool learns what it cannot keep inside a map
/// callback, which most often fires in the frame thread's submit. So a pool
/// hands the buffer over here, and the stream thread frees it: before its
/// next command, or at once when idle.
///
/// What waits is what the pools give up during one pass of the thread's loop:
/// the run-ahead work pending and one command. No fixed cap bounds it. The
/// streams' pools create buffers on that thread and at their level's install,
/// the frame's pool at most one a submit. Each buffer keeps its memory-ledger
/// row until freed.
///
/// With no thread serving (boot, before the stream thread is spawned, and
/// after it ends with its renderer) a buffer is freed where it is handed
/// over: no frame of play runs then.
#[derive(Debug, Default)]
pub(crate) struct SurplusStaging {
    waiting: Mutex<Waiting>,
    #[cfg(test)]
    pub(super) freed: Mutex<Vec<Freed>>,
    #[cfg(test)]
    pub(super) freed_unserved: std::sync::atomic::AtomicU64,
}

#[derive(Debug, Default)]
struct Waiting {
    buffers: Vec<GpuBuffer>,
    /// Buffers a pool holds free or expects back from the GPU: each may be
    /// handed over inside a callback, so each has a place in `buffers`.
    places: usize,
    server: Option<Thread>,
}

/// One buffer freed by the serving thread, for tests.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Freed {
    pub(super) bytes: u64,
    pub(super) thread: Option<String>,
}

impl SurplusStaging {
    fn lock(&self) -> MutexGuard<'_, Waiting> {
        self.waiting.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Hold a place for a buffer about to return to a pool, so that handing
    /// it over never allocates.
    pub(super) fn hold_place(&self) {
        let mut waiting = self.lock();
        waiting.places += 1;
        let places = waiting.places;
        waiting.buffers.reserve(places);
    }

    /// A pool gave the buffer out again: its place goes.
    pub(super) fn release_place(&self) {
        self.lock().places -= 1;
    }

    /// Free `buffer`, whose place is held, on the serving thread, or here
    /// with none. Never allocates.
    pub(super) fn hand_over(&self, buffer: GpuBuffer) {
        let mut waiting = self.lock();
        waiting.places -= 1;
        if let Some(server) = waiting.server.clone() {
            waiting.buffers.push(buffer);
            drop(waiting);
            server.unpark();
            return;
        }
        drop(waiting);
        #[cfg(test)]
        self.freed_unserved
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        gpu_call(|| drop(buffer));
    }

    /// Hand what is given up from now on to `thread`, which holds a
    /// [`Self::server`], and unpark it each time. The last thread named
    /// serves, until its own server drops.
    pub(crate) fn served_by(&self, thread: Thread) {
        self.lock().server = Some(thread);
    }

    /// The side that frees, for the thread [`Self::served_by`] names.
    /// `calls` times each free.
    pub(crate) fn server(self: &Arc<Self>, calls: &CallLog) -> SurplusServer {
        SurplusServer {
            surplus: Arc::clone(self),
            calls: calls.clone(),
        }
    }

    fn take_one(&self) -> Option<GpuBuffer> {
        self.lock().buffers.pop()
    }

    /// Buffers waiting to be freed, and their bytes.
    #[cfg(test)]
    pub(super) fn waiting(&self) -> (usize, u64) {
        let waiting = self.lock();
        (
            waiting.buffers.len(),
            waiting.buffers.iter().map(|buffer| buffer.size()).sum(),
        )
    }
}

/// The serving thread's side.
pub(crate) struct SurplusServer {
    surplus: Arc<SurplusStaging>,
    calls: CallLog,
}

impl SurplusServer {
    /// Free every buffer waiting, outside the lock, so that no hand-over
    /// waits for a free.
    pub(crate) fn free_waiting(&self) {
        while let Some(buffer) = self.surplus.take_one() {
            #[cfg(test)]
            self.surplus.freed.lock().unwrap().push(Freed {
                bytes: buffer.size(),
                thread: std::thread::current().name().map(str::to_owned),
            });
            self.calls.time("free", || drop(buffer));
        }
    }
}

impl Drop for SurplusServer {
    /// The thread ends: what waits goes with it, and nothing waits after.
    fn drop(&mut self) {
        {
            let mut waiting = self.surplus.lock();
            // A renderer rebuild spawns its own stream thread before this one
            // ends: that one serves by then, and goes on.
            if waiting
                .server
                .as_ref()
                .is_some_and(|server| server.id() == std::thread::current().id())
            {
                waiting.server = None;
            }
        }
        self.free_waiting();
    }
}

#[cfg(test)]
#[path = "surplus_staging_tests.rs"]
mod tests;
