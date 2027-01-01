//! The verbs over prefabs and their instances, what an edit inside an
//! instance warns of, and the judgement on the protected values a run gave.
//! What an instance is, and its state, is `map::prefab`'s.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

#[cfg(test)]
mod adopt_tests;
#[cfg(test)]
mod adopt_ways_tests;
mod contents;
mod doubts;
pub(super) mod edited;
#[cfg(test)]
mod edited_tests;
pub(super) mod extract;
#[cfg(test)]
mod extract_tests;
mod instance;
pub(super) mod place;
#[cfg(test)]
pub(super) mod place_tests;
pub(super) mod placed;
pub(super) mod protect;
#[cfg(test)]
mod protect_tests;
mod rebuild;
mod saved;
#[cfg(test)]
mod saved_tests;
mod steps;
mod taken;
mod twins;
pub(super) mod update;
#[cfg(test)]
mod update_held_tests;
#[cfg(test)]
pub(super) mod update_tests;
#[cfg(test)]
mod update_ways_tests;
pub(super) mod values;
#[cfg(test)]
pub(super) mod values_tests;
#[cfg(test)]
mod walk_tests;
pub(super) mod worked;
