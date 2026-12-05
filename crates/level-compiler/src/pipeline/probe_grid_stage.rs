//! The SH probe grid and the affinity flood, laid out once per build before
//! the SH gates, for every SH reader after them.
//! See: context/lib/build_pipeline.md §Build Cache (SH analysis)

use std::time::Instant;

use super::runtime_cells::RuntimeCells;
use crate::geometry::GeometryResult;
use crate::probe_grid::ProbeGrid;
use crate::reporter::{Timings, WallSpan};
use crate::sh_bake::ShConfig;

/// The probe grid's Build Summary row: its layout and the flood's portal
/// graph. A light floods, and an affinity cell is located, in the row of the
/// stage that first reads it.
pub(super) const PROBE_GRID_ROW: &str = "Probe Grid";

/// Lay out the build's probe grid over the pre-atlas geometry and build the
/// affinity flood over the runtime cells' portals: the one grid and flood
/// the SH gates, the SH and delta bakes, the mover stages and the billboard
/// scatter read. No ray is traced.
pub(super) fn lay_out_probe_grid<'r>(
    geo_result: &GeometryResult,
    runtime: &'r RuntimeCells,
    sh_config: &ShConfig,
    timings: &mut Timings,
) -> ProbeGrid<'r> {
    let started = Instant::now();
    let grid = ProbeGrid::lay_out(
        geo_result,
        &runtime.cells.tree,
        &runtime.cells.exterior_cells,
        &runtime.portals,
        sh_config.probe_spacing,
    );
    timings.row(PROBE_GRID_ROW, WallSpan::since(started));
    grid
}
