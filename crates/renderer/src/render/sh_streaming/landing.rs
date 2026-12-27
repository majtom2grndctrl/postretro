//! The level's SH write stream on the frame thread: sending requests to the
//! stream thread, landing their batches in order, and what each landing
//! makes true.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use super::gpu::ShStreamJob;
use super::install_journal::ComposeEffects;
use super::out_texels::OutTexels;
use super::requests::{InstallRequest, WordRequest};
use super::*;
use crate::render::GpuDevice;
use crate::render::stream_thread::{LaneRank, PayloadHold, StreamThread};
use crate::render::uploads::stream_landing::{LandingBound, LandingPolicy, StreamLanding};
use crate::render::uploads::{MarkSite, SliceBound, UploadQueue};

#[cfg(test)]
mod test_hooks;

/// The most SH streaming lands in one play drain: staged bytes and copy
/// commands, at least one slice a drain. Against SH's 0.5 ms GPU share: on
/// the GTX 1660 Super a 4 MiB / 2,048-copy slice measured 1.4–1.9 ms of GPU,
/// so a quarter of it, 1 MiB / 512 copies, lands in about 0.35–0.48 ms. The
/// base, and the size the stream thread cuts slices to: the waiting budget
/// raises a drain's bound in proportion to its time budget
/// (`waiting_budget.rs`). Provisional, the owner's to change.
pub(in crate::render) const SH_LANDING_BOUND: SliceBound = SliceBound {
    bytes: 1024 * 1024,
    copies: 512,
};

/// Every SH slice's encoder label: trace reducers group the SH drain's GPU
/// work by it (`tools/playback_reduce`).
const SH_SLICE_LABEL: &str = "Streamed SH Upload Copies";

/// What a landed request makes true.
pub(super) enum LandingNote {
    /// A promotion and eviction pass or a victim round, numbered in request
    /// order; [`OutTexels`] holds the texels it writes. Each cluster it
    /// promotes, by placement serial, is sampleable once it lands.
    Words {
        serial: u64,
        promoted: Vec<(u32, u64)>,
    },
    /// An install: committed once its writes have landed.
    Install(InstallLanding),
    /// One request of a replacement clear (`session_clear.rs`): its texels
    /// are [`OutTexels`]' under `words_serial`, and its clear's last makes
    /// the pool clean.
    SessionClear {
        words_serial: u64,
        clear_serial: u64,
        last: bool,
    },
    /// One drain's growth slice (`growth/spread_walk.rs`): the dense slots
    /// and sparse rows it copies, counted where it lands. The last makes the
    /// growth's swap due in the drain it lands.
    GrowthSlice { last: bool, slots: u64, rows: u64 },
    /// One drain's moves of a shrink (`growth/clearing.rs`): its texels are
    /// [`OutTexels`]' under `serial`, and the affinity rows of the nodes it
    /// moved compose again from here.
    Move { serial: u64, rows: Vec<u32> },
    /// A batch a test packed by hand.
    #[cfg(test)]
    Packed,
}

/// An install's commit, waiting for its batch to land.
pub(super) struct InstallLanding {
    pub(super) cluster_id: u32,
    pub(super) serial: u64,
    pub(super) wrote_dense: bool,
    pub(super) sparse_sections: Vec<u32>,
    /// What compose reads of the install, applied at landing: until then no
    /// compose plan names its rows.
    pub(super) effects: ComposeEffects,
    /// Its decoded payload bytes, counted where it lands.
    pub(super) payload_bytes: u64,
    /// A canonical empty cluster: it writes nothing and waits on no compose.
    pub(super) empty: bool,
    /// The whole direct mover cells (layout plans) its placement marked
    /// written: a reset that drops the install before it lands hands them
    /// back, so the next cluster carrying their terms writes them.
    pub(super) whole_direct: Vec<usize>,
}

/// One level's SH stream: its lane's landing queue, and the texels a frame
/// may not write while a request writing them is out.
pub(super) struct ShStream {
    landing: StreamLanding<LandingNote>,
    policy: LandingPolicy,
    /// [`SH_LANDING_BOUND`] but in tests that set their own.
    bound: SliceBound,
    next_words_serial: u64,
    out_texels: OutTexels,
    /// Clusters whose install landed since the drain's outcome last took
    /// them.
    landed_installs: Vec<u32>,
    /// Clusters whose promotion landed since the drain's outcome last took
    /// them: sampleable now.
    landed_promotions: Vec<u32>,
    /// Install payload bytes sent and not yet dropped on the stream thread:
    /// the level's host row for them.
    payload_row: postretro_memory::HostRow,
    /// Install requests sent (tests: a refusal sends none).
    #[cfg(test)]
    installs_sent: u64,
}

impl Default for ShStream {
    fn default() -> Self {
        Self {
            landing: StreamLanding::new(None, SH_LANDING_BOUND, MarkSite::ShUploads),
            policy: LandingPolicy::BUILD_DEFAULT,
            bound: SH_LANDING_BOUND,
            next_words_serial: 0,
            out_texels: OutTexels::default(),
            landed_installs: Vec::new(),
            landed_promotions: Vec::new(),
            payload_row: postretro_memory::HostRow::new("sh streaming", "stream payloads"),
            #[cfg(test)]
            installs_sent: 0,
        }
    }
}

impl ShStream {
    /// When this level's batches land.
    pub(super) fn policy(&self) -> LandingPolicy {
        self.policy
    }

    /// Run `work` on the stream thread ahead of every queued build, after
    /// the one running (here, with no lane): a growth's sizing. A gone
    /// thread is fatal; the work never runs on the frame thread.
    pub(super) fn run_ahead(
        &mut self,
        work: Box<dyn FnOnce() + Send>,
    ) -> Result<(), ShResidencyDrainError> {
        self.landing.run_ahead(work).map_err(stream_failed)
    }

    /// While `awaited`, the open size change's requests are built before any
    /// other load's, and those up to the one numbered `waits_on` with them.
    pub(super) fn raise_step(&self, awaited: bool, waits_on: u64) {
        self.landing.raise_through(|number, note| {
            let copies = matches!(
                note,
                LandingNote::GrowthSlice { .. } | LandingNote::Move { .. }
            );
            awaited && (copies || number <= waits_on)
        });
    }

    /// Requests sent so far: the number the latest carries.
    pub(super) fn requested(&self) -> u64 {
        self.landing.requested()
    }

    /// A cluster turned sampleable since the drain's outcome last said so.
    pub(super) fn promotion_landed(&self) -> bool {
        !self.landed_promotions.is_empty()
    }

    /// Every request up to the one numbered `request` has landed, or a
    /// reset dropped it.
    pub(super) fn settled_through(&self, request: u64) -> bool {
        self.landing.settled_through(request)
    }
}

impl ShResidencyState {
    /// Open this level's lane on the renderer's stream thread, once: its
    /// staging pool moves there.
    pub(in crate::render) fn attach_stream(&mut self, thread: &StreamThread, rank: &LaneRank) {
        self.open_lane(|| Some(thread.clone()), rank);
    }

    fn open_lane(&mut self, thread: impl FnOnce() -> Option<StreamThread>, rank: &LaneRank) {
        if self.stream.landing.has_lane() {
            return;
        }
        let Some(pools) = self.gpu.as_mut() else {
            return;
        };
        let Some(thread) = thread() else {
            return;
        };
        let Some(pool) = pools.take_staging() else {
            return;
        };
        let bound = self.stream.bound;
        let lane = thread.open_lane(
            pool,
            bound,
            SH_SLICE_LABEL,
            postretro_memory::HostRow::new("sh streaming", "stream scratch"),
            rank,
        );
        // Nothing out yet: every request so far had nothing to build.
        let policy = self.stream.policy;
        let payload_row = self.stream.payload_row.clone();
        let landed_installs = std::mem::take(&mut self.stream.landed_installs);
        let landed_promotions = std::mem::take(&mut self.stream.landed_promotions);
        #[cfg(test)]
        let installs_sent = self.stream.installs_sent;
        self.stream = ShStream {
            landing: StreamLanding::new(Some(lane), bound, MarkSite::ShUploads),
            policy,
            bound,
            landed_installs,
            landed_promotions,
            payload_row,
            #[cfg(test)]
            installs_sent,
            ..ShStream::default()
        };
    }

    /// A state no renderer attached (unit tests) opens its own thread.
    fn ensure_lane(&mut self, device: &GpuDevice) {
        if cfg!(test) {
            self.open_lane(
                || StreamThread::spawn(device.clone()).ok(),
                &LaneRank::default(),
            );
        }
    }

    /// Run `work` on the stream thread, in order with the requests sent
    /// before and after it (here when there is no lane). A gone thread is
    /// fatal; the work never runs on the frame thread.
    pub(super) fn hand_off_to_stream(
        &mut self,
        work: Box<dyn FnOnce() + Send>,
    ) -> Result<(), ShResidencyDrainError> {
        self.stream.landing.hand_off(work).map_err(stream_failed)
    }

    /// Drop `leftovers` on the stream thread (here when there is no lane).
    pub(super) fn discard_on_stream(&self, leftovers: impl Send + 'static) {
        self.stream.landing.discard(leftovers);
    }

    /// The landing bound: per drain, and each record's cap.
    pub(super) fn landing_bound(&self) -> SliceBound {
        self.stream.bound
    }

    /// When this level's batches land (tests and capture's synchronous path).
    pub(in crate::render) fn set_landing_policy(&mut self, policy: LandingPolicy) {
        self.stream.policy = policy;
    }

    /// The lane's staging buffers created so far.
    #[cfg(feature = "dev-tools")]
    pub(in crate::render) fn stream_staging_created(&self) -> Option<u64> {
        self.stream.landing.staging_counts().map(|counts| counts.1)
    }

    /// The stream thread's build time on this level's lane so far, a running
    /// build's included; zero before the lane opens.
    #[cfg(feature = "dev-tools")]
    pub(in crate::render) fn stream_busy_nanos(&self) -> u64 {
        self.stream.landing.build_busy_nanos().unwrap_or(0)
    }

    /// Some request has not landed.
    pub(super) fn stream_has_out(&self) -> bool {
        self.stream.landing.has_out()
    }

    /// Send a promotion and eviction pass's (or a victim round's) request.
    /// `references` is the load's tile-reference table: on a level with no
    /// tile, no reference can change, so no frame rewrite needs the texels
    /// the request writes.
    pub(super) fn send_words(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        mover_channel: &crate::render::mover_channel::MoverChannelResources,
        references: &ProbeDepthTileReferences,
        request: WordRequest,
    ) -> Result<(), ShResidencyDrainError> {
        let Some(note) = self.word_note(references, request.is_empty()) else {
            return Ok(());
        };
        self.send_word_job(device, queue, mover_channel, request, note)
    }

    /// Send a word request's job with `note`: built on the stream thread
    /// from the values it captured.
    pub(super) fn send_word_job(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        mover_channel: &crate::render::mover_channel::MoverChannelResources,
        request: WordRequest,
        note: LandingNote,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::StreamSend);
        if self.gpu.is_some() {
            self.ensure_lane(device);
        }
        let record_cap = self.stream.bound;
        // A promotion that changed no word writes nothing, but its note still
        // lands behind every earlier request.
        let job = match self.gpu.as_ref() {
            Some(pools) if !request.is_empty() => Some(Box::new(ShStreamJob::Words {
                request,
                targets: pools.stream_targets(mover_channel, self.grid_dimensions),
                record_cap,
            })
                as Box<dyn crate::render::stream_thread::StreamJob>),
            _ => None,
        };
        let sent = self.request(job, note, Some(queue));
        self.meter.enter(resume);
        sent
    }

    /// Number a request that writes moment texels, and note its probes'
    /// words before it (`priors`), for a mover's rewrite while it is out: on
    /// a level with no depth tile no reference can change, so it notes none.
    pub(super) fn note_texel_request(
        &mut self,
        references: &ProbeDepthTileReferences,
        priors: Vec<(u32, u32)>,
    ) -> u64 {
        let serial = self.stream.next_words_serial;
        self.stream.next_words_serial += 1;
        let texel_priors = if references.tile_count() > 0 {
            priors
        } else {
            Vec::new()
        };
        self.stream.out_texels.sent(serial, texel_priors);
        serial
    }

    /// The note a word request lands with: the promotions it makes true and
    /// the words its texels held before it. `None` when it carries neither
    /// a write nor a promotion.
    fn word_note(
        &mut self,
        references: &ProbeDepthTileReferences,
        writes_nothing: bool,
    ) -> Option<LandingNote> {
        let super::word_changes::SentWords { promoted, priors } = self.word_changes.take_sent();
        if writes_nothing && promoted.is_empty() {
            return None;
        }
        let serial = self.note_texel_request(references, priors);
        Some(LandingNote::Words { serial, promoted })
    }

    /// Send a placed install's request: its payload moves to the stream
    /// thread, which parses, packs and stages it, and drops it there.
    pub(super) fn send_install_request(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        mover_channel: &crate::render::mover_channel::MoverChannelResources,
        request: InstallRequest,
        landing: InstallLanding,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::StreamSend);
        self.ensure_lane(device);
        let targets = match self.gpu.as_ref() {
            Some(pools) => pools.install_targets(mover_channel, self.grid_dimensions),
            None => Err(ShResidencyDrainError::GpuCapacity {
                reason: "an install request was sent with no GPU pools",
            }),
        };
        let sent = targets.and_then(|targets| {
            let held = PayloadHold::new(&self.stream.payload_row, request.chunk.bytes.len() as u64);
            let job = Box::new(ShStreamJob::Install {
                request,
                targets,
                record_cap: self.stream.bound,
                held,
            }) as Box<dyn crate::render::stream_thread::StreamJob>;
            #[cfg(test)]
            self.count_install_sent();
            self.request(Some(job), LandingNote::Install(landing), Some(queue))
        });
        self.meter.enter(resume);
        sent
    }

    /// Clusters whose install landed since the last call: the drain's
    /// `installed`.
    pub(super) fn take_landed_installs(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.stream.landed_installs)
    }

    /// Clusters whose promotion landed since the last call: the drain's
    /// `sampleable`.
    pub(super) fn take_landed_promotions(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.stream.landed_promotions)
    }

    /// Send `job` as one request, landing in order with every other.
    pub(super) fn send_stream_job(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        job: Box<dyn crate::render::stream_thread::StreamJob>,
        note: LandingNote,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::StreamSend);
        self.ensure_lane(device);
        let sent = self.request(Some(job), note, Some(queue));
        self.meter.enter(resume);
        sent
    }

    /// A request with nothing to build (a state without GPU pools, or an
    /// install that wrote nothing): it lands in its turn.
    pub(super) fn send_note(
        &mut self,
        queue: Option<&UploadQueue>,
        note: LandingNote,
    ) -> Result<(), ShResidencyDrainError> {
        self.request(None, note, queue)
    }

    fn request(
        &mut self,
        job: Option<Box<dyn crate::render::stream_thread::StreamJob>>,
        note: LandingNote,
        queue: Option<&UploadQueue>,
    ) -> Result<(), ShResidencyDrainError> {
        self.stream
            .landing
            .request(job, note)
            .map_err(stream_failed)?;
        if self.stream.policy == LandingPolicy::Synchronous {
            return self.flush_stream_with(queue);
        }
        Ok(())
    }

    /// The drain's landing: built slices in request order, under `bound`
    /// (`None`: a lifted drain, unbounded), then what each landed request
    /// makes true.
    pub(super) fn land_stream(
        &mut self,
        queue: &UploadQueue,
        bound: Option<LandingBound>,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::Submit);
        let policy = self.stream.policy;
        let landed = self.stream.landing.land_within(Some(queue), policy, bound);
        self.meter.enter(ShDrainPhase::StreamLand);
        let applied = self.apply_landed(landed);
        self.meter.enter(resume);
        applied
    }

    fn flush_stream_with(
        &mut self,
        queue: Option<&UploadQueue>,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::Submit);
        let landed = self.stream.landing.land_all(queue);
        self.meter.enter(ShDrainPhase::StreamLand);
        let applied = self.apply_landed(landed);
        self.meter.enter(resume);
        applied
    }

    /// Drop every request out, as a generation reset does: none of it lands.
    /// Each sampled word a dropped request changed goes back to the word the
    /// GPU holds, its prior from the oldest such request, so a texel written
    /// from the mirror (a mover's rewrite, a clear's prior) never names a
    /// word the GPU never got. Returns the whole direct mover cells the
    /// dropped installs had marked written, for the channel to take back.
    pub(super) fn reset_stream(&mut self) -> Vec<usize> {
        let dropped = self.stream.landing.reset();
        for (probe, word) in self.stream.out_texels.take_gpu_words() {
            if let Some(sampled) = self.sampled_words.get_mut(probe as usize) {
                *sampled = word;
            }
        }
        self.stream.landed_installs.clear();
        self.stream.landed_promotions.clear();
        dropped
            .into_iter()
            .flat_map(|note| match note {
                LandingNote::Install(install) => install.whole_direct,
                _ => Vec::new(),
            })
            .collect()
    }

    /// The frame writes a probe's texel now: if a request out writes it
    /// too, with the reference it captured, write it again when the newest
    /// such request lands. Returns the word the GPU holds for it until then
    /// (the oldest such request's prior), `None` with no request out writing
    /// it: the frame's texel writes that word, so no word reaches the GPU
    /// ahead of its batch.
    pub(super) fn rewrite_texel_after_stream(&mut self, probe: u32) -> Option<u32> {
        self.stream.out_texels.frame_wrote(probe)
    }

    fn apply_landed(
        &mut self,
        landed: Result<Vec<LandingNote>, crate::render::uploads::stream_landing::StreamFailed>,
    ) -> Result<(), ShResidencyDrainError> {
        for batch in self.stream.landing.take_landed_batches() {
            self.meter.count_landed(batch);
        }
        self.meter
            .count_slices(self.stream.landing.take_landed_slices());
        if let Some(scratch) = self.stream.landing.take_returned_scratch()
            && let Some(pools) = self.gpu.as_mut()
        {
            pools.keep_upload_scratch(scratch);
        }
        for note in landed.map_err(stream_failed)? {
            match note {
                LandingNote::Words { serial, promoted } => {
                    self.stream
                        .out_texels
                        .landed(serial, &mut self.pending_depth_tile_texels);
                    self.land_promotions(promoted);
                }
                LandingNote::Install(install) => self.land_install(install)?,
                LandingNote::SessionClear {
                    words_serial,
                    clear_serial,
                    last,
                } => {
                    self.stream
                        .out_texels
                        .landed(words_serial, &mut self.pending_depth_tile_texels);
                    self.land_session_clear(clear_serial, last);
                }
                LandingNote::GrowthSlice { last, slots, rows } => {
                    self.meter.count_growth_copies(slots, rows);
                    self.growth.slice_landed(last);
                }
                LandingNote::Move { serial, rows } => {
                    self.stream
                        .out_texels
                        .landed(serial, &mut self.pending_depth_tile_texels);
                    self.land_move(rows);
                }
                #[cfg(test)]
                LandingNote::Packed => {}
            }
        }
        Ok(())
    }

    /// A promotion request landed: each cluster it promoted is sampleable,
    /// unless it left since (a placement serial names which install).
    fn land_promotions(&mut self, promoted: Vec<(u32, u64)>) {
        for (cluster_id, serial) in promoted {
            if self
                .installed
                .get(&cluster_id)
                .is_some_and(|installed| installed.serial == serial)
                && self.sampleable.insert(cluster_id)
            {
                self.stream.landed_promotions.push(cluster_id);
            }
        }
    }

    /// The install's batch has landed: it is installed now and enters
    /// compose. Its row references, resident rows and dirty marks apply here,
    /// and its compose epochs count from here.
    fn land_install(&mut self, install: InstallLanding) -> Result<(), ShResidencyDrainError> {
        let InstallLanding {
            cluster_id,
            serial,
            wrote_dense,
            sparse_sections,
            effects,
            payload_bytes,
            empty,
            whole_direct: _,
        } = install;
        let waiting = self
            .installed
            .get(&cluster_id)
            .is_some_and(|installed| installed.serial == serial && !installed.landed);
        if !waiting {
            // Reset before its writes landed: nothing else drops a placed
            // install.
            return Ok(());
        }
        let (required_indirect, required_direct) = if empty {
            // It shares nothing, so it waits on no other install's compose.
            (self.indirect_compose_epoch, self.direct_compose_epoch)
        } else {
            let (written_indirect, written_direct) = required_compose_epochs(
                self.indirect_compose_epoch,
                self.direct_compose_epoch,
                self.direct_compose_required,
                wrote_dense,
                sparse_sections,
            )?;
            let (pending_indirect, pending_direct) = self.highest_pending_epochs();
            (
                written_indirect.max(pending_indirect),
                written_direct.max(pending_direct),
            )
        };
        self.apply_compose_effects(effects)?;
        let installed = self
            .installed
            .get_mut(&cluster_id)
            .expect("checked installed above");
        installed.required_indirect_epoch = required_indirect;
        installed.required_direct_epoch = required_direct;
        installed.landed = true;
        self.pending_promotion.insert(cluster_id);
        self.stream.landed_installs.push(cluster_id);
        self.meter.count_install(payload_bytes);
        Ok(())
    }
}

fn stream_failed(
    failed: crate::render::uploads::stream_landing::StreamFailed,
) -> ShResidencyDrainError {
    ShResidencyDrainError::StreamFailed(failed.0)
}
