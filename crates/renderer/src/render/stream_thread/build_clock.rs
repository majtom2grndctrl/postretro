// One lane's build time on the stream thread, readable from the frame thread while a build runs.
// See: context/lib/rendering_pipeline.md §4 (Streaming frame bounds), §12 (Camera-Route Playback)

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

/// Nanoseconds the stream thread has spent building a lane's batches:
/// finished builds, plus the running one's time so far. Camera-route
/// playback differences two reads around a frame to learn whether, and how
/// long, the stream thread built during it.
#[derive(Clone, Default)]
pub(crate) struct BuildClock(Arc<Mutex<ClockState>>);

#[derive(Default)]
struct ClockState {
    finished_ns: u64,
    running_since: Option<Instant>,
}

impl BuildClock {
    /// Start timing a build; it stops when the guard drops.
    pub(super) fn start(&self) -> RunningBuild<'_> {
        self.lock().running_since = Some(Instant::now());
        RunningBuild(self)
    }

    #[cfg_attr(not(any(test, feature = "dev-tools")), allow(dead_code))]
    pub(crate) fn busy_nanos(&self) -> u64 {
        let state = self.lock();
        let running = state
            .running_since
            .map_or(0, |since| nanos(since.elapsed().as_nanos()));
        state.finished_ns.saturating_add(running)
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, ClockState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub(super) struct RunningBuild<'a>(&'a BuildClock);

impl Drop for RunningBuild<'_> {
    fn drop(&mut self) {
        let mut state = self.0.lock();
        if let Some(since) = state.running_since.take() {
            state.finished_ns = state
                .finished_ns
                .saturating_add(nanos(since.elapsed().as_nanos()));
        }
    }
}

fn nanos(value: u128) -> u64 {
    u64::try_from(value).unwrap_or(u64::MAX)
}
