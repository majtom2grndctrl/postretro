//! The verbs over prefabs and their instances, and what an edit inside an
//! instance warns of. What an instance is, and its state, is
//! `map::prefab`'s.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

pub(super) mod edited;
#[cfg(test)]
mod edited_tests;
mod instance;
pub(super) mod place;
#[cfg(test)]
mod place_tests;
pub(super) mod protect;
#[cfg(test)]
mod protect_tests;
