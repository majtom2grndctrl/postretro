//! One running load on its own session owner, for tests that stream a level
//! without loading one, and the test-only session installs they share.
//! See: context/lib/testing_guide.md

use std::ops::{Deref, DerefMut};

use anyhow::Result;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::{DrainBounds, LightmapLeft, ProbeLeft, ShDrainBatch, ShLeft};
use postretro_render_cpu::streaming_ledger::StreamingLedger;
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::{
    LevelStreaming, LoadFrame, PreparedDrains, SessionStreaming, ShLoadBatch, StreamingView,
};
use crate::cpu_timing::StreamingStage;
use crate::session::lightmap_residency::LightmapStreamingSession;
use crate::session::probe_residency::ProbeStreamingSession;
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::load::LoadRank;

/// One frame of a single load, its view and streaming's clock together.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OneLoadFrame<'a> {
    pub(crate) visible_cells: &'a VisibleCells,
    pub(crate) main_visible_cells: &'a VisibleCells,
    pub(crate) sh_visible_cells: &'a VisibleCells,
    pub(crate) camera_cell: Option<usize>,
    pub(crate) path: VisibilityPath,
    pub(crate) monotonic_seconds: f64,
    pub(crate) settling: bool,
    pub(crate) cpu: &'a StageFrame<StreamingStage>,
}

impl<'a> OneLoadFrame<'a> {
    pub(crate) fn view(&self) -> StreamingView<'a> {
        StreamingView {
            visible_cells: self.visible_cells,
            main_visible_cells: self.main_visible_cells,
            sh_visible_cells: self.sh_visible_cells,
            camera_cell: self.camera_cell,
            path: self.path,
            mirror_is_optional: false,
        }
    }

    pub(crate) fn load(
        &self,
        set: LevelSetId,
        residency_set: Option<&'a CellResidencySetSection>,
    ) -> LoadFrame<'a> {
        LoadFrame {
            set,
            residency_set,
            view: self.view(),
            settling: self.settling,
        }
    }
}

/// A session owner whose one load runs. Derefs to that load.
#[derive(Debug)]
pub(crate) struct RunningLoad {
    pub(crate) streaming: SessionStreaming,
}

impl Default for RunningLoad {
    fn default() -> Self {
        Self::on(LevelSetId::for_test(1))
    }
}

impl RunningLoad {
    pub(crate) fn on(set: LevelSetId) -> Self {
        Self::over(SessionStreaming::default(), set)
    }

    pub(crate) fn over(mut streaming: SessionStreaming, set: LevelSetId) -> Self {
        streaming.install_empty(LoadRank::Running, set);
        Self { streaming }
    }

    /// The running level ends and an empty one takes its place, on `set`.
    pub(crate) fn next_level(&mut self, set: LevelSetId) {
        self.streaming.release_all();
        self.streaming.install_empty(LoadRank::Running, set);
    }

    /// One frame's step of the one load. Its SH batch, empty without SH.
    pub(crate) fn prepare_drains(
        &mut self,
        residency_set: Option<&CellResidencySetSection>,
        frame: OneLoadFrame<'_>,
    ) -> Result<ShDrainBatch> {
        let load = frame.load(self.set(), residency_set);
        self.streaming.set_clock(frame.monotonic_seconds);
        let prepared = self
            .streaming
            .prepare_drains(frame.cpu, std::iter::once(load))?;
        assert!(prepared.beside.is_none(), "one load");
        Ok(prepared.sh.map(|load| load.batch).unwrap_or_default())
    }
}

impl Deref for RunningLoad {
    type Target = LevelStreaming;

    fn deref(&self) -> &LevelStreaming {
        self.streaming.running().expect("a load runs")
    }
}

impl DerefMut for RunningLoad {
    fn deref_mut(&mut self) -> &mut LevelStreaming {
        self.streaming.running_mut().expect("a load runs")
    }
}

/// What the running level's drains left each drain of a load beside it, in a
/// test with no renderer to ask; `None` skips the drain.
#[derive(Debug, Clone, Copy)]
pub(crate) struct RoomBeside {
    pub(crate) lightmap: Option<LightmapLeft>,
    pub(crate) probes: Option<ProbeLeft>,
    pub(crate) sh: Option<ShLeft>,
}

impl RoomBeside {
    pub(crate) const NONE: Self = Self {
        lightmap: None,
        probes: None,
        sh: None,
    };

    /// An idle running level's: the whole of each budget and count.
    pub(crate) fn whole() -> Self {
        let mut ledger = StreamingLedger::<LevelSetId>::default();
        ledger.begin_frame();
        let load = LevelSetId::for_test(u64::MAX);
        Self {
            lightmap: ledger.lightmap_left(load),
            probes: ledger.probes_left(load),
            sh: ledger.sh_left(load),
        }
    }
}

impl SessionStreaming {
    /// One frame's step for every load, up to the renderer's drains: the first
    /// load's SH batch, then that of a load beside it, on `room`. A lightmap or
    /// probe batch that runs waits in its session.
    pub(crate) fn step_without_renderer<'f>(
        &mut self,
        cpu: &StageFrame<StreamingStage>,
        loads: impl Iterator<Item = LoadFrame<'f>> + Clone,
        room: RoomBeside,
    ) -> Result<[Option<ShLoadBatch>; 2]> {
        let PreparedDrains { sh, beside } = self.prepare_drains(cpu, loads)?;
        let Some((set, begun)) = beside else {
            return Ok([sh, None]);
        };
        let (level, share) = self.beside(set).expect("the load beside streams");
        if begun.lightmap {
            level.finish_lightmap_drain(begun.lifted, cpu, share)?;
            if let Some(left) = room.lightmap {
                assert!(level.lightmap_mut().unwrap().bound_parked_batch(left));
            }
        }
        if begun.probe {
            level.finish_probe_drain(room.probes.map(DrainBounds::Left), cpu, share)?;
        }
        let beside = match begun.sh {
            Some(pending) => {
                level.finish_sh_drain(pending, room.sh.map(DrainBounds::Left), share)?
            }
            None => None,
        };
        Ok([sh, beside.map(|batch| ShLoadBatch { set, batch })])
    }

    /// Installs a load with no session yet, for the caller to fill.
    pub(crate) fn install_empty(&mut self, rank: LoadRank, set: LevelSetId) -> &mut LevelStreaming {
        let level = self.new_load(set, rank);
        self.loads[rank as usize].insert(level)
    }
}

impl LevelStreaming {
    pub(crate) fn install_sh(&mut self, session: ShStreamingSession) {
        self.sh = Some(session);
    }

    pub(crate) fn install_lightmap(&mut self, session: LightmapStreamingSession) {
        self.lightmap = Some(session);
    }

    pub(crate) fn install_probe(&mut self, session: ProbeStreamingSession) {
        self.probe = Some(session);
    }

    pub(crate) fn install_cell_demand(&mut self, stage: CellDemand) {
        self.cell_demand = Some(stage);
    }
}
