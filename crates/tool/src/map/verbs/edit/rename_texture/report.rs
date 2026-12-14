//! What a `rename-texture` run prints: per map, the faces renamed or
//! unchanged and whether it was written; the run's warnings; and its
//! refusal or failed write. `--json` prints exactly one object whatever the
//! outcome once the maps are read.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write as _;

use super::super::retexture::{Retextured, faces_text};
use crate::map::output::Output;
use crate::map::save::batch::Unsaved;
use crate::map::verbs::json::{Fields, Json};

/// One run over every map it read.
pub(super) struct Run {
    pub(super) old: String,
    pub(super) new: String,
    pub(super) dry_run: bool,
    pub(super) json: bool,
    /// Each map read, in the order the paths reached it.
    pub(super) files: Vec<FileReport>,
    /// Warnings about the whole run, such as a running editor.
    pub(super) warnings: Vec<String>,
}

/// One map's part in the run.
pub(super) struct FileReport {
    /// The path as typed, or as a directory walk reached it.
    pub(super) name: String,
    /// The faces renamed, by the name each held as read.
    pub(super) renamed: Retextured,
    /// Faces named `<old>` that already hold `<new>` byte for byte.
    pub(super) held: usize,
    /// `--force-lock` flags, and faces left as they were.
    pub(super) notes: Vec<String>,
    /// About this map: a lost earlier write first, then a new name not
    /// found, without the `postretro map: <file>: ` prefix.
    pub(super) warnings: Vec<String>,
    /// Each refuses the run.
    pub(super) problems: Vec<String>,
    pub(super) written: bool,
}

impl FileReport {
    /// Faces named `<old>`, case aside, renamed or not.
    pub(super) fn matched(&self) -> usize {
        self.renamed.faces() + self.held
    }
}

/// How the run ended.
pub(super) enum Outcome {
    /// Every changed map written, or none under `--dry-run`.
    Done,
    /// Nothing written anywhere: each problem with its map's position.
    Refused(Vec<(usize, String)>),
    /// No map holds `<old>`; the close matches, as "did you mean …".
    Unmatched(Option<String>),
    /// A write failed partway: maps before it are written.
    Failed(Unsaved),
}

impl Run {
    /// Add each warning to its map's, after any lost-write warning.
    pub(super) fn warn(&mut self, warnings: Vec<(usize, String)>) {
        for (at, warning) in warnings {
            self.files[at].warnings.push(warning);
        }
    }

    pub(super) fn output(&self, outcome: &Outcome) -> Output {
        let mut stderr = String::new();
        for file in &self.files {
            for warning in &file.warnings {
                let _ = writeln!(stderr, "postretro map: {}: {warning}", file.name);
            }
        }
        for warning in &self.warnings {
            let _ = writeln!(stderr, "postretro map: {warning}");
        }
        let error = self.error(outcome);
        if let Some(error) = &error {
            stderr.push_str(&error.text);
        }
        let stdout = if self.json {
            self.json(error.as_ref())
        } else if matches!(outcome, Outcome::Done | Outcome::Failed(_)) {
            self.text(outcome)
        } else {
            String::new()
        };
        Output {
            code: if error.is_some() { 1 } else { 0 },
            stdout,
            stderr,
        }
    }

    fn error(&self, outcome: &Outcome) -> Option<Error> {
        match outcome {
            Outcome::Done => None,
            Outcome::Refused(problems) => {
                let mut message = String::from("refused; nothing written in any map");
                let mut files: Vec<&str> = Vec::new();
                for (at, problem) in problems {
                    let name = self.files[*at].name.as_str();
                    let _ = write!(message, "\n  {name}: {problem}");
                    if !files.contains(&name) {
                        files.push(name);
                    }
                }
                Some(Error::new(message, &files))
            }
            Outcome::Unmatched(close) => {
                let maps = self.files.len();
                let mut message = format!(
                    "no face in {maps} {} is named `{}`, case aside",
                    if maps == 1 { "map" } else { "maps" },
                    self.old
                );
                if let Some(close) = close {
                    let _ = write!(message, "; {close}?");
                }
                message.push_str("; nothing written");
                Some(Error::new(message, &[]))
            }
            Outcome::Failed(failed) => {
                let name = self.files[failed.file].name.as_str();
                let written: Vec<&str> = self.written().collect();
                let mut message = format!(
                    "{name}: {}; stopped after writing {} of {} changed maps",
                    failed.message,
                    written.len(),
                    self.changed()
                );
                if !written.is_empty() {
                    let _ = write!(message, ": {}", written.join(", "));
                }
                Some(Error::new(message, &[name]))
            }
        }
    }

    /// Maps the run renames faces in, written or not.
    fn changed(&self) -> usize {
        self.files
            .iter()
            .filter(|file| file.renamed.faces() > 0)
            .count()
    }

    fn written(&self) -> impl Iterator<Item = &str> {
        self.files
            .iter()
            .filter(|file| file.written)
            .map(|file| file.name.as_str())
    }

    /// Each map's line, its counts by old name and its notes, then the run.
    fn text(&self, outcome: &Outcome) -> String {
        let mut out = String::new();
        for file in &self.files {
            if file.renamed.faces() == 0 {
                let _ = writeln!(out, "{}: unchanged", file.name);
            } else {
                let status = if file.written {
                    "written"
                } else if self.dry_run {
                    "not written (dry run)"
                } else {
                    "not written"
                };
                let _ = writeln!(
                    out,
                    "{}: renamed {} to {}; {status}",
                    file.name,
                    faces_text(file.renamed.faces()),
                    self.new
                );
                out.push_str(&file.renamed.rows());
            }
            for note in &file.notes {
                let _ = writeln!(out, "note: {note}");
            }
        }
        let written = self.written().count();
        let maps = self.files.len();
        match outcome {
            Outcome::Failed(_) => {
                let _ = writeln!(
                    out,
                    "Stopped after writing {written} of {} changed maps. Reopen any \
                     written in TrenchBroom before saving there.",
                    self.changed()
                );
            }
            _ if self.dry_run => out.push_str("Dry run; no map is written.\n"),
            _ if written == 0 => out.push_str("Nothing changed; no map is written.\n"),
            _ => {
                let _ = writeln!(
                    out,
                    "Wrote {written} of {maps} maps. Reopen them in TrenchBroom before \
                     saving there."
                );
            }
        }
        out
    }

    fn json(&self, error: Option<&Error>) -> String {
        let strings = |list: &[String]| Json::Array(list.iter().cloned().map(Json::Str).collect());
        let files = self
            .files
            .iter()
            .map(|file| {
                Fields::new()
                    .with("file", file.name.as_str())
                    .with("written", file.written)
                    .with("renamed", file.renamed.json())
                    .with("notes", strings(&file.notes))
                    .with("warnings", strings(&file.warnings))
                    .build()
            })
            .collect();
        let mut fields = Fields::new()
            .with("old", self.old.as_str())
            .with("new", self.new.as_str())
            .with("dry_run", self.dry_run)
            .with("files", Json::Array(files))
            .with("warnings", strings(&self.warnings));
        if let Some(error) = error {
            fields.push(
                "error",
                Fields::new()
                    .with("kind", "refused")
                    .with("message", error.message.as_str())
                    .with("files", strings(&error.files)),
            );
        }
        fields.build().to_json()
    }
}

/// A run that refused or stopped: its message, without prefix, and the
/// maps it names.
struct Error {
    message: String,
    files: Vec<String>,
    /// The message for stderr, under the tool's prefix.
    text: String,
}

impl Error {
    fn new(message: String, files: &[&str]) -> Self {
        Self {
            text: format!("postretro map: {message}\n"),
            files: files.iter().map(|file| file.to_string()).collect(),
            message,
        }
    }
}
