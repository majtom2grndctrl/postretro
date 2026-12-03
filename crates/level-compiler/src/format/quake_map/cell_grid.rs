// The Quake authoring grid translated into the cell-grid pitch: the largest
// power-of-two step of a map unit at or under the engine's cell ceiling.
// See: context/lib/build_pipeline.md §Source-format neutrality

use crate::map_format::MapFormat;
use crate::partition::CELL_CEILING_M;

/// The cell-grid pitch, in metres, a Quake-family map resolves: its grid's
/// steps are powers of two of a unit, so 1024 units, 26.0096 m, at the
/// 0.0254 m idTech2 unit. `None` when even one unit exceeds the ceiling.
pub(crate) fn cell_grid_pitch_m(format: MapFormat) -> Option<f64> {
    largest_doubling_step_at_or_under(format.units_to_meters(), CELL_CEILING_M)
}

/// The largest `unit_m × 2^k`, k ≥ 0, at or under `ceiling_m`. It rounds down,
/// never up: a step exactly at the ceiling is taken, one just over it gives
/// way to the step below. Doubling is exact in floating point, so the result
/// is the grid step's own value.
pub(crate) fn largest_doubling_step_at_or_under(unit_m: f64, ceiling_m: f64) -> Option<f64> {
    if unit_m.is_nan() || unit_m <= 0.0 || unit_m > ceiling_m {
        return None;
    }
    let mut step = unit_m;
    while step * 2.0 <= ceiling_m {
        step *= 2.0;
    }
    Some(step)
}
