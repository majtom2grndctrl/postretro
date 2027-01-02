//! The writes a save has dropped from the files a run reads, and those git is
//! stopped over, for `--json`: the front end says the same on stderr.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::map::lost_write::lost_on_disk;
use crate::map::prefab::{Library, named_in};
use crate::map::verbs::edit::Seams;

/// Read before the run writes, which replaces the records.
pub(super) struct Notices<'c> {
    /// `None` where nobody asks.
    seams: Option<&'c Seams<'c>>,
    /// Each file asked about so far.
    told: BTreeSet<PathBuf>,
}

impl<'c> Notices<'c> {
    pub(super) fn new(seams: Option<&'c Seams<'c>>) -> Self {
        Self {
            seams,
            told: BTreeSet::new(),
        }
    }

    pub(super) fn of_map(&mut self, map: &str) -> Vec<String> {
        self.of(Path::new(map), map)
    }

    /// Those from the prefabs the map at `map`, of `text`, holds instances
    /// of, each with its file.
    pub(super) fn of_prefabs(&mut self, map: &str, text: &str) -> Vec<String> {
        if self.seams.is_none() {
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

    /// What is lost from the file at `path`, which the caller names `shown`,
    /// and that git is stopped over it.
    fn of(&mut self, path: &Path, shown: &str) -> Vec<String> {
        let Some(seams) = self.seams else {
            return Vec::new();
        };
        let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
        if !self.told.insert(real) {
            return Vec::new();
        }
        let lost = seams
            .cache
            .as_deref()
            .and_then(|cache| lost_on_disk(cache, path));
        let mut said = lost.map_or_else(Vec::new, |loss| loss.messages(shown));
        said.extend(seams.stops.messages(path, shown));
        said
    }
}
