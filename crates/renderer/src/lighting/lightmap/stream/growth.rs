// A lightmap pool's next generation, through the renderer's shared growth lane (`render/growth_lane.rs`): its textures created on the upload thread's in-play lane, the layers no slice copies zeroed a bounded count a job, held there until its swap, and dropped off the frame thread whenever it leaves.
// See: context/lib/rendering_pipeline.md §4 (Bounded lightmap pool)

use postretro_level_loader::{DrainBounds, LightmapLeft};
use postretro_memory::Claim;
use postretro_render_cpu::lightmap_pool::{
    GrowthSlice, LightmapPoolModel, PerPool, PoolGrowth, PoolKind,
};
use postretro_render_cpu::streaming_gpu_limits::streaming_gpu_limits;

use super::super::pool::PoolFormat;
use super::counters::LightmapStreamCounters;
use super::textures::PoolTextures;
#[cfg(test)]
pub(super) use crate::render::growth_lane::GROWTH_RETRIES;
use crate::render::growth_lane::{self, Advance, GrowthSpec, Received};
use crate::render::queue_writes::QueueWrites;
use crate::render::{GpuDevice, UploadError, UploadSubmitter};

#[cfg(test)]
pub(super) use super::growth_ledger::{CreationHold, GenerationEvent, GrowthLedger};

/// What a lightmap pool's growth creates: the pool's textures at the grown
/// layer count, the grown layers and the spare zeroed.
pub(super) struct LightmapGrowth {
    kind: PoolKind,
    growth: PoolGrowth,
    format: PoolFormat,
    #[cfg(test)]
    ledger: std::sync::Arc<std::sync::Mutex<GrowthLedger>>,
}

impl GrowthSpec for LightmapGrowth {
    type Generation = PoolTextures;
    type Zeroing = PoolTextures;

    fn describe(&self) -> String {
        format!("the {} pool's", self.kind.name())
    }

    fn create(&self, device: &GpuDevice) -> Result<PoolTextures, UploadError> {
        Ok(PoolTextures::new(
            device,
            self.kind,
            self.format,
            self.growth.to_layers + 1,
        ))
    }

    fn zeroing(&self, textures: &PoolTextures) -> PoolTextures {
        textures.clone()
    }

    /// Layers no slice copies: the grown ones and the spare.
    fn units(&self, _: &PoolTextures) -> usize {
        (self.growth.to_layers + 1 - self.growth.from_layers) as usize
    }

    /// At most [`growth_layers_per_drain`](postretro_render_cpu::streaming_gpu_limits::StreamingGpuLimits::growth_layers_per_drain)
    /// layers a job.
    fn zero(&self, textures: &PoolTextures, first: usize, writes: &dyn QueueWrites) -> usize {
        let left = self.units(textures) - first;
        let count = (streaming_gpu_limits().growth_layers_per_drain as usize).min(left);
        textures.zero_layers(self.growth.from_layers + first as u32, count as u32, writes);
        count
    }

    #[cfg(test)]
    fn created(&self, _id: u64, _textures: &PoolTextures) {
        self.ledger.lock().unwrap().created(self.kind);
    }

    #[cfg(test)]
    fn zeroed(&self, id: u64, _: &PoolTextures, first: usize, count: usize) {
        self.ledger.lock().unwrap().zeroed(
            id,
            self.kind,
            self.growth,
            self.growth.from_layers + first as u32,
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
    /// Each pool's growth in flight, as the model asked it.
    growths: PerPool<Option<PoolGrowth>>,
    /// Layers the drain's jobs zero, and those it may ask for still: a load
    /// beside the running level gets what that level's drain left.
    asked: PerPool<u32>,
    left: PerPool<u32>,
    #[cfg(test)]
    pub(super) ledger: std::sync::Arc<std::sync::Mutex<GrowthLedger>>,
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
            growths: PerPool::default(),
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
        growth: PoolGrowth,
        format: PoolFormat,
        claim: Claim,
        device: &GpuDevice,
        queue: &wgpu::Queue,
    ) {
        self.growths[kind] = Some(growth);
        let spec = LightmapGrowth {
            kind,
            growth,
            format,
            #[cfg(test)]
            ledger: std::sync::Arc::clone(&self.ledger),
        };
        self.lane.request(kind, spec, claim, device, queue);
        self.advance(kind);
    }

    /// Before a drain plans: take the upload thread's replies, offer each
    /// generation the model once it is whole, and queue its next job. A
    /// growth whose jobs failed past their retries is given up instead. A
    /// job zeroes a whole slice of layers, so one goes only where `bounds`
    /// leave a slice. Never waits.
    pub(super) fn poll(
        &mut self,
        model: &mut LightmapPoolModel,
        counters: &mut LightmapStreamCounters,
        bounds: DrainBounds<LightmapLeft>,
    ) {
        self.asked = PerPool::default();
        self.left = match bounds {
            DrainBounds::Left(left) => left.growth_layers,
            DrainBounds::Play | DrainBounds::Lifted => PerPool::both(u32::MAX),
        };
        let received = self.lane.receive_all();
        self.count(received, counters);
        for kind in PoolKind::ALL {
            let Some(growth) = self.growths[kind] else {
                continue;
            };
            debug_assert_eq!(model.growing(kind), Some(growth));
            match self.advance(kind) {
                Advance::Abandoned {
                    failures,
                    first: true,
                } => {
                    model.abandon_generation(kind);
                    log::warn!(
                        "[Renderer] Streamed lightmap: the {} pool's growth from {} to {} layers \
                         is abandoned after {failures} failed jobs; the pool stays at its live \
                         layers, and its waiting blocks stay missing, until fewer blocks are \
                         wanted",
                        kind.name(),
                        growth.from_layers,
                        growth.to_layers,
                    );
                }
                Advance::Whole { first: true } => model.generation_arrived(kind),
                _ => {}
            }
        }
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
                    if let Some(textures) = self.lane.generation(kind) {
                        counters.growing_pool_bytes[kind] = textures.bytes();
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
        let next = self
            .lane
            .generation(kind)
            .expect("a slice copies into a generation that arrived");
        debug_assert_eq!(next.array_layers(), slice.growth.to_layers + 1);
        #[cfg(test)]
        {
            let id = self.lane.growth_id(kind);
            let mut ledger = self.ledger.lock().unwrap();
            ledger.copied(id.expect("a slice of a growth"), slice);
        }
        next.clone()
    }

    /// `kind`'s last live layer landed in its growing generation: take it, to
    /// go live.
    pub(super) fn take_landed(
        &mut self,
        kind: PoolKind,
        counters: &mut LightmapStreamCounters,
    ) -> PoolTextures {
        counters.growing_pool_bytes[kind] = 0;
        self.growths[kind] = None;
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
        self.growths[kind] = None;
        let hook = self.dropped_hook(kind);
        self.lane.drop_growth(kind, hook);
    }

    /// Drop `textures` on the upload thread's in-play lane, ahead of any
    /// creation queued after: a pool's next generation is created only once
    /// its last one is gone. The exception is a growing generation a mid-level
    /// reset dropped: a slice's job on the stream thread may hold a clone
    /// until the next landing discards it, so a growth asked for before then
    /// would briefly give the pool a third generation. No play path makes such
    /// a reset.
    pub(super) fn retire(&mut self, kind: PoolKind, textures: PoolTextures) {
        let hook = self.dropped_hook(kind);
        self.lane.retire(textures, hook);
    }

    /// The test ledger's record of a generation dropped off the frame thread.
    fn dropped_hook(&self, kind: PoolKind) -> impl FnOnce() + Send + 'static {
        #[cfg(test)]
        let ledger = std::sync::Arc::clone(&self.ledger);
        move || {
            #[cfg(test)]
            ledger.lock().unwrap().dropped(kind);
            let _ = kind;
        }
    }
}
