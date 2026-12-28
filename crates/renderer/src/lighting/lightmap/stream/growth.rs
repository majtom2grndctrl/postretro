// A lightmap pool's next generation, larger or smaller, through the renderer's shared growth lane (`render/growth_lane.rs`): its textures, and a shrink's second block table, created on the upload thread's in-play lane, the layers no slice copies whole zeroed a bounded count a job, held there until its swap, and dropped off the frame thread whenever it leaves.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use std::sync::Arc;

use postretro_level_loader::{DrainBounds, LightmapLeft};
use postretro_memory::Claim;
use postretro_render_cpu::lightmap_pool::{
    GrowthSlice, LightmapPoolModel, PerPool, PoolGrowth, PoolKind, PoolShrink,
};
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;

use super::super::pool::PoolFormat;
use super::block_table;
use super::counters::LightmapStreamCounters;
use super::textures::{Generation, PoolTextures};
#[cfg(test)]
pub(super) use crate::render::growth_lane::GROWTH_RETRIES;
use crate::render::growth_lane::{self, Advance, GrowthSpec, Received};
use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuBuffer, GpuDevice, UploadError, UploadSubmitter};

#[cfg(test)]
pub(super) use super::growth_ledger::{CreationHold, GenerationEvent, GrowthLedger};

/// A pool's change of size, as the model asked for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SizeChange {
    Grow(PoolGrowth),
    Shrink(PoolShrink),
}

impl SizeChange {
    pub(super) fn old_layers(self) -> u32 {
        match self {
            Self::Grow(growth) => growth.from_layers,
            Self::Shrink(shrink) => shrink.from_layers,
        }
    }

    pub(super) fn new_layers(self) -> u32 {
        match self {
            Self::Grow(growth) => growth.to_layers,
            Self::Shrink(shrink) => shrink.to_layers,
        }
    }

    /// The new generation's layers the upload thread zeroes run from here
    /// through the spare. Slices copy a growth's live layers whole; a shrink's
    /// blocks cover parts of layers.
    fn first_zeroed(self) -> u32 {
        match self {
            Self::Grow(growth) => growth.from_layers,
            Self::Shrink(_) => 0,
        }
    }

    /// Whether this is what `model` has open in `kind`'s pool.
    fn is_open_in(self, model: &LightmapPoolModel, kind: PoolKind) -> bool {
        match self {
            Self::Grow(growth) => model.growing(kind) == Some(growth),
            Self::Shrink(shrink) => model.shrinking(kind) == Some(shrink),
        }
    }
}

/// What a request for a pool's next generation creates.
pub(super) struct NextSize {
    pub(super) change: SizeChange,
    pub(super) format: PoolFormat,
    /// A shrink's second table as it starts, no entry resident.
    pub(super) blank_table: Option<Arc<[u8]>>,
}

/// What a lightmap pool's size change creates: the pool's textures at the new
/// layer count, every layer no slice copies whole zeroed, and a shrink's second
/// block table.
pub(super) struct LightmapGrowth {
    kind: PoolKind,
    next: NextSize,
    #[cfg(test)]
    ledger: Arc<std::sync::Mutex<GrowthLedger>>,
}

impl GrowthSpec for LightmapGrowth {
    type Generation = Generation;
    type Zeroing = PoolTextures;

    fn describe(&self) -> String {
        format!("the {} pool's", self.kind.name())
    }

    fn create(&self, device: &GpuDevice) -> Result<Generation, UploadError> {
        let next = &self.next;
        Ok(Generation {
            textures: PoolTextures::new(
                device,
                self.kind,
                next.format,
                next.change.new_layers() + 1,
            ),
            table: next
                .blank_table
                .as_ref()
                .map(|bytes| block_table(device, bytes)),
        })
    }

    fn zeroing(&self, generation: &Generation) -> PoolTextures {
        generation.textures.clone()
    }

    /// Layers no slice copies whole: a growth's grown ones, all of a
    /// shrink's, and the spare.
    fn units(&self, _: &PoolTextures) -> usize {
        let change = self.next.change;
        (change.new_layers() + 1 - change.first_zeroed()) as usize
    }

    /// At most [`growth_layers_per_drain`](postretro_render_cpu::streaming_gpu_limits::StreamingGpuLimits::growth_layers_per_drain)
    /// layers a job.
    fn zero(&self, textures: &PoolTextures, first: usize, writes: &dyn QueueWrites) -> usize {
        let left = self.units(textures) - first;
        let count = (streaming_gpu_limits().growth_layers_per_drain as usize).min(left);
        let first = self.next.change.first_zeroed() + first as u32;
        textures.zero_layers(first, count as u32, writes);
        count
    }

    #[cfg(test)]
    fn created(&self, _id: u64, _generation: &Generation) {
        self.ledger.lock().unwrap().created(self.kind);
    }

    #[cfg(test)]
    fn zeroed(&self, id: u64, _: &PoolTextures, first: usize, count: usize) {
        self.ledger.lock().unwrap().zeroed(
            id,
            self.kind,
            self.next.change,
            self.next.change.first_zeroed() + first as u32,
            count as u32,
        );
    }

    #[cfg(test)]
    fn dropped(&self, _id: u64) {
        self.ledger.lock().unwrap().dropped(self.kind);
    }
}

/// Both pools' generations on their way: the shared lane keyed by pool.
pub(super) struct GrowthLane {
    lane: growth_lane::GrowthLane<PoolKind, LightmapGrowth>,
    /// Each pool's size change in flight, as the model asked it.
    changes: PerPool<Option<SizeChange>>,
    /// Layers the drain's jobs zero, and those it may ask for still: a load
    /// beside the running level gets what that level's drain left.
    asked: PerPool<u32>,
    left: PerPool<u32>,
    #[cfg(test)]
    pub(super) ledger: Arc<std::sync::Mutex<GrowthLedger>>,
}

impl std::ops::Deref for GrowthLane {
    type Target = growth_lane::GrowthLane<PoolKind, LightmapGrowth>;
    fn deref(&self) -> &Self::Target {
        &self.lane
    }
}

impl std::ops::DerefMut for GrowthLane {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.lane
    }
}

impl GrowthLane {
    pub(super) fn new() -> Self {
        Self {
            lane: growth_lane::GrowthLane::new("Streamed lightmap"),
            changes: PerPool::default(),
            asked: PerPool::default(),
            left: PerPool::default(),
            #[cfg(test)]
            ledger: Default::default(),
        }
    }

    /// Whether no upload thread is attached yet.
    pub(super) fn needs_uploads(&self) -> bool {
        self.lane.needs_uploads()
    }

    /// Build and drop generations on the renderer's upload thread.
    pub(super) fn attach(&mut self, uploads: UploadSubmitter) {
        self.lane.attach(uploads);
    }

    /// Once nothing can fail the drain that asked for it: create `kind`'s
    /// next generation on the in-play lane, or in a later drain's poll with
    /// this frame's layers spent. Its jobs read in `claim`.
    pub(super) fn request(
        &mut self,
        kind: PoolKind,
        next: NextSize,
        claim: Claim,
        device: &GpuDevice,
        queue: &wgpu::Queue,
    ) {
        self.changes[kind] = Some(next.change);
        let spec = LightmapGrowth {
            kind,
            next,
            #[cfg(test)]
            ledger: Arc::clone(&self.ledger),
        };
        self.lane.request(kind, spec, claim, device, queue);
        self.advance(kind);
    }

    /// Before a drain plans: take the upload thread's replies, offer each
    /// generation the model once it is whole, and queue its next job. A
    /// growth whose jobs failed past their retries is given up instead. A
    /// job zeroes a whole slice of layers, so one goes only where `bounds`
    /// leave a slice. Never waits. Returns the pools whose planned resize was
    /// given up.
    pub(super) fn poll(
        &mut self,
        model: &mut LightmapPoolModel,
        counters: &mut LightmapStreamCounters,
        bounds: DrainBounds<LightmapLeft>,
    ) -> PerPool<bool> {
        self.asked = PerPool::default();
        self.left = match bounds {
            DrainBounds::Left(left) => left.growth_layers,
            DrainBounds::Play | DrainBounds::Lifted => PerPool::both(u32::MAX),
        };
        let received = self.lane.receive_all();
        self.count(received, counters);
        let mut given_up = PerPool::both(false);
        for kind in PoolKind::ALL {
            let Some(change) = self.changes[kind] else {
                continue;
            };
            debug_assert!(change.is_open_in(model, kind));
            match self.advance(kind) {
                Advance::Abandoned {
                    failures,
                    first: true,
                } => {
                    // Read first: the give-up ends the growth's plan.
                    let planned = matches!(change, SizeChange::Shrink(_)) || model.regrows(kind);
                    given_up[kind] = planned;
                    model.abandon_generation(kind);
                    let (what, waiting) = match planned {
                        true => ("planned resize", ""),
                        false => ("growth", ", and its waiting blocks stay missing,"),
                    };
                    log::warn!(
                        "[Renderer] Streamed lightmap: the {} pool's {what} from {} to {} layers \
                         is abandoned after {failures} failed jobs; the pool stays at its live \
                         layers{waiting} until fewer blocks are wanted",
                        kind.name(),
                        change.old_layers(),
                        change.new_layers(),
                    );
                }
                Advance::Whole { first: true } => model.generation_arrived(kind),
                _ => {}
            }
        }
        given_up
    }

    /// [`growth_lane::GrowthLane::advance`] within the layers left, counting
    /// the ones its job takes.
    fn advance(&mut self, kind: PoolKind) -> Advance {
        let slice = streaming_gpu_limits().growth_layers_per_drain;
        if !self.lane.has_next_job(kind) {
            return self.lane.advance(kind);
        }
        if self.left[kind] < self.asked[kind].saturating_add(slice) {
            return Advance::Pending;
        }
        self.asked[kind] += slice;
        self.lane.advance(kind)
    }

    /// Layers the drain's jobs zero in `kind`'s next generation.
    pub(super) fn layers_asked(&self, kind: PoolKind) -> u32 {
        self.asked[kind]
    }

    /// Wait for every job out to report: only the synchronous preload and
    /// harnesses do. Returns whether anything came back.
    pub(super) fn settle(&mut self, counters: &mut LightmapStreamCounters) -> bool {
        let any = self.lane.has_out();
        let received = self.lane.settle();
        self.count(received, counters);
        any
    }

    fn count(&self, received: Vec<Received<PoolKind>>, counters: &mut LightmapStreamCounters) {
        for received in received {
            let (kind, zeroed) = match received {
                Received::Created(kind, zeroed) => {
                    if let Some(next) = self.lane.generation(kind) {
                        counters.growing_pool_bytes[kind] = next.textures.bytes();
                        counters.growth_transient_peak_bytes = counters
                            .growth_transient_peak_bytes
                            .max(counters.held_bytes());
                    }
                    (kind, zeroed)
                }
                Received::Zeroed(kind, zeroed) => (kind, zeroed),
            };
            counters.growth_layers_zeroed[kind] += zeroed as u64;
        }
    }

    /// The growing generation `slice` copies live layers into, for the
    /// slice's job: after the drain's repack copies, in its own batch.
    pub(super) fn slice_target(&self, kind: PoolKind, slice: GrowthSlice) -> PoolTextures {
        let next = &self.arrived(kind).textures;
        debug_assert_eq!(next.array_layers(), slice.growth.to_layers + 1);
        #[cfg(test)]
        {
            let id = self.lane.growth_id(kind);
            let mut ledger = self.ledger.lock().unwrap();
            ledger.copied(id.expect("a slice of a growth"), slice);
        }
        next.clone()
    }

    /// The smaller generation a shrink's slice copies blocks into, and the
    /// second table their entries go to.
    pub(super) fn shrink_target(&self, kind: PoolKind) -> (PoolTextures, GpuBuffer) {
        let next = self.arrived(kind);
        let table = next.table.as_ref().expect("a shrink creates its table");
        (next.textures.clone(), table.clone())
    }

    fn arrived(&self, kind: PoolKind) -> &Generation {
        self.lane
            .generation(kind)
            .expect("a slice copies into a generation that arrived")
    }

    /// The last copy into `kind`'s next generation landed: take it, to go
    /// live.
    pub(super) fn take_landed(
        &mut self,
        kind: PoolKind,
        counters: &mut LightmapStreamCounters,
    ) -> Generation {
        counters.growing_pool_bytes[kind] = 0;
        self.changes[kind] = None;
        self.lane
            .take(kind)
            .expect("a generation that landed is on the lane")
    }

    /// A reset, or the model after a give-up, dropped `kind`'s generation
    /// before its swap: drop it off the frame thread, in the job still
    /// building it or when it comes back. While its creation is out, the
    /// pool's next creation waits for that reply.
    pub(super) fn drop_growth(&mut self, kind: PoolKind, counters: &mut LightmapStreamCounters) {
        counters.growing_pool_bytes[kind] = 0;
        self.changes[kind] = None;
        let hook = self.dropped_hook(kind);
        self.lane.drop_growth(kind, hook);
    }

    /// Drop `generation` on the upload thread's in-play lane, ahead of any
    /// creation queued after: a pool's next generation is created only once
    /// its last one is gone. The exception is a growing generation a mid-level
    /// reset dropped: a slice's job on the stream thread may hold a clone
    /// until the next landing discards it, so a growth asked for before then
    /// would briefly give the pool a third generation. No play path makes such
    /// a reset.
    pub(super) fn retire(&mut self, kind: PoolKind, generation: Generation) {
        let hook = self.dropped_hook(kind);
        self.lane.retire(generation, hook);
    }

    /// The test ledger's record of a generation dropped off the frame thread.
    fn dropped_hook(&self, kind: PoolKind) -> impl FnOnce() + Send + 'static {
        #[cfg(test)]
        let ledger = Arc::clone(&self.ledger);
        move || {
            #[cfg(test)]
            ledger.lock().unwrap().dropped(kind);
            let _ = kind;
        }
    }
}
