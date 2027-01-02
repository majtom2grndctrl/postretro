//! Prefabs and their instances, read: what one holds, the version a name
//! gives, and the state each instance of a map is in. Nothing here writes.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

mod content;
mod contents;
mod digest;
mod facing;
#[cfg(test)]
mod facing_tests;
mod fit;
mod holders;
mod keeps;
mod library;
mod name;
mod pairs;
mod parameters;
mod places;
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
mod unedited;
mod unprotected;
mod values;
mod ways;
#[cfg(test)]
mod ways_tests;

use crate::map::view::{Bounds, View};

pub(crate) use content::{Misplaced, Reads, protected_keys, stands_square};
pub(crate) use contents::Contents;
pub(crate) use fit::Fit;
pub(crate) use holders::Holders;
pub(crate) use keeps::Keeps;
pub(crate) use library::{Library, Unusable, prefab_of_file, shown};
pub(crate) use name::{InstanceName, is_allowed, named_in, plain};
pub(crate) use pairs::{Pairs, Side};
pub(crate) use parameters::{Parameter, listed, parameters};
pub(crate) use reasons::Reason;
#[cfg(test)]
pub(crate) use reasons::Unfit;
pub(crate) use rebuilt::Rebuilt;
pub(crate) use refused::{LABEL, Refused, label_wanted, refused, refused_in};
pub(crate) use renamed::{Behind, Rename, Renamed};
pub(crate) use same::{ORIGIN, may_be_wrapped, same_brush, same_entity, same_facing};
pub(crate) use state::{
    Changes, Copy, Edit, InstanceLink, Source, State, holds_instance, instance_links,
    instance_links_with, instances,
};
#[cfg(test)]
pub(crate) use tests::version_of;
pub(crate) use unedited::{hold_alike, is_as_named};
pub(crate) use unprotected::{Unprotected, is_plain};
pub(crate) use values::{
    Changed, Comparison, Cut, Held, Labelled, Mend, Value, differing, is_read, mends, protecting,
};
pub(crate) use ways::{Across, Adopt, Here, apart, instance_around, placed};

/// How many things of one kind a message names.
pub(crate) const NAMED: usize = 5;

/// The first few of `all`, and how many more there are.
pub(crate) fn some_of(all: &[String]) -> String {
    let first = all.iter().take(NAMED).map(String::as_str);
    let first = first.collect::<Vec<_>>().join(", ");
    match all.len().saturating_sub(NAMED) {
        0 => first,
        more => format!("{first} and {more} more"),
    }
}

/// The bounds of all `view` holds: a prefab's, measured from its pivot.
pub(crate) fn bounds(view: &View<'_>) -> Option<Bounds> {
    let entities = view.entities.iter().map(|entity| entity.bounds);
    let brushes = view.brushes.iter().map(|brush| brush.bounds);
    entities.chain(brushes).reduce(Bounds::union)
}
