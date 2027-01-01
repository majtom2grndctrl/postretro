//! What the map tool reads of git: a file at a revision, and the merge git
//! stopped over a map. Reads only: nothing here writes the index, the work
//! tree or the repository, and a command that would is named, never run.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

mod bases;
mod notice;
mod refusals;
mod runner;
mod sides;
mod stages;
mod stop;
#[cfg(test)]
pub(crate) mod tests;

pub(crate) use notice::Stops;
pub(crate) use runner::Repository;
pub(crate) use stop::{Stop, Version, stop};
