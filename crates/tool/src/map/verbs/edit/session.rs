//! One edit run's shared state and its ending: the selection as read, the
//! working tree, the lock test, the run's notes and refusals; then
//! `--resolve`, the rename guard, the light check, the report (the new-face
//! rule's sources and the face verbs' counts among it) and the write.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::Path;

use super::face::FaceReport;
use super::linked::Links;
use super::{Opening, Seams, entity_node, light, new_face_report, refs, refused, select};
use crate::map::document::{Document, NodeId};
use crate::map::edit::lock::Locks;
use crate::map::edit::{Transaction, report, uv};
use crate::map::editor;
use crate::map::geometry::{ON_PLANE_EPSILON, Plane};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::lost_write::{self, Change, ObjectText, WrittenObject};
use crate::map::meta::{NAME_KEY, NOTE_CLASS, REGION_CLASS};
use crate::map::output::{Failure, Output};
use crate::map::query::diff::report::{Entry, Sizes};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::style;
use crate::map::verbs::Refusal;
use crate::map::verbs::args::Args;
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::ObjectId;

/// How far below 1 the dot of two unit normals may fall for one written
/// face to be found as read: a move recomputes a plane from moved points,
/// leaving noise far under this. Two faces of one convex brush may lie
/// closer than this (the solid test parts normals `1e-9` apart), so the
/// closest normal is taken.
const SAME_NORMAL: f64 = 1e-6;

/// One edit run: the map as read and its index, the working tree, the
/// locked regions, and what the run has to say so far.
pub(in crate::map::verbs) struct Session<'a> {
    pub(super) opening: &'a Opening,
    /// The map as read; every selection resolves against it.
    pub(super) index: Index<'a>,
    pub(super) run: Transaction<'a>,
    pub(super) locks: Locks,
    /// The map's linked groups as read.
    pub(super) links: Links,
    pub(super) notes: Notes,
    /// Each refuses the run; all are reported together.
    pub(super) problems: Vec<String>,
    pub(super) common: Common,
    /// `--resolve`'s note, as typed.
    resolve: Option<String>,
    /// Objects the lock test has run on, so each says its refusal or its
    /// `--force-lock` flag once however many operations reach it.
    lock_tested: HashSet<ObjectId>,
    /// Each brush a cut made and each object `clone` added, with its
    /// source's descriptor as read.
    pub(super) pieces: Vec<(NodeId, String)>,
    /// A face verb's faces changed, counted for the report.
    pub(super) face_report: Option<FaceReport>,
}

impl<'a> Session<'a> {
    pub(super) fn new(opening: &'a Opening, args: &Args) -> Self {
        let document = &opening.input.maps[0].document;
        let index = Index::build(document);
        let locks = Locks::of(&index);
        let links = Links::of(&index.view);
        Self {
            opening,
            index,
            run: Transaction::new(document),
            locks,
            links,
            notes: Notes::default(),
            problems: Vec::new(),
            common: Common::of(args),
            resolve: args.value("--resolve").map(str::to_string),
            lock_tested: HashSet::new(),
            pieces: Vec::new(),
            face_report: None,
        }
    }

    /// The objects `terms` select as read: one, or any number with `--all`.
    pub(super) fn select(&self, terms: &[String], all: bool) -> Result<Vec<ObjectId>, Refusal> {
        select(&self.opening.input, &self.index, terms, Some(all))
    }

    /// The one object an option's value selects as read (`--resolve`,
    /// `--into`); `--all` does not reach it. A selection that names nothing
    /// or several joins the run's problems, so it is reported with every
    /// other refusal; `None` then. A word the grammar cannot read still
    /// fails the run at once, exit status 2.
    pub(super) fn select_option(
        &mut self,
        option: &str,
        typed: &str,
    ) -> Result<Option<ObjectId>, Refusal> {
        let terms = [typed.to_string()];
        match select(&self.opening.input, &self.index, &terms, None) {
            Ok(objects) => Ok(objects.first().copied()),
            Err(refusal) => match refusal.as_problem() {
                Some(problem) => {
                    self.problems.push(format!("{option}: {problem}"));
                    Ok(None)
                }
                None => Err(refusal),
            },
        }
    }

    /// `object`'s descriptor as read, quoted for a shell.
    pub(super) fn describe(&self, object: ObjectId) -> String {
        shell_word(self.index.descriptor(object)).into_owned()
    }

    /// The object document entity `entity` is as read: an entity or a
    /// group.
    pub(super) fn object_of(&self, entity: usize) -> Option<ObjectId> {
        let view = &self.index.view;
        if let Some(found) = view.entities.iter().position(|held| held.source == entity) {
            return Some(ObjectId::Entity(found));
        }
        view.groups
            .iter()
            .position(|held| held.source == entity)
            .map(ObjectId::Group)
    }

    /// Brush `held` of document entity `entity` as read.
    pub(super) fn brush_object(&self, entity: usize, held: usize) -> ObjectId {
        let view = &self.index.view;
        let brush = view
            .brushes
            .iter()
            .position(|brush| brush.source == (entity, held))
            .expect("every document brush is in the view");
        ObjectId::Brush(brush)
    }

    /// The lock test on `object` as read, once per object per run.
    pub(super) fn lock(&mut self, object: ObjectId) {
        if !self.lock_tested.insert(object) {
            return;
        }
        check_lock(
            &self.locks,
            &self.index,
            object,
            &self.common,
            &mut self.notes,
            &mut self.problems,
        );
    }

    /// Remove `--resolve`'s note, check what no single operation can —
    /// region names, references, lights — and report and write.
    pub(super) fn finish(mut self, seams: &Seams<'_>) -> Result<Output, Refusal> {
        if let Some(typed) = self.resolve.take() {
            self.resolve_note(&typed)?;
        }
        self.region_names();
        self.unwritable_faces();
        self.problems.extend(self.opening.new_faces.refusals());
        if self.problems.is_empty() {
            refs::guard(
                &mut self.run,
                &self.index,
                Path::new(&self.opening.input.typed),
                &self.locks,
                &self.common,
                &mut self.notes,
                &mut self.problems,
            );
        }
        if self.problems.is_empty() {
            let parted = self.links.parted(&self.run.doc);
            self.problems.extend(parted);
        }
        if !self.problems.is_empty() {
            return Err(refused(&self.opening.input, &self.problems));
        }
        self.conclude(seams)
    }

    /// Refuse each face the run would write holding a number that is not
    /// finite, named as read: no map can hold `inf` or `nan`, and
    /// TrenchBroom could not read it back. Every face edit, carry, copy,
    /// move and cut reaches the save through here. A line as read is finite
    /// (the parser refuses others) and a line that keeps its text prints
    /// it, so only lines whose text the run dropped are read.
    ///
    /// A written face is found as read by its plane: of the read faces on
    /// that plane, the one whose normal is closest. In a brush whose every
    /// line the run rewrote, as a move does, shifting the planes and
    /// re-sorting the lines, it is the read face whose normal is closest,
    /// since a move keeps normals. In a brush the run reshaped in place, a
    /// face on no read plane is one the run made, such as a cut's, and is
    /// named by its brush, as is one whose points are not finite.
    fn unwritable_faces(&mut self) {
        let mut found = Vec::new();
        for brush in self
            .run
            .doc
            .entities
            .iter()
            .flat_map(|entity| &entity.brushes)
        {
            // A line that kept its text kept its plane: the brush was
            // reshaped in place, not moved.
            let reshaped = brush.faces.iter().any(|face| face.source.text.is_some());
            for face in &brush.faces {
                if face.source.text.is_some() {
                    continue;
                }
                let fault = if face.points.iter().any(|point| !point.is_finite()) {
                    Some(None)
                } else {
                    uv::non_finite(&face.surface).map(Some)
                };
                if let Some(fault) = fault {
                    let plane = Plane::from_points(&face.points);
                    found.push((
                        brush.id,
                        plane,
                        reshaped,
                        face.surface.texture.clone(),
                        fault,
                    ));
                }
            }
        }
        for (id, plane, reshaped, texture, fault) in found {
            let view = &self.index.view;
            let as_read = (0..view.brushes.len()).find(|&brush| {
                let (entity, held) = view.brushes[brush].source;
                view.document.entities[entity].brushes[held].id == id
            });
            let read_face = as_read.zip(plane).and_then(|(brush, plane)| {
                let facing: Vec<(usize, f64, f64)> = view.brushes[brush]
                    .faces
                    .clone()
                    .filter_map(|face| {
                        let read = view.faces[face].plane?;
                        let dot = read.normal.dot(plane.normal);
                        (dot > 1.0 - SAME_NORMAL).then_some((face, dot, read.distance))
                    })
                    .collect();
                let closest = |on_plane: bool| {
                    facing
                        .iter()
                        .filter(|(_, _, distance)| {
                            !on_plane || (distance - plane.distance).abs() <= ON_PLANE_EPSILON
                        })
                        .max_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|&(face, ..)| face)
                };
                match closest(true) {
                    Some(face) => Some(face),
                    None if reshaped => None,
                    None => closest(false),
                }
            });
            let read = read_face.map(|face| {
                let (entity, held) = view.brushes[view.faces[face].brush].source;
                &view.document.entities[entity].brushes[held].faces[view.faces[face].line]
            });
            let named = match (as_read, read_face) {
                (_, Some(face)) => self.describe(ObjectId::Face(face)),
                (Some(brush), None) => {
                    format!("a face of {}", self.describe(ObjectId::Brush(brush)))
                }
                (None, None) => format!("a face of `{texture}` the run makes"),
            };
            let held_rotation = read
                .and_then(|face| uv::Alignment::read(&face.surface))
                .map(|alignment| alignment.attributes.rotation)
                .and_then(|rotation| Some((uv::unturnable(rotation)?, rotation.is_finite())));
            let problem = match (fault, held_rotation) {
                (None, _) => format!(
                    "{named}: the edit would move its points past the largest number a map can \
                     hold"
                ),
                // A held rotation that is not finite faults whatever field
                // the edit reaches: `face set` turns Valve 220 axes by the
                // rotation's change, which from it is not a number, so only
                // `face align reset`, which writes fresh axes, clears it.
                (Some(_), Some((reason, false))) => {
                    format!("{named}: its {reason}; give it one with face align reset first")
                }
                (Some(("rotation", _)), Some((reason, true))) => {
                    format!("{named}: its {reason}; set one with face set rotation=<angle> first")
                }
                (Some((field, value)), _) => format!(
                    "{named}: the edit would write {} for its {field}, which no map can hold",
                    style::number(value)
                ),
            };
            self.problems.push(problem);
        }
    }

    /// `--resolve <note>`: one `map_note`, removed in the same write. A
    /// note inside a linked instance goes from every instance, as `remove`
    /// takes it, even when the run's own operation already took the named
    /// copy, as removing its whole instance does. A note the run also sets
    /// or moves goes all the same: the removal replaces the run's earlier
    /// postconditions on it, and the report lists it once, as removed.
    fn resolve_note(&mut self, typed: &str) -> Result<(), Refusal> {
        let Some(object) = self.select_option("--resolve", typed)? else {
            return Ok(());
        };
        let is_note = matches!(object, ObjectId::Entity(entity)
            if self.index.view.entity(entity).classname() == NOTE_CLASS);
        if !is_note {
            self.problems.push(format!(
                "--resolve takes a map_note; {} is not one",
                self.describe(object)
            ));
            return Ok(());
        }
        let id = entity_node(&self.index, object).expect("a note is an entity");
        let copies = match super::remove::mirrored(self, object) {
            Ok(copies) => copies,
            // A note the run removed already is resolved; a link that
            // cannot be mirrored holds no copy of it to take.
            Err(_) if self.run.entity(id).is_none() => return Ok(()),
            Err(reason) => {
                self.problems.push(reason);
                return Ok(());
            }
        };
        let notes: Vec<ObjectId> = std::iter::once(object)
            .chain(copies.into_iter().map(|(copy, _)| copy))
            .collect();
        for object in notes {
            let id = entity_node(&self.index, object).expect("a note's copy is an entity");
            if self.run.entity(id).is_some() {
                self.lock(object);
                if let Err(reason) = self.run.remove_entity(id) {
                    self.problems.push(reason);
                }
            }
        }
        Ok(())
    }

    /// No `map_region` the run writes may take a locked region's name.
    fn region_names(&mut self) {
        let before: HashSet<(NodeId, Option<&str>)> = self
            .run
            .before
            .entities
            .iter()
            .map(|entity| (entity.id, entity.property(NAME_KEY)))
            .collect();
        for entity in &self.run.doc.entities {
            if entity.classname() != REGION_CLASS {
                continue;
            }
            let Some(name) = entity.property(NAME_KEY) else {
                continue;
            };
            if before.contains(&(entity.id, Some(name))) {
                continue;
            }
            if self.locks.names_locked(&self.index, name) {
                self.problems.push(format!(
                    "a map_region cannot take the name `{name}`: that names a locked region"
                ));
            }
        }
    }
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
pub(in crate::map::verbs) struct Notes {
    /// Facts about the edit, such as a rounding.
    pub(super) notes: Vec<String>,
    /// Things the author may want to know before going on, without the
    /// `postretro map: <file>: ` prefix. Repeats print once.
    pub(super) warnings: Vec<String>,
}

impl Notes {
    /// Add `warning` unless the run said it already, so `--json` lists it
    /// once too.
    pub(super) fn warn_once(&mut self, warning: String) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }
}

/// Flags every edit verb reads.
pub(in crate::map::verbs) struct Common {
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

impl Session<'_> {
    /// Finish the transaction, report it, and write unless `--dry-run`. Cut
    /// pieces and copies get their `source` named in the report.
    fn conclude(self, seams: &Seams<'_>) -> Result<Output, Refusal> {
        let Self {
            opening,
            index,
            links,
            run,
            notes,
            common,
            pieces,
            face_report,
            ..
        } = self;
        let (index, links, common) = (&index, &links, &common);
        let input = &opening.input;
        let file = input.typed.as_str();
        let mut notes = notes;
        let before_objects = report::objects(&index.view);
        let describe = |entity: &crate::map::document::Entity| match before_objects.get(&entity.id)
        {
            Some(&object) => {
                let mut text = shell_word(index.descriptor(object)).into_owned();
                let source = run
                    .before
                    .entities
                    .iter()
                    .position(|held| held.id == entity.id);
                if let Some(place) = source.and_then(|source| links.place(source)) {
                    let group = ObjectId::Group(links.instance_group(place));
                    let _ = write!(
                        text,
                        " (in linked instance {} of `link:{}`)",
                        shell_word(index.descriptor(group)),
                        links.links[place.link].id
                    );
                }
                text
            }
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
        let finished = run.finish().map_err(|message| {
            Refusal::failure(Some(file.to_string()), Failure::Refused(message))
        })?;
        let after = Index::build(&finished.doc);
        let sizes = TextureSizes::for_map(Path::new(file));
        let mut entries = report::entries(
            index,
            &after,
            &Sizes {
                old: &sizes,
                new: &sizes,
            },
        );
        name_sources(&after, &mut entries, &pieces);

        // The front end puts the lost-write warning first on stderr; `--json`
        // lists it first too. Read before this write replaces the record.
        let lost = match &seams.cache {
            Some(root) if common.json => {
                let read = &input.maps[0].document;
                lost_write::lost(root, Path::new(file), read, &opening.opened.text)
                    .map(|loss| loss.messages())
                    .unwrap_or_default()
            }
            _ => Vec::new(),
        };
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
            if let Some(report) = &face_report {
                fields.push(report.key(), report.json());
            }
            fields.push("new_faces", new_face_report::json(&opening.new_faces));
            let strings =
                |list: &[String]| Json::Array(list.iter().cloned().map(Json::Str).collect());
            fields.push("notes", strings(&notes.notes));
            let listed: Vec<String> = lost.into_iter().chain(warnings.iter().cloned()).collect();
            fields.push("warnings", strings(&listed));
            return Ok(Output {
                code: 0,
                stdout: fields.build().to_json(),
                stderr,
            });
        }
        let mut stdout = crate::map::verbs::read::diff_text(index, &after, &entries);
        if let Some(report) = &face_report {
            stdout.push_str(&report.text());
        }
        stdout.push_str(&new_face_report::text(&opening.new_faces));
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
}

/// Each brush a cut made, and each copy, names its source.
fn name_sources(after: &Index<'_>, entries: &mut [Entry], pieces: &[(NodeId, String)]) {
    if pieces.is_empty() {
        return;
    }
    let view = &after.view;
    for entry in entries.iter_mut().filter(|entry| entry.old.is_none()) {
        let entity = |source: usize| &view.document.entities[source];
        let id = match entry.new {
            Some(ObjectId::Brush(brush)) => {
                let (holder, held) = view.brushes[brush].source;
                entity(holder).brushes[held].id
            }
            Some(ObjectId::Entity(held)) => entity(view.entities[held].source).id,
            Some(ObjectId::Group(held)) => entity(view.groups[held].source).id,
            _ => continue,
        };
        if let Some((_, source)) = pieces.iter().find(|(piece, _)| *piece == id) {
            entry
                .reports
                .push(crate::map::query::diff::report::Report::Source(
                    source.clone(),
                ));
        }
    }
}

/// Replace `map`'s lost-write record after a write that turned `before`
/// into `after`, a run outside the edit session (`merge-brushes`)
/// included: the record then holds each object that write changed.
pub(crate) fn record_write(root: &Path, map: &Path, before: &Document, after: &Document) {
    let old = Index::build(before);
    let new = Index::build(after);
    let sizes = TextureSizes::for_map(map);
    let entries = report::entries(
        &old,
        &new,
        &Sizes {
            old: &sizes,
            new: &sizes,
        },
    );
    lost_write::store(root, map, after, written_objects(&old, &new, &entries));
}

/// What the lost-write record keeps of a write: each changed, added or
/// removed object's content. Objects only readdressed changed nothing. A
/// changed entity is recorded by its keys alone, its brushes standing as
/// their own entries; one whose keys did not change is left out, or a save
/// that dropped the whole write would still find it and not read as a
/// revert.
fn written_objects(before: &Index<'_>, after: &Index<'_>, entries: &[Entry]) -> Vec<WrittenObject> {
    use crate::map::query::diff::report::Report;
    entries
        .iter()
        .filter(|entry| !matches!(entry.reports.as_slice(), [Report::Readdressed]))
        .filter_map(|entry| {
            let (change, index, object) = match (entry.old, entry.new) {
                (Some(old), Some(new)) if same_keys(before, old, after, new) => return None,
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

/// Whether `old` and `new` are entities holding the same keys, in any
/// order: the lost-write comparison reads keys as a set.
fn same_keys(before: &Index<'_>, old: ObjectId, after: &Index<'_>, new: ObjectId) -> bool {
    matches!((sorted_keys(before, old), sorted_keys(after, new)), (Some(a), Some(b)) if a == b)
}

/// The keys of the entity `object` stands for, sorted; `None` for a brush,
/// a face, a region or the default layer.
fn sorted_keys(index: &Index<'_>, object: ObjectId) -> Option<Vec<(String, String)>> {
    let view = &index.view;
    let position = match object {
        ObjectId::Worldspawn => view.worldspawn?,
        ObjectId::Entity(entity) => view.entities[entity].source,
        ObjectId::Group(group) => view.groups[group].source,
        ObjectId::Layer(layer) => view.layers[layer].source?,
        ObjectId::Brush(_) | ObjectId::Face(_) | ObjectId::Region(_) => return None,
    };
    let mut keys = view.document.entities[position].properties.clone();
    keys.sort_unstable();
    Some(keys)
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
