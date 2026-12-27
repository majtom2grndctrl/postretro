//! Prefabs and their instances, read: what one holds, the version a name
//! gives, and the state each instance of a map is in. Nothing here writes.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod content;
mod digest;
mod facing;
mod library;
mod name;
mod parameters;
mod projection;
mod reasons;
mod refused;
mod same;
mod state;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
pub(crate) mod test_mod;
#[cfg(test)]
pub(crate) mod tests;
mod ways;

use crate::map::view::{Bounds, View};

pub(crate) use content::protected_keys;
pub(crate) use library::{Library, Unusable, prefab_of_file};
pub(crate) use name::{InstanceName, is_allowed};
pub(crate) use parameters::{Parameter, listed, parameters};
pub(crate) use reasons::Reason;
pub(crate) use refused::{LABEL, label_wanted, refused};
pub(crate) use state::{
    Changes, Edit, InstanceLink, Source, State, holds_instance, instance_links, instance_links_with,
};
#[cfg(test)]
pub(crate) use tests::version_of;

/// The bounds of all `view` holds: a prefab's, measured from its pivot.
pub(crate) fn bounds(view: &View<'_>) -> Option<Bounds> {
    let entities = view.entities.iter().map(|entity| entity.bounds);
    let brushes = view.brushes.iter().map(|brush| brush.bounds);
    entities.chain(brushes).reduce(Bounds::union)
}
