//! The level's SH write stream on the frame thread: sending requests to the
//! stream thread, landing their batches in order, and what each landing
//! makes true.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

#[cfg(test)]
use super::gpu::StagedUploads;
use super::gpu::{PayloadHold, ShStreamJob};
use super::install_journal::ComposeEffects;
use super::out_texels::OutTexels;
use super::requests::{InstallRequest, WordRequest};
use super::*;
use crate::render::GpuDevice;
use crate::render::stream_thread::StreamThread;
use crate::render::uploads::stream_landing::{LandingPolicy, StreamLanding};
use crate::render::uploads::{MarkSite, SliceBound, UploadQueue};

/// The most SH streaming lands in one play drain: staged bytes and copy
/// commands, at least one slice a drain. Against SH's 0.5 ms GPU share: on
/// the GTX 1660 Super a 4 MiB / 2,048-copy slice cost 1.4–1.9 ms of GPU
/// (`streaming-frame-bounds--sh-pool` Task 7), so a quarter of it, 1 MiB /
/// 512 copies, lands in about 0.35–0.48 ms. The base, and the size the
/// stream thread cuts slices to: the waiting budget raises a drain's bound
/// in proportion to its time budget (`waiting_budget.rs`). Provisional, the
/// owner's to change.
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
    /// the one running (here, with no lane): a growth's sizing.
    pub(super) fn run_ahead(&self, work: Box<dyn FnOnce() + Send>) {
        self.landing.run_ahead(work);
    }
}

impl ShResidencyState {
    /// Open this level's lane on the renderer's stream thread, once: its
    /// staging pool moves there.
    pub(in crate::render) fn attach_stream(&mut self, thread: &StreamThread) {
        self.open_lane(|| Some(thread.clone()));
    }

    fn open_lane(&mut self, thread: impl FnOnce() -> Option<StreamThread>) {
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
            self.open_lane(|| StreamThread::spawn(device.clone()).ok());
        }
    }

    /// Run `work` on the stream thread, in order with the requests sent
    /// before and after it (here when there is no lane).
    pub(super) fn hand_off_to_stream(&self, work: Box<dyn FnOnce() + Send>) {
        self.stream.landing.hand_off(work);
    }

    /// Drop `leftovers` on the stream thread (here when there is no lane).
    pub(super) fn discard_on_stream(&self, leftovers: impl Send + 'static) {
        self.stream.landing.discard(leftovers);
    }

    /// The landing bound: per drain, and each record's cap.
    pub(super) fn landing_bound(&self) -> SliceBound {
        self.stream.bound
    }

    /// A test's own landing bound, set before the lane opens.
    #[cfg(test)]
    pub(super) fn set_landing_bound(&mut self, bound: SliceBound) {
        assert!(
            !self.stream.landing.has_lane(),
            "the landing bound is set before the first drain"
        );
        self.stream.bound = bound;
        self.stream.landing = StreamLanding::new(None, bound, MarkSite::ShUploads);
    }

    /// When this level's batches land (tests and capture's synchronous path).
    pub(in crate::render) fn set_landing_policy(&mut self, policy: LandingPolicy) {
        self.stream.policy = policy;
    }

    /// Requests out, not yet landed.
    #[cfg(test)]
    pub(in crate::render) fn stream_out(&self) -> usize {
        self.stream.landing.out()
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

    /// `send_words` for a state with no GPU pools: the note alone, landed
    /// at once under the synchronous test policy.
    #[cfg(test)]
    pub(super) fn send_words_without_gpu(
        &mut self,
        references: &ProbeDepthTileReferences,
        request: WordRequest,
    ) -> Result<(), ShResidencyDrainError> {
        assert!(self.gpu.is_none(), "a GPU state sends through send_words");
        match self.word_note(references, request.is_empty()) {
            Some(note) => self.send_note(None, note),
            None => Ok(()),
        }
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

    /// Install payload bytes in the stream, from send until each drops on
    /// the stream thread: the stream payload row's figure.
    #[cfg(test)]
    pub(super) fn stream_payload_bytes(&self) -> u64 {
        self.stream.payload_row.reserved()
    }

    /// The lane's recycled staging bytes: allocated, held by no batch.
    #[cfg(test)]
    pub(super) fn stream_staging_free_bytes(&self) -> u64 {
        self.stream.landing.staging_free_bytes()
    }

    /// Install requests sent since the state was made.
    #[cfg(test)]
    pub(super) fn installs_sent(&self) -> u64 {
        self.stream.installs_sent
    }

    #[cfg(test)]
    pub(super) fn count_install_sent(&mut self) {
        self.stream.installs_sent += 1;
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

    /// Send a batch a test packed by hand.
    #[cfg(test)]
    pub(super) fn send_packed(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        uploads: StagedUploads,
        note: LandingNote,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::StreamSend);
        self.ensure_lane(device);
        let job = (!uploads.is_empty()).then(|| {
            Box::new(ShStreamJob::Packed(uploads))
                as Box<dyn crate::render::stream_thread::StreamJob>
        });
        let sent = self.request(job, note, Some(queue));
        self.meter.enter(resume);
        sent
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
    /// (`None`: a Settling drain, unbounded), then what each landed request
    /// makes true.
    pub(super) fn land_stream(
        &mut self,
        queue: &UploadQueue,
        bound: Option<SliceBound>,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::Submit);
        let policy = self.stream.policy;
        let landed = self.stream.landing.land_within(Some(queue), policy, bound);
        self.meter.enter(ShDrainPhase::StreamLand);
        let applied = self.apply_landed(landed);
        self.meter.enter(resume);
        applied
    }

    /// One drain's landing for a state with no GPU pools (model tests):
    /// its notes, at the policy's count.
    #[cfg(test)]
    pub(super) fn land_stream_without_gpu(&mut self) -> Result<(), ShResidencyDrainError> {
        assert!(self.gpu.is_none(), "a GPU state lands through its drain");
        let policy = self.stream.policy;
        let landed = self.stream.landing.land_within(None, policy, None);
        self.apply_landed(landed)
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
    pub(super) fn reset_stream(&mut self) {
        drop(self.stream.landing.reset());
        self.stream.out_texels.clear();
        self.stream.landed_installs.clear();
        self.stream.landed_promotions.clear();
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

    /// Fail the next build on this level's lane (tests: a failed build is
    /// fatal).
    #[cfg(test)]
    pub(super) fn send_failing_build(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
    ) -> Result<(), ShResidencyDrainError> {
        self.ensure_lane(device);
        self.request(
            Some(Box::new(ShStreamJob::Fail(
                "injected build failure".to_owned(),
            ))),
            LandingNote::Packed,
            Some(queue),
        )
    }

    /// Send a batch a test staged by hand; under the test default it lands
    /// before this returns.
    #[cfg(test)]
    pub(super) fn submit_test_uploads(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        uploads: StagedUploads,
    ) {
        self.send_packed(device, queue, uploads, LandingNote::Packed)
            .expect("a test batch lands");
    }

    /// Every staging buffer this level's SH writes have created, on the
    /// stream thread or (before its lane opens) the frame thread.
    #[cfg(test)]
    pub(super) fn sh_staging_created(&self) -> u64 {
        self.stream
            .landing
            .staging_counts()
            .map_or(0, |counts| counts.1)
            + self
                .gpu
                .as_ref()
                .map_or(0, StreamingGpuPools::frame_staging_created)
    }

    /// The ticket this level's next streamed job takes (tests).
    #[cfg(test)]
    pub(super) fn stream_next_ticket(&self) -> u64 {
        self.stream.landing.next_ticket().unwrap_or(0)
    }

    /// The landing queue's slice log (tests).
    #[cfg(test)]
    pub(super) fn stream_log(&self) -> &[crate::render::uploads::stream_landing::SliceLog] {
        &self.stream.landing.log
    }
}

fn stream_failed(
    failed: crate::render::uploads::stream_landing::StreamFailed,
) -> ShResidencyDrainError {
    ShResidencyDrainError::StreamFailed(failed.0)
}
