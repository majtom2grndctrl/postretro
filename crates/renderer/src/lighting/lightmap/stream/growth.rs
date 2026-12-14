// A pool's next generation on the upload thread: created on its in-play lane, ahead of any queued level load; the layers no slice copies zeroed a bounded count a drain; offered to the model once whole, or given up after its retries; and every generation that leaves, before its swap or retired after it, dropped there, the pool's next creation waiting for one still being built.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use postretro_memory::Claim;
use postretro_render_cpu::lightmap_pool::{
    GROWTH_LAYERS_PER_DRAIN, GrowthSlice, LightmapPoolModel, PerPool, PoolGrowth, PoolKind,
};

use super::super::pool::PoolFormat;
use super::counters::LightmapStreamCounters;
use super::textures::PoolTextures;
use crate::render::{GpuDevice, UploadContext, UploadError, UploadSubmitter, UploadThread};

#[cfg(test)]
pub(super) use super::growth_ledger::{CreationHold, GenerationEvent, GrowthLedger};

/// Retries a growth's jobs take, past its first failure, before the growth
/// is given up: a job that failed, or found no upload thread to run on.
pub(super) const GROWTH_RETRIES: u32 = 3;

/// What a job sent back from the upload thread.
enum Reply {
    /// The generation, with its first `zeroed` layers at or past the live
    /// count zeroed; `None` when it left before the job finished: the job
    /// built nothing, or dropped what it built.
    Created {
        kind: PoolKind,
        id: u64,
        result: Result<Option<(PoolTextures, u32)>, UploadError>,
    },
    /// That many more such layers zeroed.
    Zeroed {
        kind: PoolKind,
        id: u64,
        result: Result<u32, UploadError>,
    },
    /// A generation dropped.
    Dropped,
}

/// One pool's generation asked for and not yet live.
struct Growing {
    id: u64,
    growth: PoolGrowth,
    format: PoolFormat,
    /// The claim its request read in: every job reads its generation in it,
    /// a retry's included.
    claim: Claim,
    /// Set when the generation leaves before its swap: a job still on its
    /// way builds nothing, or drops what it built on the upload thread.
    cancel: Arc<AtomicBool>,
    textures: Option<PoolTextures>,
    /// Layers from `growth.from_layers` on zeroed so far.
    zeroed: u32,
    /// A job for it is out: one at a time, so a drain queues at most one
    /// zeroing of at most [`GROWTH_LAYERS_PER_DRAIN`] layers per pool.
    job_out: bool,
    /// Offered to the model.
    arrived: bool,
    /// Jobs that failed, or found no upload thread.
    failures: u32,
    /// Given up: the model drops it in its next held drain.
    abandoned: bool,
}

impl Growing {
    /// Layers no slice copies: the grown ones and the spare.
    fn to_zero(&self) -> u32 {
        self.growth.to_layers + 1 - self.growth.from_layers
    }

    /// Count a failed job. The first is logged; the rest retry quietly,
    /// and the give-up is logged in its turn.
    fn fail(&mut self, kind: PoolKind, error: &dyn std::fmt::Display) {
        self.failures += 1;
        if self.failures == 1 {
            log::warn!(
                "[Renderer] Streamed lightmap: the {} pool's growth job failed, retried up to \
                 {GROWTH_RETRIES} times: {error}",
                kind.name()
            );
        }
    }
}

/// Both pools' generations on their way, and the upload thread that builds
/// and drops them.
pub(super) struct GrowthLane {
    uploads: Option<UploadSubmitter>,
    /// A stream driven with no renderer's upload thread attached (a harness)
    /// builds on its own.
    own_thread: Option<UploadThread>,
    sender: mpsc::Sender<Reply>,
    replies: mpsc::Receiver<Reply>,
    pools: PerPool<Option<Growing>>,
    next_id: u64,
    /// Jobs out whose reply has not come back.
    out: u32,
    /// Each pool whose dropped generation's creation job is still out with
    /// nothing in hand to retire. The job may be past its last cancel check,
    /// so the pool's next creation waits for its reply: never the live, the
    /// dropped and a new generation at once.
    stale_creation: PerPool<bool>,
    #[cfg(test)]
    pub(super) ledger: Arc<std::sync::Mutex<GrowthLedger>>,
    /// Creation jobs still to fail, as a device out of memory would.
    #[cfg(test)]
    pub(super) fail_creations: u32,
    /// Holds the next creation job sent, past its last cancel check.
    #[cfg(test)]
    pub(super) hold_next_creation: Option<CreationHold>,
}

impl GrowthLane {
    pub(super) fn new() -> Self {
        let (sender, replies) = mpsc::channel();
        Self {
            uploads: None,
            own_thread: None,
            sender,
            replies,
            pools: PerPool::default(),
            next_id: 0,
            out: 0,
            stale_creation: PerPool::both(false),
            #[cfg(test)]
            ledger: Default::default(),
            #[cfg(test)]
            fail_creations: 0,
            #[cfg(test)]
            hold_next_creation: None,
        }
    }

    /// Whether no upload thread is attached yet.
    pub(super) fn needs_uploads(&self) -> bool {
        self.uploads.is_none()
    }

    /// Build and drop generations on the renderer's upload thread.
    pub(super) fn attach(&mut self, uploads: UploadSubmitter) {
        if self.uploads.is_none() {
            self.uploads = Some(uploads);
        }
    }

    /// After the drain that asked for it submitted: create `kind`'s next
    /// generation on the in-play lane. Its jobs read in `claim`.
    pub(super) fn request(
        &mut self,
        kind: PoolKind,
        growth: PoolGrowth,
        format: PoolFormat,
        claim: Claim,
        device: &GpuDevice,
        queue: &wgpu::Queue,
    ) {
        debug_assert!(
            self.pools[kind].is_none(),
            "one generation asked for a pool"
        );
        if self.uploads.is_none() {
            match UploadThread::spawn(device.clone(), queue.clone()) {
                Ok(thread) => {
                    self.uploads = thread.submitter();
                    self.own_thread = Some(thread);
                }
                Err(error) => log::error!(
                    "[Renderer] Streamed lightmap: no upload thread for pool growth: {error}"
                ),
            }
        }
        let id = self.next_id;
        self.next_id += 1;
        self.pools[kind] = Some(Growing {
            id,
            growth,
            format,
            claim,
            cancel: Arc::new(AtomicBool::new(false)),
            textures: None,
            zeroed: 0,
            job_out: false,
            arrived: false,
            failures: 0,
            abandoned: false,
        });
        self.send_next(kind);
    }

    /// Before a drain plans: take the upload thread's replies, offer each
    /// generation the model once it is whole, and queue its next job. A
    /// growth whose jobs failed past their retries is given up instead.
    /// Never waits.
    pub(super) fn poll(
        &mut self,
        model: &mut LightmapPoolModel,
        counters: &mut LightmapStreamCounters,
    ) {
        while let Ok(reply) = self.replies.try_recv() {
            self.receive(reply, counters);
        }
        for kind in PoolKind::ALL {
            let Some(growing) = self.pools[kind].as_mut() else {
                continue;
            };
            debug_assert_eq!(model.growing(kind), Some(growing.growth));
            if growing.job_out || growing.abandoned {
                continue;
            }
            if growing.failures > GROWTH_RETRIES {
                growing.abandoned = true;
                model.abandon_growth(kind);
                log::warn!(
                    "[Renderer] Streamed lightmap: the {} pool's growth from {} to {} layers is \
                     abandoned after {} failed jobs; the pool stays at its live layers, and its \
                     waiting blocks stay missing, until fewer blocks are wanted",
                    kind.name(),
                    growing.growth.from_layers,
                    growing.growth.to_layers,
                    growing.failures,
                );
                continue;
            }
            if growing.textures.is_some() && growing.zeroed == growing.to_zero() {
                if !std::mem::replace(&mut growing.arrived, true) {
                    model.generation_arrived(kind);
                }
                continue;
            }
            self.send_next(kind);
        }
    }

    /// Wait for every job out to report: only the synchronous preload and
    /// harnesses do. Returns whether anything came back.
    pub(super) fn settle(&mut self, counters: &mut LightmapStreamCounters) -> bool {
        let mut any = false;
        while self.out > 0 {
            let Ok(reply) = self.replies.recv() else {
                break;
            };
            self.receive(reply, counters);
            any = true;
        }
        any
    }

    fn receive(&mut self, reply: Reply, counters: &mut LightmapStreamCounters) {
        self.out -= 1;
        let (kind, id) = match &reply {
            Reply::Dropped => return,
            Reply::Created { kind, id, .. } | Reply::Zeroed { kind, id, .. } => (*kind, *id),
        };
        let Some(growing) = self.pools[kind].as_mut().filter(|growing| growing.id == id) else {
            // A dropped generation's creation is in. What it built drops on
            // the in-play lane, queued ahead of the pool's next creation,
            // which may go from now on.
            if let Reply::Created { result, .. } = reply {
                if let Ok(Some((textures, _))) = result {
                    self.retire(kind, textures);
                }
                self.stale_creation[kind] = false;
            }
            return;
        };
        growing.job_out = false;
        let zeroed = match reply {
            Reply::Created { result, .. } => result.map(|created| {
                // `None`: the job built nothing or dropped what it built,
                // for a cancel. Only a dropped generation is cancelled, so
                // this one never is.
                let Some((textures, zeroed)) = created else {
                    return 0;
                };
                counters.growing_pool_bytes[kind] = textures.bytes();
                counters.growth_transient_peak_bytes = counters
                    .growth_transient_peak_bytes
                    .max(counters.held_bytes());
                growing.textures = Some(textures);
                zeroed
            }),
            Reply::Zeroed { result, .. } => result,
            Reply::Dropped => unreachable!("handled above"),
        };
        match zeroed {
            Ok(zeroed) => {
                growing.zeroed += zeroed;
                counters.growth_layers_zeroed[kind] += u64::from(zeroed);
            }
            // The next drain asks again, or gives the growth up.
            Err(error) => growing.fail(kind, &error),
        }
    }

    /// Queue `kind`'s next job: its creation, or its next zeroing, in the
    /// claim its request read in. A creation waits, and counts no failure,
    /// while a dropped generation's creation is still out.
    fn send_next(&mut self, kind: PoolKind) {
        let Some(growing) = self.pools[kind].as_mut() else {
            return;
        };
        if growing.textures.is_none() && self.stale_creation[kind] {
            return;
        }
        let Some(uploads) = &self.uploads else {
            growing.fail(kind, &UploadError::ThreadGone);
            return;
        };
        let (id, growth, format) = (growing.id, growing.growth, growing.format);
        let _claim = postretro_memory::scope_claim(growing.claim);
        let sender = self.sender.clone();
        let cancel = Arc::clone(&growing.cancel);
        #[cfg(test)]
        let ledger = Arc::clone(&self.ledger);
        let sent = match &growing.textures {
            None => {
                let count = GROWTH_LAYERS_PER_DRAIN.min(growing.to_zero());
                #[cfg(test)]
                let fail = self.fail_creations > 0;
                #[cfg(test)]
                {
                    self.fail_creations = self.fail_creations.saturating_sub(1);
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
                    let textures =
                        PoolTextures::new(&context.device, kind, format, growth.to_layers + 1);
                    #[cfg(test)]
                    ledger.lock().unwrap().created(kind);
                    if cancel.load(Ordering::Acquire) {
                        // It left while being built: it drops here, before
                        // the pool's next creation, which waits for this
                        // job's reply.
                        drop(textures);
                        #[cfg(test)]
                        ledger.lock().unwrap().dropped(kind);
                        return Ok(None);
                    }
                    textures.zero_layers(growth.from_layers, count, &context.writes);
                    #[cfg(test)]
                    ledger
                        .lock()
                        .unwrap()
                        .zeroed(id, kind, growth, growth.from_layers, count);
                    // A cancel from here on comes too late for the job: the
                    // frame thread retires what it built when the reply is in.
                    #[cfg(test)]
                    if let Some(hold) = hold {
                        hold.wait();
                    }
                    Ok(Some((textures, count)))
                };
                uploads.submit_in_play(job, move |result| {
                    let _ = sender.send(Reply::Created { kind, id, result });
                })
            }
            Some(textures) if growing.zeroed < growing.to_zero() => {
                let textures = textures.clone();
                let first = growth.from_layers + growing.zeroed;
                let count = GROWTH_LAYERS_PER_DRAIN.min(growing.to_zero() - growing.zeroed);
                let job = move |context: &UploadContext| {
                    if cancel.load(Ordering::Acquire) {
                        return Ok(0);
                    }
                    textures.zero_layers(first, count, &context.writes);
                    #[cfg(test)]
                    ledger
                        .lock()
                        .unwrap()
                        .zeroed(id, kind, growth, first, count);
                    Ok(count)
                };
                uploads.submit_in_play(job, move |result| {
                    let _ = sender.send(Reply::Zeroed { kind, id, result });
                })
            }
            Some(_) => return,
        };
        growing.job_out = sent;
        self.out += u32::from(sent);
        if !sent {
            growing.fail(kind, &UploadError::ThreadGone);
        }
    }

    /// Record `slice`'s copies of `live`'s layers into `kind`'s growing
    /// generation, after the drain's repack copies.
    pub(super) fn record_slice(
        &self,
        kind: PoolKind,
        slice: GrowthSlice,
        live: &PoolTextures,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let next = self.pools[kind]
            .as_ref()
            .and_then(|growing| growing.textures.as_ref())
            .expect("a slice copies into a generation that arrived");
        debug_assert_eq!(next.array_layers(), slice.growth.to_layers + 1);
        live.copy_layers_into(encoder, next, slice.first, slice.count);
    }

    /// After the slice's drain submitted: the grown generation, when the
    /// slice swaps.
    pub(super) fn sliced(
        &mut self,
        kind: PoolKind,
        slice: GrowthSlice,
        counters: &mut LightmapStreamCounters,
    ) -> Option<PoolTextures> {
        #[cfg(test)]
        {
            let id = self.pools[kind].as_ref().map(|growing| growing.id);
            let mut ledger = self.ledger.lock().unwrap();
            ledger.copied(id.expect("a slice of a growth"), slice);
        }
        if !slice.swap {
            return None;
        }
        counters.growing_pool_bytes[kind] = 0;
        self.pools[kind].take()?.textures
    }

    /// A reset, or the model after a give-up, dropped `kind`'s generation
    /// before its swap: drop it off the frame thread, in the job still
    /// building it or when it comes back. While its creation is out, the
    /// pool's next creation waits for that reply.
    pub(super) fn drop_growth(&mut self, kind: PoolKind, counters: &mut LightmapStreamCounters) {
        counters.growing_pool_bytes[kind] = 0;
        let Some(growing) = self.pools[kind].take() else {
            return;
        };
        growing.cancel.store(true, Ordering::Release);
        match growing.textures {
            Some(textures) => self.retire(kind, textures),
            None if growing.job_out => self.stale_creation[kind] = true,
            None => {}
        }
    }

    /// Drop `textures` on the upload thread's in-play lane, ahead of any
    /// creation queued after: a pool's next generation is created only once
    /// its last one is gone.
    pub(super) fn retire(&mut self, kind: PoolKind, textures: PoolTextures) {
        let Some(uploads) = &self.uploads else {
            // No growth ever reached an upload thread: nothing is in flight.
            return;
        };
        let sender = self.sender.clone();
        #[cfg(test)]
        let ledger = Arc::clone(&self.ledger);
        let sent = uploads.submit_in_play(
            move |_: &UploadContext| {
                drop(textures);
                #[cfg(test)]
                ledger.lock().unwrap().dropped(kind);
                #[cfg(not(test))]
                let _ = kind;
                Ok(())
            },
            move |_: Result<(), UploadError>| {
                let _ = sender.send(Reply::Dropped);
            },
        );
        self.out += u32::from(sent);
    }
}

impl Drop for GrowthLane {
    /// A level's unload or change drops each generation on its way off the
    /// frame thread, and nothing here waits. A generation in hand drops in a
    /// job on the in-play lane. One still being built is cancelled, and its
    /// job drops what it built. One back in a reply not yet read drops in a
    /// last lane job, which drains the reply channel; every job queued ahead
    /// of that one has replied by the time it runs. A reply sent after it
    /// fails to send, and its generation drops on the upload thread.
    fn drop(&mut self) {
        for kind in PoolKind::ALL {
            if let Some(growing) = self.pools[kind].take() {
                growing.cancel.store(true, Ordering::Release);
                if let Some(textures) = growing.textures {
                    self.retire(kind, textures);
                }
            }
        }
        let Some(uploads) = &self.uploads else {
            return;
        };
        let replies = std::mem::replace(&mut self.replies, mpsc::channel().1);
        #[cfg(test)]
        let ledger = Arc::clone(&self.ledger);
        uploads.submit_in_play(
            move |_: &UploadContext| {
                while let Ok(reply) = replies.try_recv() {
                    if let Reply::Created {
                        kind,
                        result: Ok(Some((textures, _))),
                        ..
                    } = reply
                    {
                        drop(textures);
                        #[cfg(test)]
                        ledger.lock().unwrap().dropped(kind);
                        #[cfg(not(test))]
                        let _ = kind;
                    }
                }
                drop(replies);
                Ok(())
            },
            |_: Result<(), UploadError>| {},
        );
    }
}
