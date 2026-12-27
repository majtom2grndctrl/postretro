//! The verbs that make groups and layers, move objects between them,
//! dissolve groups and cut links, one file each.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(super) mod carry;
mod cut;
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
pub(super) mod samples;
pub(super) mod ungroup;
#[cfg(test)]
mod ungroup_tests;
pub(super) mod unlink;
#[cfg(test)]
mod unlink_tests;
