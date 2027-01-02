//! What ends one edit: `--resolve`, then the checks no single operation can
//! make and no later line of a recipe can repair (the region names, faces no
//! map can hold, the linked groups), then each node it changed, read back.
//! What a later line can repair `chain` judges once, on the last map, and
//! it proves the whole text there before the write.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::cell::OnceCell;
use std::collections::HashMap;

use super::face::FaceReport;
use super::linked::Links;
use super::prefab::worked;
use super::refs::{self, Lost};
use super::refused;
use super::session::{Notes, Session};
use crate::map::blocked::Blocked;
use crate::map::document::{ById, Document, NodeId};
use crate::map::edit::new_face::Resolved;
use crate::map::edit::uv;
use crate::map::geometry::{ON_PLANE_EPSILON, Plane};
use crate::map::index::Index;
use crate::map::meta::{NAME_KEY, REGION_CLASS};
use crate::map::style;
use crate::map::verbs::refusal::Refusal;
use crate::map::view::ObjectId;

/// How far below 1 the dot of two unit normals may fall for one written
/// face to be found as read: a move recomputes a plane from moved points,
/// leaving noise far under this. Two faces of one convex brush may lie
/// closer than this (the solid test parts normals `1e-9` apart), so the
/// closest normal is taken.
const SAME_NORMAL: f64 = 1e-6;

/// One edit, closed: the map it left, and what a chain needs of it for the
/// judgements and the report at the end.
pub(super) struct Step {
    /// The map as the edit left it, what it changed read back from its text.
    pub(super) doc: Document,
    pub(super) notes: Notes,
    /// The names and tags it took away, and what that did to references.
    pub(super) lost: Lost,
    pub(super) pieces: Vec<(NodeId, NodeId)>,
    pub(super) copied: HashMap<NodeId, NodeId>,
    /// What it did in the map's groups, by its own words.
    pub(super) worked: worked::Edit,
    /// The prefab instance it placed.
    pub(super) placed: Option<NodeId>,
    pub(super) face_report: Option<FaceReport>,
    /// The alignment its new faces took, by texture.
    pub(super) new_faces: Vec<(String, Resolved)>,
}

/// A map as an edit read it, for a chain that starts from the same one.
pub(super) struct Read<'a> {
    pub(super) index: Index<'a>,
    pub(super) links: Links,
}

impl<'a> Session<'a> {
    /// Remove `--resolve`'s note, check what no single operation can, and
    /// close the edit into the step it makes.
    pub(super) fn close(mut self) -> Result<(Step, Read<'a>), Refusal> {
        self.resolve()?;
        let input = &self.opening.input;
        self.settled().map_err(|problems| refused(input, &problems))
    }

    /// [`Session::close`] for a run with no note to resolve: the problems as
    /// they are, for one that can leave out the edit that has them.
    pub(super) fn settled(mut self) -> Result<(Step, Read<'a>), Vec<String>> {
        self.region_names();
        self.unwritable_faces();
        self.problems.extend(self.opening.new_faces.refusals());
        let lost = if self.problems.is_empty() {
            refs::losses(&mut self)
        } else {
            Lost::default()
        };
        if self.problems.is_empty() {
            let parted = self.links.parted(&self.run.doc);
            self.problems.extend(parted);
        }
        if !self.problems.is_empty() {
            return Err(self.problems);
        }
        let worked = worked::Edit::of(&self);
        self.notes.notes.splice(0..0, self.idle.take());
        let doc = self.run.settle().map_err(|message| vec![message])?;
        let used = self.opening.new_faces.used();
        let step = Step {
            doc,
            notes: self.notes,
            lost,
            pieces: self.pieces,
            copied: self.copied,
            worked,
            placed: self.placed,
            face_report: self.face_report,
            new_faces: used
                .iter()
                .map(|(texture, resolved)| (texture.clone(), resolved.clone()))
                .collect(),
        };
        let read = Read {
            index: self.index,
            links: self.links,
        };
        Ok((step, read))
    }
}

impl Session<'_> {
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
            .filter(|entity| !entity.as_parsed())
            .flat_map(|entity| &entity.brushes)
            .filter(|brush| !brush.as_parsed())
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
                        let read = view.plane(face)?;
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
        let first_new = self.run.before.next_id();
        let before: OnceCell<ById<'_>> = OnceCell::new();
        for entity in &self.run.doc.entities {
            // One the map as read holds as it stands took no name.
            if entity.as_parsed() && entity.id < first_new || entity.classname() != REGION_CLASS {
                continue;
            }
            let Some(name) = entity.property(NAME_KEY) else {
                continue;
            };
            let before = before.get_or_init(|| self.run.before.entities_by_id());
            let old = before.get(entity.id);
            if old.is_some_and(|old| old.property(NAME_KEY) == Some(name)) {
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
