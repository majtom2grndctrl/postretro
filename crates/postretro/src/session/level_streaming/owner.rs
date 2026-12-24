//! The session's streaming owner: the threads, the one drain budget and the
//! loads that share them.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::sync::Arc;

use anyhow::Result;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::ShStreamingMode;
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;

#[cfg(any(test, feature = "dev-tools"))]
use super::PlayDrainCapSource;
use super::{
    DrainAdmission, LevelStreaming, LoadFrame, PreparedDrains, PreparedLevelStreaming, ShLoadBatch,
};
use crate::cpu_timing::StreamingStage;
use crate::streaming::issuer_busy::IssuerBusyLog;
use crate::streaming::load::{LoadRank, StreamLoad};
use crate::streaming::request::PerResource;
use crate::streaming::shared_drain::{LoadShare, SharedDrain};
use crate::streaming::stream_io::StreamIo;

/// What every streamed load shares, and the loads: at most one running, at
/// most one not committed yet, each found by the renderer set it fills.
/// Installing or releasing one touches nothing of the other's.
#[derive(Debug, Default)]
pub(crate) struct SessionStreaming {
    /// The loads, at their rank's index. Dropped before `io`, whose drop
    /// joins the threads.
    pub(super) loads: [Option<LevelStreaming>; 2],
    /// The read issuer and decode pool. Outlives every level.
    pub(super) io: StreamIo,
    pub(super) drain: SharedDrain,
    /// Streaming's own time, in seconds: every load's hysteresis, retries and
    /// log windows read it. Nothing resets it, so no load sees it step back.
    clock_seconds: f64,
    /// How SH streams; `None` (play) is what the environment asks for.
    pub(super) sh_mode: Option<ShStreamingMode>,
    /// Where each load installed from now on has its issuer busy time
    /// logged; `None` (play) times nothing. The walk measurement installs one.
    issuer_busy: Option<Arc<IssuerBusyLog>>,
    /// The dev-tools slider's or the walk measurement's play drain cap;
    /// `None` is the production cap. Outlives the level, as a developer
    /// lever, until set back.
    #[cfg(any(test, feature = "dev-tools"))]
    pub(super) play_drain_cap_override: Option<std::num::NonZeroU64>,
    /// Who set the override: the launch seed or a lever.
    #[cfg(any(test, feature = "dev-tools"))]
    pub(super) play_drain_cap_source: PlayDrainCapSource,
    /// The latest step's time in the first half of a load beside the running
    /// level: its demand and its offers, which run among the running load's.
    #[cfg(test)]
    beside_begin: std::time::Duration,
}

impl Drop for SessionStreaming {
    fn drop(&mut self) {
        self.release_all();
    }
}

impl SessionStreaming {
    /// Streams SH in `mode` whatever the environment asks for, and everything
    /// under production's play drain cap.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(crate) fn with_sh_mode(mode: ShStreamingMode) -> Self {
        let mut streaming = Self::default();
        streaming.sh_mode = Some(mode);
        streaming
    }

    /// `set`, whose load is not committed yet, streams from here on without
    /// sessions prepared for it: its first frame builds them. Panics as
    /// [`Self::install`] does.
    #[cfg(all(feature = "capture", feature = "observability"))]
    pub(crate) fn open(&mut self, set: LevelSetId) {
        let level = self.new_load(set, LoadRank::Beside);
        self.loads[LoadRank::Beside as usize] = Some(level);
    }

    /// Installs the load [`super::prepare_level_streaming`] built, at `rank`,
    /// over `residency_set`, its level's id 51. Fails on nothing: every
    /// fallible step ran when the sessions were built.
    ///
    /// Panics if the set, or another load at `rank`, still streams: whoever
    /// ended that load did not release it.
    pub(crate) fn install(
        &mut self,
        rank: LoadRank,
        residency_set: Option<&CellResidencySetSection>,
        prepared: PreparedLevelStreaming,
    ) {
        let mut level = self.new_load(prepared.set, rank);
        level.install_prepared(residency_set, prepared);
        self.loads[rank as usize] = Some(level);
    }

    /// An empty load that may take `rank`'s place.
    pub(super) fn new_load(&mut self, set: LevelSetId, rank: LoadRank) -> LevelStreaming {
        assert!(
            self.load(set).is_none(),
            "[Streaming] {set:?} already streams"
        );
        if let Some(held) = &self.loads[rank as usize] {
            panic!(
                "[Streaming] {set:?} installs as {rank:?} while {:?} still is",
                held.set()
            );
        }
        LevelStreaming::new(set, StreamLoad::new(rank, self.issuer_busy.clone()))
    }

    /// The load that fills `set` commits: it becomes the running one. Its rank
    /// changes, from its next read and decode on, and its waits start now: its
    /// sessions, permits, reads and demand carry on. One that never drained has
    /// nothing to carry.
    ///
    /// Panics if `set` has no load waiting to commit, or another load still
    /// runs.
    pub(crate) fn promote(&mut self, set: LevelSetId) {
        if let Some(running) = self.running() {
            panic!(
                "[Streaming] {set:?} promoted while {:?} still runs",
                running.set()
            );
        }
        let Some(mut level) =
            self.loads[LoadRank::Beside as usize].take_if(|level| level.set() == set)
        else {
            panic!("[Streaming] {set:?} promoted without a load waiting to commit");
        };
        level.promote(self.clock_seconds);
        self.loads[LoadRank::Running as usize] = Some(level);
    }

    /// Ends the load that streams into `set`, if one does: its sessions,
    /// their manifest clones and their routes go, and nothing already read
    /// reaches another load. Waits on no read. The threads stay.
    pub(crate) fn release(&mut self, set: LevelSetId) {
        for load in &mut self.loads {
            load.take_if(|level| level.set() == set);
        }
    }

    /// Ends every load, for a session or surface that is going.
    pub(crate) fn release_all(&mut self) {
        // Stopped together, so neither reads while the other's routes retire.
        for level in self.loads.iter().flatten() {
            level.retire();
        }
        self.loads = Default::default();
    }

    /// Moves streaming's time on by one rendered frame. It runs through held,
    /// world-less and time-frozen frames, across every level's end and start.
    pub(crate) fn advance_clock(&mut self, frame_dt: f32) {
        if frame_dt.is_finite() && frame_dt > 0.0 {
            self.clock_seconds += f64::from(frame_dt);
        }
    }

    pub(crate) fn clock_seconds(&self) -> f64 {
        self.clock_seconds
    }

    #[cfg(test)]
    pub(crate) fn set_clock(&mut self, seconds: f64) {
        self.clock_seconds = seconds;
    }

    /// The load the player is in.
    pub(crate) fn running(&self) -> Option<&LevelStreaming> {
        self.at(LoadRank::Running)
    }

    pub(crate) fn running_mut(&mut self) -> Option<&mut LevelStreaming> {
        self.loads[LoadRank::Running as usize].as_mut()
    }

    pub(super) fn at(&self, rank: LoadRank) -> Option<&LevelStreaming> {
        self.loads[rank as usize].as_ref()
    }

    /// The load that streams into `set`.
    pub(crate) fn load(&self, set: LevelSetId) -> Option<&LevelStreaming> {
        self.loads.iter().flatten().find(|level| level.set() == set)
    }

    pub(crate) fn load_mut(&mut self, set: LevelSetId) -> Option<&mut LevelStreaming> {
        self.loads
            .iter_mut()
            .flatten()
            .find(|level| level.set() == set)
    }

    /// What the latest drain admitted of the running load, per resource;
    /// nothing after [`Self::clear_admission`].
    pub(crate) fn admission(&self) -> DrainAdmission {
        let share = self.drain.share(LoadRank::Running);
        PerResource::from_fn(|resource| share.admission(resource))
    }

    /// A frame that streams nothing admits nothing: the previous drain's
    /// list must not read as this frame's.
    pub(crate) fn clear_admission(&mut self) {
        self.drain.begin();
    }

    /// Every load installed from now on has its issuer busy time logged into
    /// `busy`.
    #[cfg(test)]
    pub(crate) fn install_issuer_busy_log(&mut self, busy: Arc<IssuerBusyLog>) {
        self.issuer_busy = Some(busy);
    }

    /// One frame's streaming work for every load `loads` names, the running
    /// load first whatever order they come in:
    ///
    /// 1. each session without a route registers one on the shared issuer,
    ///    and each resource updates its load's demand and offers its ready
    ///    items to one merged list;
    /// 2. the list is admitted once against the frame's one budget;
    /// 3. the first load takes its own admitted prefix and submits its own
    ///    reads.
    ///
    /// A load beside the running level takes its share only after every drain
    /// of that level's has run: its half-step comes back begun
    /// ([`Self::beside`]).
    ///
    /// A load no frame names keeps its state and its reads in flight.
    /// A frame naming a set no load streams into is an error.
    pub(crate) fn prepare_drains<'f>(
        &mut self,
        cpu: &StageFrame<StreamingStage>,
        loads: impl Iterator<Item = LoadFrame<'f>> + Clone,
    ) -> Result<PreparedDrains> {
        self.drain.begin();
        #[cfg(test)]
        {
            self.beside_begin = Default::default();
        }
        for load in loads.clone() {
            anyhow::ensure!(
                self.load(load.set).is_some(),
                "[Streaming] a frame streams {:?}, which no installed load fills",
                load.set
            );
        }
        let alone = self.loads.iter().flatten().count() == 1;
        let mut begun = [None, None];
        for ((rank, level), begun) in LoadRank::ALL
            .into_iter()
            .zip(&mut self.loads)
            .zip(&mut begun)
        {
            let Some(level) = level else { continue };
            let Some(load) = loads.clone().find(|load| load.set == level.set()) else {
                continue;
            };
            #[cfg(test)]
            let started = std::time::Instant::now();
            level.open_reads(&mut self.io)?;
            *begun = Some(level.begin_drains(
                &load,
                alone,
                self.clock_seconds,
                cpu,
                &mut self.drain.offers(rank),
            )?);
            #[cfg(test)]
            if rank == LoadRank::Beside {
                self.beside_begin = started.elapsed();
            }
        }
        let settles_alone = alone && loads.clone().any(|load| load.settling);
        self.admit_offered(settles_alone)?;
        let mut prepared = PreparedDrains::default();
        for ((rank, level), begun) in LoadRank::ALL.into_iter().zip(&mut self.loads).zip(begun) {
            let (Some(level), Some(begun)) = (level, begun) else {
                continue;
            };
            let set = level.set();
            if rank == LoadRank::Beside && !alone {
                prepared.beside = Some((set, begun));
                continue;
            }
            prepared.sh = level
                .finish_drains(begun, cpu, self.drain.share(rank))?
                .map(|batch| ShLoadBatch { set, batch });
        }
        Ok(prepared)
    }

    /// The load beside the running level, if it fills `set`, and its share of
    /// the latest admission.
    pub(super) fn beside(
        &mut self,
        set: LevelSetId,
    ) -> Option<(&mut LevelStreaming, LoadShare<'_>)> {
        let share = self.drain.share(LoadRank::Beside);
        self.loads[LoadRank::Beside as usize]
            .as_mut()
            .filter(|level| level.set() == set)
            .map(|level| (level, share))
    }

    /// The latest drain's merged list after admission: the walk
    /// measurement reads each drain's cut and admitted bytes here.
    #[cfg(test)]
    pub(crate) fn shared_drain(&self) -> &SharedDrain {
        &self.drain
    }

    #[cfg(test)]
    pub(crate) fn beside_begin(&self) -> std::time::Duration {
        self.beside_begin
    }

    #[cfg(test)]
    pub(crate) fn drain_capacity(&self) -> usize {
        self.drain.capacity()
    }
}
