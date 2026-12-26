// The lightmap pools' lane on the renderer's stream thread: a drain asks for its batch, a later one lands it, and what each landing makes true.
// See: context/lib/rendering_pipeline.md §4 (Lightmap cell-block residency; Streaming frame bounds)

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use postretro_level_loader::{DrainBounds, LightmapLeft, PreparedLightmapBlock};
use postretro_memory::HostRow;
use postretro_render_cpu::lightmap_pool::{GrowthSlice, PairLandings, PerPool, PoolKind};

use super::execute::Executed;
use super::growth::GrowthLane;
use super::install_job::{GrowthJob, PlanJob, ShrinkJob, payload_bytes};
use super::textures::Generation;
use super::{DrainEffects, LightmapDrainPhase, LightmapResidencyDrainError, LightmapStreamState};
use crate::render::GpuDevice;
use crate::render::stream_thread::{LaneRank, PayloadHold, StreamJob, StreamThread};
use crate::render::uploads::stream_landing::{LandingPolicy, StreamFailed, StreamLanding};
use crate::render::uploads::{MarkSite, SliceBound, UploadQueue};

const SLICE_LABEL: &str = "Streamed Lightmap Drain";

/// A lightmap batch lands whole: a table entry and the texels it names share
/// a submission, so the lane never cuts one.
const WHOLE_BATCH: SliceBound = SliceBound {
    bytes: u64::MAX,
    copies: u32::MAX,
};

/// One request out, and what its landing makes true.
#[derive(Debug, Clone, Copy)]
struct Asked {
    /// The drain that asked. A play drain lands one drain's requests at most:
    /// those built so far, in order, the rest in later drains.
    drain: u64,
    /// The generation's controller that asked: one replaced since hears
    /// nothing of it.
    controller: u64,
    installs: u64,
    /// Each pool's repack copies, counted once they land.
    copies: PerPool<u64>,
    /// A held level's slice: the hold lasts until it lands.
    holds: bool,
    /// Copies into a pool's next generation, and nothing else.
    slice: Option<SizeSlice>,
}

/// One slice of a pool's size change.
#[derive(Debug, Clone, Copy)]
struct SizeSlice {
    kind: PoolKind,
    copied: Copied,
    /// The change's last: its landing makes the generation live.
    swap: bool,
}

#[derive(Debug, Clone, Copy)]
enum Copied {
    /// Whole live layers, into a growing generation.
    Layers(u32),
    /// Block halves, into a shrinking pool's next one.
    Blocks(u64),
}

/// The lane and the batches out on it.
pub(super) struct LightmapStream {
    landing: StreamLanding<Asked>,
    policy: LandingPolicy,
    /// Which pairs each plan batch out installs, for the outcomes.
    pub(super) pairs: PairLandings,
    /// Drains that asked for a batch, and controllers so far.
    drains: u64,
    controller: u64,
    payload_row: HostRow,
    /// Table write runs the stream thread's plan batches wrote, counted as
    /// each builds: contiguous entries merged into one buffer write.
    pub(super) table_runs: Arc<AtomicU64>,
}

impl Default for LightmapStream {
    fn default() -> Self {
        Self {
            landing: StreamLanding::new(None, WHOLE_BATCH, MarkSite::LightmapDrain),
            policy: LandingPolicy::BUILD_DEFAULT,
            pairs: PairLandings::default(),
            drains: 0,
            controller: 0,
            payload_row: HostRow::new("lightmap stream", "stream payloads"),
            table_runs: Arc::default(),
        }
    }
}

impl LightmapStream {
    /// Pairs placed whose batch is still out, and the batches out: each
    /// drain's requests, its plan and size-change slices, land together as one.
    pub(super) fn wait(&self) -> (u64, u64) {
        let mut pairs = 0;
        let mut batches = 0;
        let mut last_drain = None;
        for asked in self.landing.notes_out() {
            pairs += asked.installs;
            if last_drain != Some(asked.drain) {
                batches += 1;
                last_drain = Some(asked.drain);
            }
        }
        (pairs, batches)
    }

    /// A new controller's reset: the old one's batches still land, in order,
    /// and report nothing to it.
    pub(super) fn forget_controller(&mut self) {
        self.controller += 1;
        self.pairs.forget();
    }

    /// `kind`'s next generation was dropped: none of its copies out is
    /// submitted. A pool asks for its next generation only once its last one
    /// has landed and retired, so every copy out is the dropped one's.
    ///
    /// A copy job still queued or built on the stream thread keeps the dropped
    /// textures alive until the next landing discards it, which can be after
    /// the upload lane's own drop of them. A growth asked for before then
    /// would briefly give the pool a third generation. Only a mid-level reset
    /// drops a growth with copies out, and no play path makes one.
    pub(super) fn drop_growth(&mut self, kind: PoolKind) {
        self.landing
            .drop_where(|asked| asked.slice.is_some_and(|slice| slice.kind == kind));
    }

    /// While `awaited`, a size change's slices are built before any other
    /// load's requests.
    pub(super) fn raise_slices(&self, awaited: bool) {
        self.landing
            .raise_through(|_, asked| awaited && asked.slice.is_some());
    }

    fn ask(
        &mut self,
        job: Option<Box<dyn StreamJob>>,
        asked: Asked,
    ) -> Result<(), LightmapResidencyDrainError> {
        self.landing.request(job, asked).map_err(stream_failed)
    }
}

fn stream_failed(error: StreamFailed) -> LightmapResidencyDrainError {
    LightmapResidencyDrainError::Stream(error.0)
}

impl LightmapStreamState {
    /// Open this level's lane on the renderer's stream thread, once: its
    /// warmed staging moves there.
    pub(crate) fn attach_stream(&mut self, thread: &StreamThread, rank: &LaneRank) {
        if self.stream.landing.has_lane() {
            return;
        }
        let Some(staging) = self.staging.take() else {
            return;
        };
        let lane = thread.open_lane(
            staging,
            WHOLE_BATCH,
            SLICE_LABEL,
            HostRow::new("lightmap stream", "stream scratch"),
            rank,
        );
        self.stream.landing = StreamLanding::new(Some(lane), WHOLE_BATCH, MarkSite::LightmapDrain);
    }

    /// A state no renderer attached (unit tests) opens its own thread.
    fn ensure_lane(&mut self, device: &GpuDevice) {
        if cfg!(test)
            && !self.stream.landing.has_lane()
            && let Ok(thread) = StreamThread::spawn(device.clone())
        {
            self.attach_stream(&thread, &LaneRank::default());
        }
    }

    /// Close the lane with nothing out, so a test can attach its own thread.
    #[cfg(test)]
    pub(super) fn close_stream(&mut self, device: &GpuDevice) {
        assert!(!self.stream.landing.has_out());
        self.staging = Some(crate::render::StagingPool::new(device));
        self.stream.landing = StreamLanding::new(None, WHOLE_BATCH, MarkSite::LightmapDrain);
    }

    /// Batches landed so far.
    #[cfg(test)]
    pub(super) fn landed_batches(&self) -> usize {
        self.stream
            .landing
            .log
            .iter()
            .filter(|slice| slice.last)
            .count()
    }

    /// Copy commands the landings have submitted, growth layers included.
    #[cfg(test)]
    pub(super) fn landed_copies(&self) -> u64 {
        self.stream
            .landing
            .log
            .iter()
            .map(|slice| u64::from(slice.copies))
            .sum()
    }

    /// Whether any batch is out.
    #[cfg(test)]
    pub(super) fn stream_out(&self) -> bool {
        self.stream.landing.has_out()
    }

    /// Every request out, oldest first: whether it is a size change's slice,
    /// and whether the thread builds it before any other load's.
    #[cfg(test)]
    pub(crate) fn raised_requests(&self) -> Vec<(bool, bool)> {
        let out = self.stream.landing.raised_out();
        out.map(|(asked, raised)| (asked.slice.is_some(), raised))
            .collect()
    }

    /// The payload bytes the stream holds: sent, and not yet built.
    #[cfg(test)]
    pub(super) fn stream_payload_bytes(&self) -> u64 {
        self.stream.payload_row.reserved()
    }

    /// The row [`Self::stream_payload_bytes`] reads, to read after a drop.
    #[cfg(test)]
    pub(super) fn payload_row(&self) -> HostRow {
        self.stream.payload_row.clone()
    }

    /// Drop every batch out, its payloads and slices on the stream thread.
    /// For a level no later drain fills: the model keeps the places it gave.
    /// A replaced generation goes to the upload thread to drop, its work done
    /// or not, and so does one not yet live, with its lane, as when the level
    /// ends: only a drain would have released the one or taken in the other.
    /// Neither pool resizes from here on.
    /// Returns what a refused drain landed and no later one will report.
    pub(crate) fn drop_batches(&mut self) -> DrainEffects {
        self.stream.landing.reset();
        self.stream.pairs = PairLandings::default();
        self.resizes.decline();
        self.retire_replaced();
        self.growth = GrowthLane::new();
        for kind in PoolKind::ALL {
            self.model.release_retirement(kind);
            self.counters.retiring_pool_bytes[kind] = 0;
            self.counters.growing_pool_bytes[kind] = 0;
        }
        std::mem::take(&mut self.landed_effects)
    }

    pub(super) fn landing_policy(&self) -> LandingPolicy {
        self.stream.policy
    }

    /// When this level's batches land: capture's synchronous path, and tests.
    pub(crate) fn set_landing_policy(&mut self, policy: LandingPolicy) {
        self.stream.policy = policy;
    }

    /// Before a drain plans: land what the stream thread built, in request
    /// order. A play drain lands requests of one earlier drain at most, the
    /// landing rule and not a tuned limit; a lifted one, which draws no world
    /// frame, every ready one; one beside a running level that landed its own
    /// this frame, none.
    pub(super) fn land_stream(
        &mut self,
        queue: &UploadQueue,
        bounds: DrainBounds<LightmapLeft>,
    ) -> Result<(), LightmapResidencyDrainError> {
        let stream = &mut self.stream;
        let limit = match bounds {
            DrainBounds::Lifted => usize::MAX,
            DrainBounds::Left(left) if !left.lands => 0,
            DrainBounds::Play | DrainBounds::Left(_) => {
                stream.landing.front_group(|a, b| a.drain == b.drain)
            }
        };
        let landed = stream
            .landing
            .land_batches(Some(queue), stream.policy, limit)
            .map_err(stream_failed)?;
        self.end_phase(LightmapDrainPhase::Submit);
        self.drain_work.landed = !landed.is_empty();
        self.apply_landed(queue, landed);
        self.end_phase(LightmapDrainPhase::StreamLand);
        Ok(())
    }

    /// Land every batch out, waiting for its build: the synchronous path.
    fn land_stream_whole(
        &mut self,
        queue: &UploadQueue,
    ) -> Result<(), LightmapResidencyDrainError> {
        let landed = self
            .stream
            .landing
            .land_all(Some(queue))
            .map_err(stream_failed)?;
        self.apply_landed(queue, landed);
        Ok(())
    }

    /// What was just submitted is true from here on: its pairs are
    /// installed, a hold's slice is done, and a generation whose last copy
    /// landed goes live, the old one retiring behind that submission.
    /// Its copies count here, so a dropped request's never do.
    fn apply_landed(&mut self, queue: &UploadQueue, landed: Vec<Asked>) {
        for asked in landed {
            match asked.slice {
                Some(slice) => {
                    let kind = slice.kind;
                    match slice.copied {
                        Copied::Layers(layers) => {
                            self.counters.growth_layers_copied[kind] += u64::from(layers);
                        }
                        Copied::Blocks(copies) => {
                            self.counters.shrink_copy_commands[kind] += copies;
                        }
                    }
                    if slice.swap {
                        self.swap_generation(queue, kind);
                    }
                }
                None => self.stream.pairs.land(),
            }
            self.counters.installs += asked.installs;
            for kind in PoolKind::ALL {
                self.counters.repack_copy_commands[kind] += asked.copies[kind];
            }
            if asked.holds && asked.controller == self.stream.controller {
                self.model.slices_landed();
            }
        }
        for batch in self.stream.landing.take_landed_batches() {
            self.counters.stream_batches += 1;
            self.counters.stream_build_ns += batch.build_nanos;
        }
        self.counters.table_write_runs = self.stream.table_runs.load(Ordering::Relaxed);
    }

    /// The live textures, and across a shrink the block table that addresses
    /// them, change here together; `landed_effects` has the bind groups follow
    /// before the frame draws.
    fn swap_generation(&mut self, queue: &UploadQueue, kind: PoolKind) {
        let Generation { textures, table } = self.growth.take_landed(kind, &mut self.counters);
        let c = &mut self.counters;
        // Read first: landing ends the change.
        let swaps = match (&table, self.model.regrows(kind)) {
            (Some(_), _) => &mut c.shrinks,
            (None, true) => &mut c.regrows,
            (None, false) => &mut c.growths,
        };
        swaps[kind] += 1;
        self.model.generation_landed(kind);
        let table = table.map(|next| std::mem::replace(&mut self.table, next));
        self.landed_effects.table_replaced |= table.is_some();
        let generation = self.pools[kind]
            .as_mut()
            .expect("a pool that changed size has a generation");
        generation.replace(queue.raw(), textures, table);
        c.pool_layers[kind] = self.model.live_layers(kind);
        c.active_pool_bytes[kind] = generation.live.bytes();
        c.retiring_pool_bytes[kind] = generation.retiring_bytes();
        c.growth_transient_peak_bytes = c.growth_transient_peak_bytes.max(c.held_bytes());
        self.landed_effects.pool_replaced = true;
        self.landed_effects.meter_changed = true;
    }

    /// Ask the stream thread for the drain's plan: its moves, uploads and
    /// table writes as one request, then each size change's slice as its own.
    /// Uploaded pairs' payloads leave `ready`. Under the synchronous policy
    /// all of it lands before this returns. Nothing here can refuse the
    /// plan: an error is the stream's, and fatal. Returns what it asked for.
    pub(super) fn request_plan(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        ready: &mut Vec<PreparedLightmapBlock>,
        held: bool,
    ) -> Result<Executed, LightmapResidencyDrainError> {
        self.ensure_lane(device);
        let plan = self.model.plan();
        let slices: Vec<(PoolKind, GrowthSlice)> = PoolKind::ALL
            .into_iter()
            .filter_map(|kind| plan.pools[kind].growth_slice.map(|slice| (kind, slice)))
            .collect();
        let shrinks: Vec<_> = PoolKind::ALL
            .into_iter()
            .filter_map(|kind| Some((kind, plan.pools[kind].shrink_slice.as_ref()?)))
            .collect();
        let shrink_records = shrinks.iter().any(|(_, slice)| !slice.entries.is_empty());
        let copies = PerPool::from_fn(|kind| plan.pools[kind].copies.clone());
        let moves = PoolKind::ALL.iter().any(|&kind| !copies[kind].is_empty());
        let records = moves
            || !plan.uploads.is_empty()
            || !plan.table_writes.is_empty()
            || !plan.clears.is_empty();
        // A pair already resident installs with nothing to record, in its
        // turn like any other.
        let reports = !plan.installed.is_empty() || !plan.evicted.is_empty();
        let mut executed = Executed {
            asked: records || !slices.is_empty() || shrink_records,
            uploads: plan.uploads.len() as u64,
            table_writes: plan.table_writes.len() as u64,
            clears: plan.clears.len() as u64,
            install_bytes: 0,
        };
        if !executed.asked && !reports && shrinks.is_empty() {
            return Ok(executed);
        }
        self.stream.drains += 1;
        let asked = Asked {
            drain: self.stream.drains,
            controller: self.stream.controller,
            installs: 0,
            copies: PerPool::default(),
            holds: held,
            slice: None,
        };
        let mut held_slices = 0;
        if records || reports {
            let uploads: Vec<_> = plan
                .uploads
                .iter()
                .map(|&upload| {
                    let at = ready
                        .iter()
                        .position(|prepared| prepared.block == upload.block)
                        .expect("fail_mismatched_payloads failed every upload without a payload");
                    (upload, ready.swap_remove(at).payload)
                })
                .collect();
            let bytes: usize = uploads.iter().map(|(_, p)| payload_bytes(p)).sum();
            executed.install_bytes = bytes as u64;
            let asked = Asked {
                installs: uploads.len() as u64,
                copies: PerPool::from_fn(|kind| copies[kind].len() as u64),
                holds: held && moves,
                ..asked
            };
            held_slices += u32::from(asked.holds);
            self.stream.pairs.request(
                &plan.installed,
                plan.evicted.iter().map(|eviction| eviction.block),
            );
            let job = records.then(|| {
                Box::new(PlanJob {
                    format: self.format,
                    copies,
                    uploads,
                    payload_bytes: bytes,
                    table_writes: plan.table_writes.clone(),
                    clears: plan.clears.clone(),
                    runs: self.stream.table_runs.clone(),
                    live: PerPool::from_fn(|kind| {
                        self.pools[kind]
                            .as_ref()
                            .map(|generation| generation.live.clone())
                    }),
                    table: self.table.clone(),
                    _held: PayloadHold::new(&self.stream.payload_row, bytes as u64),
                }) as Box<dyn StreamJob>
            });
            self.stream.ask(job, asked)?;
        }
        for (kind, slice) in slices {
            let live = self.pools[kind]
                .as_ref()
                .expect("a pool that grows has a generation")
                .live
                .clone();
            let next = self.growth.slice_target(kind, slice);
            held_slices += u32::from(held);
            self.stream.ask(
                Some(Box::new(GrowthJob { slice, live, next })),
                Asked {
                    slice: Some(SizeSlice {
                        kind,
                        copied: Copied::Layers(slice.count),
                        swap: slice.swap,
                    }),
                    ..asked
                },
            )?;
        }
        for (kind, slice) in shrinks {
            let live = self.pools[kind]
                .as_ref()
                .expect("a pool that shrinks has a generation")
                .live
                .clone();
            let (next, next_table) = self.growth.shrink_target(kind);
            held_slices += u32::from(held);
            // A pool with no resident block swaps on a slice of nothing.
            let job = (!slice.entries.is_empty()).then(|| {
                Box::new(ShrinkJob {
                    format: self.format,
                    copies: slice.copies.clone(),
                    entries: slice.entries.clone(),
                    runs: self.stream.table_runs.clone(),
                    live,
                    next,
                    next_table,
                }) as Box<dyn StreamJob>
            });
            self.stream.ask(
                job,
                Asked {
                    slice: Some(SizeSlice {
                        kind,
                        copied: Copied::Blocks(slice.copies.len() as u64),
                        swap: slice.swap,
                    }),
                    ..asked
                },
            )?;
        }
        for _ in 0..held_slices {
            self.model.slices_requested();
        }
        if self.stream.policy == LandingPolicy::Synchronous {
            self.land_stream_whole(queue)?;
            self.model.report_landed_generations();
        }
        Ok(executed)
    }

    /// Staging buffers this level has created, the warmed ones included.
    #[cfg(any(test, feature = "dev-tools"))]
    pub(crate) fn staging_buffers_created(&self) -> u64 {
        self.stream
            .landing
            .staging_counts()
            .or_else(|| self.staging.as_ref().map(|pool| pool.counts()))
            .map_or(0, |(_, created, _)| created)
    }

    /// Drop pairs the drain turned away on the stream thread.
    pub(super) fn discard_pairs(&self, pairs: Vec<PreparedLightmapBlock>) {
        if !pairs.is_empty() {
            self.stream.landing.discard(pairs);
        }
    }
}
