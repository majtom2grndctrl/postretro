//! An SH growth's generation, through the renderer's shared growth lane
//! (`render/growth_lane.rs`): created on the upload thread's in-play lane,
//! ahead of any queued level load; every dense layer and sparse range zeroed
//! a bounded job at a time; handed to the frame thread once whole, which
//! owns it until its swap; and every generation that leaves, before its
//! swap or retired after it, dropped there.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool)

use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use postretro_memory::Claim;

use super::super::gpu::{GenerationSpec, ShGeneration, ZeroItem};
use crate::render::growth_lane::{self, Advance, GrowthSpec, Received};
use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuDevice, UploadError};

#[cfg(test)]
use super::ledger::GenerationLedger;

/// What an SH growth creates: one generation holding every family it
/// grows, zeroed in items of at most `zero_bound` bytes a job.
pub(in crate::render::sh_streaming) struct ShGrowthSpec {
    spec: GenerationSpec,
    zero_bound: u64,
    #[cfg(test)]
    ledger: Arc<std::sync::Mutex<GenerationLedger>>,
}

impl GrowthSpec for ShGrowthSpec {
    type Generation = ShGeneration;
    type Zeroing = Arc<Vec<ZeroItem>>;

    fn describe(&self) -> String {
        "the SH pool's".to_owned()
    }

    fn create(&self, device: &GpuDevice) -> Result<ShGeneration, UploadError> {
        self.spec
            .create(device)
            .map_err(|error| UploadError::Wgpu(error.to_string()))
    }

    fn zeroing(&self, generation: &ShGeneration) -> Arc<Vec<ZeroItem>> {
        Arc::new(generation.zero_items(self.zero_bound))
    }

    fn units(&self, items: &Arc<Vec<ZeroItem>>) -> usize {
        items.len()
    }

    /// Items from `first` up to the bound's bytes, at least one.
    fn zero(&self, items: &Arc<Vec<ZeroItem>>, first: usize, writes: &dyn QueueWrites) -> usize {
        let count = next_items(items, first, self.zero_bound);
        for item in &items[first..first + count] {
            item.zero(writes);
        }
        count
    }

    #[cfg(test)]
    fn created(&self, id: u64, generation: &ShGeneration) {
        self.ledger.lock().unwrap().created(id, generation.bytes());
    }

    #[cfg(test)]
    fn zeroed(&self, id: u64, items: &Arc<Vec<ZeroItem>>, first: usize, count: usize) {
        self.ledger
            .lock()
            .unwrap()
            .zeroed(id, &items[first..first + count]);
    }

    #[cfg(test)]
    fn dropped(&self, id: u64) {
        self.ledger.lock().unwrap().dropped(id);
    }
}

/// The items the next zeroing job covers, from `first`: at most `bound`
/// bytes, at least one item.
fn next_items(items: &[ZeroItem], first: usize, bound: u64) -> usize {
    let mut bytes = 0u64;
    let mut count = 0usize;
    for item in &items[first..] {
        let next = bytes + item.bytes();
        if count > 0 && next > bound {
            break;
        }
        bytes = next;
        count += 1;
    }
    count
}

/// What the lane has for the frame thread after a poll.
pub(in crate::render::sh_streaming) enum LaneEvent {
    /// Nothing yet: a job is out, or the creation waits on a drop.
    Pending,
    /// The generation, created and zeroed whole: it is the frame's now.
    Arrived(Box<ShGeneration>),
    /// Its jobs failed past their retries: nothing of it remains.
    Abandoned,
    /// No growth is asked for.
    Idle,
}

/// One retired backing on its way to drop, counted until it has.
struct Dropping(Arc<AtomicU32>);

impl Dropping {
    fn new(count: &Arc<AtomicU32>) -> Self {
        count.fetch_add(1, Ordering::AcqRel);
        Self(Arc::clone(count))
    }
}

impl Drop for Dropping {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

/// One level's SH generation on its way: the shared lane, one key.
pub(in crate::render::sh_streaming) struct GenerationLane {
    lane: growth_lane::GrowthLane<(), ShGrowthSpec>,
    /// The most bytes one zeroing job covers, at least one item.
    zero_bound: u64,
    /// Bytes of the generation the upload thread reported zeroed and no
    /// drain has counted yet.
    zeroed_bytes: u64,
    /// Whether the drain may ask for a zeroing job, and whether it did: a
    /// load beside the running level gets the frame's one job only where that
    /// level's drain left it.
    may_zero: bool,
    zeroing_asked: bool,
    /// Retired backings sent to drop and not dropped yet.
    dropping: Arc<AtomicU32>,
    #[cfg(test)]
    pub(in crate::render::sh_streaming) ledger: Arc<std::sync::Mutex<GenerationLedger>>,
}

impl std::ops::Deref for GenerationLane {
    type Target = growth_lane::GrowthLane<(), ShGrowthSpec>;
    fn deref(&self) -> &Self::Target {
        &self.lane
    }
}

impl std::ops::DerefMut for GenerationLane {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.lane
    }
}

impl GenerationLane {
    pub(in crate::render::sh_streaming) fn new(zero_bound: u64) -> Self {
        Self {
            lane: growth_lane::GrowthLane::new("Streamed SH"),
            zero_bound,
            zeroed_bytes: 0,
            may_zero: true,
            zeroing_asked: false,
            dropping: Arc::default(),
            #[cfg(test)]
            ledger: Default::default(),
        }
    }

    /// The most bytes one zeroing job covers (tests set their own).
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn set_zero_bound(&mut self, bytes: u64) {
        self.zero_bound = bytes;
    }

    /// A drain begins: `may_zero` says whether its jobs may zero.
    pub(in crate::render::sh_streaming) fn open_drain(&mut self, may_zero: bool) {
        self.may_zero = may_zero;
        self.zeroing_asked = false;
    }

    /// The drain asked for a job that zeroes.
    pub(in crate::render::sh_streaming) fn zeroing_asked(&self) -> bool {
        self.zeroing_asked
    }

    /// [`growth_lane::GrowthLane::advance`], holding its next job back where
    /// the drain may not zero: every job does, a creation's included.
    fn advance(&mut self) -> Advance {
        if self.lane.has_next_job(()) {
            if !self.may_zero {
                return Advance::Pending;
            }
            self.zeroing_asked = true;
        }
        self.lane.advance(())
    }

    /// Create a generation from `spec` on the in-play lane, now or in the
    /// first later drain that may zero, its jobs in `claim`. Returns its id.
    pub(in crate::render::sh_streaming) fn request(
        &mut self,
        spec: GenerationSpec,
        claim: Claim,
        device: &GpuDevice,
        queue: &wgpu::Queue,
    ) -> u64 {
        let spec = ShGrowthSpec {
            spec,
            zero_bound: self.zero_bound,
            #[cfg(test)]
            ledger: Arc::clone(&self.ledger),
        };
        let id = self.lane.request((), spec, claim, device, queue);
        self.advance();
        id
    }

    /// Take the upload thread's replies, hand over a generation that is
    /// whole, and queue its next job. Never waits.
    pub(in crate::render::sh_streaming) fn poll(&mut self) -> LaneEvent {
        let received = self.lane.receive_all();
        self.count_zeroed(&received);
        self.step()
    }

    /// Wait for every job out to report, queueing the next until the
    /// generation is whole or given up: the fixed-count landing of model
    /// tests only.
    pub(in crate::render::sh_streaming) fn settle(&mut self) -> LaneEvent {
        loop {
            let received = self.lane.settle();
            self.count_zeroed(&received);
            match self.step() {
                LaneEvent::Pending if self.lane.has_out() => continue,
                event => return event,
            }
        }
    }

    /// The bytes of the generation's zeroing the upload thread reported
    /// since the last take: what a drain counts for the playback row.
    pub(in crate::render::sh_streaming) fn take_zeroed_bytes(&mut self) -> u64 {
        std::mem::take(&mut self.zeroed_bytes)
    }

    /// Tally the bytes of the zeroing units `received` reported: the last
    /// units of the generation's zeroing reported so far, before `step` can
    /// hand the generation over.
    fn count_zeroed(&mut self, received: &[Received<()>]) {
        let units: usize = received
            .iter()
            .map(|received| match received {
                Received::Created((), units) | Received::Zeroed((), units) => *units,
            })
            .sum();
        let Some((items, zeroed)) = self.lane.zeroing(()) else {
            return;
        };
        let reported = items
            .get(zeroed.saturating_sub(units)..zeroed)
            .unwrap_or(&[]);
        self.zeroed_bytes += reported.iter().map(ZeroItem::bytes).sum::<u64>();
    }

    fn step(&mut self) -> LaneEvent {
        match self.advance() {
            Advance::Idle => LaneEvent::Idle,
            Advance::Pending => LaneEvent::Pending,
            Advance::Whole { .. } => {
                #[cfg(test)]
                if let Some(id) = self.lane.growth_id(()) {
                    self.ledger.lock().unwrap().arrived(id);
                }
                self.lane.take(()).map_or(LaneEvent::Idle, |generation| {
                    LaneEvent::Arrived(Box::new(generation))
                })
            }
            Advance::Abandoned { failures, .. } => {
                log::warn!(
                    "[Renderer] Streamed SH: a pool growth is abandoned after {failures} failed \
                     jobs; the clusters that waited on it are refused"
                );
                self.drop_growth();
                LaneEvent::Abandoned
            }
        }
    }

    /// Drop the generation asked for before its handover: a reset, or a
    /// growth given up. Off the frame thread, in the job still building it
    /// or when it comes back.
    pub(in crate::render::sh_streaming) fn drop_growth(&mut self) {
        let hook = self.retired_hook();
        self.lane.drop_growth((), hook);
    }

    /// Drop `leftovers` (a generation, or one's retired backings) on the
    /// in-play lane, ahead of any creation queued after.
    pub(in crate::render::sh_streaming) fn retire(&mut self, leftovers: Box<dyn Send>) {
        let hook = self.retired_hook();
        let dropped = Dropping::new(&self.dropping);
        // The lane drops the leftovers before it runs, or drops, the hook.
        self.lane.retire(leftovers, move || {
            hook();
            drop(dropped);
        });
    }

    /// Retired backings are still on their way to drop.
    pub(in crate::render::sh_streaming) fn is_dropping(&self) -> bool {
        self.dropping.load(Ordering::Acquire) > 0
    }

    fn retired_hook(&self) -> impl FnOnce() + Send + 'static {
        #[cfg(test)]
        let ledger = Arc::clone(&self.ledger);
        move || {
            #[cfg(test)]
            ledger.lock().unwrap().retired();
        }
    }

    /// The test ledger of every creation, zeroing and drop.
    #[cfg(test)]
    pub(in crate::render::sh_streaming) fn ledger(
        &self,
    ) -> Arc<std::sync::Mutex<GenerationLedger>> {
        Arc::clone(&self.ledger)
    }
}
