//! Prefabs and their instances, read: what one holds, the version a name
//! gives, and whether an instance holds what its prefab holds. Nothing here
//! writes.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod content;
mod digest;
mod facing;
mod projection;
mod same;
#[cfg(test)]
mod tests;

pub(crate) use content::{Content, Reads};
pub(crate) use digest::{matches_version, version};
pub(crate) use same::same;
