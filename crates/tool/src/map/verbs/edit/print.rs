//! An edit run's report, as text and as `--json`: what changed between the
//! first map and the last, the face verbs' counts, the alignment new faces
//! took, and what the run has to say.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::fmt::Write as _;

use super::chain::How;
use super::face::FaceReport;
use super::new_face_report;
use super::session::Notes;
use crate::map::edit::new_face::Resolved;
use crate::map::index::Index;
use crate::map::output::Output;
use crate::map::query::diff::entries_json;
use crate::map::query::diff::report::Entry;
use crate::map::select::bound::Bound;
use crate::map::verbs::json::{Fields, Json};
use crate::map::verbs::read::diff_text;

/// All a run that did not refuse has to print.
pub(super) struct Report<'r> {
    pub(super) file: &'r str,
    pub(super) how: &'r How,
    pub(super) written: bool,
    /// The prefab the run writes beside the map.
    pub(super) prefab: Option<&'r Prefab>,
    pub(super) before: &'r Index<'r>,
    pub(super) after: &'r Index<'r>,
    pub(super) entries: &'r [Entry],
    /// Each face verb's counts, by its line of a recipe.
    pub(super) face_reports: &'r [(Option<usize>, FaceReport)],
    pub(super) new_faces: &'r [(String, Resolved)],
    /// What a recipe's names hold at its end; `None` for a verb run alone.
    pub(super) names: Option<&'r Bound>,
    pub(super) notes: &'r Notes,
    /// What the last write lost, as `--json` lists it.
    pub(super) lost: &'r [String],
}

/// A prefab file written, or to be, in one run with the map.
pub(super) struct Prefab {
    pub(super) file: String,
    pub(super) json: Fields,
}

impl Report<'_> {
    pub(super) fn output(&self) -> Output {
        let mut stderr = String::new();
        let mut printed: Vec<&String> = Vec::new();
        for warning in &self.notes.warnings {
            if !printed.contains(&warning) {
                printed.push(warning);
                let _ = writeln!(stderr, "postretro map: {}: {warning}", self.file);
            }
        }
        Output {
            code: 0,
            stdout: if self.how.json {
                self.json()
            } else {
                self.text()
            },
            stderr,
        }
    }

    fn json(&self) -> String {
        let mut fields = Fields::new()
            .with("file", self.file)
            .with("written", self.written)
            .with("dry_run", self.how.dry_run);
        if let Some(prefab) = self.prefab {
            fields.push("prefab", prefab.json.clone());
        }
        let changes = entries_json(self.before, self.after, self.entries).build();
        if let Json::Object(changes) = changes {
            for (key, value) in changes {
                fields.push(&key, value);
            }
        }
        match self.names {
            // One verb's counts stand under a key of their own.
            None => {
                for (_, report) in self.face_reports {
                    fields.push(report.key(), report.json());
                }
            }
            Some(names) => {
                let edits = self.face_reports.iter().map(|(line, report)| {
                    Fields::new()
                        .with("line", line.unwrap_or_default())
                        .with(report.key(), report.json())
                        .build()
                });
                fields.push("face_edits", Json::Array(edits.collect()));
                fields.push("names", self.names_json(names));
            }
        }
        fields.push("new_faces", new_face_report::json(self.new_faces));
        let strings =
            |list: Vec<&String>| Json::Array(list.into_iter().cloned().map(Json::Str).collect());
        fields.push("notes", strings(self.notes.notes.iter().collect()));
        let warnings = self.lost.iter().chain(&self.notes.warnings).collect();
        fields.push("warnings", strings(warnings));
        fields.build().to_json()
    }

    /// Each bound name with the descriptors of what it holds, in file order.
    fn names_json(&self, names: &Bound) -> Fields {
        let mut fields = Fields::new();
        for (name, held) in names {
            let view = &self.after.view;
            let mut objects: Vec<_> = held.iter().filter_map(|&id| view.object_at(id)).collect();
            objects.sort_by_key(|&object| self.after.file_order(object));
            let descriptors = objects
                .into_iter()
                .map(|object| Json::descriptor(self.after.descriptor(object)))
                .collect();
            fields.push(name, Json::Array(descriptors));
        }
        fields
    }

    fn text(&self) -> String {
        let mut out = diff_text(self.before, self.after, self.entries);
        for (line, report) in self.face_reports {
            if let Some(line) = line {
                let _ = write!(out, "line {line}: ");
            }
            out.push_str(&report.text());
        }
        out.push_str(&new_face_report::text(self.new_faces));
        for note in &self.notes.notes {
            let _ = writeln!(out, "note: {note}");
        }
        let file = self.file;
        let prefab = self.prefab.map(|prefab| &prefab.file);
        let _ = if self.written {
            let files = match prefab {
                Some(prefab) => format!("{prefab} and {file}. Reopen them"),
                None => format!("{file}. Reopen it"),
            };
            writeln!(out, "Wrote {files} in TrenchBroom before saving there.")
        } else if let Some(prefab) = prefab {
            writeln!(
                out,
                "Dry run; {prefab} was not written, and {file} is unchanged."
            )
        } else if self.how.dry_run {
            writeln!(out, "Dry run; {file} is unchanged.")
        } else {
            writeln!(out, "Nothing changed; {file} is unchanged.")
        };
        out
    }
}
