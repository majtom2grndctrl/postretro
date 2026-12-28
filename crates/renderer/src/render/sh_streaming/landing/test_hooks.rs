//! Test hooks on the level's SH write stream: landing without GPU pools,
//! batches packed by hand, an injected build failure, and the counts and
//! logs tests read.
//! See: context/lib/rendering_pipeline.md §4 (Bounded SH pool, Write stream)

use super::*;
use crate::render::sh_streaming::gpu::StagedUploads;

impl ShResidencyState {
    /// A test's own landing bound, set before the lane opens.
    pub(in crate::render::sh_streaming) fn set_landing_bound(&mut self, bound: SliceBound) {
        assert!(
            !self.stream.landing.has_lane(),
            "the landing bound is set before the first drain"
        );
        self.stream.bound = bound;
        self.stream.landing = StreamLanding::new(None, bound, MarkSite::ShUploads);
    }

    /// Requests out, not yet landed.
    pub(in crate::render) fn stream_out(&self) -> usize {
        self.stream.landing.out()
    }

    /// Every request out, oldest first: whether it is a resize's own, and
    /// whether the thread builds it before any other load's.
    pub(in crate::render) fn raised_requests(&self) -> Vec<(bool, bool)> {
        let own = |note: &LandingNote| {
            matches!(
                note,
                LandingNote::GrowthSlice { .. } | LandingNote::Move { .. }
            )
        };
        let out = self.stream.landing.raised_out();
        out.map(|(note, raised)| (own(note), raised)).collect()
    }

    /// `send_words` for a state with no GPU pools: the note alone, landed
    /// at once under the synchronous test policy.
    pub(in crate::render::sh_streaming) fn send_words_without_gpu(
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

    /// Install payload bytes in the stream, from send until each drops on
    /// the stream thread: the stream payload row's figure.
    pub(in crate::render::sh_streaming) fn stream_payload_bytes(&self) -> u64 {
        self.stream.payload_row.reserved()
    }

    /// The lane's recycled staging bytes: allocated, held by no batch.
    pub(in crate::render::sh_streaming) fn stream_staging_free_bytes(&self) -> u64 {
        self.stream.landing.staging_free_bytes()
    }

    /// Install requests sent since the state was made.
    pub(in crate::render::sh_streaming) fn installs_sent(&self) -> u64 {
        self.stream.installs_sent
    }

    pub(in crate::render::sh_streaming) fn count_install_sent(&mut self) {
        self.stream.installs_sent += 1;
    }

    /// Send a batch a test packed by hand.
    pub(in crate::render::sh_streaming) fn send_packed(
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

    /// One drain's landing for a state with no GPU pools (model tests):
    /// its notes, at the policy's count.
    pub(in crate::render::sh_streaming) fn land_stream_without_gpu(
        &mut self,
    ) -> Result<(), ShResidencyDrainError> {
        assert!(self.gpu.is_none(), "a GPU state lands through its drain");
        let policy = self.stream.policy;
        let landed = self.stream.landing.land_within(None, policy, None);
        self.apply_landed(landed)
    }

    /// Fail the next build on this level's lane (tests: a failed build is
    /// fatal).
    pub(in crate::render::sh_streaming) fn send_failing_build(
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
    pub(in crate::render::sh_streaming) fn submit_test_uploads(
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
    pub(in crate::render::sh_streaming) fn sh_staging_created(&self) -> u64 {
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
    pub(in crate::render::sh_streaming) fn stream_next_ticket(&self) -> u64 {
        self.stream.landing.next_ticket().unwrap_or(0)
    }

    /// The landing queue's slice log (tests).
    pub(in crate::render::sh_streaming) fn stream_log(
        &self,
    ) -> &[crate::render::uploads::stream_landing::SliceLog] {
        &self.stream.landing.log
    }
}
