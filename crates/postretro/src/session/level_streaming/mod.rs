//! Level streaming: SH, lightmap blocks and reflection probes, for the level
//! the player is in and one that may settle before its commit, over the
//! session's one read issuer and one drain step.
//! See: context/lib/rendering_pipeline.md §4

mod beside;
#[cfg(test)]
mod beside_tests;
#[cfg(test)]
mod budget_gate_tests;
mod drain_cap;
#[cfg(test)]
mod drain_cap_seed_tests;
#[cfg(test)]
pub(crate) mod drain_cap_tests;
mod hooks;
mod level;
mod level_data;
mod owner;
mod probe;
#[cfg(test)]
mod retire_tests;
#[cfg(test)]
mod route_tests;
mod sessions;
pub(crate) mod settle;
#[cfg(test)]
pub(crate) mod test_fixture;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod two_load_tests;

use postretro_level_format::cell_residency_set::CellResidencySetSection;
use postretro_level_loader::{LevelWorld, ShDrainBatch};
use postretro_renderer::{LevelSetId, MoverTravel};
use postretro_stage_timing::StageFrame;
use postretro_visibility::{VisibilityPath, VisibleCells};

pub(crate) use beside::BesideStep;
#[cfg(test)]
pub(crate) use drain_cap::parse_cap_mib;
#[cfg(any(test, feature = "dev-tools"))]
pub(crate) use drain_cap::{PlayDrainCap, PlayDrainCapSource};
pub(crate) use hooks::{PreparedLevelStreaming, prepare_level_streaming};
use level::BegunDrains;
pub(crate) use level::LevelStreaming;
pub(crate) use level_data::{StreamingLevelData, StreamingLevelParts, decode_streaming_level_data};
pub(crate) use owner::SessionStreaming;
#[cfg(test)]
pub(crate) use sessions::MAX_CONSECUTIVE_ROLLED_BACK_DRAINS;
pub(crate) use sessions::WantedStreaming;

use crate::cpu_timing::StreamingStage;
use crate::render_preparation::{PlanarRenderPreparation, VisibleRenderPreparation};
use crate::streaming::request::PerResource;
use crate::streaming::shared_drain::ResourceAdmission;

/// The dev-tools slider's launch seed, in decoded MiB: the slider's unit. A
/// capture run names it in every build, to say that it is not read, so the
/// name lives outside `drain_cap`, which a build without dev-tools keeps free
/// of it.
#[cfg(any(
    test,
    feature = "dev-tools",
    all(feature = "capture", feature = "observability")
))]
pub(crate) const PLAY_DRAIN_CAP_SEED_ENV: &str = "POSTRETRO_PLAY_DRAIN_CAP_MIB";

/// What every load of one frame's streaming step shares.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamingFrame<'a> {
    /// The frame's `script_time`, which its uniforms carry: what a probe's
    /// install fade starts from. Streaming itself keeps its own time
    /// ([`SessionStreaming::advance_clock`]).
    pub(crate) scene_time: f64,
    /// This frame's streaming CPU stages; the binary folds them under
    /// `render_prep`.
    pub(crate) cpu: &'a StageFrame<StreamingStage>,
}

/// One load's visibility this frame, as every streamed resource reads it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct StreamingView<'a> {
    /// Every cell the frame draws, the planar mirror's included. Lightmap
    /// demand reads it under the visibility path's rules.
    pub(crate) visible_cells: &'a VisibleCells,
    /// The cells the main view draws, never the planar mirror's: probe
    /// demand reads these alone, so a cell only the mirror reaches adds no
    /// probe.
    pub(crate) main_visible_cells: &'a VisibleCells,
    /// The cells SH visible targeting reads. SH reads every visible cluster on
    /// any path, so the mirror's cells join only where they may add reads
    /// (`PlanarRenderPreparation::sh_visible_cells`); otherwise the same set as
    /// `visible_cells`.
    pub(crate) sh_visible_cells: &'a VisibleCells,
    /// The locator's camera cell; `None` holds id-51 demand.
    pub(crate) camera_cell: Option<usize>,
    pub(crate) path: VisibilityPath,
    /// The cells only the planar mirror shows are an optional demand: the
    /// level's pools are at a seam window's size, which counts none of them.
    pub(crate) mirror_is_optional: bool,
}

impl<'a> StreamingView<'a> {
    /// What a frame that walked `visible`, then `planar`'s mirror, streams for.
    pub(crate) fn of(
        planar: &'a PlanarRenderPreparation,
        visible: &'a VisibleRenderPreparation,
    ) -> Self {
        let main = &visible.visible_cells;
        Self {
            visible_cells: planar.drawn_cells(main),
            main_visible_cells: main,
            sh_visible_cells: planar.sh_visible_cells(main),
            camera_cell: Some(visible.stats.camera_cell as usize),
            path: visible.stats.path,
            mirror_is_optional: false,
        }
    }

    pub(crate) fn with_optional_mirror(self, mirror_is_optional: bool) -> Self {
        Self {
            mirror_is_optional,
            ..self
        }
    }
}

/// One load's part of a frame's streaming step.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LoadFrame<'a> {
    /// The renderer set the load streams into: which load this is.
    pub(crate) set: LevelSetId,
    /// The level's id 51, present whenever the level carries one, whether or
    /// not its lightmap streams.
    pub(crate) residency_set: Option<&'a CellResidencySetSection>,
    pub(crate) view: StreamingView<'a>,
    /// The load is held, undrawn, until its settle set is resident.
    pub(crate) settling: bool,
}

impl<'a> LoadFrame<'a> {
    /// The main view's cells, while the rest of what the frame draws is an
    /// optional demand. A settle waits on the mirror's cells as on any other.
    fn optional_beyond(&self) -> Option<&'a VisibleCells> {
        let view = &self.view;
        let optional = view.mirror_is_optional
            && !self.settling
            && !std::ptr::eq(view.main_visible_cells, view.visible_cells);
        optional.then_some(view.main_visible_cells)
    }
}

/// One load's part of a frame, with the level it streams.
#[derive(Debug, Clone, Copy)]
pub(crate) struct LevelFrame<'a> {
    /// The renderer set the load streams into: which load this is.
    pub(crate) set: LevelSetId,
    pub(crate) level: &'a LevelWorld,
    pub(crate) view: StreamingView<'a>,
    /// The load is held, undrawn, until its settle set is resident.
    pub(crate) settling: bool,
    /// Each mover's travel where it spawned, which lights a settling load. A
    /// drawn level's movers reach the renderer from its registry.
    pub(crate) movers: &'a [MoverTravel],
}

impl<'a> LevelFrame<'a> {
    fn load(&self) -> LoadFrame<'a> {
        LoadFrame {
            set: self.set,
            residency_set: self.level.cell_residency_set.as_ref(),
            view: self.view,
            settling: self.settling,
        }
    }
}

/// What one frame's streaming step admitted of one load against the frame's
/// one budget, per resource: the items each takes into its batch and their
/// decoded bytes.
pub(crate) type DrainAdmission = PerResource<ResourceAdmission>;

/// One load's SH batch, for the renderer set it fills.
#[derive(Debug)]
pub(crate) struct ShLoadBatch {
    pub(crate) set: LevelSetId,
    pub(crate) batch: ShDrainBatch,
}

/// What [`SessionStreaming::prepare_drains`] leaves for the frame's drains.
#[derive(Debug, Default)]
pub(crate) struct PreparedDrains {
    /// The SH batch of the load whose drains run first; its lightmap and probe
    /// batches wait in its sessions.
    pub(crate) sh: Option<ShLoadBatch>,
    /// A load beside the running level, begun and its offers admitted.
    beside: Option<(LevelSetId, BegunDrains)>,
}

/// One frame's streaming step, half done. The running load's SH batch goes to
/// [`SessionStreaming::drain_sh_streaming`] next, then `beside` to
/// [`SessionStreaming::run_beside_streaming_step`].
#[derive(Debug, Default)]
pub(crate) struct LevelStreamingStep<'a> {
    pub(crate) sh: Option<ShLoadBatch>,
    pub(crate) beside: BesideStep<'a>,
    /// The running load's, read by camera-route playback's rows.
    #[cfg_attr(not(feature = "dev-tools"), allow(dead_code))]
    pub(crate) admission: DrainAdmission,
}
