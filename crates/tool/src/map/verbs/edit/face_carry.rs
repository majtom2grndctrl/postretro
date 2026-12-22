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
use crate::map::document::{Document, Face, Surface, SurfaceField};
use crate::map::edit::translate::centres;
use crate::map::edit::uv;
use crate::map::index::Index;
use crate::map::merge::linked::Motion;
use crate::map::query::diff::textures::{Lookup, TextureSizes};
use crate::map::view::ObjectId;
use crate::map::vm;

/// Apply `edit` to each face of `faces`, the map as read in file order as
/// [`super::faces::select`] gives them, and carry the result into every
/// linked copy of it. `edit` takes a selected face and its line as read and
/// returns the line edited, its points unchanged; a face whose line text it
/// keeps prints that text.
///
/// A face the selection reaches in several instances of one link takes the
/// edit once, in the first in file order, so a relative edit applies once.
///
/// Each face the run changes takes the lock test, carried copies included.
/// A link whose instances do not prove copies, or that nests, refuses the
/// run, named once.
///
/// Returns each face the run changes, sources and copies, for the verb's
/// report.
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
            placed: Placed::of(&session.index, held),
            edited: &edited,
        };
        let copies = copy_faces(&session.index, &mut brushes, &copies);
        for copy in &copies {
            carried.insert(copy.held.face);
            let result = carry(session, &source, copy, sizes);
            if land(session, copy.held, copy.placed.read, result) {
                landed.push(copy.held);
            }
        }
    }
    landed
}

/// For each of `counterparts`, the copies of face `source` in the other
/// instances of its link, whether that copy, as read, drew its texture
/// differently from `source` carried into its frame ([`draws_alike`]). A
/// sync gives such a copy the whole carried face, and the run notes it
/// ([`differed`]).
pub(super) fn differing(
    index: &Index<'_>,
    brushes: &mut BrushIndex,
    source: HeldFace,
    counterparts: &[FaceCounterpart],
    sizes: &TextureSizes,
) -> Vec<bool> {
    let source = Placed::of(index, source);
    copy_faces(index, brushes, counterparts)
        .iter()
        .map(|copy| {
            let before = source.carried(copy.motion, sizes);
            standing(&source, &before, copy, sizes) == Standing::Differed
        })
        .collect()
}

/// The note for linked copy `copy`, which drew its texture differently from
/// `source` carried into its frame, taking the whole carried face.
pub(super) fn differed(session: &Session<'_>, copy: usize, source: usize) -> String {
    format!(
        "{}: this linked copy drew its texture differently from {} carried into its frame; it now \
         takes the whole carried face, as TrenchBroom's next sync from that face would leave it",
        session.describe(ObjectId::Face(copy)),
        session.describe(ObjectId::Face(source)),
    )
}

/// Each of `counterparts` as read.
fn copy_faces<'f>(
    index: &Index<'f>,
    brushes: &mut BrushIndex,
    counterparts: &[FaceCounterpart],
) -> Vec<CopyFace<'f>> {
    counterparts
        .iter()
        .map(|copy| {
            let held = brushes.held_face(index, copy);
            CopyFace {
                held,
                placed: Placed::of(index, held),
                motion: copy.copy.motion,
            }
        })
        .collect()
}

/// A face in one instance of a link, as read.
#[derive(Clone, Copy)]
struct Placed<'f> {
    read: &'f Face,
    /// Its centre as read, the point texture lock holds still.
    centre: glam::DVec3,
}

impl<'f> Placed<'f> {
    /// Face `held` of the map as read.
    fn of(index: &Index<'f>, held: HeldFace) -> Self {
        let (entity, at) = index.view.brushes[held.brush].source;
        let document: &'f Document = index.view.document;
        let faces = &document.entities[entity].brushes[at].faces;
        Self {
            read: &faces[held.line],
            centre: centres(faces)[held.line],
        }
    }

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

/// How a copy's face stood to the source face, as read.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Standing {
    /// It held the source face carried into its frame ([`agrees`]).
    Agrees,
    /// It held other numbers that draw the same ([`draws_alike`]).
    DrawsAlike,
    /// It drew its texture differently.
    Differed,
}

/// How `copy` stood to `source` as read; `before` is `source` carried into
/// the copy's frame.
fn standing(
    source: &Placed<'_>,
    before: &Surface,
    copy: &CopyFace<'_>,
    sizes: &TextureSizes,
) -> Standing {
    if agrees(&copy.placed, source, before) {
        Standing::Agrees
    } else if draws_alike(&copy.placed, source, before, sizes) {
        Standing::DrawsAlike
    } else {
        Standing::Differed
    }
}

/// `copy` after the edit to `source`'s face. The whole edited face goes
/// through texture lock: axes, offsets and rotation carried, and for
/// Standard scale; name, Valve scale and trailing fields the source's. A
/// copy that holds the source face carried keeps its own text wherever the
/// edit changed nothing. One that holds other numbers for the same drawing
/// takes the whole carried face, as TrenchBroom's sync from the source
/// leaves it, since its own fields beside the edit's could misalign the
/// texture. Only an edit that leaves every carried field as it was, and the
/// size offsets wrap by, leaves it its own text: a rename between textures
/// of one size. One that drew its texture differently takes the whole
/// carried face too, and the report says so.
fn carry(
    session: &mut Session<'_>,
    source: &Source<'_>,
    copy: &CopyFace<'_>,
    sizes: &TextureSizes,
) -> Face {
    let motion = as_motion(copy.motion);
    let texture = &source.edited.surface.texture;
    let lookup = sizes.lookup(texture);
    if uv::wraps(&source.edited.surface)
        && let Some(warning) = lookup.wrap_warning(texture)
    {
        session.notes.warn_once(warning);
    }
    let after = uv::transform(source.edited, source.placed.centre, &motion, lookup.wrap());
    let before = source.placed.carried(copy.motion, sizes);
    match standing(&source.placed, &before, copy, sizes) {
        Standing::Agrees => return kept_where_unchanged(copy.placed.read, &before, &after),
        Standing::DrawsAlike => {
            // The copy's offsets may sit whole textures from the carried
            // ones, which another size would not draw the same.
            let wrapped_by = sizes.size(&source.placed.read.surface.texture);
            if before.fields == after.fields && wrapped_by == lookup.wrap() {
                return kept_where_unchanged(copy.placed.read, &before, &after);
            }
        }
        Standing::Differed => {
            let note = differed(session, copy.held.face, source.held.face);
            session.notes.notes.push(note);
        }
    }
    let mut face = copy.placed.read.clone();
    face.surface = after;
    face.source.text = None;
    face
}

/// Texels two alignments may part by and still draw alike: the tolerance
/// TrenchBroom's own tests compare texture coordinates within.
const ALIKE_TEXELS: f64 = vm::ALMOST_ZERO;
/// How far the texture may part over one map unit, relative to its texels
/// per unit: a little over an `f32` step of a rotation near 360, the
/// coarsest of the fields a Standard face's projection is computed from.
const ALIKE_PROJECTION: f64 = 1e-6;

/// Whether `held`, as read, draws its texture as `carried`, face `from`
/// carried into its frame, would: the same name and trailing fields, the
/// same texels per unit along the same directions, and texture coordinates at its centre that
/// differ by whole textures. TrenchBroom turns a Valve 220 rotation field
/// by the angle from `u` to `v` on every texture-locked motion, a copy's own
/// placing included, and draws nothing from it, so copies it placed or
/// synced hold rotations that no other carry gives; they draw alike.
/// Offsets a whole texture apart count only for a texture whose size is
/// known.
fn draws_alike(
    held: &Placed<'_>,
    from: &Placed<'_>,
    carried: &Surface,
    sizes: &TextureSizes,
) -> bool {
    // The fields after the scales, a face's flags, are not drawn from, but a
    // copy that loses its own is worth the note.
    let trailing = |surface: &Surface| {
        let after_scales = uv::rotation_field(surface) + 3;
        surface.fields.get(after_scales..).map(<[_]>::to_vec)
    };
    if held.read.surface.texture != carried.texture
        || trailing(&held.read.surface) != trailing(carried)
    {
        return false;
    }
    let mut other = held.read.clone();
    other.surface = carried.clone();
    let (Some(ours), Some(theirs)) = (drawn(held.read), drawn(&other)) else {
        return false;
    };
    let size = match sizes.lookup(&carried.texture) {
        Lookup::Found(size) => Some(size),
        Lookup::Missing | Lookup::Unreadable(_) => None,
    };
    let reach = held.reach().max(from.reach());
    let texels = ALIKE_TEXELS.max(2.0 * f64::from(f32::EPSILON) * reach);
    (0..2).all(|at| {
        let ((a, a_offset), (b, b_offset)) = (ours[at], theirs[at]);
        let apart = (held.centre.dot(a - b) + (a_offset - b_offset)).abs();
        let apart = match size {
            Some(size) if size[at] > 0 => {
                let size = f64::from(size[at]);
                let over = apart.rem_euclid(size);
                over.min(size - over)
            }
            _ => apart,
        };
        (a - b).length() <= ALIKE_PROJECTION * a.length().max(b.length()) && apart <= texels
    })
}

/// What `face` draws its texture from, per texture axis: the axis over its
/// scale as drawn, and its offset. `None` when a field it reads is not a
/// number.
fn drawn(face: &Face) -> Option<[(glam::DVec3, f64); 2]> {
    let axes = uv::texture_axes(face)?;
    let attributes = uv::Alignment::read(&face.surface)?.attributes;
    Some([0, 1].map(|at| {
        (
            axes[at] / f64::from(uv::drawn_scale(attributes.scale[at])),
            f64::from(attributes.offset[at]),
        )
    }))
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
    let offsets = uv::offset_fields(a);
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
        self.face(index, (copy.copy.entity, copy.brush), copy.line)
    }

    /// Face `line` of the brush at document place `(entity, brush)`, as the
    /// map is read.
    pub(super) fn face(
        &mut self,
        index: &Index<'_>,
        place: (usize, usize),
        line: usize,
    ) -> HeldFace {
        let view = &index.view;
        let places = self.0.get_or_insert_with(|| {
            view.brushes
                .iter()
                .enumerate()
                .map(|(brush, held)| (held.source, brush))
                .collect()
        });
        HeldFace::at(index, view.brushes[places[&place]].faces.start + line)
    }
}
