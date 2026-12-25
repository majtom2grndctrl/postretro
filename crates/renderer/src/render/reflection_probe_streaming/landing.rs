// The probe pools' lane on the renderer's stream thread: a drain places its batch and asks for it, a later one lands it and writes the entries that show its probes.
// See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency; Streaming frame bounds), §7.3a (Install fade)
//
// The slot map moves at placement; an entry is written where its batch lands,
// by the frame thread. The order every write keeps: an eviction's entry clear
// and row free are a request of their own, with nothing to build, so they land
// behind the batch that installed the probe and ahead of one that reuses its
// slot.

use postretro_level_format::reflection_probes::ReflectionProbeClass;
use postretro_level_loader::{DrainBounds, ProbeLeft};
use postretro_memory::HostRow;
use postretro_render_cpu::reflection_probe_pool::{
    ProbeEviction, ProbeInstallMode, ProbePlacement,
};

use super::install_job::{ClassInstalls, InstallJob, install_bytes};
use super::{
    ReflectionProbeClassDrain, ReflectionProbeDrainBatch, ReflectionProbeDrainError,
    ReflectionProbeDrainOutcome, ReflectionProbeDrainReport, ReflectionProbeInstall,
    ReflectionProbeLanded, ReflectionProbeStreamFailed,
};
use crate::render::GpuDevice;
use crate::render::reflection_probe_resources::ReflectionProbeResources;
use crate::render::stream_thread::{LaneRank, PayloadHold, StreamThread};
use crate::render::uploads::stream_landing::{LandingPolicy, StreamFailed, StreamLanding};
use crate::render::uploads::{MarkSite, SliceBound, StagingPool, UploadQueue};

/// Every probe batch's encoder label: trace reducers group the probe drain's
/// GPU work by it (`tools/playback_reduce`).
const INSTALL_LABEL: &str = "Streamed Probe Installs";

/// A probe batch lands whole: its permits and slots already bound it, and
/// one is the most a play drain lands.
const WHOLE_BATCH: SliceBound = SliceBound {
    bytes: u64::MAX,
    copies: u32::MAX,
};

/// One request out, and what its landing makes true.
enum Asked {
    /// Entries to clear and rows to free: nothing to build.
    Evictions(Vec<(ReflectionProbeClass, ProbeEviction)>),
    /// A batch of tiles and rows, whose entries its landing writes.
    Installs(Vec<(ReflectionProbeClass, ProbePlacement)>),
}

/// The lane and the requests out on it, one queue for both classes.
pub(crate) struct ProbeStream {
    landing: StreamLanding<Asked>,
    policy: LandingPolicy,
    payload_row: HostRow,
    /// The last drain landed a batch.
    landed_batch: bool,
}

impl Default for ProbeStream {
    fn default() -> Self {
        Self {
            landing: StreamLanding::new(None, WHOLE_BATCH, MarkSite::ProbeInstalls),
            policy: LandingPolicy::BUILD_DEFAULT,
            payload_row: HostRow::new("probe stream", "stream payloads"),
            landed_batch: false,
        }
    }
}

fn stream_failed(error: StreamFailed) -> ReflectionProbeStreamFailed {
    ReflectionProbeStreamFailed(error.0)
}

impl ReflectionProbeResources {
    /// Open these pools' lane on the renderer's stream thread, once. Pools no
    /// drain fills open none.
    pub(crate) fn attach_stream(
        &mut self,
        device: &GpuDevice,
        thread: &StreamThread,
        rank: &LaneRank,
    ) {
        let Some(stream) = self.stream.as_mut() else {
            return;
        };
        if stream.landing.has_lane() {
            return;
        }
        let lane = thread.open_lane(
            StagingPool::new(device),
            WHOLE_BATCH,
            INSTALL_LABEL,
            HostRow::new("probe stream", "stream scratch"),
            rank,
        );
        stream.landing = StreamLanding::new(Some(lane), WHOLE_BATCH, MarkSite::ProbeInstalls);
    }

    /// Pools no renderer attached (unit tests) open their own thread.
    fn ensure_lane(&mut self, device: &GpuDevice) {
        if cfg!(test)
            && self
                .stream
                .as_ref()
                .is_some_and(|stream| !stream.landing.has_lane())
            && let Ok(thread) = StreamThread::spawn(device.clone())
        {
            self.attach_stream(device, &thread, &LaneRank::default());
        }
    }

    /// What waits on the stream, from its batches out, never the
    /// controller's landed state: probe-class installs placed whose batch has
    /// not landed, and those batches; an eviction's request out is no batch.
    /// `None` for pools no drain fills.
    #[cfg(feature = "dev-tools")]
    pub(crate) fn stream_wait(&self) -> Option<crate::render::PlaybackStreamWait> {
        let stream = self.stream.as_ref()?;
        let mut wait = crate::render::PlaybackStreamWait::default();
        for asked in stream.landing.notes_out() {
            if let Asked::Installs(placements) = asked {
                wait.items += placements.len() as u64;
                wait.batches += 1;
            }
        }
        Some(wait)
    }

    /// When this level's batches land: capture's synchronous path, and tests.
    pub(crate) fn set_stream_landing_policy(&mut self, policy: LandingPolicy) {
        if let Some(stream) = self.stream.as_mut() {
            stream.policy = policy;
        }
    }

    /// Whether the last drain landed a batch.
    pub(super) fn landed_batch(&self) -> bool {
        self.stream
            .as_ref()
            .is_some_and(|stream| stream.landed_batch)
    }

    /// Drop every request out: none lands, and what they hold goes to the
    /// stream thread. The map keeps the entries already landed, each on its
    /// own tiles, since no write that would reuse one is left to land. For
    /// pools no later drain fills: their slots stay given to what was
    /// dropped.
    pub(crate) fn drop_stream_requests(&mut self) {
        if let Some(stream) = self.stream.as_mut() {
            stream.landing.reset();
        }
    }

    /// One drain. It checks and places `batch` in the slot maps, which can
    /// refuse it and write nothing; lands what the stream thread built, with
    /// this drain's `batch.mode`; then asks for `batch`. Placing first means
    /// a probe this drain evicts gets no entry from a batch it lands.
    ///
    /// A refused batch still lands what earlier drains asked for. An `Err` is
    /// the stream's, and fatal.
    pub(crate) fn drain(
        &mut self,
        device: &GpuDevice,
        queue: &UploadQueue,
        batch: ReflectionProbeDrainBatch,
    ) -> Result<ReflectionProbeDrainReport, ReflectionProbeStreamFailed> {
        if !self.is_streamed() {
            return Ok(ReflectionProbeDrainReport::refused(
                ReflectionProbeDrainError::NotStreaming,
            ));
        }
        self.ensure_lane(device);
        let ReflectionProbeDrainBatch {
            mode,
            bounds,
            classes,
            ..
        } = batch;
        let (outcome, requests) = match self.check_drain(&classes) {
            Ok(()) => {
                let (outcome, requests) = self.place(classes);
                (Ok(outcome), Some(requests))
            }
            Err(refusal) => {
                self.discard_classes(classes);
                (Err(refusal), None)
            }
        };
        let mut landed = Vec::new();
        self.land(queue, mode, bounds, &mut landed)?;
        if let Some(requests) = requests {
            self.request(requests)?;
            self.land_if_synchronous(queue, mode, &mut landed)?;
        }
        if let Some(stream) = self.stream.as_mut() {
            // No meter reads these; taken so a long session keeps none.
            stream.landing.take_landed_batches();
        }
        Ok(ReflectionProbeDrainReport { outcome, landed })
    }

    /// Drop a batch no pool takes, its tiles on the stream thread.
    fn discard_classes(&self, classes: Vec<ReflectionProbeClassDrain>) {
        let tiles: Vec<ReflectionProbeInstall> = classes
            .into_iter()
            .flat_map(|drain| drain.installs)
            .collect();
        if let Some(stream) = self.stream.as_ref()
            && !tiles.is_empty()
        {
            stream.landing.discard(tiles);
        }
    }

    /// Place a checked batch: slots given and taken, nothing written.
    fn place(
        &mut self,
        classes: Vec<ReflectionProbeClassDrain>,
    ) -> (ReflectionProbeDrainOutcome, Requests) {
        let mut outcome = ReflectionProbeDrainOutcome::default();
        let mut requests = Requests::default();
        let mut refused = Vec::new();
        for drain in classes {
            let class = drain.class;
            let pool = self.class_mut(class);
            let probes: Vec<u32> = drain.installs.iter().map(|install| install.probe).collect();
            let placed = pool.place(&drain.evict, &probes);
            outcome.evicted += placed.evictions.len();
            outcome.installed += placed.placed.len();
            outcome
                .refused
                .extend(placed.refused.iter().map(|&probe| (class, probe)));
            requests
                .evictions
                .extend(placed.evictions.iter().map(|&eviction| (class, eviction)));
            let mut installs = Vec::with_capacity(placed.placed.len());
            for install in drain.installs {
                let placement = placed
                    .placed
                    .iter()
                    .find(|placement| placement.probe == install.probe);
                match placement {
                    Some(&placement) => {
                        requests.placements.push((class, placement));
                        requests.payload_bytes += install_bytes(&install) as u64;
                        installs.push((placement.slot, install));
                    }
                    None => refused.push(install),
                }
            }
            if !installs.is_empty() {
                requests.installs.push(ClassInstalls {
                    class,
                    targets: pool.install_targets(),
                    installs,
                });
            }
        }
        if let Some(stream) = self.stream.as_ref()
            && !refused.is_empty()
        {
            stream.landing.discard(refused);
        }
        (outcome, requests)
    }

    /// Ask for a placed batch: its evictions, then its installs.
    fn request(&mut self, requests: Requests) -> Result<(), ReflectionProbeStreamFailed> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(());
        };
        if !requests.evictions.is_empty() {
            stream
                .landing
                .request(None, Asked::Evictions(requests.evictions))
                .map_err(stream_failed)?;
        }
        if !requests.installs.is_empty() {
            let job = InstallJob {
                classes: requests.installs,
                _held: PayloadHold::new(&stream.payload_row, requests.payload_bytes),
            };
            stream
                .landing
                .request(Some(Box::new(job)), Asked::Installs(requests.placements))
                .map_err(stream_failed)?;
        }
        Ok(())
    }

    /// This drain's landing, in request order. In play it lands at most one
    /// batch, with the evictions ahead of it and right behind it; a lifted
    /// drain, which draws no world frame, lands every ready one; a drain
    /// beside a running level that landed the frame's one lands none, only
    /// the evictions ahead of its next.
    fn land(
        &mut self,
        queue: &UploadQueue,
        mode: ProbeInstallMode,
        bounds: DrainBounds<ProbeLeft>,
        landed: &mut Vec<ReflectionProbeLanded>,
    ) -> Result<(), ReflectionProbeStreamFailed> {
        let Some(stream) = self.stream.as_mut() else {
            return Ok(());
        };
        stream.landing.begin_drain().map_err(stream_failed)?;
        let limit = match bounds {
            _ if stream.policy != LandingPolicy::Bounded => usize::MAX,
            DrainBounds::Lifted => usize::MAX,
            DrainBounds::Play => 1,
            DrainBounds::Left(left) => usize::from(left.lands),
        };
        let batches = self.land_requests(queue, mode, limit, landed)?;
        if let Some(stream) = self.stream.as_mut() {
            stream.landed_batch = batches > 0;
        }
        Ok(())
    }

    /// Under the synchronous policy, land what was just asked for, waiting on
    /// its build.
    fn land_if_synchronous(
        &mut self,
        queue: &UploadQueue,
        mode: ProbeInstallMode,
        landed: &mut Vec<ReflectionProbeLanded>,
    ) -> Result<(), ReflectionProbeStreamFailed> {
        let synchronous = self
            .stream
            .as_ref()
            .is_some_and(|stream| stream.policy == LandingPolicy::Synchronous);
        if synchronous {
            self.land_requests(queue, mode, usize::MAX, landed)?;
        }
        Ok(())
    }

    /// Land each request whose turn it is, one at a time: an eviction's
    /// writes are staged on the frame before the next batch submits, which
    /// carries them ahead of that batch's own. At most `limit` batches; how
    /// many landed.
    fn land_requests(
        &mut self,
        queue: &UploadQueue,
        mode: ProbeInstallMode,
        limit: usize,
        landed: &mut Vec<ReflectionProbeLanded>,
    ) -> Result<usize, ReflectionProbeStreamFailed> {
        let mut batches = 0;
        loop {
            let Some(stream) = self.stream.as_mut() else {
                return Ok(batches);
            };
            let Some(builds) = stream.landing.front_builds() else {
                return Ok(batches);
            };
            if builds && batches == limit {
                return Ok(batches);
            }
            let Some(asked) = stream
                .landing
                .land_front(Some(queue), stream.policy)
                .map_err(stream_failed)?
            else {
                return Ok(batches);
            };
            batches += usize::from(builds);
            self.apply_landed(queue, asked, mode, landed);
        }
    }

    /// What was just submitted is true from here on: the frame thread's only
    /// probe writes.
    fn apply_landed(
        &mut self,
        queue: &UploadQueue,
        asked: Asked,
        mode: ProbeInstallMode,
        landed: &mut Vec<ReflectionProbeLanded>,
    ) {
        match asked {
            Asked::Evictions(evictions) => {
                self.drained.evicted += evictions.len() as u64;
                for (class, eviction) in evictions {
                    self.class_mut(class).land_eviction(queue, eviction);
                }
            }
            Asked::Installs(placements) => {
                self.drained.installed += placements.len() as u64;
                for (class, placement) in placements {
                    let shown = self.class_mut(class).land_placement(queue, placement, mode);
                    landed.push(ReflectionProbeLanded {
                        class,
                        probe: placement.probe,
                        shown,
                    });
                }
            }
        }
    }
}

/// A placed batch, ready to ask for.
#[derive(Default)]
struct Requests {
    evictions: Vec<(ReflectionProbeClass, ProbeEviction)>,
    placements: Vec<(ReflectionProbeClass, ProbePlacement)>,
    installs: Vec<ClassInstalls>,
    payload_bytes: u64,
}

#[cfg(test)]
impl ReflectionProbeResources {
    /// The stream, for tests reading its queue.
    fn test_stream(&self) -> &ProbeStream {
        self.stream.as_ref().expect("the pools stream")
    }

    /// Requests not yet landed, evictions' included.
    pub(in crate::render) fn stream_requests_out(&self) -> usize {
        self.test_stream().landing.out()
    }

    /// The host row [`Self::stream_payload_bytes`] reads, to read once the pools have dropped.
    pub(in crate::render) fn stream_payload_row(&self) -> HostRow {
        self.test_stream().payload_row.clone()
    }

    /// The tile bytes the stream holds: sent, and not yet built.
    pub(in crate::render) fn stream_payload_bytes(&self) -> u64 {
        self.test_stream().payload_row.reserved()
    }

    /// Staging buffers live on the lane: building, built or recycled.
    pub(in crate::render) fn stream_staging_live(&self) -> u64 {
        self.test_stream()
            .landing
            .staging_counts()
            .expect("the lane is open")
            .2
    }

    /// Every batch submitted so far, oldest first: the drain that landed it
    /// and its staged bytes.
    pub(in crate::render) fn stream_landings(&self) -> Vec<(u64, u64)> {
        self.test_stream()
            .landing
            .log
            .iter()
            .filter(|slice| slice.last)
            .map(|slice| (slice.drain, slice.bytes))
            .collect()
    }
}
