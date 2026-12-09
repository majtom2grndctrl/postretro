//! The edit verbs: `set`, `unset`, `add`, `remove`, `move`. Each opens one
//! map, resolves its selection once against the file as read, runs its
//! operations as one transaction, reports every object it changed, and
//! writes atomically unless `--dry-run`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod light;
#[cfg(test)]
mod light_tests;
#[cfg(test)]
mod lock_tests;
mod refs;
#[cfg(test)]
mod refs_tests;
mod set;
#[cfg(test)]
pub(crate) mod tests;

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use super::args::Args;
use super::json::{Fields, Json};
use super::{Input, Loaded, Refusal, exactly_one, find_all, read_words, usage};
use crate::map::document::{Document, NodeId};
use crate::map::edit::lock::Locks;
use crate::map::edit::{Transaction, report};
use crate::map::editor::{self, Detector};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::lost_write::{self, Change, ObjectText, WrittenObject};
use crate::map::output::{Failure, Output};
use crate::map::query::diff::report::{Entry, Sizes};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::save::{self, Opened};
use crate::map::view::ObjectId;

/// Every edit verb but `merge-brushes`, for dispatch and help.
pub(crate) const EDIT_VERBS: &[&str] = &["set", "unset"];

/// What a run reaches outside the map: where lost-write records live, and
/// how it asks whether TrenchBroom runs. Tests pass their own.
pub(crate) struct Seams<'a> {
    pub(crate) cache: Option<PathBuf>,
    pub(crate) detector: &'a dyn Detector,
}

impl Seams<'static> {
    /// The user's cache and the host's process list.
    pub(crate) fn system() -> Self {
        Self {
            cache: lost_write::cache_root(),
            detector: &editor::System,
        }
    }
}

/// The options each edit verb takes besides `--json`, `--help` and `--all`.
pub(in crate::map::verbs) fn switches(verb: &str) -> &'static [&'static str] {
    match verb {
        "set" => &["--dry-run", "--undeclared", "--force-lock", "--with-refs"],
        _ => &["--dry-run", "--force-lock", "--with-refs"],
    }
}

/// Run one edit verb.
pub(in crate::map::verbs) fn execute(
    verb: &str,
    args: &Args,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    match verb {
        "set" => set::set(args, seams),
        "unset" => set::unset(args, seams),
        _ => Err(usage(format!("unknown map command `{verb}`"))),
    }
}

/// One map opened for editing, read as an [`Input`] so the read surface's
/// selection runs on it unchanged.
pub(super) struct Opening {
    pub(super) opened: Opened,
    pub(super) input: Input,
}

pub(super) fn open(path: &str) -> Result<Opening, Refusal> {
    let typed = path.to_string();
    let fail = |failure| Refusal::failure(Some(typed.clone()), failure);
    if Path::new(path).is_dir() {
        return Err(fail(Failure::Input(
            "an edit takes one map, not a directory".to_string(),
        )));
    }
    let opened = save::open(Path::new(path)).map_err(|message| fail(Failure::Input(message)))?;
    let document = Document::parse(opened.text.clone())
        .map_err(|error| fail(Failure::Input(error.to_string())))?;
    Ok(Opening {
        opened,
        input: Input {
            typed: typed.clone(),
            is_directory: false,
            maps: vec![Loaded {
                file: typed,
                document,
            }],
        },
    })
}

/// The objects `terms` select: one, or any number with `--all`.
pub(super) fn select(
    input: &Input,
    index: &Index<'_>,
    terms: &[String],
    all: bool,
) -> Result<Vec<ObjectId>, Refusal> {
    let indices = std::slice::from_ref(index);
    let words = read_words(input, indices, terms)?;
    let found = find_all(input, indices, &words)?;
    exactly_one(input, indices, &found, terms, Some(all))?;
    Ok(found
        .objects
        .into_iter()
        .map(|(_, object)| object)
        .collect())
}

/// The entity node an object stands for, if it is one entity.
pub(super) fn entity_node(index: &Index<'_>, object: ObjectId) -> Option<NodeId> {
    let view = &index.view;
    let position = match object {
        ObjectId::Worldspawn => view.worldspawn?,
        ObjectId::Entity(entity) => view.entities[entity].source,
        _ => return None,
    };
    Some(view.document.entities[position].id)
}

/// A refusal naming each object's problem, one per line.
pub(super) fn refused(input: &Input, problems: &[String]) -> Refusal {
    let mut message = String::from("refused; nothing written");
    for problem in problems {
        let _ = write!(message, "\n  {problem}");
    }
    Refusal::failure(Some(input.typed.clone()), Failure::Refused(message))
}

/// Refuse, or flag under `--force-lock`, an edit to `object` as read: one
/// of a locked region's own objects always refuses; one inside a locked
/// region refuses unless forced.
pub(super) fn check_lock(
    locks: &Locks,
    index: &Index<'_>,
    object: ObjectId,
    common: &Common,
    notes: &mut Notes,
    problems: &mut Vec<String>,
) {
    let descriptor = shell_word(index.descriptor(object)).into_owned();
    if let Some(region) = locks.own(index, object) {
        problems.push(format!(
            "{descriptor} belongs to locked region `{region}`; no flag edits a locked \
             region's own entities or brushes"
        ));
        return;
    }
    for hit in locks.object(index, object) {
        if common.force_lock {
            notes
                .notes
                .push(format!("{descriptor}: changed inside {hit} (--force-lock)"));
        } else {
            problems.push(format!(
                "{descriptor} is in {hit}; pass --force-lock only when the author asks for it"
            ));
        }
    }
}

/// What a run says besides its changes.
#[derive(Default)]
pub(super) struct Notes {
    /// Facts about the edit, such as a rounding.
    pub(super) notes: Vec<String>,
    /// Things the author may want to know before going on, without the
    /// `postretro map: <file>: ` prefix. Repeats print once.
    pub(super) warnings: Vec<String>,
}

/// Flags every edit verb reads.
pub(super) struct Common {
    pub(super) dry_run: bool,
    pub(super) json: bool,
    /// Edit objects inside locked regions, flagging each.
    pub(super) force_lock: bool,
    /// Rewrite the map references a rename leaves.
    pub(super) with_refs: bool,
}

impl Common {
    pub(super) fn of(args: &Args) -> Self {
        Self {
            dry_run: args.switch("--dry-run"),
            json: args.json,
            force_lock: args.switch("--force-lock"),
            with_refs: args.switch("--with-refs"),
        }
    }
}

/// Finish the transaction, report it, and write unless `--dry-run`.
pub(super) fn conclude(
    opening: &Opening,
    index: &Index<'_>,
    run: Transaction<'_>,
    notes: Notes,
    common: &Common,
    seams: &Seams<'_>,
) -> Result<Output, Refusal> {
    let input = &opening.input;
    let file = input.typed.as_str();
    let mut notes = notes;
    let before_objects = report::objects(&index.view);
    let describe = |entity: &crate::map::document::Entity| match before_objects.get(&entity.id) {
        Some(&object) => shell_word(index.descriptor(object)).into_owned(),
        None => format!(
            "the new {}{}",
            entity.classname(),
            entity
                .property("origin")
                .map(|origin| format!(" at {origin}"))
                .unwrap_or_default()
        ),
    };
    let problems = light::check(run.before, &run.doc, describe, &mut notes);
    if !problems.is_empty() {
        return Err(refused(input, &problems));
    }
    let finished = run
        .finish()
        .map_err(|message| Refusal::failure(Some(file.to_string()), Failure::Refused(message)))?;
    let after = Index::build(&finished.doc);
    let sizes = TextureSizes::for_map(Path::new(file));
    let entries = report::entries(
        index,
        &after,
        &Sizes {
            old: &sizes,
            new: &sizes,
        },
    );

    let mut warnings = notes.warnings;
    let changed = finished.text != opening.opened.text;
    let write = changed && !common.dry_run;
    if write {
        opening
            .opened
            .replace_with(&finished.text)
            .map_err(|message| {
                Refusal::failure(Some(file.to_string()), Failure::Refused(message))
            })?;
        if let Some(notice) = editor::write_notice(seams.detector.detect()) {
            warnings.push(notice);
        }
        if let Some(root) = &seams.cache {
            lost_write::store(
                root,
                Path::new(file),
                &finished.doc,
                written_objects(index, &after, &entries),
            );
        }
    }

    let mut stderr = String::new();
    let mut printed: Vec<&String> = Vec::new();
    for warning in &warnings {
        if !printed.contains(&warning) {
            printed.push(warning);
            let _ = writeln!(stderr, "postretro map: {file}: {warning}");
        }
    }
    if common.json {
        let mut fields = Fields::new()
            .with("file", file)
            .with("written", write)
            .with("dry_run", common.dry_run);
        if let Json::Object(more) =
            crate::map::query::diff::entries_json(index, &after, &entries).build()
        {
            for (key, value) in more {
                fields.push(&key, value);
            }
        }
        let strings = |list: &[String]| Json::Array(list.iter().cloned().map(Json::Str).collect());
        fields.push("notes", strings(&notes.notes));
        fields.push("warnings", strings(&warnings));
        return Ok(Output {
            code: 0,
            stdout: fields.build().to_json(),
            stderr,
        });
    }
    let mut stdout = super::read::diff_text(index, &after, &entries);
    for note in &notes.notes {
        let _ = writeln!(stdout, "note: {note}");
    }
    if write {
        let _ = writeln!(
            stdout,
            "Wrote {file}. Reopen it in TrenchBroom before saving there."
        );
    } else if common.dry_run {
        let _ = writeln!(stdout, "Dry run; {file} is unchanged.");
    } else {
        let _ = writeln!(stdout, "Nothing changed; {file} is unchanged.");
    }
    Ok(Output {
        code: 0,
        stdout,
        stderr,
    })
}

/// What the lost-write record keeps of a write: each changed, added or
/// removed object's content. Objects only readdressed changed nothing.
fn written_objects(before: &Index<'_>, after: &Index<'_>, entries: &[Entry]) -> Vec<WrittenObject> {
    use crate::map::query::diff::report::Report;
    entries
        .iter()
        .filter(|entry| !matches!(entry.reports.as_slice(), [Report::Readdressed]))
        .filter_map(|entry| {
            let (change, index, object) = match (entry.old, entry.new) {
                (Some(_), Some(new)) => (Change::Changed, after, new),
                (None, Some(new)) => (Change::Added, after, new),
                (Some(old), None) => (Change::Removed, before, old),
                (None, None) => return None,
            };
            let keys_only = matches!(change, Change::Changed);
            Some(WrittenObject {
                change,
                descriptor: index.descriptor(object).to_string(),
                object: object_text(index, object, keys_only)?,
            })
        })
        .collect()
}

fn object_text(index: &Index<'_>, object: ObjectId, keys_only: bool) -> Option<ObjectText> {
    let view = &index.view;
    let document = view.document;
    let entity_text = |position: usize, brushes: std::ops::Range<usize>| {
        let entity = &document.entities[position];
        ObjectText::Entity {
            keys: entity.properties.clone(),
            brushes: if keys_only {
                Vec::new()
            } else {
                brushes
                    .map(|brush| {
                        let (owner, held) = view.brushes[brush].source;
                        document.brush_text(&document.entities[owner].brushes[held])
                    })
                    .collect()
            },
        }
    };
    match object {
        ObjectId::Worldspawn => Some(entity_text(view.worldspawn?, 0..0)),
        ObjectId::Entity(entity) => {
            let held = &view.entities[entity];
            Some(entity_text(held.source, held.brushes.clone()))
        }
        ObjectId::Group(group) => Some(entity_text(view.groups[group].source, 0..0)),
        ObjectId::Layer(layer) => Some(entity_text(view.layers[layer].source?, 0..0)),
        ObjectId::Brush(brush) => {
            let (owner, held) = view.brushes[brush].source;
            let entity = &document.entities[owner];
            Some(ObjectText::Brush {
                owner_classname: entity.classname().to_string(),
                text: document.brush_text(&entity.brushes[held]),
            })
        }
        ObjectId::Face(_) | ObjectId::Region(_) => None,
    }
}

/// The map path and the words after it.
pub(super) fn path_and_rest(args: &Args, verb: &str) -> Result<(String, Vec<String>), Refusal> {
    let mut positionals = args.positionals.iter();
    let path = positionals
        .next()
        .ok_or_else(|| usage(format!("{verb} needs a map")))?
        .clone();
    Ok((path, positionals.cloned().collect()))
}
