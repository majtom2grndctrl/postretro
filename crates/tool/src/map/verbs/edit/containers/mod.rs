//! The verbs that make groups and layers, move objects between them and
//! dissolve groups, one file each.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod carry;
pub(super) mod group;
#[cfg(test)]
mod group_tests;
pub(super) mod layer;
#[cfg(test)]
mod layer_tests;
#[cfg(test)]
mod lock_tests;
pub(super) mod put;
#[cfg(test)]
mod put_tests;
#[cfg(test)]
mod samples;
pub(super) mod ungroup;
#[cfg(test)]
mod ungroup_tests;
