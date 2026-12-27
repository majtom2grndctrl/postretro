//! The maps of the mod that hold instances of a prefab, for a run that finds
//! no file of it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use crate::map::prefab::{Library, named_in, shown};
use crate::map::verbs::walk::maps_under;

/// The path of each, as a message names it.
pub(super) fn holders(library: &Library, prefab: &str) -> Result<Vec<String>, String> {
    let maps = maps_under(library.mod_root())?;
    let held = maps.iter().filter(|map| {
        let bytes = std::fs::read(map).unwrap_or_default();
        let named = named_in(&String::from_utf8_lossy(&bytes));
        named.iter().any(|held| held == prefab)
    });
    Ok(held.map(|map| shown(map)).collect())
}
