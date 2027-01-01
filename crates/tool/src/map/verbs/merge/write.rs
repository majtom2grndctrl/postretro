//! Where a merge writes, and the record it leaves as an edit does: an
//! editor's save can undo a merge too.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::path::Path;

use super::versions::Read;
use crate::map::document::Document;
use crate::map::editor;
use crate::map::lost_write::{self, Loss};
use crate::map::output::Failure;
use crate::map::save::create::{self, Uncreated};
use crate::map::save::{self, Opened};
use crate::map::verbs::edit::{Seams, record_rewrite};
use crate::map::verbs::refusal::{Refusal, usage};

pub(super) struct Target {
    /// As typed.
    pub(super) name: String,
    /// `None` for a file the merge makes. Opened before any version is read,
    /// so that a write meanwhile is seen.
    opened: Option<Opened>,
}

/// What became of the target.
pub(super) struct Wrote {
    pub(super) written: bool,
    /// What to say where TrenchBroom may hold the map open.
    pub(super) notice: Option<String>,
}

impl Target {
    pub(super) fn of(name: &str) -> Result<Self, Refusal> {
        let path = Path::new(name);
        // Every verb that walks a folder looks for it.
        if path.extension().is_none_or(|end| end != "map") {
            return Err(usage(format!(
                "merge: a map's file name ends in `.map`, and `{name}` does not"
            )));
        }
        let fail =
            |message: String| Refusal::failure(Some(name.to_string()), Failure::Input(message));
        let opened = match create::check(path) {
            Ok(()) => None,
            Err(Uncreated::Exists) => Some(save::open(path).map_err(fail)?),
            Err(reason) => return Err(fail(uncreated(reason))),
        };
        Ok(Self {
            name: name.to_string(),
            opened,
        })
    }

    pub(super) fn path(&self) -> &Path {
        Path::new(&self.name)
    }

    /// What of the last write to the map neither side holds: the merge writes
    /// over it, or it was lost before.
    pub(super) fn lost(&self, seams: &Seams<'_>, read: &Read) -> Option<Loss> {
        let root = seams.cache.as_deref()?;
        let of = |side: &Document| lost_write::lost(root, self.path(), side, &side.print());
        let (ours, theirs) = (of(&read.ours)?, of(&read.theirs)?);
        let held = ours.objects.len();
        let objects: Vec<_> = ours
            .objects
            .into_iter()
            .filter(|object| theirs.objects.contains(object))
            .collect();
        let reverted = ours.reverted && theirs.reverted && objects.len() == held;
        (!objects.is_empty()).then_some(Loss { objects, reverted })
    }

    /// Put `result` in the file, unless it holds that already.
    pub(super) fn write(
        &self,
        seams: &Seams<'_>,
        result: &Document,
        read: &Read,
    ) -> Result<Wrote, String> {
        let text = result.print();
        if self.opened.as_ref().is_some_and(|held| held.text == text) {
            return Ok(Wrote {
                written: false,
                notice: None,
            });
        }
        // What the file held, for the record; where it was no map, `ours`.
        let held = self.opened.as_ref();
        let held = held.and_then(|held| Document::parse(held.text.clone()).ok());
        match &self.opened {
            Some(opened) => opened.replace_with(&text)?,
            None => create::create(self.path(), &text).map_err(uncreated)?,
        }
        if let Some(root) = &seams.cache {
            let before = held.as_ref().unwrap_or(&read.ours);
            record_rewrite(root, self.path(), before, result);
        }
        Ok(Wrote {
            written: true,
            notice: editor::write_notice(seams.detector.detect()),
        })
    }
}

fn uncreated(reason: Uncreated) -> String {
    match reason {
        Uncreated::Exists => "another program wrote it meanwhile; nothing written".to_string(),
        Uncreated::NoFolder(folder) => format!(
            "there is no folder `{}` to write it in; make the folder first",
            folder.display()
        ),
        Uncreated::Failed(error) => format!("{error}; nothing written"),
    }
}
