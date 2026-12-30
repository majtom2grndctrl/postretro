//! A prefab file saved in one run with the map an instance of it stands in:
//! both are tested before either is written, and the prefab goes first.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashSet;
use std::path::PathBuf;

use crate::map::document::{Document, NodeId};
use crate::map::edit::Finished;
use crate::map::prefab::Source;
use crate::map::save::Opened;
use crate::map::save::batch::{Batch, Unsaved};
use crate::map::verbs::json::Fields;

pub(super) struct Beside {
    /// The file as the run names it.
    pub(super) file: String,
    pub(super) path: PathBuf,
    /// The prefab as read; `None` for one the run makes.
    pub(super) opened: Option<Opened>,
    pub(super) read: Document,
    pub(super) finished: Finished,
    /// Its name, and what it holds once written.
    pub(super) prefab: String,
    pub(super) source: Source,
    /// The instances the run rebuilds from it that were instances before.
    pub(super) updated: HashSet<NodeId>,
    /// What to do when the map's write fails after the prefab's.
    pub(super) if_map_fails: String,
}

/// A file the run did not write, and why.
pub(super) struct Failed {
    pub(super) file: String,
    pub(super) message: String,
}

impl Beside {
    /// Write the prefab, then the map `name`.
    pub(super) fn save(
        self,
        cache: Option<PathBuf>,
        name: &str,
        opened: Opened,
        read: Document,
        finished: Finished,
    ) -> Result<(), Failed> {
        let mut batch = Batch::new(cache);
        match self.opened {
            Some(opened) => batch.add(self.file, opened, self.read, Some(self.finished)),
            None => batch.add_new(self.file, self.path, self.read, self.finished),
        }
        batch.add(name.to_string(), opened, read, Some(finished));
        let failed = |unsaved: Unsaved| Failed {
            file: batch.files()[unsaved.file].name.clone(),
            message: unsaved.message,
        };
        let saved = match batch.save() {
            Ok(saved) => saved,
            Err(unsaved) => {
                let first = unsaved.into_iter().next();
                return Err(failed(first.expect("a reason nothing was written")));
            }
        };
        match saved.failed.map(failed) {
            None => Ok(()),
            Some(failed) if saved.written.is_empty() => Err(Failed {
                message: format!("{}, and nothing else was written", failed.message),
                ..failed
            }),
            Some(failed) => Err(Failed {
                message: format!("{}. {}", failed.message, self.if_map_fails),
                ..failed
            }),
        }
    }

    pub(super) fn json(&self, written: bool) -> Fields {
        Fields::new()
            .with("file", self.file.as_str())
            .with("version", self.source.version.to_string())
            .with("written", written)
    }
}
