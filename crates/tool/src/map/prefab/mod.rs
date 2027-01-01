//! Prefabs and their instances, read: what one holds, the version a name
//! gives, and the state each instance of a map is in. Nothing here writes.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod content;
mod digest;
mod facing;
#[cfg(test)]
mod facing_tests;
mod fit;
mod holders;
mod library;
mod name;
mod parameters;
mod projection;
mod reasons;
mod rebuilt;
mod refused;
mod renamed;
mod same;
mod state;
#[cfg(test)]
mod state_tests;
#[cfg(test)]
pub(crate) mod test_mod;
#[cfg(test)]
pub(crate) mod tests;
mod values;
mod ways;
#[cfg(test)]
mod ways_tests;

use crate::map::view::{Bounds, View};

pub(crate) use content::{Misplaced, Reads, protected_keys, stands_square};
pub(crate) use fit::Fit;
pub(crate) use holders::Holders;
pub(crate) use library::{Library, Unusable, prefab_of_file, shown};
pub(crate) use name::{InstanceName, Stamp, is_allowed, named_in, plain};
pub(crate) use parameters::{Parameter, listed, parameters};
pub(crate) use reasons::Reason;
#[cfg(test)]
pub(crate) use reasons::Unfit;
pub(crate) use rebuilt::Rebuilt;
pub(crate) use refused::{LABEL, Refused, label_wanted, refused, refused_in};
pub(crate) use renamed::{Behind, Rename, Renamed};
pub(crate) use same::{same_brush, same_entity};
pub(crate) use state::{
    Changes, Copy, Edit, InstanceLink, Source, State, holds_instance, instance_links,
    instance_links_with, instances,
};
#[cfg(test)]
pub(crate) use tests::version_of;
pub(crate) use values::{
    Changed, Comparison, Cut, Held, Labelled, Mend, Value, differing, is_read, mends, protecting,
};
pub(crate) use ways::{Across, Adopt, Here, instance_around, place};

/// The bounds of all `view` holds: a prefab's, measured from its pivot.
pub(crate) fn bounds(view: &View<'_>) -> Option<Bounds> {
    let entities = view.entities.iter().map(|entity| entity.bounds);
    let brushes = view.brushes.iter().map(|brush| brush.bounds);
    entities.chain(brushes).reduce(Bounds::union)
}
