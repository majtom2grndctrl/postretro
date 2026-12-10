//! Per-camera-cell reflection-probe fit: the cell→probe relation, pinned
//! cells, each class's fit set over id 51 at a lead and reflection distance,
//! and the drops that hold every set within its class's ceiling. Reads cell
//! bounds and bindings only, never a camera pose.
//! See: context/lib/resource_management.md §5.3

pub(crate) mod apply;
pub(crate) mod drops;
pub(crate) mod face_bounds;
pub(crate) mod fit_sets;
pub(crate) mod pins;
pub(crate) mod relation;

pub(crate) use apply::{CellFitScene, ClassCeilings, fit_probes, section_fit};

#[cfg(test)]
pub(crate) mod census;
#[cfg(test)]
mod census_heavy_tests;
#[cfg(test)]
pub(crate) mod census_tap;
#[cfg(test)]
mod fit_stage_tests;
#[cfg(test)]
mod test_fixtures;
