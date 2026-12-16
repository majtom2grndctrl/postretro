//! The level's SH write stream on the frame thread: sending requests to the
//! stream thread, landing their batches in order, and what each landing
//! makes true.
//! See: context/lib/rendering_pipeline.md §4 (Cluster SH residency, Streaming frame bounds)

use super::gpu::{ShStreamJob, StagedUploads};
use super::requests::WordRequest;
use super::*;
use crate::render::GpuDevice;
use crate::render::stream_thread::StreamThread;
use crate::render::uploads::stream_landing::{LandingPolicy, StreamLanding};
use crate::render::uploads::{MarkSite, SliceBound, UploadQueue};

/// The most SH streaming lands in one play drain: staged bytes and copy
/// commands, at least one slice a drain. Provisional; Task 7 of
/// `streaming-frame-bounds--sh-pool` sets it within SH's GPU share.
pub(in crate::render) const SH_LANDING_BOUND: SliceBound = SliceBound {
    bytes: 4 * 1024 * 1024,
    copies: 2048,
};

/// Every SH slice's encoder label: trace reducers group the SH drain's GPU
/// work by it (`tools/playback_reduce`).
const SH_SLICE_LABEL: &str = "Streamed SH Upload Copies";

/// What a landed request makes true.
pub(super) enum LandingNote {
    /// A promotion and eviction pass or a victim round, numbered in request
    /// order: the probes whose moment texels it writes.
    Words { serial: u64, texel_probes: Vec<u32> },
    /// An install: committed once its writes have landed.
    Install(InstallLanding),
    /// A session clear's staged part.
    Clear,
}

/// An install's commit, waiting for its batch to land.
pub(super) struct InstallLanding {
    pub(super) cluster_id: u32,
    pub(super) serial: u64,
    pub(super) wrote_dense: bool,
    pub(super) sparse_sections: Vec<u32>,
    /// Every dirty mark the install made: marked again at landing, so the
    /// compose after it covers what it wrote.
    pub(super) dirty: Vec<(RowSet, u32)>,
    pub(super) dirty_keys: Vec<(u32, u32)>,
}

/// One level's SH stream: its lane's landing queue, and the texels a frame
/// may not write while a request writing them is out.
pub(super) struct ShStream {
    landing: StreamLanding<LandingNote>,
    policy: LandingPolicy,
    /// [`SH_LANDING_BOUND`] but in tests that set their own.
    bound: SliceBound,
    next_words_serial: u64,
    /// Each probe's newest out request writing its moment texel.
    out_texels: BTreeMap<u32, u64>,
    /// Texels the frame wrote while a request writing them was out: queued
    /// again when it lands, so its older reference does not stay.
    rewrite_at_landing: BTreeSet<u32>,
}

impl Default for ShStream {
    fn default() -> Self {
        Self {
            landing: StreamLanding::new(None, SH_LANDING_BOUND, MarkSite::ShUploads),
            policy: LandingPolicy::BUILD_DEFAULT,
            bound: SH_LANDING_BOUND,
            next_words_serial: 0,
            out_texels: BTreeMap::new(),
            rewrite_at_landing: BTreeSet::new(),
        }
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
        let lane = thread.open_lane(pool, bound, SH_SLICE_LABEL);
        // Nothing out yet: every request so far had nothing to build.
        let policy = self.stream.policy;
        self.stream = ShStream {
            landing: StreamLanding::new(Some(lane), bound, MarkSite::ShUploads),
            policy,
            bound,
            ..ShStream::default()
        };
    }

    /// A state no renderer attached (unit tests) opens its own thread.
    fn ensure_lane(&mut self, device: &GpuDevice) {
        if cfg!(test) {
            self.open_lane(|| StreamThread::spawn(device.clone()).ok());
        }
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

    /// Send a promotion and eviction pass's (or a victim round's) request.
    pub(super) fn send_words(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        mover_channel: &crate::render::mover_channel::MoverChannelResources,
        request: WordRequest,
    ) -> Result<(), ShResidencyDrainError> {
        if request.is_empty() {
            return Ok(());
        }
        let serial = self.stream.next_words_serial;
        self.stream.next_words_serial += 1;
        let texel_probes = request.texel_probes();
        for &probe in &texel_probes {
            self.stream.out_texels.insert(probe, serial);
        }
        let note = LandingNote::Words {
            serial,
            texel_probes,
        };
        if self.gpu.is_some() {
            self.ensure_lane(device);
        }
        let job = match self.gpu.as_ref() {
            Some(pools) => Some(Box::new(ShStreamJob::Words {
                request,
                targets: pools.stream_targets(mover_channel, self.grid_dimensions),
            })
                as Box<dyn crate::render::stream_thread::StreamJob>),
            None => None,
        };
        self.request(job, note, Some(queue))
    }

    /// Send a batch the frame thread packed.
    pub(super) fn send_packed(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        uploads: StagedUploads,
        note: LandingNote,
    ) -> Result<(), ShResidencyDrainError> {
        self.ensure_lane(device);
        let job = (!uploads.is_empty()).then(|| {
            Box::new(ShStreamJob::Packed(uploads))
                as Box<dyn crate::render::stream_thread::StreamJob>
        });
        self.request(job, note, Some(queue))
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

    /// The drain's landing: built slices in request order, under the landing
    /// bound unless `settling`, then what each landed request makes true.
    pub(super) fn land_stream(
        &mut self,
        queue: &UploadQueue,
        settling: bool,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::Submit);
        let policy = self.stream.policy;
        let landed = self.stream.landing.land(Some(queue), policy, settling);
        self.meter.enter(resume);
        self.apply_landed(landed)
    }

    /// Land every request out, waiting on the stream thread: an SH or
    /// mover-channel growth copies the live pools on the queue, so every
    /// write to them lands first. The one production wait (interim, until
    /// growth lands in slices).
    pub(super) fn flush_stream(
        &mut self,
        queue: &UploadQueue,
    ) -> Result<(), ShResidencyDrainError> {
        self.flush_stream_with(Some(queue))
    }

    fn flush_stream_with(
        &mut self,
        queue: Option<&UploadQueue>,
    ) -> Result<(), ShResidencyDrainError> {
        let resume = self.meter.enter(ShDrainPhase::Submit);
        let landed = self.stream.landing.land_all(queue);
        self.meter.enter(resume);
        self.apply_landed(landed)
    }

    /// Drop every request out, as a generation reset does: none of it lands.
    pub(super) fn reset_stream(&mut self) {
        drop(self.stream.landing.reset());
        self.stream.out_texels.clear();
        self.stream.rewrite_at_landing.clear();
    }

    /// The frame writes a probe's texel now: if a request out writes it
    /// too, with the reference it captured, write it again when that lands.
    pub(super) fn rewrite_texel_after_stream(&mut self, probe: u32) {
        if self.stream.out_texels.contains_key(&probe) {
            self.stream.rewrite_at_landing.insert(probe);
        }
    }

    fn apply_landed(
        &mut self,
        landed: Result<Vec<LandingNote>, crate::render::uploads::stream_landing::StreamFailed>,
    ) -> Result<(), ShResidencyDrainError> {
        for batch in self.stream.landing.take_landed_batches() {
            self.meter.count_landed(batch);
        }
        if let Some(scratch) = self.stream.landing.take_returned_scratch()
            && let Some(pools) = self.gpu.as_mut()
        {
            pools.keep_upload_scratch(scratch);
        }
        for note in landed.map_err(stream_failed)? {
            match note {
                LandingNote::Words {
                    serial,
                    texel_probes,
                } => {
                    for probe in texel_probes {
                        if self.stream.out_texels.get(&probe) == Some(&serial) {
                            self.stream.out_texels.remove(&probe);
                            if self.stream.rewrite_at_landing.remove(&probe) {
                                self.pending_depth_tile_texels.insert(probe);
                            }
                        }
                    }
                }
                LandingNote::Install(install) => self.land_install(install)?,
                LandingNote::Clear => {}
            }
        }
        Ok(())
    }

    /// The install's batch has landed: it enters compose now. Its compose
    /// epochs count from here, and its dirty rows are marked again, so a
    /// compose that ran before its writes landed does not stand in for one.
    fn land_install(&mut self, install: InstallLanding) -> Result<(), ShResidencyDrainError> {
        let InstallLanding {
            cluster_id,
            serial,
            wrote_dense,
            sparse_sections,
            dirty,
            dirty_keys,
        } = install;
        let waiting = self
            .installed
            .get(&cluster_id)
            .is_some_and(|installed| installed.serial == serial && !installed.landed);
        if !waiting {
            // Evicted, or reset, before its writes landed.
            return Ok(());
        }
        let (written_indirect, written_direct) = required_compose_epochs(
            self.indirect_compose_epoch,
            self.direct_compose_epoch,
            self.direct_compose_required,
            wrote_dense,
            sparse_sections,
        )?;
        let (pending_indirect, pending_direct) = self.highest_pending_epochs();
        for (set, row) in dirty {
            self.row_set_insert(set, row);
        }
        self.dirty_rows.extend(dirty_keys);
        let installed = self
            .installed
            .get_mut(&cluster_id)
            .expect("checked installed above");
        installed.required_indirect_epoch = written_indirect.max(pending_indirect);
        installed.required_direct_epoch = written_direct.max(pending_direct);
        installed.landed = true;
        self.pending_promotion.insert(cluster_id);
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
            LandingNote::Clear,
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
        self.send_packed(device, queue, uploads, LandingNote::Clear)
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
