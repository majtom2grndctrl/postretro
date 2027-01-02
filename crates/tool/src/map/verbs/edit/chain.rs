//! Edits run one after another as one write: each reads the map the one
//! before it left, and what a later one can repair (references, lights) or
//! undo (a light's mover) is judged once, on the last map against the first.
//! A verb run alone is a chain of one.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::beside::Beside;
use super::ending::{Read, Step};
use super::face::FaceReport;
use super::linked::Links;
use super::prefab::placed::Placed;
use super::prefab::worked::Worked;
use super::prefab::{edited, values};
use super::print::{Prefab, Report};
use super::redirects;
use super::refs::{self, Edit, Judged, Settled};
use super::session::Notes;
use super::written::written_objects;
use super::{Opening, Seams, light, names, refused, rides};
use crate::map::document::{Brush, Document, Entity, NodeId};
use crate::map::edit::new_face::Resolved;
use crate::map::edit::proved;
use crate::map::edit::{Finished, report};
use crate::map::editor;
use crate::map::index::Index;
use crate::map::lost_write;
use crate::map::output::{Failure, Output};
use crate::map::query::diff::report::{Entry, Report as Change, Sizes};
use crate::map::save::Opened;
use crate::map::verbs::args::Args;
use crate::map::verbs::refusal::Refusal;
use crate::map::view::ObjectId;

/// What the run does with its result, whatever it edits.
pub(super) struct How {
    pub(super) dry_run: bool,
    pub(super) json: bool,
}

impl How {
    pub(super) fn of(args: &Args) -> Self {
        Self {
            dry_run: args.switch("--dry-run"),
            json: args.json,
        }
    }
}

/// The line of a recipe a step came from.
pub(super) struct FromLine<'l> {
    pub(super) number: usize,
    /// The name it binds, and what it made.
    pub(super) binds: Option<(&'l str, Vec<NodeId>)>,
}

/// A line's note or warning, once however many lines say the same.
struct Said {
    lines: Vec<usize>,
    text: String,
}

/// How many lines a repeated note names before it counts the rest.
const LINES_NAMED: usize = 3;

impl Said {
    fn text(&self) -> String {
        let (named, rest) = self.lines.split_at(self.lines.len().min(LINES_NAMED));
        let named: Vec<String> = named.iter().map(usize::to_string).collect();
        let lines = match (&named[..], rest.len()) {
            ([], _) => return self.text.clone(),
            ([line], _) => format!("line {line}"),
            (named, 0) => format!("lines {}", named.join(", ")),
            (named, rest) => format!("lines {} and {rest} more", named.join(", ")),
        };
        format!("{lines}: {}", self.text)
    }
}

/// Add what `line` says to `said`.
fn say(said: &mut Vec<Said>, line: Option<usize>, texts: Vec<String>) {
    for text in texts {
        // A verb run alone says each thing as it comes.
        let known = said
            .iter_mut()
            .find(|held| line.is_some() && held.text == text);
        match (known, line) {
            (Some(held), Some(line)) if held.lines.last() != Some(&line) => held.lines.push(line),
            (Some(_), _) => {}
            (None, line) => said.push(Said {
                lines: line.into_iter().collect(),
                text,
            }),
        }
    }
}

/// Which node each piece or copy came from, over every step.
#[derive(Default)]
pub(super) struct Lineage(HashMap<NodeId, NodeId>);

impl Lineage {
    pub(super) fn extend(&mut self, more: impl IntoIterator<Item = (NodeId, NodeId)>) {
        self.0.extend(more);
    }

    /// What `node` came from, its own source first. A source is older than
    /// what came from it, so this ends.
    pub(super) fn sources(&self, node: NodeId) -> impl Iterator<Item = NodeId> + '_ {
        std::iter::successors(self.0.get(&node).copied(), |node| self.0.get(node).copied())
    }
}

/// The edits so far, and the map they leave.
pub(super) struct Chain<'a> {
    first: &'a Opening,
    /// The first map's index and links, when an edit already read them.
    read: Option<Read<'a>>,
    /// The map the steps so far left; `None` before the first.
    last: Option<Opening>,
    notes: Vec<Said>,
    warnings: Vec<Said>,
    losses: Vec<refs::Loss>,
    broken_lights: light::Broken,
    pieces: Lineage,
    copied: Lineage,
    worked: Worked,
    placed: Placed,
    face_reports: Vec<(Option<usize>, FaceReport)>,
    new_faces: Vec<(String, Resolved)>,
    /// The instances an update left as their prefab has them, whose values
    /// are judged though the run gave none.
    updated: HashSet<NodeId>,
}

impl<'a> Chain<'a> {
    pub(super) fn new(first: &'a Opening) -> Self {
        Self {
            first,
            read: None,
            last: None,
            notes: Vec::new(),
            warnings: Vec::new(),
            losses: Vec::new(),
            broken_lights: light::Broken::default(),
            pieces: Lineage::default(),
            copied: Lineage::default(),
            worked: Worked::default(),
            placed: Placed::default(),
            face_reports: Vec::new(),
            new_faces: Vec::new(),
            updated: HashSet::new(),
        }
    }

    /// A chain for the one edit that read `first` as `read`.
    pub(super) fn of_one(first: &'a Opening, read: Read<'a>) -> Self {
        Self {
            read: Some(read),
            ..Self::new(first)
        }
    }

    /// The same chain, of a run that updates `instances` from their prefabs.
    pub(super) fn updating(self, instances: impl IntoIterator<Item = NodeId>) -> Self {
        Self {
            updated: instances.into_iter().collect(),
            ..self
        }
    }

    /// The map the next edit reads.
    pub(super) fn standing(&self) -> &Opening {
        self.last.as_ref().unwrap_or(self.first)
    }

    /// Take the next edit's step, `line` of a recipe or a verb run alone.
    pub(super) fn take(&mut self, line: Option<FromLine<'_>>, step: Step) {
        let number = line.as_ref().map(|line| line.number);
        if let Some(number) = number {
            let standing = self.last.as_ref().unwrap_or(self.first).document();
            self.broken_lights.follow(standing, &step.doc, number);
        }
        let names = self.standing().names.as_ref().map(|names| {
            let mut names = names::carried(names, &step.doc, &step.pieces);
            if let Some((name, made)) = line.and_then(|line| line.binds) {
                names.insert(name.to_string(), made);
            }
            names
        });
        if let Some(placed) = step.placed {
            self.placed.take(&step.doc, placed);
        }
        let standing = self.standing();
        let turned =
            !self.updated.is_empty() || redirects::relevant(standing.document(), &step.doc);
        // An edit that can turn none leaves each as it was.
        let known = match turned {
            true => None,
            false => standing.known_references(),
        };
        let mut last = standing.next(step.doc, names).knows(known);
        let first = self.first;
        let settled = self.last.as_mut().and_then(|last| last.settled.take());
        last.settled = if turned {
            let mut settled = settled.unwrap_or_else(|| Settled::of(&first.references()));
            settled.take(&Edit {
                first: first.document(),
                before: self.last.as_ref().unwrap_or(first).document(),
                after: last.document(),
                rewrites: &step.lost.rewrites,
                copied: &step.copied,
                losses: &step.lost.losses,
                now: &last.references(),
            });
            Some(settled)
        } else {
            settled
        };
        self.last = Some(last);
        say(&mut self.notes, number, step.notes.notes);
        say(&mut self.warnings, number, step.notes.warnings);
        self.losses
            .extend(step.lost.losses.into_iter().map(|mut loss| {
                loss.line = number;
                loss
            }));
        self.pieces.extend(step.pieces);
        self.copied.extend(step.copied);
        self.worked.take(step.worked);
        self.face_reports
            .extend(step.face_report.map(|report| (number, report)));
        for (texture, resolved) in step.new_faces {
            let known = self
                .new_faces
                .iter()
                .any(|(held, other)| *held == texture && other.attributes == resolved.attributes);
            if !known {
                self.new_faces.push((texture, resolved));
            }
        }
    }

    /// What speaks against the last map, or else what the run is told of it.
    /// `index` and `links` are the first map's, `after` is the last one's; `beside` is
    /// a prefab the run writes too.
    fn judge(
        &self,
        index: &Index<'_>,
        links: &Links,
        after: &Index<'_>,
        beside: Option<&Beside>,
    ) -> Result<Notes, Vec<String>> {
        let first = self.first;
        let last = self.standing();
        let mut notes = Notes {
            notes: self.notes.iter().map(Said::text).collect(),
            warnings: self.warnings.iter().map(Said::text).collect(),
        };
        // `None` where no edit could have turned a reference.
        let references = last
            .settled
            .as_ref()
            .map(|settled| (settled, first.references(), last.references()));
        let values = references.as_ref().map(|(_, read, now)| {
            values::judge(&values::Run {
                first,
                before: index,
                after,
                read,
                now,
                copied: &self.copied,
                updated: &self.updated,
                saved: beside.map(|beside| (beside.prefab.as_str(), &beside.source)),
            })
        });
        let values = values.unwrap_or_default();
        let broken = references
            .as_ref()
            .map_or_else(Vec::new, |(settled, _, now)| {
                let judged = Judged {
                    map: Path::new(&first.input.typed),
                    before: index,
                    after,
                    definitions: &first.definitions,
                    now,
                    settled,
                    losses: &self.losses,
                    by_values: &values.judged,
                    copied: &self.copied,
                };
                refs::judge(&judged, &mut notes)
            });
        let mut problems = values.problems;
        problems.extend(broken);
        if problems.is_empty() {
            let describe = |entity: &Entity| described(index, links, entity);
            let (was, now) = (first.document(), last.document());
            problems = light::check(was, now, &self.broken_lights, describe, &mut notes);
        }
        if !problems.is_empty() {
            return Err(problems);
        }
        notes
            .notes
            .extend(rides::changes(index, after, &self.copied));
        notes.warnings.extend(values.warnings);
        if let Some((settled, _, now)) = &references {
            let told = &values.told;
            redirects::report(after, index, settled, now, &self.copied, told, &mut notes);
        }
        Ok(notes)
    }

    /// Judge the last map as [`Chain::finish`] does, for a run that goes on
    /// from it: the map and what is told of it, or what speaks against it.
    pub(super) fn judged(mut self) -> Result<(Opening, Notes), Vec<String>> {
        let Read { index, links } = self.read.take().unwrap_or_else(|| read(self.first));
        let after = Index::build(self.standing().document());
        let notes = self.judge(&index, &links, &after, None)?;
        let mut last = self.last.expect("a run that goes on took a step");
        // The next run is judged by the map it reads.
        last.settled = None;
        Ok((last, notes))
    }

    /// Judge the last map, report how it differs from the first, and write
    /// it unless `how` says not to: together with the prefab `beside` it, for
    /// a run that writes one.
    pub(super) fn finish(
        mut self,
        opened: &Opened,
        how: &How,
        seams: &Seams<'_>,
        beside: Option<Beside>,
    ) -> Result<Output, Refusal> {
        let first = self.first;
        let input = &first.input;
        let file = input.typed.as_str();
        let path = Path::new(file);
        let refuse =
            |message: String| Refusal::failure(Some(file.to_string()), Failure::Refused(message));
        let Read { index, links } = self.read.take().unwrap_or_else(|| read(first));
        let index = &index;
        let last = self.last.as_ref().unwrap_or(first);
        let doc = last.document();
        let text = proved(doc).map_err(refuse)?;
        let after = Index::build(doc);
        let judged = self.judge(index, &links, &after, beside.as_ref());
        let mut notes = judged.map_err(|problems| refused(input, &problems))?;
        notes.warnings.splice(0..0, first.definitions.warnings());
        // One beside a prefab the run writes holds what that will.
        if beside.is_none() {
            let warnings = edited::warnings(&edited::Run {
                first,
                before: index,
                after: &after,
                copied: &self.copied,
                placed: &self.placed,
                worked: &self.worked,
            });
            notes.warnings.extend(warnings);
        }
        let sizes = first.sizes();
        let mut entries = report::entries(
            index,
            &after,
            &Sizes {
                old: sizes,
                new: sizes,
            },
        );
        name_sources(index, &after, &mut entries, &self.pieces);

        // The front end puts the lost-write warning first on stderr, then
        // git's stop; `--json` lists them first too. Read before this write
        // replaces the record.
        let mut lost = match &seams.cache {
            Some(root) if how.json => lost_write::lost(root, path, first.document(), &opened.text)
                .map(|loss| loss.messages(file))
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        if how.json {
            lost.extend(seams.stops.messages(path, file));
        }
        let write = (text != opened.text || beside.is_some()) && !how.dry_run;
        let prefab = beside.as_ref().map(|beside| Prefab {
            file: beside.file.clone(),
            json: beside.json(write),
        });
        if write {
            match beside {
                None => opened.replace_with(&text).map_err(refuse)?,
                Some(beside) => {
                    let (cache, read) = (seams.cache.clone(), first.document().clone());
                    let finished = Finished {
                        doc: doc.clone(),
                        text,
                    };
                    let saved = beside.save(cache, file, opened.clone(), read, finished);
                    saved.map_err(|failed| {
                        Refusal::failure(Some(failed.file), Failure::Refused(failed.message))
                    })?;
                }
            }
            if let Some(notice) = editor::write_notice(seams.detector.detect()) {
                notes.warnings.push(notice);
            }
            if let Some(root) = &seams.cache {
                let written = written_objects(index, &after, &entries);
                lost_write::store(root, path, doc, written);
            }
        }
        // A later line can remove or retexture what an earlier one made.
        let made = textures_made(first.document(), doc);
        self.new_faces
            .retain(|(texture, _)| made.contains(texture.as_str()));
        self.new_faces
            .sort_by(|(one, _), (other, _)| one.cmp(other));
        let report = Report {
            file,
            how,
            written: write,
            prefab: prefab.as_ref(),
            before: index,
            after: &after,
            entries: &entries,
            face_reports: &self.face_reports,
            new_faces: &self.new_faces,
            names: last.names.as_ref(),
            notes: &notes,
            lost: &lost,
        };
        Ok(report.output())
    }
}

/// The textures on the brushes `after` holds otherwise than `before` does.
fn textures_made<'d>(before: &'d Document, after: &'d Document) -> HashSet<&'d str> {
    let brushes = |document: &'d Document| {
        let entities = document.entities.iter();
        entities.flat_map(|entity| &entity.brushes)
    };
    let before: HashMap<NodeId, &Brush> = brushes(before).map(|brush| (brush.id, brush)).collect();
    brushes(after)
        .filter(|brush| {
            let old = before.get(&brush.id);
            !old.is_some_and(|old| brush.shares_block(old) || brush.same_faces(old))
        })
        .flat_map(|brush| &brush.faces)
        .map(|face| face.surface.texture.as_str())
        .collect()
}

pub(super) fn read(opening: &Opening) -> Read<'_> {
    let index = Index::build(opening.document());
    let links = Links::of(&index.view, &opening.definitions, |object| {
        index.shell_descriptor(object).into_owned()
    });
    Read { index, links }
}

/// `entity` of the last map as a refusal names it: by its descriptor in the
/// first, where the author finds it, since nothing is written.
fn described(index: &Index<'_>, links: &Links, entity: &Entity) -> String {
    let view = &index.view;
    let Some(object) = view.object_at(entity.id) else {
        let origin = entity.property("origin");
        let at = origin.map(|origin| format!(" at {origin}"));
        return format!("the new {}{}", entity.classname(), at.unwrap_or_default());
    };
    let mut text = index.shell_descriptor(object).into_owned();
    let place = view
        .document
        .entity_position(entity.id)
        .and_then(|source| links.place(source));
    if let Some(place) = place {
        let group = ObjectId::Group(links.instance_group(place));
        let _ = write!(
            text,
            " (in linked instance {} of `link:{}`)",
            index.shell_descriptor(group),
            links.links[place.link].id
        );
    }
    text
}

/// Each brush a cut made, and each copy, names what it came from: the
/// nearest source the first map holds, by its descriptor there, else the
/// nearest that still stands.
fn name_sources(before: &Index<'_>, after: &Index<'_>, entries: &mut [Entry], pieces: &Lineage) {
    if pieces.0.is_empty() {
        return;
    }
    let (read, now) = (report::objects(&before.view), report::objects(&after.view));
    for entry in entries.iter_mut().filter(|entry| entry.old.is_none()) {
        let Some(id) = entry.new.and_then(|object| after.view.node_of(object)) else {
            continue;
        };
        let named = |index: &Index<'_>, objects: &HashMap<NodeId, ObjectId>| {
            let object = pieces
                .sources(id)
                .find_map(|id| objects.get(&id).copied())?;
            Some(index.descriptor(object).to_string())
        };
        if let Some(source) = named(before, &read).or_else(|| named(after, &now)) {
            entry.reports.push(Change::Source(source));
        }
    }
}
