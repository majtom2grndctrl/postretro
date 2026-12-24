//! What ends an edit run: the checks no single operation can make
//! (`--resolve`, the region names, unwritable faces, the rename guard, the
//! linked groups, the light check), then the report (the new-face rule's
//! sources and the face verbs' counts among it) and the write.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::Path;

use super::session::Session;
use super::written::written_objects;
use super::{Seams, light, new_face_report, refs, refused, rides};
use crate::map::blocked::Blocked;
use crate::map::document::NodeId;
use crate::map::edit::{report, uv};
use crate::map::editor;
use crate::map::geometry::{ON_PLANE_EPSILON, Plane};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::lost_write;
use crate::map::meta::{NAME_KEY, REGION_CLASS};
use crate::map::output::{Failure, Output};
use crate::map::query::diff::report::{Entry, Sizes};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::style;
use crate::map::verbs::json::{Fields, Json};
use crate::map::verbs::refusal::Refusal;
use crate::map::view::ObjectId;

/// How far below 1 the dot of two unit normals may fall for one written
/// face to be found as read: a move recomputes a plane from moved points,
/// leaving noise far under this. Two faces of one convex brush may lie
/// closer than this (the solid test parts normals `1e-9` apart), so the
/// closest normal is taken.
const SAME_NORMAL: f64 = 1e-6;

impl Session<'_> {
    /// Remove `--resolve`'s note, check what no single operation can —
    /// region names, references, lights — and report and write.
    pub(super) fn finish(mut self, seams: &Seams<'_>) -> Result<Output, Refusal> {
        self.resolve()?;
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
    /// line the run rewrote, as a shift does, moving the planes and
    /// re-sorting the lines, it is the read face whose normal is closest,
    /// since a shift keeps normals; a turn or a mirror refuses a held field
    /// it cannot turn before this. In a brush the run reshaped in place, a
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
                .and_then(|rotation| {
                    Some((uv::unturnable_advice(rotation)?, rotation.is_finite()))
                });
            let problem = match (fault, held_rotation) {
                (None, _) => format!(
                    "{named}: the edit would move its points past the largest number a map can \
                     hold"
                ),
                (Some(_), Some((advice, false)))
                | (Some(("rotation", _)), Some((advice, true))) => {
                    format!("{named}: {advice}")
                }
                (Some((field, value)), _) => format!(
                    "{named}: the edit would write {} for its {field}, which no map can hold",
                    style::number(value)
                ),
            };
            self.problems.push(problem);
        }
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
                let name = name.to_string();
                self.problems
                    .push(Blocked::TakesLockedName { name }.to_string());
            }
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
            copied,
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
        notes.notes.extend(rides::changes(index, &after, &copied));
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
    let sources: HashMap<NodeId, &String> = pieces.iter().map(|(id, text)| (*id, text)).collect();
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
        if let Some(source) = sources.get(&id) {
            entry
                .reports
                .push(crate::map::query::diff::report::Report::Source(
                    source.to_string(),
                ));
        }
    }
}
