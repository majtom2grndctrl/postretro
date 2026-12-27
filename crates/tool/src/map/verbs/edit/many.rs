//! How a run over many maps ends, whatever it does to each: every changed
//! map written, or a refusal, a failed write or an unread map, with the
//! maps each names.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;

use crate::map::output::Failure;
use crate::map::save::batch::Unsaved;
use crate::map::verbs::json::{Fields, Json};

/// A run that refused or stopped: its kind and exit status as every edit
/// verb gives them, its message without prefix, and the maps it names.
pub(super) struct Error {
    /// `refused` (exit status 1) or `input` (exit status 2).
    kind: &'static str,
    pub(super) code: i32,
    message: String,
    files: Vec<String>,
}

impl Error {
    pub(super) fn refused(message: String, files: &[&str]) -> Self {
        Self {
            kind: "refused",
            code: 1,
            files: files.iter().map(|file| file.to_string()).collect(),
            message,
        }
    }

    /// Nothing written anywhere, for each problem with its map.
    pub(super) fn every_map(problems: &[(&str, &str)]) -> Self {
        let mut message = String::from("refused; nothing written in any map");
        let mut files: Vec<&str> = Vec::new();
        for &(name, problem) in problems {
            let _ = write!(message, "\n  {name}: {problem}");
            if !files.contains(&name) {
                files.push(name);
            }
        }
        Self::refused(message, &files)
    }

    /// The write of map `name` failed, after those of `written`, of the
    /// `changed` maps the run was to write.
    pub(super) fn partway(name: &str, failed: &Unsaved, written: &[&str], changed: usize) -> Self {
        // The failed map's message says it was left as it was. One that ends
        // in advice ends a sentence, so the count starts the next.
        let stopped = if failed.message.ends_with('.') {
            " Stopped"
        } else {
            "; stopped"
        };
        let mut message = format!(
            "{name}: {}{stopped} after writing {} of {changed} changed maps",
            failed.message,
            written.len(),
        );
        if !written.is_empty() {
            let _ = write!(message, ": {}", written.join(", "));
        }
        // A failed write refuses, as it does in every edit verb.
        Self::refused(message, &[name])
    }

    /// Map `name`, or the project above it, could not be read.
    pub(super) fn unopened(name: &str, failure: &Failure) -> Self {
        let (code, kind, message) = match failure {
            Failure::Usage(message) | Failure::Input(message) => (2, "input", message),
            Failure::Refused(message) => (1, "refused", message),
        };
        Self {
            kind,
            code,
            ..Self::refused(format!("{name}: {message}"), &[name])
        }
    }

    /// The message for stderr, under the tool's prefix.
    pub(super) fn text(&self) -> String {
        format!("postretro map: {}\n", self.message)
    }

    pub(super) fn json(&self) -> Fields {
        Fields::new()
            .with("kind", self.kind)
            .with("message", self.message.as_str())
            .with("files", strings(&self.files))
    }
}

/// The last line of a run's text: how many maps it wrote of the `maps` it
/// read, or where a failed write stopped it among those `changed`.
pub(super) struct Ended {
    pub(super) failed: bool,
    pub(super) dry_run: bool,
    pub(super) written: usize,
    pub(super) changed: usize,
    pub(super) maps: usize,
}

impl Ended {
    pub(super) fn line(&self) -> String {
        let Self {
            written,
            changed,
            maps,
            ..
        } = self;
        if self.failed {
            format!(
                "Stopped after writing {written} of {changed} changed maps. Reopen any written \
                 in TrenchBroom before saving there.\n"
            )
        } else if self.dry_run {
            "Dry run; no map is written.\n".to_string()
        } else if *written == 0 {
            "Nothing changed; no map is written.\n".to_string()
        } else {
            format!(
                "Wrote {written} of {maps} maps. Reopen them in TrenchBroom before saving there.\n"
            )
        }
    }
}

pub(super) fn strings(list: &[String]) -> Json {
    Json::Array(list.iter().cloned().map(Json::Str).collect())
}
