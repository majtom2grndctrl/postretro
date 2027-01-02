// Long GPU calls made off the frame thread, and named stretches of work, timed
// for a windowed run's frame record.
// See: context/lib/rendering_pipeline.md §12

use std::panic::Location;
#[cfg(feature = "dev-tools")]
use std::{
    sync::{
        Arc, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread::ThreadId,
    time::{Duration, Instant},
};

/// The shortest call off the frame thread that is told.
#[cfg(feature = "dev-tools")]
const LONG_CALL: Duration = Duration::from_millis(1);
/// Calls told and not yet taken: far past what one frame's time holds.
#[cfg(feature = "dev-tools")]
const UNTAKEN: usize = 1024;

/// A device's log of long GPU calls. It rides the device handle, so whichever
/// thread makes a call reaches it. Nobody listens but a windowed run's frame
/// record: until one does, a call costs one check more, and without
/// `dev-tools` nothing.
#[derive(Clone, Debug, Default)]
pub(crate) struct CallLog {
    #[cfg(feature = "dev-tools")]
    listener: Arc<OnceLock<Listener>>,
}

#[cfg(feature = "dev-tools")]
#[derive(Debug)]
struct Listener {
    /// Its calls are the frame's own work and waits, which the record has.
    frame_thread: ThreadId,
    calls: SyncSender<TimedCall>,
    /// Calls there was no room for.
    lost: Arc<AtomicU64>,
}

/// One GPU call off the frame thread, or one named stretch of any thread's.
#[cfg(feature = "dev-tools")]
#[derive(Debug, Clone)]
pub struct TimedCall {
    pub what: &'static str,
    /// The thread's name.
    pub thread: String,
    pub site: &'static Location<'static>,
    pub start: Instant,
    pub end: Instant,
}

impl CallLog {
    /// Makes `call`, which asks something of the GPU. It is told as `what`, from
    /// the caller's own line, when it took [`LONG_CALL`] off the frame thread.
    #[inline]
    #[track_caller]
    pub(crate) fn time<T>(&self, what: &'static str, call: impl FnOnce() -> T) -> T {
        self.time_at(what, Location::caller(), call)
    }

    /// [`Self::time`], from a line the caller names.
    #[inline]
    pub(crate) fn time_at<T>(
        &self,
        what: &'static str,
        site: &'static Location<'static>,
        call: impl FnOnce() -> T,
    ) -> T {
        #[cfg(feature = "dev-tools")]
        if let Some(listener) = self.listener.get() {
            return listener.time(what, site, call);
        }
        let _ = (what, site);
        call()
    }

    /// Tells the stretch from now to the mark's drop as `what`, however short
    /// and whichever thread it is on. `None` while nobody listens.
    #[cfg(feature = "dev-tools")]
    #[track_caller]
    pub(crate) fn mark(&self, what: &'static str) -> Option<CallMark> {
        self.listener.get()?;
        Some(CallMark {
            log: self.clone(),
            what,
            site: Location::caller(),
            start: Instant::now(),
        })
    }

    /// Listens from now on, for the calling thread's frames. `None` when
    /// something already does.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn listen(&self) -> Option<TimedCalls> {
        let (calls, told) = sync_channel(UNTAKEN);
        let lost = Arc::<AtomicU64>::default();
        let listener = Listener {
            frame_thread: std::thread::current().id(),
            calls,
            lost: Arc::clone(&lost),
        };
        self.listener.set(listener).ok()?;
        Some(TimedCalls { told, lost })
    }
}

#[cfg(feature = "dev-tools")]
impl Listener {
    fn time<T>(
        &self,
        what: &'static str,
        site: &'static Location<'static>,
        call: impl FnOnce() -> T,
    ) -> T {
        if std::thread::current().id() == self.frame_thread {
            return call();
        }
        let start = Instant::now();
        let made = call();
        let end = Instant::now();
        if is_long(start, end) {
            self.tell(what, site, start, end);
        }
        made
    }

    fn tell(
        &self,
        what: &'static str,
        site: &'static Location<'static>,
        start: Instant,
        end: Instant,
    ) {
        let thread = std::thread::current();
        let call = TimedCall {
            what,
            thread: thread.name().unwrap_or("unnamed").to_owned(),
            site,
            start,
            end,
        };
        // A listener that hung up wants no more, and loses none.
        if let Err(std::sync::mpsc::TrySendError::Full(_)) = self.calls.try_send(call) {
            self.lost.fetch_add(1, Ordering::Relaxed);
        }
    }
}

#[cfg(feature = "dev-tools")]
fn is_long(start: Instant, end: Instant) -> bool {
    end.saturating_duration_since(start) >= LONG_CALL
}

/// A named stretch of work, told as it drops.
#[cfg(feature = "dev-tools")]
#[derive(Debug)]
#[must_use = "the stretch ends where the mark drops"]
pub struct CallMark {
    log: CallLog,
    what: &'static str,
    site: &'static Location<'static>,
    start: Instant,
}

#[cfg(feature = "dev-tools")]
impl Drop for CallMark {
    fn drop(&mut self) {
        if let Some(listener) = self.log.listener.get() {
            listener.tell(self.what, self.site, self.start, Instant::now());
        }
    }
}

/// What the log tells its one listener.
#[cfg(feature = "dev-tools")]
#[derive(Debug)]
pub struct TimedCalls {
    told: Receiver<TimedCall>,
    lost: Arc<AtomicU64>,
}

#[cfg(feature = "dev-tools")]
impl TimedCalls {
    /// Hands over every call told since the last take. Never waits.
    pub fn take(&self, sink: impl FnMut(TimedCall)) {
        self.told.try_iter().for_each(sink);
    }

    /// Calls the log had no room to keep.
    pub fn lost(&self) -> u64 {
        self.lost.load(Ordering::Relaxed)
    }
}

#[cfg(all(test, feature = "dev-tools"))]
#[path = "gpu_calls_tests.rs"]
mod tests;
