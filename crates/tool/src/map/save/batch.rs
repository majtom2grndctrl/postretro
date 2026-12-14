//! Several maps saved as one run. Every map is planned before any is
//! written; the save's own tests (changed on disk since read, read-only)
//! run on every map the run changes before the first write, so a refusal
//! anywhere writes nothing anywhere; then each changed map is replaced
//! atomically on its own, in order. A write that fails partway stops the
//! run, and the result says which maps were written. `rename-texture` saves
//! through it, and `update-prefabs` is to.
//!
//! See: context/lib/build_pipeline.md §Edit verbs · context/research/map-editor-cli.md §6.4

use std::path::{Path, PathBuf};

use super::Opened;
use crate::map::document::Document;
use crate::map::edit::Finished;
use crate::map::lost_write::{self, Loss};
use crate::map::verbs::edit::record_write;

/// The maps of one run, each as read with what the run plans for it.
pub(crate) struct Batch {
    /// Where lost-write records live; `None` reads and keeps none.
    cache: Option<PathBuf>,
    files: Vec<BatchFile>,
}

/// One map of a batch.
pub(crate) struct BatchFile {
    /// The map as the run names it in messages: the path as typed, or as a
    /// directory walk reached it.
    pub(crate) name: String,
    opened: Opened,
    /// The map as read, for the lost-write record of a write.
    read: Document,
    /// The text and tree the run writes; `None` when it changes nothing.
    planned: Option<Finished>,
    /// What a save since the last tool write to this map dropped, read when
    /// the map joined the batch, before any write.
    pub(crate) loss: Option<Loss>,
}

impl BatchFile {
    /// Whether the run writes this map.
    pub(crate) fn changes(&self) -> bool {
        self.planned.is_some()
    }
}

/// A map the batch did not write, and why, without the map's name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Unsaved {
    /// Its position in the batch.
    pub(crate) file: usize,
    pub(crate) message: String,
}

/// What a save wrote.
#[derive(Debug, PartialEq)]
pub(crate) struct Saved {
    /// The maps written, by position in the batch, in order.
    pub(crate) written: Vec<usize>,
    /// The write that failed and stopped the run; its message says the map
    /// was left as it was, not that nothing was written. Maps after it were
    /// not tried; maps before it stay written.
    pub(crate) failed: Option<Unsaved>,
}

#[cfg(test)]
thread_local! {
    /// Runs once on this thread between the plan and the pre-check: a
    /// test's way to change a map on disk after the run read it.
    pub(crate) static AFTER_PLAN: std::cell::RefCell<Option<Box<dyn FnOnce()>>> =
        std::cell::RefCell::new(None);
}

impl Batch {
    pub(crate) fn new(cache: Option<PathBuf>) -> Self {
        Self {
            cache,
            files: Vec::new(),
        }
    }

    /// Add a map with its plan: `planned` is the finished transaction, or
    /// `None` when the run changes nothing in it. A plan that prints the
    /// map's own text changes nothing either. The map's lost-write record
    /// is read now, so every loss is read before any write.
    pub(crate) fn add(
        &mut self,
        name: String,
        opened: Opened,
        read: Document,
        planned: Option<Finished>,
    ) {
        let loss = self
            .cache
            .as_deref()
            .and_then(|root| lost_write::lost(root, Path::new(&name), &read, &opened.text));
        let planned = planned.filter(|finished| finished.text != opened.text);
        self.files.push(BatchFile {
            name,
            opened,
            read,
            planned,
            loss,
        });
    }

    pub(crate) fn files(&self) -> &[BatchFile] {
        &self.files
    }

    /// The save's own tests on every map the run changes, and only those:
    /// one that changed on disk since it was read, or is read-only, would
    /// refuse its write. Reads only. A folder that refuses the temporary
    /// file is not tested here: that fails at the write.
    pub(crate) fn check(&self) -> Vec<Unsaved> {
        #[cfg(test)]
        if let Some(hook) = AFTER_PLAN.with(|hook| hook.borrow_mut().take()) {
            hook();
        }
        self.files
            .iter()
            .enumerate()
            .filter(|(_, file)| file.changes())
            .filter_map(|(at, file)| {
                file.opened
                    .check()
                    .err()
                    .map(|message| Unsaved { file: at, message })
            })
            .collect()
    }

    /// Write every changed map. First [`Batch::check`] runs on each; any
    /// finding refuses the whole batch, nothing written. Then each map is
    /// replaced atomically in order, its own save testing it once more,
    /// and a write record is stored for each map written. The first write
    /// that fails stops the run.
    pub(crate) fn save(&self) -> Result<Saved, Vec<Unsaved>> {
        let refused = self.check();
        if !refused.is_empty() {
            return Err(refused);
        }
        let mut written = Vec::new();
        for (at, file) in self.files.iter().enumerate() {
            let Some(planned) = &file.planned else {
                continue;
            };
            if let Err(message) = file.opened.replace_partway(&planned.text) {
                return Ok(Saved {
                    written,
                    failed: Some(Unsaved { file: at, message }),
                });
            }
            if let Some(root) = &self.cache {
                record_write(root, Path::new(&file.name), &file.read, &planned.doc);
            }
            written.push(at);
        }
        Ok(Saved {
            written,
            failed: None,
        })
    }
}
