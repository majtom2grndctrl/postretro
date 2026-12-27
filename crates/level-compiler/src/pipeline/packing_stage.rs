//! Packing and what follows it: the PRL write, its always-run bound
//! sub-rows, the build cache's finish, and the Build Summary's details.
//! See: context/lib/build_pipeline.md §Progress reporting, controls, and logging

use std::sync::Arc;
use std::time::Instant;

use super::finalized_publication::{FinalizedPrlPackInputs, write_finalized_prl};
use super::stage_costs::recut::BrushSources;
use super::{StageId, begin_stage, finish_stage, stage_units};
use crate::mover_light_gate::MoverLightSummary;
use crate::mover_probe_channel::DepthReservation;
use crate::reflection_probes::ProbePoolReport;
use crate::reporter::{BuildSummary, CostCauses, Reporter, Timings, WallSpan};
use crate::sh_bake::ProbeDepthTiles;
use crate::surface_classes::SurfaceClasses;
use crate::{Args, cache};

/// The Build Summary row after Packing: filing the brush sources, the
/// cache's promotion and sweep, and the summary's detail blocks.
pub(super) const BUILD_FINISH_ROW: &str = "Build Finish";

/// What Packing writes, and what the Build Summary reports after it.
pub(super) struct PackingInputs<'a> {
    pub(super) args: &'a Args,
    /// When the build started, for the summary's total.
    pub(super) started: Instant,
    /// Every finished section the PRL carries.
    pub(super) pack: FinalizedPrlPackInputs<'a>,
    pub(super) stage_cache: &'a Option<cache::StageCache>,
    pub(super) brush_sources: &'a BrushSources,
    pub(super) surface_classes: &'a SurfaceClasses,
    /// The skies' block; empty for a level with none.
    pub(super) sky_lines: Vec<String>,
    pub(super) mover_light_summary: &'a MoverLightSummary,
    pub(super) probe_depth_tiles: &'a ProbeDepthTiles,
    pub(super) mover_depth_reservation: &'a DepthReservation,
    pub(super) mover_bounce_summary: Vec<String>,
    pub(super) mover_placement_summary: Option<String>,
    pub(super) cost_causes: CostCauses,
    pub(super) timings: Timings,
    pub(super) reporter: &'a Arc<dyn Reporter>,
}

/// The Packing stage, then the cache's finish and the Build Summary.
pub(super) fn pack_and_summarize(inputs: PackingInputs<'_>) -> anyhow::Result<()> {
    let PackingInputs {
        args,
        started,
        pack,
        stage_cache,
        brush_sources,
        surface_classes,
        sky_lines,
        mover_light_summary,
        probe_depth_tiles,
        mover_depth_reservation,
        mover_bounce_summary,
        mover_placement_summary,
        cost_causes,
        mut timings,
        reporter,
    } = inputs;
    let stage_start = begin_stage(reporter.as_ref(), StageId::Packing);
    let probe_pools = ProbePoolReport::of(pack.reflection_probes);
    let footprint = write_finalized_prl(pack)?;
    // Id-50 cluster chunks, served or encoded, plus one always-fresh unit
    // for the rest of the pack: serialising and writing run every build.
    stage_units::settled(
        reporter.as_ref(),
        StageId::Packing,
        footprint.chunk_memo.served as usize,
        footprint.chunk_memo.encoded as usize + 1,
    );
    finish_stage(
        &mut timings,
        reporter.as_ref(),
        StageId::Packing,
        stage_start,
        true,
    );
    // Timed inside Packing, which writes them; listed because they run on
    // every build.
    timings.sub_row(
        StageId::Packing.label(),
        "SH bound",
        footprint.sh_mandatory.elapsed,
    );
    timings.sub_row(
        StageId::Packing.label(),
        "Lightmap bound",
        footprint.lightmap_pool.elapsed,
    );

    let finish_start = Instant::now();
    // Promoted first, so the ceiling the cache lines report prices this
    // build's set as the next build's sweep will.
    let cache_lines = stage_cache.as_ref().map_or_else(Vec::new, |cache| {
        // Filed in this build's use set before it is promoted.
        brush_sources.file(cache);
        cache.finish_successful_build(args.cache_max_bytes);
        cache.summary_lines(args.cache_max_bytes)
    });
    let lightmap_family_bytes =
        footprint.payload_bytes_of(&crate::mover_light_gate::LIGHTMAP_FAMILY);
    let mut details = surface_classes.lines();
    details.extend(sky_lines);
    details.extend(mover_light_summary.lines(lightmap_family_bytes));
    details.extend(footprint.sh_mandatory.lines());
    details.push(probe_depth_tiles.summary_line(
        mover_depth_reservation.shrunk_cap,
        mover_depth_reservation.live,
    ));
    details.extend(mover_bounce_summary);
    details.extend(mover_placement_summary);
    details.extend(footprint.lightmap_pool.lines());
    details.extend(footprint.seam_share.lines());
    details.extend(probe_pools.lines());
    details.extend(cache_lines);
    // One instant ends the last row and Total, so nothing after it is
    // left unrowed.
    let finished = WallSpan::since(finish_start);
    timings.row(BUILD_FINISH_ROW, finished);
    let mut summary = BuildSummary::new(
        timings.into_rows(),
        finished.end.saturating_duration_since(started),
        details,
    );
    summary.cost_causes = cost_causes;
    reporter.finalize(summary);

    Ok(())
}
