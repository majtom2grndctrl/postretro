//! Per-camera-cell reflection-probe fit: the cell→probe relation, pinned
//! cells, and each class's fit set over id 51 at a lead and reflection
//! distance. Reads cell bounds and bindings only, never a camera pose.
//! See: context/lib/resource_management.md §5.3

pub(crate) mod face_bounds;
pub(crate) mod fit_sets;
pub(crate) mod pins;
pub(crate) mod relation;

#[cfg(test)]
pub(crate) mod census;
#[cfg(test)]
mod census_heavy_tests;
#[cfg(test)]
pub(crate) mod census_tap;
#[cfg(test)]
mod test_fixtures;
