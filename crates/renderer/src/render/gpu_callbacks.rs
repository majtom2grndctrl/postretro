// What a work-done callback cannot know by itself: when the call that runs it began, and whether another thread submitted before it was asked for. The clock of a windowed run's frame record needs both to bound a time.
// See: context/lib/rendering_pipeline.md §12

#[cfg(feature = "dev-tools")]
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Instant,
};

#[cfg(feature = "dev-tools")]
thread_local! {
    /// When the poll or submit under way on this thread began.
    static BEGAN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Rides the device handle, so every thread that polls or submits reaches it.
/// Until a clock watches, a call costs one check more, and without `dev-tools`
/// nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct CallbackRuns {
    #[cfg(feature = "dev-tools")]
    shared: Arc<Shared>,
}

#[cfg(feature = "dev-tools")]
#[derive(Debug, Default)]
struct Shared {
    watched: AtomicBool,
    /// Submits off the frame thread, begun and ended.
    begun: AtomicU64,
    ended: AtomicU64,
}

impl CallbackRuns {
    /// Makes `call`, a poll or a submit: any may run callbacks, whoever asked
    /// for them.
    #[inline]
    pub(crate) fn during<T>(&self, call: impl FnOnce() -> T) -> T {
        #[cfg(feature = "dev-tools")]
        let _run = self.shared.watched.load(Ordering::Relaxed).then(Run::begin);
        call()
    }

    /// Makes `submit` off the frame thread.
    pub(crate) fn submit_beside<T>(&self, submit: impl FnOnce() -> T) -> T {
        #[cfg(feature = "dev-tools")]
        self.shared.begun.fetch_add(1, Ordering::SeqCst);
        let made = self.during(submit);
        #[cfg(feature = "dev-tools")]
        self.shared.ended.fetch_add(1, Ordering::SeqCst);
        made
    }
}

#[cfg(feature = "dev-tools")]
impl CallbackRuns {
    /// From now on each call notes when it began.
    pub(crate) fn watch(&self) {
        self.shared.watched.store(true, Ordering::Relaxed);
    }

    /// When the call that runs the present callback began. `None` in a call
    /// that did not come through [`Self::during`].
    pub(crate) fn began() -> Option<Instant> {
        BEGAN.get()
    }

    /// How many submits were made off the frame thread; `None` with one under
    /// way.
    pub(crate) fn submits_beside(&self) -> Option<u64> {
        // The ended ones first: one that ends in between reads as under way.
        let ended = self.shared.ended.load(Ordering::SeqCst);
        let begun = self.shared.begun.load(Ordering::SeqCst);
        (begun == ended).then_some(begun)
    }
}

/// A call under way. It ends where this drops, a panic's unwinding included.
#[cfg(feature = "dev-tools")]
struct Run;

#[cfg(feature = "dev-tools")]
impl Run {
    fn begin() -> Self {
        BEGAN.set(Some(Instant::now()));
        Self
    }
}

#[cfg(feature = "dev-tools")]
impl Drop for Run {
    fn drop(&mut self) {
        BEGAN.set(None);
    }
}
