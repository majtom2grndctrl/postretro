// The thread that draws new letters' shadow coverage while the frame thread
// prepares the letters themselves. It owns its own font system and scaler, and
// shares only a batch of letters that either thread may claim from.
// See: context/lib/ui.md §5

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, OnceLock};
#[cfg(test)]
use std::thread::JoinHandle;

use glyphon::SwashCache;
use glyphon::cosmic_text::{self, fontdb};

use postretro_ui::text::FontSystem;

use super::atlas::MaskKey;
use super::raster::{LetterRaster, rasterize};

enum Job {
    /// The fonts every later batch draws from.
    Fonts {
        locale: String,
        db: fontdb::Database,
    },
    Letters(Arc<Batch>),
    #[cfg(test)]
    Hold(Hold),
    #[cfg(test)]
    Reached(Sender<()>),
}

/// One encode's new letters. Whichever thread claims a letter draws it.
pub(super) struct Batch {
    keys: Vec<MaskKey>,
    next: AtomicUsize,
    /// Only the worker writes here. Setting a `OnceLock` waits for another
    /// thread that is setting it, and the frame thread never waits.
    results: Vec<OnceLock<LetterRaster>>,
    /// Nanoseconds the worker spent on the batch.
    #[cfg(test)]
    busy_ns: std::sync::atomic::AtomicU64,
}

impl Batch {
    fn new(keys: Vec<MaskKey>) -> Self {
        Self {
            results: keys.iter().map(|_| OnceLock::new()).collect(),
            next: AtomicUsize::new(0),
            keys,
            #[cfg(test)]
            busy_ns: Default::default(),
        }
    }

    /// The next letter nobody has claimed.
    pub(super) fn claim(&self) -> Option<usize> {
        let index = self.next.fetch_add(1, Ordering::Relaxed);
        (index < self.keys.len()).then_some(index)
    }

    /// The worker's drawing of a letter, once it is finished.
    pub(super) fn finished(&self, index: usize) -> Option<&LetterRaster> {
        self.results.get(index)?.get()
    }
}

/// The worker thread ended, so nothing sent will be drawn: it panicked, since
/// only dropping the worker closes its queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct WorkerGone;

/// The thread's queue. Dropping it lets the thread finish the letter in hand
/// and exit, and waits for nothing.
pub(super) struct RasterWorker {
    jobs: Sender<Job>,
    /// The font generation the thread draws from.
    fonts_sent: Option<u64>,
    #[cfg(test)]
    thread: JoinHandle<()>,
    #[cfg(test)]
    pace: Pace,
}

impl RasterWorker {
    /// `None` where no second core could run the thread beside the frame, or
    /// when it does not start.
    pub(super) fn spawn_if_useful() -> Option<Self> {
        if !std::thread::available_parallelism().is_ok_and(|cores| cores.get() > 1) {
            return None;
        }
        Self::spawn()
            .inspect_err(|e| {
                log::warn!(
                    "[Renderer] text shadow raster thread did not start: {e}; \
                     the frame thread draws every letter"
                );
            })
            .ok()
    }

    pub(super) fn spawn() -> std::io::Result<Self> {
        let (jobs, inbox) = channel();
        let thread = std::thread::Builder::new()
            .name("ui shadow raster".into())
            .spawn(move || run(&inbox))?;
        #[cfg(not(test))]
        drop(thread);
        Ok(Self {
            jobs,
            fonts_sent: None,
            #[cfg(test)]
            thread,
            #[cfg(test)]
            pace: Pace::Free,
        })
    }

    /// Hand `keys` over, behind the current fonts if the thread lacks them.
    pub(super) fn send(
        &mut self,
        fonts: &mut FontSystem,
        keys: Vec<MaskKey>,
    ) -> Result<Arc<Batch>, WorkerGone> {
        let generation = fonts.generation();
        if self.fonts_sent != Some(generation) {
            let cosmic = fonts.cosmic_mut();
            self.post(Job::Fonts {
                locale: cosmic.locale().to_owned(),
                db: cosmic.db().clone(),
            })?;
            self.fonts_sent = Some(generation);
        }
        let batch = Arc::new(Batch::new(keys));
        self.post(Job::Letters(Arc::clone(&batch)))?;
        #[cfg(test)]
        self.keep_pace();
        Ok(batch)
    }

    fn post(&self, job: Job) -> Result<(), WorkerGone> {
        self.jobs.send(job).map_err(|_| WorkerGone)
    }
}

fn run(inbox: &Receiver<Job>) {
    let mut fonts = None;
    let mut swash_cache = SwashCache::new();
    #[cfg(test)]
    let mut hold = None;
    for job in inbox {
        match job {
            Job::Fonts { locale, db } => {
                fonts = Some(cosmic_text::FontSystem::new_with_locale_and_db(locale, db));
            }
            Job::Letters(batch) => {
                let fonts = fonts.as_mut().expect("fonts are sent before any batch");
                #[cfg(test)]
                let start = std::time::Instant::now();
                while let Some(index) = batch.claim() {
                    #[cfg(test)]
                    Hold::take_effect(&mut hold);
                    // A letter this thread cannot draw stays unfinished, and
                    // the frame thread draws it: a face can join the session's
                    // fonts without moving their generation.
                    if let Some(raster) = rasterize(fonts, &mut swash_cache, &batch.keys[index]) {
                        let _ = batch.results[index].set(raster);
                    }
                }
                #[cfg(test)]
                batch
                    .busy_ns
                    .store(start.elapsed().as_nanos() as u64, Ordering::Relaxed);
            }
            #[cfg(test)]
            Job::Hold(next) => hold = Some(next),
            #[cfg(test)]
            Job::Reached(reply) => {
                let _ = reply.send(());
            }
        }
    }
}

/// How far the worker is into a batch when the frame thread goes on, which
/// tests fix so that who draws what does not depend on timing.
#[cfg(test)]
enum Pace {
    Free,
    /// It has drawn every letter it can.
    Finished,
    /// It has claimed one letter and stopped there.
    Held(Receiver<()>),
}

/// Stops the worker inside the next letter it claims.
#[cfg(test)]
struct Hold {
    stopped: Sender<()>,
    release: Receiver<()>,
    panic: bool,
}

#[cfg(test)]
impl Hold {
    fn take_effect(hold: &mut Option<Self>) {
        if let Some(hold) = hold.take() {
            let _ = hold.stopped.send(());
            let _ = hold.release.recv();
            assert!(!hold.panic, "the raster worker dies, as a test asked");
        }
    }
}

#[cfg(test)]
impl Batch {
    pub(super) fn busy(&self) -> std::time::Duration {
        std::time::Duration::from_nanos(self.busy_ns.load(Ordering::Relaxed))
    }
}

#[cfg(test)]
impl RasterWorker {
    fn keep_pace(&mut self) {
        match std::mem::replace(&mut self.pace, Pace::Free) {
            Pace::Free => {}
            Pace::Finished => {
                self.wait_until_idle();
                self.pace = Pace::Finished;
            }
            Pace::Held(stopped) => {
                let _ = stopped.recv();
            }
        }
    }

    /// From now on the frame thread goes on only once the worker has drawn
    /// every letter it can.
    pub(super) fn finish_every_batch(&mut self) {
        self.pace = Pace::Finished;
    }

    /// Stop the worker inside the first letter of the next batch, until the
    /// returned sender drops. `panic`: it then panics instead of going on.
    pub(super) fn hold_next_letter(&mut self, panic: bool) -> Sender<()> {
        let (release, wait) = channel();
        let (stopped, is_stopped) = channel();
        self.post(Job::Hold(Hold {
            stopped,
            release: wait,
            panic,
        }))
        .expect("the worker is running");
        self.pace = Pace::Held(is_stopped);
        release
    }

    /// Wait until the worker has run everything sent so far, or has ended.
    pub(super) fn wait_until_idle(&self) {
        let (reply, reached) = channel();
        if self.post(Job::Reached(reply)).is_ok() {
            let _ = reached.recv();
        }
    }

    /// Drop the queue, as dropping the worker does, and hand back the thread.
    pub(super) fn into_thread(self) -> JoinHandle<()> {
        self.thread
    }

    /// Wait for a worker that a panic ends.
    pub(super) fn wait_for_end(&self) {
        while !self.thread.is_finished() {
            std::thread::yield_now();
        }
    }
}
