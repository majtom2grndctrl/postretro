//! Face edits, carried into linked groups. An edit to a face inside a
//! linked instance lands in every instance: it applies once, to the face of
//! the first selected instance in file order, and each other instance's
//! copy of that face takes the edited face carried into its frame by
//! texture lock, as TrenchBroom's linked-group sync leaves it. Every face
//! verb but `rename-texture`, which carries nothing, writes through
//! [`apply`].
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use super::faces::HeldFace;
use super::linked::{FaceCounterpart, Rigid};
use super::{Opening, Session};
use crate::map::document::{Face, Surface, SurfaceField};
use crate::map::edit::translate::centres;
use crate::map::edit::uv;
use crate::map::index::Index;
use crate::map::merge::linked::Motion;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::ObjectId;

/// Apply `edit` to each face of `faces`, the map as read in file order as
/// [`super::faces::select`] gives them, and carry the result into every
/// linked copy of it. `edit` takes a selected face and its line as read and
/// returns the line edited, its points unchanged; a face whose line text it
/// keeps prints that text.
///
/// A face the selection reaches in several instances of one link takes the
/// edit once, in the first in file order, so a relative edit applies once
/// (research LK-1). Each face the run changes takes the
/// lock test, carried copies included (LK-4). A link whose instances do not
/// prove copies, or that nests, refuses the run, named once.
///
/// Returns each face the run changes, sources and copies, for the verb's
/// report (LK-5).
pub(super) fn apply(
    session: &mut Session<'_>,
    faces: &[HeldFace],
    sizes: &TextureSizes,
    edit: impl Fn(&HeldFace, &Face) -> Result<Face, String>,
) -> Vec<HeldFace> {
    let opening: &Opening = session.opening;
    let document = &opening.input.maps[0].document;
    let mut brushes = BrushIndex::default();
    let mut carried: HashSet<usize> = HashSet::new();
    let mut landed = Vec::new();
    for &held in faces {
        // A copy of a face an earlier selected instance edits already.
        if carried.contains(&held.face) {
            continue;
        }
        let at = session.index.view.brushes[held.brush].source.1;
        let read = &document.entities[held.entity].brushes[at].faces[held.line];
        let edited = match edit(&held, read) {
            Ok(edited) => edited,
            Err(reason) => {
                let problem = format!("{}: {reason}", session.describe(ObjectId::Face(held.face)));
                session.problems.push(problem);
                continue;
            }
        };
        let copies = match session.links.place(held.entity) {
            None => Vec::new(),
            Some(place) => {
                match session
                    .links
                    .face_counterparts(document, place, at, held.line)
                {
                    Ok(copies) => copies,
                    Err(reason) => {
                        if !session.problems.contains(&reason) {
                            session.problems.push(reason);
                        }
                        continue;
                    }
                }
            }
        };
        if land(session, held, read, edited.clone()) {
            landed.push(held);
        }
        if copies.is_empty() {
            continue;
        }
        let source = Source {
            held,
            placed: Placed {
                read,
                centre: centres(&document.entities[held.entity].brushes[at].faces)[held.line],
            },
            edited: &edited,
        };
        let copies: Vec<CopyFace<'_>> = copies
            .iter()
            .map(|copy| {
                let face = brushes.held_face(&session.index, copy);
                let faces = &document.entities[face.entity].brushes[copy.brush].faces;
                CopyFace {
                    held: face,
                    placed: Placed {
                        read: &faces[face.line],
                        centre: centres(faces)[face.line],
                    },
                    motion: copy.copy.motion,
                }
            })
            .collect();
        let mut synced_from = vec![None; copies.len()];
        for (at, copy) in copies.iter().enumerate() {
            carried.insert(copy.held.face);
            let result = carry(session, &source, &copies, at, &mut synced_from, sizes);
            if land(session, copy.held, copy.placed.read, result) {
                landed.push(copy.held);
            }
        }
    }
    landed
}

/// A face in one instance of a link, as read.
#[derive(Clone, Copy)]
struct Placed<'f> {
    read: &'f Face,
    /// Its centre as read, the point texture lock holds still.
    centre: glam::DVec3,
}

impl Placed<'_> {
    /// `self` carried by `motion` with texture lock, wrapped by its texture's
    /// size, as TrenchBroom's sync from this face writes it.
    fn carried(&self, motion: Rigid, sizes: &TextureSizes) -> Surface {
        let size = sizes.size(&self.read.surface.texture);
        uv::transform(self.read, self.centre, &as_motion(motion), size)
    }

    /// The largest texture coordinate, either axis, at the face's centre:
    /// the magnitude texture lock computes its offsets at. 0 when the face's
    /// alignment cannot be read.
    fn reach(&self) -> f64 {
        let (Some(axes), Some(scale)) =
            (uv::texture_axes(self.read), uv::scale(&self.read.surface))
        else {
            return 0.0;
        };
        axes.iter()
            .zip(scale)
            .map(|(&axis, scale)| (self.centre.dot(axis) / f64::from(uv::drawn_scale(scale))).abs())
            .fold(0.0, f64::max)
    }
}

/// The face an edit starts from, in the instance that takes it first.
struct Source<'f> {
    held: HeldFace,
    placed: Placed<'f>,
    edited: &'f Face,
}

/// The source face's copy in another instance.
struct CopyFace<'f> {
    held: HeldFace,
    placed: Placed<'f>,
    /// From the source's instance into this one.
    motion: Rigid,
}

fn as_motion(motion: Rigid) -> Motion {
    Motion {
        rotation: motion.linear,
        translation: motion.translation,
    }
}

/// Copy `at` of `copies` after the edit to `source`'s face. The whole
/// edited face goes through texture lock: axes, offsets and rotation
/// carried, and for Standard scale; name, Valve scale and trailing fields
/// the source's. A copy in step with the source as read ([`in_step`])
/// keeps its own text wherever the edit changed nothing (research LK-6). A
/// copy that held another alignment takes the whole carried face, and the
/// report says so (LK-2).
fn carry(
    session: &mut Session<'_>,
    source: &Source<'_>,
    copies: &[CopyFace<'_>],
    at: usize,
    synced_from: &mut [Option<bool>],
    sizes: &TextureSizes,
) -> Face {
    let copy = &copies[at];
    let motion = as_motion(copy.motion);
    let texture = &source.edited.surface.texture;
    let lookup = sizes.lookup(texture);
    if uv::wraps(&source.edited.surface)
        && let Some(warning) = lookup.wrap_warning(texture)
    {
        session.notes.warn_once(warning);
    }
    let before = source.placed.carried(copy.motion, sizes);
    let after = uv::transform(source.edited, source.placed.centre, &motion, lookup.wrap());
    if agrees(&copy.placed, &source.placed, &before)
        || in_step(source, copies, at, synced_from, sizes)
    {
        return kept_where_unchanged(copy.placed.read, &before, &after);
    }
    let note = format!(
        "{}: this linked copy's alignment differed from {} carried into its frame; it now \
         takes the whole carried face, as TrenchBroom's next sync from that face would leave it",
        session.describe(ObjectId::Face(copy.held.face)),
        session.describe(ObjectId::Face(source.held.face)),
    );
    session.notes.notes.push(note);
    let mut face = copy.placed.read.clone();
    face.surface = after;
    face.source.text = None;
    face
}

/// Whether copy `at` and the source face hold one instance's face carried
/// into each, as TrenchBroom's sync from that instance leaves them, where
/// that instance is a copy: the copy itself, or a third. A carry does not
/// undo itself, so the source's face carried into the copy's frame need not
/// give back what the copy holds: a Valve 220 rotation field turns by the
/// angle from `u` to `v` on every carry, and offsets round anew.
/// `synced_from` memoises, per copy, whether the source holds that copy's
/// face carried.
fn in_step(
    source: &Source<'_>,
    copies: &[CopyFace<'_>],
    at: usize,
    synced_from: &mut [Option<bool>],
    sizes: &TextureSizes,
) -> bool {
    let copy = &copies[at];
    (0..copies.len()).any(|from| {
        let other = &copies[from];
        let back = other.motion.inverse();
        let source_agrees = *synced_from[from].get_or_insert_with(|| {
            agrees(
                &source.placed,
                &other.placed,
                &other.placed.carried(back, sizes),
            )
        });
        source_agrees
            && (from == at
                || agrees(
                    &copy.placed,
                    &other.placed,
                    &other.placed.carried(copy.motion.after(&back), sizes),
                ))
    })
}

/// `copy` with each field, and the name, the edit changed in the carried
/// face: where the carried face before and after the edit hold the same
/// value, the copy's own text stays.
fn kept_where_unchanged(copy: &Face, before: &Surface, after: &Surface) -> Face {
    let mut face = copy.clone();
    if after.texture != before.texture {
        face.set_texture(&after.texture);
    }
    let fields: Vec<SurfaceField> = copy
        .surface
        .fields
        .iter()
        .zip(&before.fields)
        .zip(&after.fields)
        .map(|((own, before), after)| {
            if before == after {
                own.clone()
            } else {
                after.clone()
            }
        })
        .collect();
    if fields != face.surface.fields {
        face.surface.fields = fields;
        face.source.text = None;
    }
    face
}

/// Whether `held`, as read, holds `carried`, face `from` carried into its
/// frame, within the precision a face line is written at: the same name,
/// the same fields, words equal and numbers within one `f32` step of each
/// other. TrenchBroom holds offsets, rotation and scale in `f32` and writes
/// each as its shortest round-trip `f32` text, so a step there is the
/// finest difference a saved line shows. The step is taken at the larger
/// magnitude, and never below its size at 1: an axis component is a
/// unit-vector coordinate, and the noise a rotation leaves on one that
/// should be 0 sits far below that. An offset is the difference of two
/// texture coordinates, `from`'s centre's and `held`'s, each rounded to
/// `f32` at its own magnitude, which may far exceed the offset's; it may
/// sit a step of each off, taken at the larger. Rotations compare modulo
/// 360: the carry writes `[0, 360)`, as TrenchBroom's transform does, and a
/// copy holding `-90` draws as one at `270`.
fn agrees(held: &Placed<'_>, from: &Placed<'_>, carried: &Surface) -> bool {
    let (a, b) = (&held.read.surface, carried);
    let rotation = uv::rotation_field(a);
    // A Valve 220 line holds each offset after its axis; a Standard line
    // starts with them.
    let offsets = if a.states_axes() { [4, 10] } else { [0, 1] };
    let reach = held.reach().max(from.reach());
    a.texture == b.texture
        && a.fields.len() == b.fields.len()
        && a.fields
            .iter()
            .zip(&b.fields)
            .enumerate()
            .all(|(at, pair)| match pair {
                (SurfaceField::Number(a), SurfaceField::Number(b)) => {
                    // A rotation near 0 may meet one near 360, so its step is
                    // taken at 360.
                    let (floor, steps) = if at == rotation {
                        (360.0, 1.0)
                    } else if offsets.contains(&at) {
                        (reach.max(1.0), 2.0)
                    } else {
                        (1.0, 1.0)
                    };
                    let step = f64::from(f32::EPSILON) * a.abs().max(b.abs()).max(floor);
                    let difference = if at == rotation {
                        let turn = (a - b).rem_euclid(360.0);
                        turn.min(360.0 - turn)
                    } else {
                        (a - b).abs()
                    };
                    difference <= steps * step
                }
                (a, b) => a == b,
            })
}

/// Write `edited` over face `held`, `read` as read, unless it changes
/// nothing: a face that keeps its line takes no lock test. Whether it
/// changed.
fn land(session: &mut Session<'_>, held: HeldFace, read: &Face, edited: Face) -> bool {
    if edited.surface == read.surface && edited.source.text == read.source.text {
        return false;
    }
    session.lock(ObjectId::Brush(held.brush));
    if let Err(reason) = session.run.replace_face(held.node, held.line, edited) {
        let problem = format!("{}: {reason}", session.describe(ObjectId::Face(held.face)));
        session.problems.push(problem);
        return false;
    }
    true
}

/// View brushes by document place, built when a carry first needs one.
#[derive(Default)]
pub(super) struct BrushIndex(Option<HashMap<(usize, usize), usize>>);

impl BrushIndex {
    /// The face `copy` names, as the map is read.
    pub(super) fn held_face(&mut self, index: &Index<'_>, copy: &FaceCounterpart) -> HeldFace {
        let view = &index.view;
        let places = self.0.get_or_insert_with(|| {
            view.brushes
                .iter()
                .enumerate()
                .map(|(brush, held)| (held.source, brush))
                .collect()
        });
        let brush = places[&(copy.copy.entity, copy.brush)];
        HeldFace::at(index, view.brushes[brush].faces.start + copy.line)
    }
}
