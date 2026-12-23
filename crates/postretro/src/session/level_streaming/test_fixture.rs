//! One running load on its own session owner, for tests that stream a level
//! without loading one, and the test-only session installs they share.
//! See: context/lib/testing_guide.md

use std::ops::{Deref, DerefMut};

use anyhow::Result;
use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::ShDrainBatch;
use postretro_renderer::LevelSetId;
use postretro_stage_timing::StageFrame;
use postretro_visibility::{VisibilityPath, VisibleCells};

use super::{LevelStreaming, LoadFrame, SessionStreaming, StreamingFrame, StreamingView};
use crate::cpu_timing::StreamingStage;
use crate::session::lightmap_residency::LightmapStreamingSession;
use crate::session::probe_residency::ProbeStreamingSession;
use crate::session::sh_residency::ShStreamingSession;
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::load::LoadRank;

/// One frame of a single load, its view and the frame's clock together.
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
    pub(crate) fn clock(&self) -> StreamingFrame<'a> {
        StreamingFrame {
            monotonic_seconds: self.monotonic_seconds,
            cpu: self.cpu,
        }
    }

    pub(crate) fn view(&self) -> StreamingView<'a> {
        StreamingView {
            visible_cells: self.visible_cells,
            main_visible_cells: self.main_visible_cells,
            sh_visible_cells: self.sh_visible_cells,
            camera_cell: self.camera_cell,
            path: self.path,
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
        let [running, beside] = self
            .streaming
            .prepare_drains(frame.clock(), std::iter::once(load))?;
        assert!(beside.is_none(), "one load");
        Ok(running.map(|running| running.batch).unwrap_or_default())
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

impl SessionStreaming {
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
