//! The maps of a mod by the prefabs their instances name, for a run that has
//! to know whether a prefab's name is free.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::library::{Library, shown};
use super::name::named_in;
use crate::map::verbs::walk::maps_under;

/// Every map of one mod, with the names it holds.
pub(crate) struct Holders {
    held: Vec<(PathBuf, Vec<String>)>,
    /// Each map that cannot be read, as a message names it, and why. It may
    /// hold any name.
    pub(crate) unread: Vec<(String, String)>,
}

impl Holders {
    pub(crate) fn of(library: &Library) -> Result<Self, String> {
        let mut holders = Self {
            held: Vec::new(),
            unread: Vec::new(),
        };
        for map in maps_under(library.mod_root())? {
            match std::fs::read(&map) {
                Ok(bytes) => {
                    let names = named_in(&String::from_utf8_lossy(&bytes));
                    holders.held.push((map, names));
                }
                Err(error) => holders.unread.push((shown(&map), error.to_string())),
            }
        }
        Ok(holders)
    }

    /// Each map with an instance of `prefab`, in path order.
    pub(crate) fn paths(&self, prefab: &str) -> impl Iterator<Item = &Path> {
        let held = self.held.iter();
        let held = held.filter(move |(_, names)| names.iter().any(|name| name == prefab));
        held.map(|(map, _)| map.as_path())
    }

    /// [`Holders::paths`], as a message names them.
    pub(crate) fn of_prefab(&self, prefab: &str) -> Vec<String> {
        self.paths(prefab).map(shown).collect()
    }

    pub(super) fn names(&self) -> BTreeSet<&str> {
        let names = self.held.iter().flat_map(|(_, names)| names);
        names.map(String::as_str).collect()
    }
}
