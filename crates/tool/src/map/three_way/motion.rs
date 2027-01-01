//! Whether a side moved a group or a brush entity whole, and by what: what
//! the other side did in it then goes along.
//!
//! TrenchBroom records a group's motion in `_tb_transformation`. A map a
//! generator wrote has none, and there the one motion that carries every
//! member says it.
//!
//! See: context/lib/build_pipeline.md §Merge

mod partly;

use std::collections::HashMap;

use glam::DVec3;

use super::contents::sorted_textures;
use crate::map::document::Entity;
use crate::map::edit::facing::{ANGLE, ANGLES, MANGLE};
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::index::Index;
use crate::map::merge_brushes::linked::{BrushFaces, Motion, motions_between, parse_placement};
use crate::map::query::diff::content::keys_text;
use crate::map::view::{ObjectId, View};

/// On where a part stands: what TrenchBroom rounds at a motion.
const STANDS: f64 = 0.05;

/// How many parts alike one is tried against, for a shift and for a turn,
/// which takes longer. Past it, what moved is a doubt.
const SHIFTS_TRIED: usize = 8192;
const TURNS_TRIED: usize = 64;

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
        low: DVec3,
        high: DVec3,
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

    fn bounds(&self) -> (DVec3, DVec3) {
        match self {
            Self::Brush { low, high, .. } => (*low, *high),
            Self::Point { origin, .. } => (*origin, *origin),
        }
    }

    /// What a motion leaves of it.
    fn kind(&self) -> Kind<'_> {
        match self {
            Self::Brush { textures, .. } => Kind::Brush(textures),
            Self::Point { keys, .. } => Kind::Point(keys),
        }
    }

    /// Whether `self` could be `other` moved.
    fn is_like(&self, other: &Self) -> bool {
        self.kind() == other.kind()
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

#[derive(PartialEq, Eq, Hash)]
enum Kind<'p> {
    Brush(&'p [&'p str]),
    Point(&'p str),
}

/// The motions that carry every part of a container.
enum Carrying {
    None,
    One {
        motion: Motion,
        /// Whether it carries a part that the side has one of its kind of.
        unique: bool,
    },
    /// Several, and nothing tells which it was: a turned box of one texture.
    Many,
    /// Too many alike to try them all.
    Untold,
}

/// What a container holds, found by where it stands.
pub(super) struct Parts<'d> {
    /// By the x of each one's centre.
    parts: Vec<Part<'d>>,
    /// The outermost on each axis.
    ends: Vec<usize>,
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
                        keys: keys_text(index, entity, &["origin", ANGLE, ANGLES, MANGLE]),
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
        let centres: Vec<DVec3> = parts.iter().map(Part::centre).collect();
        let along = |axis: usize| {
            let by = |a: &usize, b: &usize| centres[*a][axis].total_cmp(&centres[*b][axis]);
            [(0..parts.len()).min_by(by), (0..parts.len()).max_by(by)]
        };
        let ends = (0..3).flat_map(along).flatten().collect();
        Self { parts, ends }
    }

    fn holds(&self, part: &Part<'_>, motion: &Motion) -> bool {
        self.near(motion.point(part.centre()).x)
            .any(|held| part.lands(motion, held))
    }

    /// Whether something stands where `motion` takes a part of `self`,
    /// whatever it is.
    fn lands_on(&self, other: &Self, motion: &Motion) -> bool {
        self.parts.iter().any(|part| {
            let at = motion.point(part.centre());
            other
                .near(at.x)
                .any(|held| held.centre().abs_diff_eq(at, STANDS))
        })
    }

    /// The parts about one x.
    fn near(&self, x: f64) -> impl Iterator<Item = &Part<'d>> {
        let first = self
            .parts
            .partition_point(|held| held.centre().x < x - STANDS);
        let held = self.parts[first..].iter();
        held.take_while(move |held| held.centre().x <= x + STANDS)
    }

    /// Whether `motion` takes every part of `self` onto one of `other`. The
    /// outermost go first: a wrong shift of a row fails at its ends.
    fn all_land(&self, other: &Self, motion: &Motion) -> bool {
        let ends = self.ends.iter().map(|&at| &self.parts[at]);
        ends.chain(&self.parts)
            .all(|part| other.holds(part, motion))
    }

    /// Whether, along each axis, the space one fills lies within the other's.
    /// A push of one end or of both leaves it so, and a move does not.
    fn nests(&self, other: &Self) -> bool {
        let span = |parts: &Self| {
            let bounds = parts.parts.iter().map(Part::bounds);
            bounds.fold(
                (DVec3::INFINITY, DVec3::NEG_INFINITY),
                |(low, high), (part_low, part_high)| (low.min(part_low), high.max(part_high)),
            )
        };
        let ((low, high), (their_low, their_high)) = (span(self), span(other));
        let (up, down) = (their_low - low, high - their_high);
        let within = up.cmpge(DVec3::splat(-STANDS)) & down.cmpge(DVec3::splat(-STANDS));
        let around = up.cmple(DVec3::splat(STANDS)) & down.cmple(DVec3::splat(STANDS));
        (within | around).all()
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
    Some(Part::Brush {
        faces,
        textures: sorted_textures(&brush.faces),
        points: brush.faces.iter().map(|face| face.points).collect(),
        centre: sum / count,
        low: held.bounds.min,
        high: held.bounds.max,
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
    if base.parts.is_empty() || side.parts.is_empty() {
        return Moved::along(around);
    }
    if base.all_land(side, &STILL) {
        return Moved::Not;
    }
    if !around.is_still() && base.parts.iter().any(|part| side.holds(part, around)) {
        return Moved::By(*around);
    }
    let stands = base.parts.iter().any(|part| stays(&part));
    if stands && stated.is_some() {
        return Moved::Not;
    }
    let untold = match carrying(base, side) {
        // One moved by its own spacing has parts where others stood, as one
        // that lost a part at one end and gained one at the other has. And so
        // has a floor made longer whose one lamp moved by a tile.
        Carrying::One { motion, unique } if stands => {
            return match unique && partly::leaves_none(base, side, &motion) {
                true => Moved::By(motion),
                false => Moved::Unsure,
            };
        }
        Carrying::One { motion, .. } if whole || (stated.is_none() && base.parts.len() > 1) => {
            return Moved::By(motion);
        }
        Carrying::One { .. } | Carrying::Many => return Moved::Unsure,
        Carrying::Untold => true,
        Carrying::None => false,
    };
    // A side that moved it may have edited parts of it too.
    match partly::moved(base, side, stands, whole) {
        Some(Moved::By(_)) if stated.is_some() => Moved::Unsure,
        Some(moved) => moved,
        None if stands => Moved::Not,
        None if untold => Moved::Unsure,
        // Every part is another now. Where they stand tells.
        None if !around.is_still() => {
            match [around, &STILL].map(|motion| base.lands_on(side, motion)) {
                [true, false] => Moved::By(*around),
                [false, true] => Moved::Not,
                _ => Moved::Unsure,
            }
        }
        None if base.nests(side) => Moved::Not,
        None => Moved::Unsure,
    }
}

impl Moved {
    /// With what holds it.
    fn along(around: &Motion) -> Self {
        match around.is_still() {
            true => Self::Not,
            false => Self::By(*around),
        }
    }
}

/// The one motion that carries every part of `base` onto one of `side`, a
/// shift before a turn.
fn carrying(base: &Parts<'_>, side: &Parts<'_>) -> Carrying {
    let carries = |motion: &Motion| base.all_land(side, motion);
    // The part fewest others are like has the fewest places to try.
    let mut kinds: HashMap<Kind<'_>, usize> = HashMap::new();
    for part in &side.parts {
        *kinds.entry(part.kind()).or_default() += 1;
    }
    let like = |part: &Part<'_>| kinds.get(&part.kind()).copied().unwrap_or_default();
    let parts = base.parts.iter().map(|part| (like(part), part));
    let Some((count, part)) = parts.min_by_key(|&(count, _)| count) else {
        return Carrying::None;
    };
    if count == 0 {
        return Carrying::None;
    }
    if count > SHIFTS_TRIED {
        return Carrying::Untold;
    }
    let held = || side.parts.iter().filter(|held| part.is_like(held));
    let one = |found: &[Motion]| match found {
        [] => Carrying::None,
        [first, rest @ ..] if rest.iter().all(|motion| alike(motion, first)) => Carrying::One {
            motion: *first,
            unique: count == 1,
        },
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
    if count > TURNS_TRIED {
        return Carrying::Untold;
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
