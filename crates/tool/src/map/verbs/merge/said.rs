//! What a merge prints, as text and as `--json`: what it wrote, or what
//! stands in the way and the ways on.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::fmt::Write as _;

use super::versions::Versions;
use super::write::Wrote;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::lost_write::Loss;
use crate::map::output::Output;
use crate::map::query::diff::entries_json;
use crate::map::query::diff::report::Entry;
use crate::map::three_way::{Changes, Report, Stuck, Who};
use crate::map::verbs::json::{Fields, Json, strings};
use crate::map::verbs::read::diff_text;
use crate::map::verbs::refusal::NOTHING_WRITTEN;

/// A merge that wrote nothing, over conflicts or over a lock.
pub(super) struct Conflicted<'c> {
    pub(super) file: &'c str,
    pub(super) versions: &'c Versions,
    pub(super) report: &'c Report,
    pub(super) prefer: Option<Who>,
    pub(super) lost: &'c Option<Loss>,
    /// What stderr was told before the run, which `--json` lists too.
    pub(super) told: &'c [String],
}

/// A merge that came to one map.
pub(super) struct Written<'w> {
    pub(super) file: &'w str,
    pub(super) versions: &'w Versions,
    pub(super) ours: &'w Index<'w>,
    pub(super) result: &'w Index<'w>,
    /// From `ours` to the result.
    pub(super) entries: &'w [Entry],
    /// `None` where one side is written as it stands.
    pub(super) report: Option<&'w Report>,
    pub(super) since: Option<Changes>,
    pub(super) lost: &'w Option<Loss>,
    /// As in [`Conflicted`].
    pub(super) told: &'w [String],
    pub(super) wrote: &'w Wrote,
}

fn sides(versions: &Versions) -> String {
    format!(
        "ours is {}, theirs is {}",
        versions.ours.name, versions.theirs.name
    )
}

/// What to say of the last write to the map, where no side holds it.
fn lost(loss: &Option<Loss>) -> Vec<String> {
    let said = loss.iter().flat_map(|loss| {
        [
            format!("warning: {}", loss.changes()),
            "note: neither ours nor theirs holds it, so the merge does not. Redo any change \
             still wanted."
                .to_string(),
        ]
    });
    said.collect()
}

fn indented(out: &mut String, text: &str, by: &str) {
    for line in text.lines() {
        let _ = writeln!(out, "{by}{line}");
    }
}

fn did(out: &mut String, versions: &Versions, stuck: &Stuck, by: &str) {
    let base = match &versions.bases[..] {
        [first, _, ..] => &first.name,
        _ => "the base",
    };
    for (who, changes) in Who::BOTH.into_iter().zip(&stuck.did) {
        let _ = writeln!(out, "{by}{}:", who.word());
        match changes.is_empty {
            true => indented(out, &format!("as {base} has it"), &format!("{by}  ")),
            false => indented(out, &changes.text, &format!("{by}  ")),
        }
    }
}

fn stuck_json(stuck: &Stuck) -> Json {
    let why = stuck.why.iter().cloned().map(Json::Str).collect();
    let [ours, theirs] = stuck.did.each_ref().map(|changes| changes.json.clone());
    Fields::new()
        .with("why", Json::Array(why))
        .with("ours", ours)
        .with("theirs", theirs)
        .build()
}

fn count(count: usize, one: &str, many: &str) -> String {
    format!("{count} {}", if count == 1 { one } else { many })
}

impl Conflicted<'_> {
    pub(super) fn output(&self, json: bool) -> Output {
        let message = self.message();
        let mut stderr = String::new();
        let lost = lost(self.lost);
        for line in &lost {
            let _ = writeln!(stderr, "postretro map: {}: {line}", self.file);
        }
        let _ = writeln!(stderr, "postretro map: {}: {message}", self.file);
        self.details(&mut stderr);
        let report = self.report;
        let stdout = if json {
            let error = Fields::new()
                .with("kind", "refused")
                .with("message", message);
            let conflicts = match self.is_over_locks() {
                true => Vec::new(),
                false => report.conflicts.iter().map(stuck_json).collect(),
            };
            let fields = Fields::new()
                .with("file", self.file)
                .with("error", error.build())
                .with("ours", self.versions.ours.name.as_str())
                .with("theirs", self.versions.theirs.name.as_str())
                .with("conflicts", Json::Array(conflicts))
                .with("lacking", report.lacking.json.clone())
                .with("locked", strings(&report.locked))
                .with("warnings", strings(&[self.told, &lost].concat()));
            fields.build().to_json()
        } else {
            String::new()
        };
        Output {
            code: 1,
            stdout,
            stderr,
        }
    }

    /// Whether only a lock is in the way, which no side taken settles.
    fn is_over_locks(&self) -> bool {
        !self.report.locked.is_empty()
    }

    fn message(&self) -> String {
        let what = match self.is_over_locks() {
            true => count(
                self.report.locked.len(),
                "object would change in a locked region",
                "objects would change in a locked region",
            ),
            false => count(self.report.conflicts.len(), "conflict", "conflicts"),
        };
        format!("{NOTHING_WRITTEN}: {what}; {}", sides(self.versions))
    }

    fn details(&self, out: &mut String) {
        let again = |flags: &str| {
            let words = self.versions.command(self.file);
            match self.prefer.filter(|_| self.is_over_locks()) {
                Some(who) => format!("`{words} --prefer {} {flags}`", who.word()),
                None => format!("`{words} {flags}`"),
            }
        };
        if self.is_over_locks() {
            for locked in &self.report.locked {
                let _ = writeln!(out, "  {locked}");
            }
            let _ = writeln!(
                out,
                "Ask whoever locked the region. To write all the same: {}",
                again("--force-lock"),
            );
            self.lacking(out);
            return;
        }
        for stuck in &self.report.conflicts {
            for (at, why) in stuck.why.iter().enumerate() {
                let _ = writeln!(out, "{}{why}", if at == 0 { "- " } else { "  " });
            }
            did(out, self.versions, stuck, "    ");
        }
        self.lacking(out);
        let _ = writeln!(
            out,
            "To settle each conflict by one side: {} or {}. To take some of each: set in {} what \
             theirs should win, then {}.",
            again("--prefer ours"),
            again("--prefer theirs"),
            self.versions.ours_file(self.file),
            again("--prefer ours"),
        );
    }

    /// What only `theirs` changed, which a plain `git add` would drop.
    fn lacking(&self, out: &mut String) {
        if self.report.lacking.is_empty {
            return;
        }
        let file = self.versions.ours_file(self.file);
        let drops = match self.versions.add {
            Some(_) => ", so a `git add` now would drop it",
            None => "",
        };
        let _ = writeln!(out, "theirs changed this too, and {file} lacks it{drops}:");
        indented(out, &self.report.lacking.text, "    ");
    }
}

impl Written<'_> {
    pub(super) fn output(&self, json: bool) -> Output {
        let mut stderr = String::new();
        let warnings = self.warnings();
        for warning in &warnings {
            let _ = writeln!(stderr, "postretro map: {}: {warning}", self.file);
        }
        Output {
            code: 0,
            stdout: if json {
                self.json(warnings)
            } else {
                self.text()
            },
            stderr,
        }
    }

    fn warnings(&self) -> Vec<String> {
        let report = self.report.iter();
        let found = report.flat_map(|report| {
            let forced = report
                .locked
                .iter()
                .map(|locked| format!("written over a lock: {locked}"));
            forced.chain(report.warnings.iter().cloned())
        });
        let found = found.map(|warning| format!("warning: {warning}"));
        let lost = lost(self.lost).into_iter();
        lost.chain(found).chain(self.wrote.notice.clone()).collect()
    }

    fn dropped(&self) -> &[Stuck] {
        self.report.map_or(&[], |report| &report.conflicts)
    }

    fn json(&self, warnings: Vec<String>) -> String {
        let mut fields = Fields::new()
            .with("file", self.file)
            .with("written", self.wrote.written)
            .with("ours", self.versions.ours.name.as_str())
            .with("theirs", self.versions.theirs.name.as_str());
        if let Json::Object(changes) = entries_json(self.ours, self.result, self.entries).build() {
            for (key, value) in changes {
                fields.push(&key, value);
            }
        }
        let settled = self.dropped().iter().map(stuck_json).collect();
        fields.push("settled", Json::Array(settled));
        fields.push(
            "since_stop",
            self.since.as_ref().map(|changes| changes.json.clone()),
        );
        fields.push("git_add", self.versions.add.clone());
        fields.push("warnings", strings(&[self.told, &warnings].concat()));
        fields.build().to_json()
    }

    fn text(&self) -> String {
        let mut out = format!("{}\n", sides(self.versions));
        out += &diff_text(self.ours, self.result, self.entries);
        if let Some(since) = self.since.as_ref().filter(|since| !since.is_empty) {
            let _ = writeln!(out, "{} was changed since git stopped:", self.file);
            indented(&mut out, &since.text, "    ");
        }
        if !self.dropped().is_empty() {
            let _ = writeln!(
                out,
                "settled by the side preferred; the other side's is dropped:"
            );
            for stuck in self.dropped() {
                for (at, why) in stuck.why.iter().enumerate() {
                    let _ = writeln!(out, "{}{why}", if at == 0 { "- " } else { "  " });
                }
                did(&mut out, self.versions, stuck, "    ");
            }
        }
        let file = self.file;
        let _ = match self.wrote.written {
            true => writeln!(
                out,
                "Wrote {file}. Reopen it in TrenchBroom before saving there."
            ),
            false => writeln!(out, "Nothing changed; {file} holds the merge already."),
        };
        if let Some(add) = &self.versions.add {
            let _ = writeln!(out, "To tell git that the map is merged: {add}");
        }
        out
    }
}

impl Versions {
    /// The command line of this merge, its flags aside.
    fn command(&self, file: &str) -> String {
        let words = match self.files() {
            Some(files) => format!("{} -o {}", files.join(" "), shell_word(file)),
            None => shell_word(file).into_owned(),
        };
        format!("postretro map merge {words}")
    }

    /// The file that holds `ours`.
    fn ours_file<'v>(&'v self, file: &'v str) -> &'v str {
        match self.files() {
            Some(_) => &self.ours.name,
            None => file,
        }
    }
}
