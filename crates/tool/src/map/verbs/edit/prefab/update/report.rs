//! What an `update-prefabs` run prints: per map, every instance with its
//! state, what was done with it, and why one was left. `--json` prints one
//! object whatever the outcome once the arguments are read.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::fmt::Write as _;

use super::super::super::many::{Ended, Error, strings};
use crate::map::output::Output;
use crate::map::verbs::json::{Fields, Json};

/// One run over every map it read.
pub(super) struct Run {
    /// `None` under `--all`.
    pub(super) prefab: Option<String>,
    pub(super) overwrite: bool,
    pub(super) dry_run: bool,
    pub(super) json: bool,
    /// Each map read, in the order the paths reached it.
    pub(super) files: Vec<FileReport>,
    /// What a save dropped from a prefab's file, for `--json` alone, as the
    /// front end prints it.
    pub(super) lost: Vec<String>,
    /// Warnings about the whole run, such as a running editor.
    pub(super) warnings: Vec<String>,
}

pub(super) struct FileReport {
    /// The path as typed, or as a directory walk reached it.
    pub(super) name: String,
    pub(super) instances: Vec<Row>,
    /// What the writes were flagged with or left to know.
    pub(super) notes: Vec<String>,
    /// Without the `postretro map: <file>: ` prefix.
    pub(super) warnings: Vec<String>,
    /// As [`Run::lost`], for this map.
    pub(super) lost: Vec<String>,
    /// Whether the run writes this map, but for `--dry-run`.
    pub(super) changed: bool,
    pub(super) written: bool,
}

impl FileReport {
    /// The map `name`, before anything is known of its instances.
    pub(super) fn of(name: String, lost: Vec<String>) -> Self {
        Self {
            name,
            instances: Vec::new(),
            notes: Vec::new(),
            warnings: Vec::new(),
            lost,
            changed: false,
            written: false,
        }
    }
}

/// The instances one write reaches: a link, or one alone.
pub(super) struct Row {
    /// Each by its descriptor.
    pub(super) copies: Vec<String>,
    pub(super) prefab: String,
    /// As the run found them.
    pub(super) state: &'static str,
    pub(super) done: Done,
    /// Why they were left, and the ways out.
    pub(super) reasons: Vec<String>,
    pub(super) notes: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Done {
    Nothing,
    Renamed,
    Rebuilt,
    Gone,
    Left,
}

impl Done {
    fn word(self) -> &'static str {
        match self {
            Self::Nothing => "none",
            Self::Renamed => "renamed",
            Self::Rebuilt => "rebuilt",
            Self::Gone => "gone",
            Self::Left => "left",
        }
    }

    fn text(self) -> &'static str {
        match self {
            Self::Nothing => "nothing to do",
            Self::Renamed => "named for the prefab's version now",
            Self::Rebuilt => "rebuilt",
            Self::Gone => "gone: the instance around it was rebuilt without it",
            Self::Left => "left as it is",
        }
    }
}

impl Run {
    pub(super) fn output(&self, error: Option<&Error>, stopped: bool) -> Output {
        let mut stderr = String::new();
        for file in &self.files {
            for warning in &file.warnings {
                let _ = writeln!(stderr, "postretro map: {}: {warning}", file.name);
            }
        }
        for warning in &self.warnings {
            let _ = writeln!(stderr, "postretro map: {warning}");
        }
        if let Some(error) = error {
            stderr.push_str(&error.text());
        }
        let stdout = if self.json {
            self.json(error)
        } else if error.is_none() || stopped {
            self.text(stopped)
        } else {
            String::new()
        };
        Output {
            code: error.map_or(0, |error| error.code),
            stdout,
            stderr,
        }
    }

    pub(super) fn changed(&self) -> usize {
        self.files.iter().filter(|file| file.changed).count()
    }

    pub(super) fn written(&self) -> Vec<&str> {
        let written = self.files.iter().filter(|file| file.written);
        written.map(|file| file.name.as_str()).collect()
    }

    /// A map with no instance the run looks at has no line.
    fn text(&self, stopped: bool) -> String {
        let mut out = String::new();
        let held = self.files.iter().filter(|file| !file.instances.is_empty());
        for file in held {
            let status = match file {
                FileReport { written: true, .. } => "written",
                FileReport { changed: false, .. } => "unchanged",
                _ if self.dry_run => "not written (dry run)",
                _ => "not written",
            };
            let _ = writeln!(out, "{}: {status}", file.name);
            for row in &file.instances {
                let _ = writeln!(
                    out,
                    "  {}: `{}`, {}; {}",
                    row.copies.join(" "),
                    row.prefab,
                    row.state,
                    row.done.text()
                );
                for reason in &row.reasons {
                    let _ = writeln!(out, "    {reason}");
                }
                for note in &row.notes {
                    let _ = writeln!(out, "    note: {note}");
                }
            }
            for note in &file.notes {
                let _ = writeln!(out, "note: {note}");
            }
        }
        if out.is_empty() {
            let what = match &self.prefab {
                Some(prefab) => format!("instance of `{prefab}`"),
                None => "prefab instance".to_string(),
            };
            let _ = writeln!(out, "No {what} in {} read.", maps(self.files.len()));
        }
        let ended = Ended {
            failed: stopped,
            dry_run: self.dry_run,
            written: self.written().len(),
            changed: self.changed(),
            maps: self.files.len(),
        };
        out.push_str(&ended.line());
        out
    }

    fn json(&self, error: Option<&Error>) -> String {
        let files = self.files.iter().map(|file| {
            let instances = file.instances.iter().map(Row::json).collect();
            Fields::new()
                .with("file", file.name.as_str())
                .with("written", file.written)
                .with("instances", Json::Array(instances))
                .with("notes", strings(&file.notes))
                .with(
                    "warnings",
                    strings(&[&file.lost[..], &file.warnings].concat()),
                )
                .build()
        });
        let mut fields = Fields::new();
        if let Some(prefab) = &self.prefab {
            fields.push("prefab", prefab.as_str());
        }
        fields.push("overwrite", self.overwrite);
        fields.push("dry_run", self.dry_run);
        fields.push("files", Json::Array(files.collect()));
        let warnings = [&self.lost[..], &self.warnings].concat();
        fields.push("warnings", strings(&warnings));
        if let Some(error) = error {
            fields.push("error", error.json());
        }
        fields.build().to_json()
    }
}

impl Row {
    fn json(&self) -> Json {
        let copies = self.copies.iter().map(|copy| Json::Str(copy.clone()));
        Fields::new()
            .with("copies", Json::Array(copies.collect()))
            .with("prefab", self.prefab.as_str())
            .with("state", self.state)
            .with("done", self.done.word())
            .with("reasons", strings(&self.reasons))
            .with("notes", strings(&self.notes))
            .build()
    }
}

pub(super) fn maps(count: usize) -> String {
    match count {
        1 => "1 map".to_string(),
        count => format!("{count} maps"),
    }
}
