//! A container that does not stand as it stood: whether it moved, or things
//! in it did.
//!
//! See: context/lib/build_pipeline.md §Merge

use glam::DMat3;

use super::fit::Fit;
use super::named::{Named, named};
use super::parts::{Part, Parts};
use super::{Moved, STILL};
use crate::map::merge_brushes::linked::Motion;

/// A container that does not stand as it stood, and what may explain it.
pub(super) struct Case<'c, 'd> {
    base: &'c Parts<'d>,
    side: &'c Parts<'d>,
    /// Whether it is one object.
    whole: bool,
    /// What holds it moved so. If it did nothing else, it stands.
    around: Motion,
    still: Fit,
    /// The other motions that may have moved it.
    fits: Vec<(Fit, Motion)>,
    /// Whether some such motion is not among them.
    untold: bool,
}

type Found<'f> = &'f (Fit, Motion);

impl<'c, 'd> Case<'c, 'd> {
    pub(super) fn of(
        base: &'c Parts<'d>,
        side: &'c Parts<'d>,
        around: &Motion,
        whole: bool,
    ) -> Self {
        let Named { motions, untold } = named(base, side, around);
        let fits = motions
            .into_iter()
            .map(|motion| (Fit::of(base, side, &motion), motion));
        Self {
            base,
            side,
            whole,
            around: *around,
            still: Fit::of(base, side, around),
            fits: fits.collect(),
            untold,
        }
    }

    pub(super) fn told(&self) -> Moved {
        let told = if self.still.is_whole() {
            Some(self.looks_still())
        } else if self.still.exact > 0 {
            Some(self.standing())
        } else {
            self.gone()
        };
        let told = told.unwrap_or_else(|| self.stayed());
        match told == self.stands() && self.is_shaken() {
            true => Moved::Unsure,
            false => told,
        }
    }

    /// Whether the brushes do not say that it stands, as none kept a line or
    /// more lines went along with some motion, and that motion explains all as
    /// well. Where lamps stayed that it does not take to their places, the
    /// floor moved alone.
    fn is_shaken(&self) -> bool {
        // All there, and no motion that the lines tell: another tool wrote
        // the lines anew.
        let has_lines = self.fits.iter().any(|(fit, _)| fit.lines > 0);
        let is_rewritten = self.still.is_all_there() && !has_lines;
        let as_well = |(fit, motion): Found<'_>| {
            fit.walls > 0 && fit.cost() <= self.still.cost() && self.leaves_none(motion)
        };
        // Of a room that moved, one lamp may have been put back where it was.
        let is_far_less = |fit: &Fit| fit.cost() + 1 < self.still.cost();
        let has_more = |found: Found<'_>| {
            (as_well(found) || is_far_less(&found.0)) && found.0.lines > self.still.lines
        };
        !is_rewritten
            && (self.fits.iter().any(has_more)
                || self.fits.iter().any(as_well)
                    && self.still.is_shaken(self.base, self.side, &self.around))
    }

    fn stands(&self) -> Moved {
        Moved::by(&self.around)
    }

    /// `motion`, beside the one of what holds it.
    fn is_shift(&self, motion: &Motion) -> bool {
        let turn = motion.rotation * self.around.rotation.transpose();
        turn.abs_diff_eq(DMat3::IDENTITY, 1e-6)
    }

    /// One that looks as it did, of which some lines read otherwise.
    fn looks_still(&self) -> Moved {
        let is_turned =
            |(fit, _): Found<'_>| fit.is_whole() && fit.brushes > 0 && fit.traced == fit.brushes;
        match self.fits.iter().any(is_turned) {
            true => Moved::Unsure,
            false => self.stands(),
        }
    }

    /// One of which the parts say nothing of a move: whether they say that it
    /// stayed.
    fn stayed(&self) -> Moved {
        if self.still.is_all_there() {
            return self.stands();
        }
        if self.untold {
            return Moved::Unsure;
        }
        // Every part is another now. Where they stand tells.
        if !self.around.is_still() {
            let lands = [&self.around, &STILL].map(|motion| self.base.lands_on(self.side, motion));
            return match lands {
                [true, false] => self.stands(),
                [false, true] => Moved::Not,
                _ => Moved::Unsure,
            };
        }
        let (edited, strayed) = (self.still.edited(), self.still.strayed);
        let is_there = match edited {
            // One that lies within what it was, and of whose brushes none kept
            // most of its lines, may have turned there first.
            0 => strayed == 0 && self.base.nests(self.side) && self.keeps_lines(),
            _ => edited >= strayed,
        };
        match is_there {
            true => Moved::Not,
            false => Moved::Unsure,
        }
    }

    /// Whether most lines of some brush are there still, on one brush. So too
    /// where either version holds no brush.
    fn keeps_lines(&self) -> bool {
        if !self.base.has_brushes() || !self.side.has_brushes() {
            return true;
        }
        let mut brushes = self.base.all().filter(|part| part.is_brush());
        brushes.any(|part| {
            let mut held = self.side.all();
            held.any(|held| part.is_mostly_traced(&self.around, held))
        })
    }

    /// One with a part where a part like it stood. One moved by its own
    /// spacing has such parts, and one that lost a part at one end and gained
    /// one at the other has them too.
    fn standing(&self) -> Moved {
        let edits = self.still.cost();
        let whole: Vec<Found<'_>> = self.fits.iter().filter(|(fit, _)| fit.is_whole()).collect();
        if whole.is_empty() {
            if let Some(motion) = self.turned_with_edits().or_else(|| self.slid_with_edits()) {
                return Moved::by(&motion);
            }
            let is_better = |(fit, motion): Found<'_>| {
                let most = match self.is_told(motion) || self.is_shift(motion) {
                    true => edits,
                    // The lines of what stands say that it was no turn.
                    false => edits.saturating_sub(2),
                };
                // A floor turned about its middle stands, with other lines.
                let is_traced = fit.traced > self.still.traced;
                // Two tiles moved by one, of which one was edited, and one of
                // two taken out and another added, are the same file.
                let is_as_good = fit.cost() == edits
                    && self.is_shift(motion)
                    && fit.edited() > self.still.edited();
                (fit.cost() < most || is_as_good || is_traced) && self.leaves_none(motion)
            };
            return match self.fits.iter().any(is_better) {
                true => Moved::Unsure,
                false => self.stands(),
            };
        }
        let likely = whole.into_iter();
        let likely: Vec<Found<'_>> = likely
            .filter(|(_, motion)| self.leaves_none(motion) && self.is_told(motion))
            .collect();
        match self.best(&likely) {
            Some(motion) if !self.is_shift(&motion) || self.has_one_moved() => Moved::by(&motion),
            None if likely.is_empty() && (edits < 2 || self.is_one_step()) => self.stands(),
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
        self.best(&fits)
    }

    /// The one shift that leaves far fewer edits to explain, and that the lines
    /// tell, where things in a row came to stand where the next one stood.
    fn slid_with_edits(&self) -> Option<Motion> {
        let least = self.fits.iter().map(|(fit, _)| fit.cost()).min()?;
        let most = self.fits.iter().map(|(fit, _)| fit.lines).max()?;
        let close = self.fits.iter().filter(|(fit, _)| fit.cost() <= least + 1);
        let mut told = close.filter(|(fit, _)| fit.lines == most);
        let (fit, motion) = told.next().filter(|_| told.next().is_none())?;
        let is_told = self.is_shift(motion)
            && fit.cost() + 2 < self.still.cost()
            && most > self.still.lines
            && self.leaves_none(motion)
            && self.has_kind_moved(motion);
        is_told.then_some(*motion)
    }

    /// Whether `motion` took along all of some kind, of which none stands. A
    /// tiled floor that lost a row at one end and gained one at the other has
    /// no such kind.
    fn has_kind_moved(&self, motion: &Motion) -> bool {
        self.base.all().any(|part| {
            let like = || self.base.all().filter(|other| other.kind == part.kind);
            like().all(|other| self.side.holds(other, motion))
                && !like().any(|other| self.side.holds(other, &self.around))
        })
    }

    /// One with no part where one like it stood. `None` where the parts say
    /// nothing of a move.
    fn gone(&self) -> Option<Moved> {
        let count = self.base.count();
        let walls = self.base.all().filter(|part| part.is_brush()).count();
        // An edit of a brush leaves most of its lines, and a motion none.
        if walls > 0 && self.still.lines == walls {
            return Some(self.stands());
        }
        let whole: Vec<Found<'_>> = self.fits.iter().filter(|(fit, _)| fit.is_whole()).collect();
        if !whole.is_empty() {
            // A handle slid to the other edge of its door looks like a mirror
            // of both, and the lines of the door say otherwise.
            let most = self.fits.iter().map(|(fit, _)| fit.lines).max();
            let is_told = whole.iter().any(|(fit, _)| Some(fit.lines) == most);
            return Some(match self.best(&whole).filter(|_| is_told) {
                Some(motion) if self.whole || count > 1 => Moved::by(&motion),
                _ => Moved::Unsure,
            });
        }
        // A side that moved it may have edited parts of it too.
        let least = self.fits.iter().map(|(fit, _)| fit.cost()).min()?;
        let close = self.fits.iter().filter(|(fit, _)| fit.cost() == least);
        let close: Vec<Found<'_>> = close.collect();
        let found = self.best(&close);
        let told = close.iter().find(|(_, motion)| Some(*motion) == found);
        let (fit, _) = told.unwrap_or(&close[0]);
        let [onto, stay] = fit.beside(&self.still);
        if onto * 2 <= count || (onto < 2 && !self.whole) || fit.exact + fit.dressed == 0 {
            return None;
        }
        // Lamps that slid say nothing of the room they are in.
        if walls > 0 && fit.walls == 0 && self.still.walls == walls {
            return Some(self.stands());
        }
        if stay > 0 || walls > 0 && fit.walls == 0 {
            return (least < self.still.cost()).then_some(Moved::Unsure);
        }
        // The lines of the brushes have to tell the same.
        let is_told = self.fits.iter().all(|(other, _)| other.lines <= fit.lines);
        Some(match found.filter(|_| is_told) {
            Some(motion) => Moved::by(&motion),
            None => Moved::Unsure,
        })
    }

    /// Whether each part that stands where one like it stood is one that
    /// `motion` took there.
    fn leaves_none(&self, motion: &Motion) -> bool {
        let (back, rest) = (motion.inverse(), self.around.inverse());
        let mut standing = self.side.all().filter(|part| self.base.holds(part, &rest));
        standing.all(|part| self.base.holds(part, &back))
    }

    /// Whether the lines of the brushes that stand where they stood allow
    /// `motion`. A floor looks the same turned half round, and its lines do
    /// not read the same. A turn that no line tells of is a lamp moved.
    fn is_told(&self, motion: &Motion) -> bool {
        let mut is_traced = false;
        for part in self.base.all().filter(|part| part.is_brush()) {
            let traced = self.side.traces(part, motion);
            if !traced && self.side.traces(part, &self.around) {
                return false;
            }
            is_traced |= traced;
        }
        self.is_shift(motion) || is_traced
    }

    /// Whether something the side has one of its kind of has left its place.
    fn has_one_moved(&self) -> bool {
        let mut parts = self.base.all();
        parts.any(|part| self.side.like(part) == 1 && !self.side.holds(part, &self.around))
    }

    /// Whether the parts that left their places all did so by one shift, as
    /// where some were picked and moved.
    fn is_one_step(&self) -> bool {
        let left: Vec<&Part<'_>> = self
            .base
            .all()
            .filter(|part| !self.side.holds(part, &self.around))
            .collect();
        self.fits.iter().any(|(_, motion)| {
            self.is_shift(motion) && left.iter().all(|part| self.side.holds(part, motion))
        })
    }

    /// The one of `found`, which explain as much, that the lines of the
    /// brushes tell: a turned box may look shifted. A shift goes before a
    /// turn. `None` where nothing tells, as of a square floor whose lines read
    /// the same turned and mirrored.
    fn best(&self, found: &[Found<'_>]) -> Option<Motion> {
        let most = found.iter().map(|(fit, _)| fit.lines).max()?;
        let told = found.iter().filter(|(fit, _)| fit.lines == most);
        let told: Vec<&Found<'_>> = told.collect();
        let shifts = told.iter().filter(|(_, motion)| self.is_shift(motion));
        let shifts: Vec<&&Found<'_>> = shifts.collect();
        let has_lines = most > 0 || !self.base.has_brushes();
        match (shifts.as_slice(), told.as_slice()) {
            ([(_, motion)], _) if has_lines => Some(*motion),
            (_, [(_, motion)]) => Some(*motion),
            _ => None,
        }
    }
}
