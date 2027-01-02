//! A streamed pool's next generation on the upload thread, one protocol for
//! every resource that grows across drains (lightmap, SH): created on the
//! in-play lane, ahead of any queued level load; zeroed one bounded job at a
//! time; handed to the frame thread once whole, or given up after its
//! retries; and every generation that leaves, before its swap or retired
//! after it, dropped there, a key's next creation waiting for one still
//! being built, and a retry for what the failed job made to leave the memory
//! ledger. What a resource creates and zeroes is its [`GrowthSpec`].
//! See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool, Bounded SH pool)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use postretro_memory::{Claim, Ledger};

use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuDevice, UploadContext, UploadError, UploadSubmitter, UploadThread};

#[cfg(test)]
mod hold;
#[cfg(test)]
pub(crate) use hold::CreationHold;

/// Retries a growth's jobs take, past its first failure, before the growth
/// is given up: a job that failed, or found no upload thread to run on.
pub(crate) const GROWTH_RETRIES: u32 = 3;

/// What one resource's growth creates and zeroes, on the upload thread.
pub(crate) trait GrowthSpec: Send + Sync + 'static {
    type Generation: Send + 'static;
    /// The handles a zeroing job carries: what it writes zeros through.
    type Zeroing: Clone + Send + 'static;

    /// What grows, for logs: "the lightmap pool's", as in "the lightmap
    /// pool's growth job failed".
    fn describe(&self) -> String;

    /// Create the generation (upload thread, in the request's claim).
    fn create(&self, device: &GpuDevice) -> Result<Self::Generation, UploadError>;

    /// What zeroing `generation` writes.
    fn zeroing(&self, generation: &Self::Generation) -> Self::Zeroing;

    /// The units of zeroing (layers, items) the generation needs whole.
    fn units(&self, zeroing: &Self::Zeroing) -> usize;

    /// One job's zeroing from unit `first`: at most the resource's bound,
    /// at least one unit while any is left. Returns the units it zeroed.
    fn zero(&self, zeroing: &Self::Zeroing, first: usize, writes: &dyn QueueWrites) -> usize;

    /// Test-only ledger hooks: a creation, a zeroing job, and a generation
    /// that left before its swap dropped off the frame thread.
    #[cfg(test)]
    fn created(&self, _id: u64, _generation: &Self::Generation) {}
    #[cfg(test)]
    fn zeroed(&self, _id: u64, _zeroing: &Self::Zeroing, _first: usize, _count: usize) {}
    #[cfg(test)]
    fn dropped(&self, _id: u64) {}
}

/// A created generation, its zeroing, and the units its creating job zeroed.
type Created<S> = Box<(
    <S as GrowthSpec>::Generation,
    <S as GrowthSpec>::Zeroing,
    usize,
)>;

/// What a job sent back from the upload thread.
enum Reply<K, S: GrowthSpec> {
    /// `None`: it built nothing, or dropped what it built, for a cancel.
    Created {
        key: K,
        id: u64,
        spec: Arc<S>,
        result: Result<Option<Created<S>>, UploadError>,
    },
    Zeroed {
        key: K,
        id: u64,
        result: Result<usize, UploadError>,
    },
    Dropped,
}

/// What a reply brought, for the resource's own counters.
pub(crate) enum Received<K> {
    /// Created, with that many units zeroed by its creating job.
    Created(K, usize),
    /// That many more units zeroed.
    Zeroed(K, usize),
}

/// A key's growth after [`GrowthLane::advance`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Advance {
    /// No growth asked for under the key.
    Idle,
    /// A job is out, or the next step waits: a creation on a dropped one's
    /// reply, any step after a failure on what the failed job made.
    Pending,
    /// Created and zeroed whole: `first` the first time it is reported.
    Whole { first: bool },
    /// Its jobs failed past their retries, after this many: `first` the
    /// first time. The caller drops it.
    Abandoned { failures: u32, first: bool },
}

/// One key's generation asked for and not yet handed over.
struct Growing<S: GrowthSpec> {
    id: u64,
    spec: Arc<S>,
    /// Every job reads its generation in the request's claim.
    claim: Claim,
    /// Set when the generation leaves before its swap: a job still on its
    /// way builds nothing, or drops what it built on the upload thread.
    cancel: Arc<AtomicBool>,
    generation: Option<S::Generation>,
    zeroing: Option<S::Zeroing>,
    zeroed: usize,
    /// A job for it is out: one at a time.
    job_out: bool,
    failures: u32,
    /// Where the growth's bytes are held, its failed jobs' among them.
    ledger: Arc<Ledger>,
    /// The epoch the last failed job's drops had all been made by, until
    /// they leave the ledger. The GPU holds what a job made until its work is
    /// done, and no projection counts a second try beside it, so neither the
    /// retry nor the give-up goes before then.
    leaving: Option<u64>,
    reported_whole: bool,
    reported_abandoned: bool,
}

impl<S: GrowthSpec> Growing<S> {
    fn whole(&self) -> bool {
        self.zeroing
            .as_ref()
            .is_some_and(|zeroing| self.zeroed >= self.spec.units(zeroing))
    }

    fn fail(&mut self, name: &str, error: &dyn std::fmt::Display) {
        self.failures += 1;
        if self.failures == 1 {
            log::warn!(
                "[Renderer] {name}: {} growth job failed, retried up to {GROWTH_RETRIES} times: \
                 {error}",
                self.spec.describe()
            );
        }
    }
}

/// Every key's generation on its way, and the upload thread that builds and
/// drops them.
pub(crate) struct GrowthLane<K: Copy + Eq + Send + 'static, S: GrowthSpec> {
    /// The resource's name in logs.
    name: &'static str,
    uploads: Option<UploadSubmitter>,
    /// A lane no renderer's upload thread is attached to (a harness) builds
    /// on its own.
    own_thread: Option<UploadThread>,
    sender: mpsc::Sender<Reply<K, S>>,
    replies: mpsc::Receiver<Reply<K, S>>,
    /// A few keys at most (a resource's pools): searched in place.
    growing: Vec<(K, Growing<S>)>,
    next_id: u64,
    /// Jobs out whose reply has not come back.
    out: u32,
    /// Keys whose dropped generation's creation job is still out with
    /// nothing in hand to retire. The job may be past its last cancel
    /// check, so the key's next creation waits for its reply: never the
    /// live, the dropped and a new generation at once ([`Self::retire`] has
    /// the one exception).
    stale_creation: Vec<K>,
    /// Creation jobs still to fail, as a device out of memory would.
    #[cfg(test)]
    pub(crate) fail_creations: u32,
    /// Creation jobs still to fail with their generation made and zeroed, as
    /// one does whose last allocation finds no memory.
    #[cfg(test)]
    pub(crate) fail_built_creations: u32,
    /// Holds the next creation job sent, past its last cancel check.
    #[cfg(test)]
    pub(crate) hold_next_creation: Option<CreationHold>,
}

impl<K: Copy + Eq + Send + 'static, S: GrowthSpec> GrowthLane<K, S> {
    pub(crate) fn new(name: &'static str) -> Self {
        let (sender, replies) = mpsc::channel();
        Self {
            name,
            uploads: None,
            own_thread: None,
            sender,
            replies,
            growing: Vec::new(),
            next_id: 0,
            out: 0,
            stale_creation: Vec::new(),
            #[cfg(test)]
            fail_creations: 0,
            #[cfg(test)]
            fail_built_creations: 0,
            #[cfg(test)]
            hold_next_creation: None,
        }
    }

    /// Whether no upload thread is attached yet.
    pub(crate) fn needs_uploads(&self) -> bool {
        self.uploads.is_none()
    }

    /// Build and drop generations on the renderer's upload thread.
    pub(crate) fn attach(&mut self, uploads: UploadSubmitter) {
        if self.uploads.is_none() {
            self.uploads = Some(uploads);
        }
    }

    /// A job is out whose reply has not come back.
    pub(crate) fn has_out(&self) -> bool {
        self.out > 0
    }

    /// Whether a generation is asked for under `key` and not handed over.
    pub(crate) fn is_growing(&self, key: K) -> bool {
        self.growing.iter().any(|(of, _)| *of == key)
    }

    fn get(&self, key: K) -> Option<&Growing<S>> {
        self.growing
            .iter()
            .find(|(of, _)| *of == key)
            .map(|(_, growing)| growing)
    }

    fn get_mut(&mut self, key: K) -> Option<&mut Growing<S>> {
        find_mut(&mut self.growing, key)
    }

    fn remove(&mut self, key: K) -> Option<Growing<S>> {
        let at = self.growing.iter().position(|(of, _)| *of == key)?;
        Some(self.growing.swap_remove(at).1)
    }

    /// Whether a growth waits for what a failed job made to leave the
    /// ledger. Only a frame's end lets it: a caller that waits without frames
    /// ends one itself.
    pub(crate) fn waits_on_failed_job(&self) -> bool {
        self.growing
            .iter()
            .any(|(_, growing)| growing.leaving.is_some())
    }

    /// Whether [`Self::advance`] would queue a job for `key` now.
    pub(crate) fn has_next_job(&self, key: K) -> bool {
        self.get(key).is_some_and(|growing| {
            !growing.job_out
                && growing.leaving.is_none()
                && growing.failures <= GROWTH_RETRIES
                && !growing.whole()
                && !(growing.generation.is_none() && self.stale_creation.contains(&key))
        })
    }

    /// Ask for `key`'s next generation from `spec`: [`Self::advance`] creates
    /// it on the in-play lane, its jobs in `claim`.
    pub(crate) fn request(
        &mut self,
        key: K,
        spec: S,
        claim: Claim,
        device: &GpuDevice,
        queue: &wgpu::Queue,
    ) -> u64 {
        debug_assert!(!self.is_growing(key), "one generation a key");
        if self.uploads.is_none() {
            match UploadThread::spawn(device.clone(), queue.clone()) {
                Ok(thread) => {
                    self.uploads = thread.submitter();
                    self.own_thread = Some(thread);
                }
                Err(error) => {
                    log::error!(
                        "[Renderer] {}: no upload thread for pool growth: {error}",
                        self.name
                    )
                }
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.growing.push((
            key,
            Growing {
                id,
                spec: Arc::new(spec),
                claim,
                cancel: Arc::new(AtomicBool::new(false)),
                generation: None,
                zeroing: None,
                zeroed: 0,
                job_out: false,
                failures: 0,
                ledger: Arc::clone(device.ledger()),
                leaving: None,
                reported_whole: false,
                reported_abandoned: false,
            },
        ));
        id
    }

    /// Take every reply in, never waiting: what each brought.
    pub(crate) fn receive_all(&mut self) -> Vec<Received<K>> {
        let mut received = Vec::new();
        while let Ok(reply) = self.replies.try_recv() {
            received.extend(self.receive(reply));
        }
        self.see_what_left();
        received
    }

    /// Wait for every job out to report: only the synchronous paths and
    /// model tests' fixed counts do.
    pub(crate) fn settle(&mut self) -> Vec<Received<K>> {
        let mut received = Vec::new();
        while self.out > 0 {
            let Ok(reply) = self.replies.recv() else {
                break;
            };
            received.extend(self.receive(reply));
        }
        self.see_what_left();
        received
    }

    /// Let each growth go on whose failed job's leavings have left. Only
    /// here, so a drain that asked whether a job goes next is not overtaken
    /// by a completion before it sends one.
    fn see_what_left(&mut self) {
        for (_, growing) in &mut self.growing {
            let ledger = &growing.ledger;
            growing.leaving = growing
                .leaving
                .filter(|&epoch| ledger.is_pending_through(epoch));
        }
    }

    /// `key`'s growth after its replies: whole, given up, or its next job
    /// queued.
    pub(crate) fn advance(&mut self, key: K) -> Advance {
        let Some(growing) = self.get_mut(key) else {
            return Advance::Idle;
        };
        if growing.job_out || growing.leaving.is_some() {
            return Advance::Pending;
        }
        if growing.failures > GROWTH_RETRIES {
            let first = !std::mem::replace(&mut growing.reported_abandoned, true);
            return Advance::Abandoned {
                failures: growing.failures,
                first,
            };
        }
        if growing.whole() {
            let first = !std::mem::replace(&mut growing.reported_whole, true);
            return Advance::Whole { first };
        }
        self.send_next(key);
        Advance::Pending
    }

    /// `key`'s generation, once created.
    pub(crate) fn generation(&self, key: K) -> Option<&S::Generation> {
        self.get(key)?.generation.as_ref()
    }

    /// `key`'s zeroing, once its generation is created, and the units of it
    /// reported zeroed so far.
    pub(crate) fn zeroing(&self, key: K) -> Option<(&S::Zeroing, usize)> {
        let growing = self.get(key)?;
        Some((growing.zeroing.as_ref()?, growing.zeroed))
    }

    /// The test id of `key`'s growth.
    #[cfg(test)]
    pub(crate) fn growth_id(&self, key: K) -> Option<u64> {
        self.get(key).map(|growing| growing.id)
    }

    /// Hand `key`'s generation over: the growth ends here.
    pub(crate) fn take(&mut self, key: K) -> Option<S::Generation> {
        self.remove(key)?.generation
    }

    fn receive(&mut self, reply: Reply<K, S>) -> Option<Received<K>> {
        self.out -= 1;
        let (key, id) = match &reply {
            Reply::Dropped => return None,
            Reply::Created { key, id, .. } | Reply::Zeroed { key, id, .. } => (*key, *id),
        };
        let name = self.name;
        let Some(growing) = find_mut(&mut self.growing, key).filter(|growing| growing.id == id)
        else {
            // A dropped generation's creation is in. What it built drops on
            // the in-play lane, queued ahead of the key's next creation,
            // which may go from now on.
            if let Reply::Created { result, spec, .. } = reply {
                if let Ok(Some(created)) = result {
                    self.retire(created, move || {
                        #[cfg(test)]
                        spec.dropped(id);
                        let _ = spec;
                    });
                }
                self.stale_creation.retain(|of| *of != key);
            }
            return None;
        };
        growing.job_out = false;
        let (zeroed, created) = match reply {
            Reply::Created { result, .. } => (
                result.map(|created| {
                    // `None` only for a cancel, of a dropped generation or
                    // of a level left, whose lane nothing advances.
                    let Some(created) = created else {
                        return 0;
                    };
                    let (generation, zeroing, zeroed) = *created;
                    growing.generation = Some(generation);
                    growing.zeroing = Some(zeroing);
                    zeroed
                }),
                true,
            ),
            Reply::Zeroed { result, .. } => (result, false),
            Reply::Dropped => unreachable!("handled above"),
        };
        match zeroed {
            Ok(zeroed) => {
                growing.zeroed += zeroed;
                Some(if created {
                    Received::Created(key, zeroed)
                } else {
                    Received::Zeroed(key, zeroed)
                })
            }
            // Once what the job made has left, the next advance asks again,
            // or gives the growth up. The job dropped all of it before it
            // replied, so in this epoch at the latest.
            Err(error) => {
                growing.fail(name, &error);
                growing.leaving = Some(growing.ledger.current_epoch());
                None
            }
        }
    }

    /// Queue `key`'s next job: its creation, or its next zeroing, in the
    /// claim its request read in. A creation waits, and counts no failure,
    /// while a dropped generation's creation is still out.
    fn send_next(&mut self, key: K) {
        let name = self.name;
        let Some(growing) = find_mut(&mut self.growing, key) else {
            return;
        };
        if growing.generation.is_none() && self.stale_creation.contains(&key) {
            return;
        }
        let Some(uploads) = &self.uploads else {
            growing.fail(name, &UploadError::ThreadGone);
            return;
        };
        let id = growing.id;
        let _claim = postretro_memory::scope_claim(growing.claim);
        let sender = self.sender.clone();
        let cancel = Arc::clone(&growing.cancel);
        let spec = Arc::clone(&growing.spec);
        let reply_spec = Arc::clone(&growing.spec);
        let sent = match &growing.zeroing {
            None => {
                #[cfg(test)]
                let fail = self.fail_creations > 0;
                #[cfg(test)]
                {
                    self.fail_creations = self.fail_creations.saturating_sub(1);
                }
                #[cfg(test)]
                let fail_built = !fail && self.fail_built_creations > 0;
                #[cfg(test)]
                {
                    self.fail_built_creations -= u32::from(fail_built);
                }
                #[cfg(test)]
                let hold = self.hold_next_creation.take();
                let job = move |context: &UploadContext| {
                    #[cfg(test)]
                    if fail {
                        return Err(UploadError::Wgpu("creation failure injected".into()));
                    }
                    // It left while queued: nothing is built.
                    if cancel.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    let generation = spec.create(&context.device)?;
                    #[cfg(test)]
                    spec.created(id, &generation);
                    if cancel.load(Ordering::Acquire) {
                        // It left while being built: it drops here, before
                        // the key's next creation, which waits for this
                        // job's reply.
                        let calls = context.device.calls();
                        calls.time("free", || drop(generation));
                        #[cfg(test)]
                        spec.dropped(id);
                        return Ok(None);
                    }
                    let zeroing = spec.zeroing(&generation);
                    let count = spec.zero(&zeroing, 0, &context.writes);
                    #[cfg(test)]
                    spec.zeroed(id, &zeroing, 0, count);
                    #[cfg(test)]
                    if fail_built {
                        drop((generation, zeroing));
                        spec.dropped(id);
                        return Err(UploadError::Wgpu("failure once built injected".into()));
                    }
                    // A cancel from here on comes too late for the job: the
                    // frame thread retires what it built when the reply is in.
                    #[cfg(test)]
                    if let Some(hold) = hold {
                        hold.wait();
                    }
                    Ok(Some(Box::new((generation, zeroing, count))))
                };
                uploads.submit_in_play(job, move |result| {
                    let _ = sender.send(Reply::Created {
                        key,
                        id,
                        spec: reply_spec,
                        result,
                    });
                })
            }
            Some(zeroing) if growing.zeroed < spec.units(zeroing) => {
                let zeroing = zeroing.clone();
                let first = growing.zeroed;
                let job = move |context: &UploadContext| {
                    if cancel.load(Ordering::Acquire) {
                        return Ok(0);
                    }
                    let count = spec.zero(&zeroing, first, &context.writes);
                    #[cfg(test)]
                    spec.zeroed(id, &zeroing, first, count);
                    Ok(count)
                };
                uploads.submit_in_play(job, move |result| {
                    let _ = sender.send(Reply::Zeroed { key, id, result });
                })
            }
            Some(_) => return,
        };
        growing.job_out = sent;
        self.out += u32::from(sent);
        if !sent {
            growing.fail(name, &UploadError::ThreadGone);
        }
    }

    /// The level is left for good, its lane kept until it is freed: a job of
    /// its growths still queued builds and writes nothing, and one creating a
    /// generation now drops it.
    pub(crate) fn leave(&self) {
        for (_, growing) in &self.growing {
            growing.cancel.store(true, Ordering::Release);
        }
    }

    /// A reset, a give-up or a session's end dropped `key`'s generation
    /// before its swap: drop it off the frame thread, in the job still
    /// building it or when it comes back. While its creation is out, the
    /// key's next creation waits for that reply.
    ///
    /// The wait on what a failed job made goes with the growth, so one asked
    /// for before that has left could hold the key's third generation. Only a
    /// mid-level reset drops a growth that still waits, and no play path makes
    /// one.
    pub(crate) fn drop_growth(&mut self, key: K, dropped: impl FnOnce() + Send + 'static) {
        let Some(growing) = self.remove(key) else {
            return;
        };
        growing.cancel.store(true, Ordering::Release);
        match growing.generation {
            Some(generation) => self.retire(generation, dropped),
            None if growing.job_out => {
                self.stale_creation.push(key);
            }
            None => {}
        }
    }

    /// Drop `leftovers` (a generation, or one's retired resources) on the
    /// in-play lane, ahead of any creation queued after: a key's next
    /// generation is created only once its last one is gone. The exception is
    /// a generation the stream thread still has a job copying into when a
    /// mid-level reset drops it: the job's handles keep it alive until the next
    /// landing discards them, so a growth asked for before then would briefly
    /// give the key a third generation. No play path makes such a reset.
    /// `dropped` runs on the lane after the drop (a test ledger's hook). With
    /// no upload thread ever attached, no growth ever ran and nothing is in
    /// flight: it drops here, unrecorded, as a renderer with none drops
    /// everything.
    pub(crate) fn retire(
        &mut self,
        leftovers: impl Send + 'static,
        dropped: impl FnOnce() + Send + 'static,
    ) {
        let Some(uploads) = &self.uploads else {
            drop((leftovers, dropped));
            return;
        };
        let sender = self.sender.clone();
        let sent = uploads.submit_in_play(
            move |context: &UploadContext| {
                context.device.calls().time("free", || drop(leftovers));
                dropped();
                Ok(())
            },
            move |_: Result<(), UploadError>| {
                let _ = sender.send(Reply::Dropped);
            },
        );
        self.out += u32::from(sent);
    }
}

fn find_mut<K: Eq, S: GrowthSpec>(
    growing: &mut [(K, Growing<S>)],
    key: K,
) -> Option<&mut Growing<S>> {
    growing
        .iter_mut()
        .find(|(of, _)| *of == key)
        .map(|(_, growing)| growing)
}

impl<K: Copy + Eq + Send + 'static, S: GrowthSpec> Drop for GrowthLane<K, S> {
    /// A level's unload or change drops each generation on its way off the
    /// frame thread, and nothing here waits. A generation in hand drops in a
    /// job on the in-play lane. One still being built is cancelled, and its
    /// job drops what it built. One back in a reply not yet read drops in a
    /// last lane job, which drains the reply channel; every job queued ahead
    /// of that one has replied by the time it runs. A reply sent after it
    /// fails to send, and its generation drops on the upload thread.
    fn drop(&mut self) {
        for (_, growing) in std::mem::take(&mut self.growing) {
            growing.cancel.store(true, Ordering::Release);
            if let Some(generation) = growing.generation {
                #[cfg(test)]
                let (spec, id) = (Arc::clone(&growing.spec), growing.id);
                self.retire(generation, move || {
                    #[cfg(test)]
                    spec.dropped(id);
                });
            }
        }
        let Some(uploads) = &self.uploads else {
            return;
        };
        let replies = std::mem::replace(&mut self.replies, mpsc::channel().1);
        uploads.submit_in_play(
            move |context: &UploadContext| {
                while let Ok(reply) = replies.try_recv() {
                    if let Reply::Created {
                        id,
                        spec,
                        result: Ok(Some(created)),
                        ..
                    } = reply
                    {
                        context.device.calls().time("free", || drop(created));
                        #[cfg(test)]
                        spec.dropped(id);
                        let _ = (id, spec);
                    }
                }
                drop(replies);
                Ok(())
            },
            |_: Result<(), UploadError>| {},
        );
    }
}
