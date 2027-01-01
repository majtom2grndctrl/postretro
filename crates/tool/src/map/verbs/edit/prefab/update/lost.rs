//! The writes a save has dropped from the files a run reads, for `--json`:
//! the front end says the same on stderr.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::map::lost_write::lost_on_disk;
use crate::map::prefab::{Library, named_in};

/// Read before the run writes, which replaces the records.
pub(super) struct Losses<'c> {
    /// Where the records live; `None` where nobody asks.
    cache: Option<&'c Path>,
    /// Each file asked about so far.
    told: BTreeSet<PathBuf>,
}

impl<'c> Losses<'c> {
    pub(super) fn new(cache: Option<&'c Path>) -> Self {
        Self {
            cache,
            told: BTreeSet::new(),
        }
    }

    pub(super) fn of_map(&mut self, map: &str) -> Vec<String> {
        self.of(Path::new(map), map)
    }

    /// Those from the prefabs the map at `map`, of `text`, holds instances
    /// of, each with its file.
    pub(super) fn of_prefabs(&mut self, map: &str, text: &str) -> Vec<String> {
        if self.cache.is_none() {
            return Vec::new();
        }
        let library = Library::of_map(Path::new(map));
        let mut lost = Vec::new();
        for prefab in named_in(text) {
            let shown = library.shown(&prefab);
            let said = self.of(&library.path(&prefab), &shown).into_iter();
            lost.extend(said.map(|said| format!("{shown}: {said}")));
        }
        lost
    }

    /// What is lost from the file at `path`, which the caller names `shown`.
    fn of(&mut self, path: &Path, shown: &str) -> Vec<String> {
        let Some(cache) = self.cache else {
            return Vec::new();
        };
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !self.told.insert(real) {
            return Vec::new();
        }
        lost_on_disk(cache, path).map_or_else(Vec::new, |loss| loss.messages(shown))
    }
}
