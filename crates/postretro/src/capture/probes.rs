// Capture's streamed reflection-probe preload and its report block.
// See: context/lib/rendering_pipeline.md §4 (Reflection-probe residency), §7.8

use anyhow::{Context, Result};
use postretro_level_loader::LevelWorld;

use crate::render::Renderer;
use crate::render_preparation::VisibleRenderPreparation;
use crate::session::probe_residency::{
    PreloadedProbes, ProbeLevelData, ProbeLevelView, ProbePreloadSummary, preload_probes,
};
use crate::streaming::cell_demand::CellDemand;
use crate::streaming::cluster_hints::ClusterHints;

/// The probe preload a capture rendered with: `None` where the level's
/// probes are all-resident or absent, so nothing streamed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CaptureProbeResidency {
    pub(super) streamed: Option<ProbePreloadSummary>,
}

impl CaptureProbeResidency {
    /// Drawn probes the pools refused for capacity, which draw unbound;
    /// `None` where probes do not stream.
    pub(super) fn refused(&self) -> Option<usize> {
        self.streamed.map(|summary| summary.total_refused())
    }

    /// World probes in drawn cells left undemanded because the captured pose
    /// has no camera cell (solid or exterior): an upper bound on those
    /// drawing unbound, since the reflection-distance test needs the cell's
    /// bounds. `None` where probes do not stream.
    pub(super) fn undemanded_without_cell(&self) -> Option<usize> {
        self.streamed.map(|summary| summary.undemanded_without_cell)
    }
}

/// Make the captured view's probes resident before any captured frame, as
/// Settling makes a level entry's: the view's mandatory probes and every
/// probe its main view draws (never the planar mirror's cells alone), world
/// probes past the reflection distance never among them, installed settled
/// so they draw at full weight from the first frame. A drawn probe past its
/// pool takes the miss policy and the capture report counts it. The
/// pools never change until another view preloads.
/// `hints` is the level's id 49. `preloaded` is what earlier views' preloads
/// left, and this one's on return: a probe both views want is not read again,
/// and a view from a solid or exterior pose keeps the cell they held.
pub(crate) fn preload_capture_probes(
    world: &LevelWorld,
    renderer: &mut Renderer,
    visible_render: &VisibleRenderPreparation,
    hints: Option<&ClusterHints>,
    preloaded: &mut PreloadedProbes,
) -> Result<CaptureProbeResidency> {
    let Some(view) = ProbeLevelView::of(world) else {
        return Ok(CaptureProbeResidency::default());
    };
    let residency_set = world
        .cell_residency_set
        .as_ref()
        .context("[Capture] a level streaming its probes carries no id 51")?;
    let set = renderer
        .active_level_set()
        .context("[Capture] no level set holds the probe pools")?;
    let data = ProbeLevelData::build(view, hints)?;
    // Capture never sets L: its view demands at the level's default lead.
    let cells = CellDemand::new(residency_set.max_lead).frame(
        residency_set,
        visible_render.stats.camera_cell,
        visible_render.stats.path,
        &visible_render.visible_cells,
    );
    // Capture waits for every batch: a probe draws from the drain that asks.
    renderer.land_reflection_probes_synchronously(set)?;
    let summary = preload_probes(
        data,
        &view.section.probes,
        set,
        crate::probe_streaming::controller::ProbeDemandFrame {
            cells,
            main_view_cells: &visible_render.visible_cells,
        },
        preloaded,
        |batch| renderer.drain_reflection_probe_residency(batch),
    )
    .context("[Capture] reflection probe preload")?;
    Ok(CaptureProbeResidency {
        streamed: Some(summary),
    })
}
