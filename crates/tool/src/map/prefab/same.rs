//! Whether an instance holds what its prefab holds now, each part compared
//! with its counterpart rather than by digest, so nothing falls either side
//! of an edge.
//!
//! The slack is what TrenchBroom's own rounding loses when it moves, turns,
//! mirrors and saves an instance; its finest grid step, 0.125, is far past
//! it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::borrow::Borrow;
use std::collections::BTreeSet;

use glam::DVec3;

use super::content::{Content, Held, Placed, Reads, protected_keys};
use super::facing;
use super::projection::{Projection, trailing};
use super::refused::LABEL;
use crate::map::document::{Brush, Entity, Face, SurfaceField};
use crate::map::edit::facing::carried_origin;
use crate::map::edit::transform::centres;
use crate::map::edit::uv;
use crate::map::merge_brushes::linked::{BrushFaces, Motion, is_square};
use crate::map::query::diff::textures::{NOT_FOUND, Size, Wraps};
use crate::map::view::reading::parse_origin;

/// On a point entity's `origin`, saved to six digits at every motion.
pub(crate) const ORIGIN: f64 = 0.05;

/// On a texel, and on the texels a unit times 1000 units.
const TEXEL: f64 = 1.0 / 128.0;
const GRADIENT: f64 = TEXEL / 1000.0;

/// Whether `instance` holds what `prefab` holds.
pub(crate) fn same(prefab: &Content<'_>, instance: &Content<'_>, reads: &Reads<'_>) -> bool {
    like(prefab, instance, Lack::Nothing, reads)
}

/// Whether two instances hold the same, each in its own place.
pub(super) fn same_beside(a: &Content<'_>, b: &Content<'_>, reads: &Reads<'_>) -> bool {
    let same = Same {
        // From where the first stands, not from a prefab's frame.
        frame: b.frame.after(&a.frame.inverse()).tidy(),
        reads,
        may_lack: Lack::Nothing,
    };
    same.held(&a.held, &b.held)
}

/// Whether nothing sets `instance`, which a project's own hand made, apart
/// from `prefab` but missing labels, missing protection marks and values the
/// prefab protects.
pub(super) fn adoptable(prefab: &Content<'_>, instance: &Content<'_>, reads: &Reads<'_>) -> bool {
    like(prefab, instance, Lack::Marks, reads)
}

/// Whether `instance` is built as `prefab` is, whatever keys its entities
/// hold.
pub(super) fn built_alike(prefab: &Content<'_>, instance: &Content<'_>, reads: &Reads<'_>) -> bool {
    like(prefab, instance, Lack::Keys, reads)
}

fn like(prefab: &Content<'_>, instance: &Content<'_>, may_lack: Lack, reads: &Reads<'_>) -> bool {
    let same = Same {
        frame: instance.frame,
        reads,
        may_lack,
    };
    same.held(&prefab.held, &instance.held) && !holds_slid(instance, reads)
}

/// The textures on the faces of `content`, in its entities and groups too.
pub(super) fn textures<'d>(content: &Content<'d>) -> BTreeSet<&'d str> {
    fn add<'d>(held: &Held<'d>, found: &mut BTreeSet<&'d str>) {
        let owned = held.entities.iter().flat_map(|held| &held.entity.brushes);
        let brushes = held.brushes.iter().copied().chain(owned);
        let faces = brushes.flat_map(|brush| &brush.faces);
        found.extend(faces.map(|face| face.surface.texture.as_str()));
        held.groups.iter().for_each(|group| add(group, found));
    }
    let mut found = BTreeSet::new();
    add(&content.held, &mut found);
    found
}

/// Whether a face of `instance`, in the entities and the groups in it too, was
/// [`slid`].
pub(super) fn holds_slid(instance: &Content<'_>, reads: &Reads<'_>) -> bool {
    any_face(&instance.held, &|face| {
        let wraps = (reads.wraps)(&face.surface.texture);
        slid(face, &instance.frame, wraps)
    })
}

/// Whether nothing finds the file of a texture in `instance`.
pub(super) fn holds_unfound(instance: &Content<'_>, reads: &Reads<'_>) -> bool {
    any_face(&instance.held, &|face| {
        (reads.wraps)(&face.surface.texture).drawn == NOT_FOUND
    })
}

/// Whether `is` holds for a face in `held`, in its entities and groups too.
fn any_face(held: &Held<'_>, is: &dyn Fn(&Face) -> bool) -> bool {
    let brushes = held.entities.iter().flat_map(|held| &held.entity.brushes);
    let mut faces = held.brushes.iter().copied().chain(brushes);
    faces.any(|brush| brush.faces.iter().any(is))
        || held.groups.iter().any(|group| any_face(group, is))
}

/// Whether the texture of `face`, of an instance at `frame`, was given an
/// offset since the last motion, where nothing finds its file: each motion
/// wraps one by a texel there, so a larger one came later. By how the level
/// draws a missing texture a whole texel is nothing, but it is the author's.
fn slid(face: &Face, frame: &Motion, wraps: Wraps) -> bool {
    !frame.is_still()
        && wraps.drawn == NOT_FOUND
        && uv::wraps(&face.surface)
        && !may_be_wrapped(face)
}

/// Whether a motion that found no file for the texture of `face` may have left
/// its offsets.
pub(crate) fn may_be_wrapped(face: &Face) -> bool {
    offsets(face).iter().all(|&offset| offset <= 1.0)
}

/// How far from none each offset of `face` is.
fn offsets(face: &Face) -> [f64; 2] {
    uv::offset_fields(&face.surface).map(|at| match face.surface.fields.get(at) {
        Some(SurfaceField::Number(offset)) => offset.abs(),
        _ => f64::INFINITY,
    })
}

/// Whether two brushes of one map hold the same, whatever corners state their
/// faces.
pub(crate) fn same_brush(a: &Brush, b: &Brush, reads: &Reads<'_>) -> bool {
    Same::standing(reads).brushes(&[a], &[b])
}

/// Whether two entities of one map hold the same: in the same group or layer,
/// with the same protected values too.
pub(crate) fn same_entity(a: &Entity, b: &Entity, reads: &Reads<'_>) -> bool {
    fn placed(entity: &Entity) -> Placed<'_> {
        let point = entity.brushes.is_empty();
        Placed {
            entity,
            origin: point.then(|| parse_origin(entity.property("origin"))),
            protected: protected_keys(entity),
        }
    }
    let (a, b) = (placed(a), placed(b));
    let own = |held: &Placed<'_>| {
        let keys = held.entity.properties.iter();
        let keys = keys.filter(|(key, _)| key.starts_with("_tb_") || held.protects(key));
        let mut own: Vec<_> = keys.cloned().collect();
        own.sort_unstable();
        own
    };
    own(&a) == own(&b) && Same::standing(reads).entity(&a, &b)
}

/// Whether two entities of one map face alike, however each states it.
pub(crate) fn same_facing(a: &Entity, b: &Entity, reads: &Reads<'_>) -> bool {
    let placed = |entity| Placed {
        entity,
        origin: None,
        protected: Vec::new(),
    };
    facing::alike(&placed(a), &placed(b), &Motion::shift(DVec3::ZERO), reads)
}

struct Same<'r> {
    frame: Motion,
    reads: &'r Reads<'r>,
    may_lack: Lack,
}

/// What an entity of a copy may lack of the original's.
#[derive(Clone, Copy, PartialEq)]
enum Lack {
    Nothing,
    /// The label and the marks, and it may hold values of its own for the
    /// keys the original protects.
    Marks,
    /// Every key but what tells where it stands and faces.
    Keys,
}

impl<'r> Same<'r> {
    /// Of two things in one map.
    fn standing(reads: &'r Reads<'r>) -> Self {
        let frame = Motion::shift(DVec3::ZERO);
        Self {
            frame,
            reads,
            may_lack: Lack::Nothing,
        }
    }

    fn held(&self, original: &Held<'_>, copy: &Held<'_>) -> bool {
        let entities = (&original.entities, &copy.entities);
        let groups = (&original.groups, &copy.groups);
        let group = |a: &Held<'_>, b: &Held<'_>| a.name == b.name && self.held(a, b);
        self.brushes(&original.brushes, &copy.brushes)
            && match self.may_lack {
                // One with no label may be like two originals that are not
                // like each other.
                Lack::Marks | Lack::Keys => {
                    matched(entities.0, entities.1, |a, b| self.unmarked(a, b))
                        && matched(groups.0, groups.1, group)
                }
                Lack::Nothing => {
                    paired(entities.0, entities.1, |a, b| self.entity(a, b))
                        && paired(groups.0, groups.1, group)
                }
            }
    }

    /// [`Same::entity`], of a copy read as if it bore the marks and the label
    /// it lacks.
    fn unmarked(&self, original: &Placed<'_>, copy: &Placed<'_>) -> bool {
        if self.may_lack == Lack::Keys {
            return original.entity.classname() == copy.entity.classname()
                && self.stands(original, copy);
        }
        let label = copy.entity.property(LABEL).unwrap_or_default();
        let marked = Placed {
            entity: copy.entity,
            origin: copy.origin,
            protected: original.protected.clone(),
        };
        let plain = |held: &Placed<'_>| {
            let mut plain = held.plain();
            plain.retain(|&(key, _)| key != LABEL);
            plain
                .iter()
                .map(|&(key, value)| (key.to_string(), value.to_string()))
                .collect::<Vec<_>>()
        };
        (label.trim().is_empty() || Some(label) == original.entity.property(LABEL))
            && copy.protected.iter().all(|key| original.protects(key))
            && plain(original) == plain(&marked)
            && self.stands(original, &marked)
    }

    fn entity(&self, original: &Placed<'_>, copy: &Placed<'_>) -> bool {
        original.protected == copy.protected
            && original.plain() == copy.plain()
            && self.stands(original, copy)
    }

    /// Whether two entities stand, face and are built alike.
    fn stands(&self, original: &Placed<'_>, copy: &Placed<'_>) -> bool {
        self.origin(original, copy)
            && facing::alike(original, copy, &self.frame, self.reads)
            && self.brushes(&original.entity.brushes, &copy.entity.brushes)
    }

    fn brushes<B: Borrow<Brush>>(&self, originals: &[B], copies: &[B]) -> bool {
        match (solids(originals), solids(copies)) {
            (Some(a), Some(b)) => paired(&a, &b, |a, b| self.brush(a, b)),
            _ => false,
        }
    }

    fn origin(&self, original: &Placed<'_>, copy: &Placed<'_>) -> bool {
        let (Some(stood), Some(stands)) = (original.origin, copy.origin) else {
            return original.origin.is_none() && copy.origin.is_none();
        };
        let class = original.class(self.reads);
        original.protects("origin")
            || carried_origin(&self.frame, &class, stood)
                .unwrap_or_else(|| self.frame.point(stood))
                .abs_diff_eq(stands, ORIGIN)
    }

    fn brush(&self, original: &Solid<'_>, copy: &Solid<'_>) -> bool {
        let back = self.frame.inverse();
        let faces = |solid: &Solid<'_>| (0..solid.brush.faces.len()).collect::<Vec<_>>();
        paired(&faces(original), &faces(copy), |&from, &to| {
            back.carries(&copy.faces, to, &original.faces, from)
                && trailing(&original.brush.faces[from]) == trailing(&copy.brush.faces[to])
                && self.drawn(original, from, &copy.brush.faces[to])
        })
    }

    /// Whether face `from` of `original`, carried by the frame, draws its
    /// texture as `copy` does.
    fn drawn(&self, original: &Solid<'_>, from: usize, copy: &Face) -> bool {
        let face = &original.brush.faces[from];
        let still = Motion::shift(DVec3::ZERO);
        let normal = original.faces.planes[from].normal;
        let wraps = (self.reads.wraps)(&face.surface.texture);
        let size = wrapped(copy, wraps);
        let (stood, stands) = (
            Projection::of(face, &still),
            Projection::of(copy, &self.frame),
        );
        let alike = |a: Option<Projection>, b: Option<Projection>| match (a, b) {
            (Some(a), Some(b)) => alike(&a, &b, normal, face.points[0], size),
            (None, None) => true,
            _ => false,
        };
        if alike(stood, stands) {
            return true;
        }
        // A Standard line cannot hold every projection a turn asks for, so
        // it is held against the one TrenchBroom's own turn writes.
        if face.surface.states_axes() || is_square(&self.frame.rotation) {
            return false;
        }
        let centre = centres(&original.brush.faces)[from];
        let carried = Face {
            points: copy.points,
            surface: uv::transform_onto(face, centre, &self.frame, &copy.points, wraps.locked),
            source: copy.source.clone(),
        };
        alike(Projection::of(&carried, &self.frame), stands)
    }
}

/// What the offsets of `copy` may differ by and still be those a motion
/// wrote: whole textures as the level draws them. Where the editor does not
/// find the texture a motion wraps by one texel, which leaves an offset under
/// one, and a whole texel in a larger one is an edit.
fn wrapped(copy: &Face, wraps: Wraps) -> Size {
    let offset = offsets(copy);
    [0, 1].map(|axis| {
        if wraps.locked[axis] == 1 && offset[axis] <= 1.0 {
            1
        } else {
            wraps.drawn[axis]
        }
    })
}

fn alike(a: &Projection, b: &Projection, normal: DVec3, at: DVec3, size: Size) -> bool {
    let (along_a, along_b) = (a.drawn(normal), b.drawn(normal));
    let texels = a.at(at) - b.at(at);
    (0..2).all(|axis| {
        let apart = match f64::from(size[axis]) {
            0.0 => texels[axis],
            size => texels[axis] - size * (texels[axis] / size).round(),
        };
        apart.abs() <= TEXEL && along_a[axis].abs_diff_eq(along_b[axis], GRADIENT)
    })
}

/// A brush and its planes, solved once.
struct Solid<'d> {
    brush: &'d Brush,
    faces: BrushFaces<'d>,
}

impl<'d> Solid<'d> {
    /// `None` for a brush with a face of no plane.
    fn read(brush: &'d Brush) -> Option<Self> {
        Some(Self {
            brush,
            faces: BrushFaces::read(brush)?,
        })
    }
}

/// `None` where one of `brushes` has a face of no plane.
fn solids<B: Borrow<Brush>>(brushes: &[B]) -> Option<Vec<Solid<'_>>> {
    brushes
        .iter()
        .map(|brush| Solid::read(brush.borrow()))
        .collect()
}

/// [`paired`], where two that are like one of `b` need not be like each other.
fn matched<A, B>(a: &[A], b: &[B], like: impl Fn(&A, &B) -> bool) -> bool {
    /// Give `one` a place, moving those in its way.
    fn place(
        one: usize,
        likes: &[Vec<usize>],
        of: &mut [Option<usize>],
        seen: &mut [bool],
    ) -> bool {
        likes[one].iter().any(|&at| {
            if std::mem::replace(&mut seen[at], true) {
                return false;
            }
            let free = of[at].is_none_or(|held| place(held, likes, of, seen));
            if free {
                of[at] = Some(one);
            }
            free
        })
    }
    if a.len() != b.len() {
        return false;
    }
    let likes = a.iter().map(|one| {
        let places = (0..b.len()).filter(|&at| like(one, &b[at]));
        places.collect::<Vec<_>>()
    });
    let likes: Vec<Vec<usize>> = likes.collect();
    let mut of = vec![None; b.len()];
    (0..a.len()).all(|one| place(one, &likes, &mut of, &mut vec![false; b.len()]))
}

/// Whether each of `a` has one of `b` to itself that is `like` it, and none
/// is left. Two that are like one of `b` are like each other, so the first
/// found will do.
fn paired<A, B>(a: &[A], b: &[B], like: impl Fn(&A, &B) -> bool) -> bool {
    let mut taken = vec![false; b.len()];
    a.len() == b.len()
        && a.iter().enumerate().all(|(at, one)| {
            // Most copies keep the order, so the same place is tried first.
            let order = (at..b.len()).chain(0..at);
            let found = order
                .into_iter()
                .find(|&other| !taken[other] && like(one, &b[other]));
            found.inspect(|&other| taken[other] = true).is_some()
        })
}
