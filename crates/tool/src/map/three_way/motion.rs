//! Whether a side moved a group or a brush entity whole, and by what: what
//! the other side did in it then goes along.
//!
//! TrenchBroom records a group's motion in `_tb_transformation`. A map a
//! generator wrote has none, and there the one motion that carries every
//! member says it.
//!
//! See: context/lib/build_pipeline.md §Merge

use glam::DVec3;

use crate::map::document::Entity;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::{BrushFaces, Motion, motions_between, parse_placement};
use crate::map::query::diff::content::keys_text;
use crate::map::view::{ObjectId, View};

/// On where a part stands: what TrenchBroom rounds at a motion.
const STANDS: f64 = 0.05;

/// How many parts alike one is tried against: past it, nothing tells them
/// apart and a guess costs more than a doubt.
const TRIED: usize = 64;

pub(super) const STILL: Motion = Motion {
    rotation: glam::DMat3::IDENTITY,
    translation: DVec3::ZERO,
};

/// What became of a container.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Moved {
    /// It stands where it stood.
    Not,
    By(Motion),
    /// It may have moved, or each thing in it may have.
    Unsure,
}

/// Whether two motions carry alike, as far as what a map writes tells.
pub(super) fn alike(a: &Motion, b: &Motion) -> bool {
    a == b
        || a.rotation.abs_diff_eq(b.rotation, 1e-5)
            && a.translation.abs_diff_eq(b.translation, 1e-3)
}

/// One thing a container holds.
pub(super) enum Part<'d> {
    Brush {
        faces: BrushFaces<'d>,
        textures: Vec<&'d str>,
        /// The three points each face line states.
        points: Vec<[DVec3; 3]>,
        /// The mean of its corners, which a motion carries.
        centre: DVec3,
    },
    Point {
        origin: DVec3,
        /// Its class and its keys, but for those that place it.
        keys: String,
    },
}

impl Part<'_> {
    fn centre(&self) -> DVec3 {
        match self {
            Self::Brush { centre, .. } => *centre,
            Self::Point { origin, .. } => *origin,
        }
    }

    /// Whether `self` could be `other` moved.
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Brush { textures: a, .. }, Self::Brush { textures: b, .. }) => a == b,
            (Self::Point { keys: a, .. }, Self::Point { keys: b, .. }) => a == b,
            _ => false,
        }
    }

    /// Whether `motion` takes `self` onto `other`.
    fn lands(&self, motion: &Motion, other: &Self) -> bool {
        motion
            .point(self.centre())
            .abs_diff_eq(other.centre(), STANDS)
            && self.is_like(other)
            && match (self, other) {
                (Self::Brush { faces: a, .. }, Self::Brush { faces: b, .. }) => {
                    motion.carries_brush(a, b)
                }
                _ => true,
            }
    }
}

impl Part<'_> {
    /// Whether `motion` takes the points that the face lines of `self` state
    /// onto those of `other`: an editor that turns a brush carries them too.
    fn traces(&self, motion: &Motion, other: &Self) -> bool {
        let (Self::Brush { points: a, .. }, Self::Brush { points: b, .. }) = (self, other) else {
            return false;
        };
        a.iter().all(|points| {
            let moved = points.map(|point| motion.point(point));
            b.iter().any(|held| match motion.mirrors() {
                // A mirrored face states its points the other way round.
                true => moved
                    .iter()
                    .all(|moved| held.iter().any(|held| held.abs_diff_eq(*moved, STANDS))),
                false => {
                    let mut pairs = held.iter().zip(&moved);
                    pairs.all(|(held, moved)| held.abs_diff_eq(*moved, STANDS))
                }
            })
        })
    }
}

/// The motions that carry every part of a container.
enum Carrying {
    None,
    One(Motion),
    /// Several, and nothing tells which it was: a turned box of one texture.
    Many,
}

/// What a container holds, found by where it stands.
pub(super) struct Parts<'d> {
    /// By the x of each one's centre.
    parts: Vec<Part<'d>>,
}

impl<'d> Parts<'d> {
    /// The parts `objects` are: entities without brushes, and brushes, those
    /// of the brush entities among them.
    pub(super) fn of(index: &Index<'d>, objects: &[ObjectId]) -> Self {
        let view = &index.view;
        let mut parts = Vec::new();
        for &object in objects {
            match object {
                ObjectId::Brush(brush) => parts.extend(brush_part(view, brush)),
                ObjectId::Entity(entity) => match view.entities[entity].origin {
                    Some(origin) => parts.push(Part::Point {
                        origin,
                        keys: keys_text(index, entity, &["origin", "angle", "angles", "mangle"]),
                    }),
                    None => {
                        let held = view.entities[entity].brushes.clone();
                        parts.extend(held.filter_map(|brush| brush_part(view, brush)));
                    }
                },
                _ => {}
            }
        }
        parts.sort_by(|a, b| a.centre().x.total_cmp(&b.centre().x));
        Self { parts }
    }

    fn holds(&self, part: &Part<'_>, motion: &Motion) -> bool {
        let at = motion.point(part.centre()).x;
        let first = self
            .parts
            .partition_point(|held| held.centre().x < at - STANDS);
        self.parts[first..]
            .iter()
            .take_while(|held| held.centre().x <= at + STANDS)
            .any(|held| part.lands(motion, held))
    }

    fn meets(&self, other: &Self) -> bool {
        let span = |parts: &Self| {
            let centres = parts.parts.iter().map(Part::centre);
            centres.fold(
                (DVec3::INFINITY, DVec3::NEG_INFINITY),
                |(low, high), centre| (low.min(centre), high.max(centre)),
            )
        };
        let ((low, high), (their_low, their_high)) = (span(self), span(other));
        low.cmple(their_high).all() && their_low.cmple(high).all()
    }
}

fn brush_part<'d>(view: &View<'d>, brush: usize) -> Option<Part<'d>> {
    let held = &view.brushes[brush];
    let (entity, at) = held.source;
    let brush = &view.document.entities[entity].brushes[at];
    let faces = BrushFaces::read(brush)?;
    let (sum, count) = held
        .hull?
        .vertices()
        .fold((DVec3::ZERO, 0.0), |(sum, count), corner| {
            (sum + corner, count + 1.0)
        });
    let mut textures: Vec<&str> = brush
        .faces
        .iter()
        .map(|face| face.surface.texture.as_str())
        .collect();
    textures.sort_unstable();
    Some(Part::Brush {
        faces,
        textures,
        points: brush.faces.iter().map(|face| face.points).collect(),
        centre: sum / count,
    })
}

/// The motion the placements of two versions of a group state. `None` where
/// neither holds one, or one does not read or is no rigid motion.
pub(super) fn stated(base: &Entity, side: &Entity) -> Option<Motion> {
    let (from, to) = (
        base.property(TRANSFORMATION_KEY),
        side.property(TRANSFORMATION_KEY),
    );
    if from.is_none() && to.is_none() {
        return None;
    }
    if from == to {
        return Some(STILL);
    }
    let placed = |text: Option<&str>| match text {
        Some(text) => Motion::placed(&parse_placement(text)?),
        None => Some(STILL),
    };
    let (from, to) = (placed(from)?, placed(to)?);
    let between = to.after(&from.inverse()).tidy();
    Some(if alike(&between, &STILL) {
        STILL
    } else {
        between
    })
}

/// What took what stood as `base` to where it stands as `side`. `stated` is
/// what a group's placements say; `around` is the motion of the group around
/// it; `whole` is whether the container is one object, a brush entity, whose
/// one brush moving is it moving.
pub(super) fn of(
    base: &Parts<'_>,
    side: &Parts<'_>,
    stated: Option<Motion>,
    around: &Motion,
    whole: bool,
) -> Moved {
    let stays = |part: &&Part<'_>| side.holds(part, &STILL);
    if let Some(motion) = stated.filter(|motion| !motion.is_still()) {
        let left = base.parts.iter().filter(stays);
        let mut left = left.filter(|part| !side.holds(part, &motion));
        return match left.next() {
            None => Moved::By(motion),
            Some(_) => Moved::Unsure,
        };
    }
    if base.parts.is_empty() || side.parts.is_empty() || base.parts.iter().any(|part| stays(&part))
    {
        return Moved::Not;
    }
    if !around.is_still() && base.parts.iter().any(|part| side.holds(part, around)) {
        return Moved::By(*around);
    }
    match carrying(base, side) {
        Carrying::One(motion) if whole || (stated.is_none() && base.parts.len() > 1) => {
            Moved::By(motion)
        }
        Carrying::One(_) | Carrying::Many => Moved::Unsure,
        // Nothing it held is left, and what it holds stands elsewhere.
        Carrying::None if !base.meets(side) => Moved::Unsure,
        Carrying::None => Moved::Not,
    }
}

/// The one motion that carries every part of `base` onto one of `side`, a
/// shift before a turn.
fn carrying(base: &Parts<'_>, side: &Parts<'_>) -> Carrying {
    let carries = |motion: &Motion| base.parts.iter().all(|part| side.holds(part, motion));
    // The part fewest others are like has the fewest places to try.
    let like = |part: &Part<'_>| side.parts.iter().filter(|held| part.is_like(held)).count();
    let parts = base.parts.iter().map(|part| (like(part), part));
    let Some((count, part)) = parts.min_by_key(|&(count, _)| count) else {
        return Carrying::None;
    };
    if count == 0 || count > TRIED {
        return Carrying::None;
    }
    let held = || side.parts.iter().filter(|held| part.is_like(held));
    let one = |found: &[Motion]| match found {
        [] => Carrying::None,
        [first, rest @ ..] if rest.iter().all(|motion| alike(motion, first)) => {
            Carrying::One(*first)
        }
        _ => Carrying::Many,
    };
    let shifts: Vec<Motion> = held()
        .map(|held| Motion::shift(snapped(held.centre() - part.centre())))
        .filter(carries)
        .collect();
    // A turned box may look shifted: the points its lines state tell.
    let is_traced = |motion: &&Motion| held().any(|held| part.traces(motion, held));
    if matches!(part, Part::Point { .. }) && !shifts.is_empty()
        || shifts.iter().any(|shift| is_traced(&shift))
    {
        return one(&shifts);
    }
    let mut turns: Vec<Motion> = Vec::new();
    for held in held() {
        let (Part::Brush { faces: a, .. }, Part::Brush { faces: b, .. }) = (part, held) else {
            continue;
        };
        for motion in motions_between(a, b).map(Motion::tidy) {
            if !turns.iter().any(|found| alike(found, &motion)) && carries(&motion) {
                turns.push(motion);
            }
        }
    }
    if turns.len() > 1 || !shifts.is_empty() {
        let traced: Vec<Motion> = turns.iter().filter(is_traced).copied().collect();
        if !traced.is_empty() {
            return one(&traced);
        }
    }
    one(if shifts.is_empty() { &turns } else { &shifts })
}

/// A shift read off corners that were computed, on the numbers a map writes.
fn snapped(shift: DVec3) -> DVec3 {
    let near = (shift * 1000.0).round() / 1000.0;
    if near.abs_diff_eq(shift, 1e-6) {
        near
    } else {
        shift
    }
}
