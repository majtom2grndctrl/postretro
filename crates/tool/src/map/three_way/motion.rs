//! Whether a side moved a group or a brush entity whole, and by what: what
//! the other side did in it then goes along.
//!
//! TrenchBroom records a group's motion in `_tb_transformation`. A map a
//! generator wrote has none, and there what it holds tells: of the motions
//! that its parts name, and of none, the one that leaves the fewest edits to
//! explain. Where two explain it about as well, it is a doubt.
//!
//! See: context/lib/build_pipeline.md §Merge

mod fit;
mod named;
mod parts;

use glam::DVec3;

use fit::Fit;
use named::{Named, named};
pub(super) use parts::Parts;

use crate::map::document::Entity;
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::merge_brushes::linked::{Motion, parse_placement};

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

impl Moved {
    /// With what holds it.
    fn along(around: &Motion) -> Self {
        match around.is_still() {
            true => Self::Not,
            false => Self::By(*around),
        }
    }
}

/// Whether two motions carry alike, as far as what a map writes tells.
pub(super) fn alike(a: &Motion, b: &Motion) -> bool {
    a == b
        || a.rotation.abs_diff_eq(b.rotation, 1e-5)
            && a.translation.abs_diff_eq(b.translation, 1e-3)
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
    if let Some(motion) = stated.filter(|motion| !motion.is_still()) {
        let mut left = base.all().filter(|part| side.holds(part, &STILL));
        return match left.any(|part| !side.holds(part, &motion)) {
            false => Moved::By(motion),
            true => Moved::Unsure,
        };
    }
    if base.count() == 0 || side.count() == 0 {
        return Moved::along(around);
    }
    let still = Fit::of(base, side, &STILL);
    // A pad turned about its middle looks the same. Its lines do not.
    let is_told = still.traced == still.brushes;
    if still.is_whole() && is_told {
        return Moved::Not;
    }
    if !around.is_still() && base.all().any(|part| side.holds(part, around)) {
        return Moved::By(*around);
    }
    if still.exact > 0 && stated.is_some() {
        return Moved::Not;
    }
    let Named { motions, untold } = named(base, side);
    let fits = motions
        .into_iter()
        .map(|motion| (Fit::of(base, side, &motion), motion));
    let case = Case {
        base,
        side,
        whole,
        fits: fits.collect(),
        still,
    };
    if case.still.is_whole() {
        return case.looks_still();
    }
    let told = match case.still.exact > 0 {
        true => Some(case.standing()),
        false => case.gone(),
    };
    match told {
        // Its placement says that it has not moved.
        Some(Moved::By(_)) if stated.is_some() => Moved::Unsure,
        Some(moved) => moved,
        None if untold => Moved::Unsure,
        // Every part is another now. Where they stand tells.
        None if !around.is_still() => {
            match [around, &STILL].map(|motion| base.lands_on(side, motion)) {
                [true, false] => Moved::By(*around),
                [false, true] => Moved::Not,
                _ => Moved::Unsure,
            }
        }
        None => case.stayed(),
    }
}

/// A container that does not stand as it stood, and what may explain it.
struct Case<'c, 'd> {
    base: &'c Parts<'d>,
    side: &'c Parts<'d>,
    whole: bool,
    still: Fit,
    fits: Vec<(Fit, Motion)>,
}

type Found<'f> = &'f (Fit, Motion);

impl Case<'_, '_> {
    /// One that looks as it did, of which some lines read otherwise.
    fn looks_still(&self) -> Moved {
        let is_turned =
            |(fit, _): Found<'_>| fit.is_whole() && fit.brushes > 0 && fit.traced == fit.brushes;
        match self.fits.iter().any(is_turned) {
            true => Moved::Unsure,
            false => Moved::Not,
        }
    }

    /// One of which the parts say nothing of a move: whether they say that it
    /// stayed.
    fn stayed(&self) -> Moved {
        let (edited, strayed) = (self.still.edited(), self.still.strayed);
        let is_there = match edited {
            0 => strayed == 0 && self.base.nests(self.side),
            _ => edited >= strayed,
        };
        match is_there {
            true => Moved::Not,
            false => Moved::Unsure,
        }
    }

    /// One with a part where a part like it stood. One moved by its own
    /// spacing has such parts, and one that lost a part at one end and gained
    /// one at the other has them too.
    fn standing(&self) -> Moved {
        let edits = self.still.cost();
        let whole: Vec<Found<'_>> = self.fits.iter().filter(|(fit, _)| fit.is_whole()).collect();
        if whole.is_empty() {
            if let Some(motion) = self.turned_with_edits() {
                return Moved::By(motion);
            }
            let is_better = |(fit, motion): Found<'_>| {
                let most = match self.is_told(motion) {
                    true => edits,
                    // The lines of what stands say that it was no turn.
                    false => edits.saturating_sub(2),
                };
                // A floor turned about its middle stands, with other lines.
                let is_traced = fit.traced > self.still.traced;
                (fit.cost() < most || is_traced) && self.leaves_none(motion)
            };
            return match self.fits.iter().any(is_better) {
                true => Moved::Unsure,
                false => Moved::Not,
            };
        }
        let likely = whole.into_iter();
        let likely: Vec<Found<'_>> = likely
            .filter(|(_, motion)| self.leaves_none(motion) && self.is_told(motion))
            .collect();
        match best(&likely) {
            Some(motion) if !motion.is_shift() || self.has_one_moved() => Moved::By(motion),
            None if likely.is_empty() && edits < 2 => Moved::Not,
            _ => Moved::Unsure,
        }
    }

    /// The one turn that the lines of every brush tell, where those of none say
    /// that it stood: lamps in it were edited.
    fn turned_with_edits(&self) -> Option<Motion> {
        let brushes = self.base.all().filter(|part| part.is_brush()).count();
        if self.still.traced > 0 || brushes == 0 {
            return None;
        }
        let fits = self.fits.iter().filter(|(fit, _)| fit.traced == brushes);
        let fits: Vec<Found<'_>> = fits
            .filter(|(_, motion)| self.leaves_none(motion))
            .collect();
        let least = fits.iter().map(|(fit, _)| fit.cost()).min()?;
        let fits: Vec<Found<'_>> = fits
            .into_iter()
            .filter(|(fit, _)| fit.cost() == least)
            .collect();
        best(&fits)
    }

    /// One with no part where one like it stood. `None` where the parts say
    /// nothing of a move.
    fn gone(&self) -> Option<Moved> {
        let count = self.base.count();
        let whole: Vec<Found<'_>> = self.fits.iter().filter(|(fit, _)| fit.is_whole()).collect();
        if !whole.is_empty() {
            return Some(match best(&whole) {
                Some(motion) if self.whole || count > 1 => Moved::By(motion),
                _ => Moved::Unsure,
            });
        }
        // A side that moved it may have edited parts of it too.
        let least = self.fits.iter().map(|(fit, _)| fit.cost()).min()?;
        let close = self.fits.iter().filter(|(fit, _)| fit.cost() == least);
        let close: Vec<Found<'_>> = close.collect();
        let found = best(&close);
        let told = close.iter().find(|(_, motion)| Some(*motion) == found);
        let (fit, _) = told.unwrap_or(&close[0]);
        let [onto, stay] = fit.beside(&self.still);
        if onto * 2 <= count || (onto < 2 && !self.whole) || fit.exact + fit.dressed == 0 {
            return None;
        }
        // Lamps that slid say nothing of the room they are in.
        let has_walls = self.base.all().any(|part| part.is_brush());
        if stay > 0 || has_walls && fit.walls == 0 {
            return (least < self.still.cost()).then_some(Moved::Unsure);
        }
        // The lines of the brushes have to tell the same.
        let is_told = self
            .fits
            .iter()
            .all(|(other, _)| other.traced <= fit.traced);
        Some(match found.filter(|_| is_told) {
            Some(motion) => Moved::By(motion),
            None => Moved::Unsure,
        })
    }

    /// Whether each part that stands where one like it stood is one that
    /// `motion` took there.
    fn leaves_none(&self, motion: &Motion) -> bool {
        let back = motion.inverse();
        let mut standing = self.side.all().filter(|part| self.base.holds(part, &STILL));
        standing.all(|part| self.base.holds(part, &back))
    }

    /// Whether the lines of the brushes that stand where they stood allow
    /// `motion`. A floor looks the same turned half round, and its lines do
    /// not read the same. A turn that no line tells of is a lamp moved.
    fn is_told(&self, motion: &Motion) -> bool {
        let mut is_traced = false;
        for part in self.base.all().filter(|part| part.is_brush()) {
            let traced = self.side.traces(part, motion);
            if !traced && self.side.traces(part, &STILL) {
                return false;
            }
            is_traced |= traced;
        }
        motion.is_shift() || is_traced
    }

    /// Whether something the side has one of its kind of has left its place.
    fn has_one_moved(&self) -> bool {
        let mut parts = self.base.all();
        parts.any(|part| self.side.like(part) == 1 && !self.side.holds(part, &STILL))
    }
}

/// The one of `found`, which explain as much, that the lines of the brushes
/// tell: a turned box may look shifted. A shift goes before a turn, and a
/// turn before a mirror, which traces more. `None` where nothing tells.
fn best(found: &[Found<'_>]) -> Option<Motion> {
    let most = found.iter().map(|(fit, _)| fit.traced).max()?;
    let traced: Vec<Found<'_>> = found
        .iter()
        .copied()
        .filter(|(fit, _)| fit.traced == most)
        .collect();
    let rank = |motion: &Motion| match (motion.is_shift(), motion.mirrors()) {
        (true, _) => 0,
        (_, false) => 1,
        _ => 2,
    };
    let first = traced.iter().map(|(_, motion)| rank(motion)).min()?;
    let (fit, _) = traced[0];
    let has_lines = most > 0 || fit.brushes == 0 && first == 0;
    let of_rank = traced.iter().filter(|(_, motion)| rank(motion) == first);
    match (has_lines, of_rank.collect::<Vec<_>>().as_slice()) {
        (true, [(_, motion)]) => Some(*motion),
        (false, _) if traced.len() == 1 => Some(traced[0].1),
        _ => None,
    }
}
