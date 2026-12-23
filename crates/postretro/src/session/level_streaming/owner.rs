//! The session's streaming owner: the threads, the one drain budget and the
//! loads that share them.
//! See: context/lib/rendering_pipeline.md §4 (one issuer, one budget)

use std::sync::Arc;

use anyhow::Result;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;

#[cfg(any(test, feature = "dev-tools"))]
use super::PlayDrainCapSource;
use super::{
    DrainAdmission, LevelStreaming, LoadFrame, PreparedLevelStreaming, ShLoadBatch, ShLoadBatches,
};
use crate::cpu_timing::StreamingStage;
use crate::streaming::issuer_busy::IssuerBusyLog;
use crate::streaming::load::{LoadRank, StreamLoad};
use crate::streaming::request::PerResource;
use crate::streaming::shared_drain::SharedDrain;
use crate::streaming::stream_io::StreamIo;

/// What every streamed load shares, and the loads: at most one running, at
/// most one beside it, each found by the renderer set it fills. Installing or
/// releasing one touches nothing of the other's.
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
}

impl SessionStreaming {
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

    /// The load beside becomes the running one. Only its rank changes, from
    /// its next read and decode on: its sessions, permits, reads and demand
    /// carry on.
    ///
    /// Panics if `set` is not the load beside, or another load still runs.
    #[cfg_attr(
        not(test),
        allow(
            dead_code,
            reason = "production starts no load beside the running level yet"
        )
    )]
    pub(crate) fn promote(&mut self, set: LevelSetId) {
        if let Some(running) = self.running() {
            panic!(
                "[Streaming] {set:?} promoted while {:?} still runs",
                running.set()
            );
        }
        let Some(level) = self.loads[LoadRank::Beside as usize].take_if(|level| level.set() == set)
        else {
            panic!("[Streaming] {set:?} promoted without streaming beside the running level");
        };
        level.set_rank(LoadRank::Running);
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

    #[cfg(any(test, feature = "dev-tools"))]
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
    /// 3. each load takes its own admitted prefix and submits its own reads.
    ///
    /// A load no frame names keeps its state and its reads in flight.
    /// A frame naming a set no load streams into is an error.
    pub(crate) fn prepare_drains<'f>(
        &mut self,
        cpu: &StageFrame<StreamingStage>,
        loads: impl Iterator<Item = LoadFrame<'f>> + Clone,
    ) -> Result<ShLoadBatches> {
        self.drain.begin();
        for load in loads.clone() {
            anyhow::ensure!(
                self.load(load.set).is_some(),
                "[Streaming] a frame streams {:?}, which no installed load fills",
                load.set
            );
        }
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
            level.open_reads(&mut self.io)?;
            let drains =
                level.begin_drains(&load, self.clock_seconds, cpu, &mut self.drain.offers(rank))?;
            *begun = Some((drains, load.settling));
        }
        // A settle beside another load shares the running level's frame, so
        // only one behind a loading screen may take the larger budget.
        let alone = self.loads.iter().flatten().count() == 1;
        let settles_alone = alone && begun.iter().flatten().any(|&(_, settling)| settling);
        self.admit_offered(settles_alone)?;
        let mut batches = ShLoadBatches::default();
        for (((rank, level), begun), batch) in LoadRank::ALL
            .into_iter()
            .zip(&mut self.loads)
            .zip(begun)
            .zip(&mut batches)
        {
            let (Some(level), Some((begun, settling))) = (level, begun) else {
                continue;
            };
            *batch = level
                .finish_drains(begun, settling, cpu, self.drain.share(rank))?
                .map(|batch| ShLoadBatch {
                    set: level.set(),
                    batch,
                });
        }
        Ok(batches)
    }

    /// The latest drain's merged list after admission: the walk
    /// measurement reads each drain's cut and admitted bytes here.
    #[cfg(test)]
    pub(crate) fn shared_drain(&self) -> &SharedDrain {
        &self.drain
    }

    #[cfg(test)]
    pub(crate) fn drain_capacity(&self) -> usize {
        self.drain.capacity()
    }
}
