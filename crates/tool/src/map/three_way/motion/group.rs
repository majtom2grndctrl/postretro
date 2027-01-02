//! Whether a group that holds groups moved: what it holds itself tells. A
//! group in it may have moved besides.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::parts::Parts;
use super::{Moved, of};
use crate::map::merge_brushes::linked::Motion;

/// What a group holds in one file.
pub(in crate::map::three_way) struct Held<'d> {
    /// At any depth.
    pub(in crate::map::three_way) all: Parts<'d>,
    /// But for what the groups in it hold.
    pub(in crate::map::three_way) own: Parts<'d>,
    /// What each group in it holds.
    pub(in crate::map::three_way) inner: Vec<Parts<'d>>,
}

impl Held<'_> {
    /// Whether some part of its own stands as `side` has it, beside `around`.
    pub(in crate::map::three_way) fn keeps_some(&self, side: &Self, around: &Motion) -> bool {
        self.own.takes_some(&side.own, around)
    }

    /// Whether a new instance that seems to stand may have moved: with the
    /// group in it that did, or before `side` lost all it held.
    pub(in crate::map::three_way) fn may_have_moved(
        &self,
        side: &Self,
        around: &Motion,
        has_moved_inside: bool,
    ) -> bool {
        let has_lost_all = self.all.count() > 0 && side.all.count() == 0;
        has_lost_all || has_moved_inside && !self.keeps_some(side, around)
    }
}

/// As [`of`], for a group.
pub(in crate::map::three_way) fn of_group(
    base: &Held<'_>,
    side: &Held<'_>,
    stated: Option<Motion>,
    around: &Motion,
) -> Moved {
    let all = of(&base.all, &side.all, stated, around, false);
    let stands = Moved::by(around);
    if stated.is_some() || base.inner.is_empty() && side.inner.is_empty() {
        return all;
    }
    if all == stands {
        // Its own floor and walls went, and the rooms in it stayed.
        let has_gone = || match of(&base.own, &side.own, None, around, false) {
            own @ Moved::By(_) => own != stands,
            _ => false,
        };
        return match base.own.has_brushes() && has_gone() {
            true => Moved::Unsure,
            false => all,
        };
    }
    // Lamps say nothing of the rooms beside them.
    if !base.own.has_brushes() && base.all.has_brushes() {
        let Moved::By(motion) = all else {
            // All that is left of its own lamps stayed: the rooms moved.
            let mut left = side.own.all();
            let is_left = all == Moved::Unsure
                && side.own.count() > 0
                && left.all(|part| base.own.holds(part, &around.inverse()));
            return if is_left { stands } else { all };
        };
        if !base.inner.iter().all(|inner| takes(inner, side, &motion)) {
            return Moved::Unsure;
        }
        if base.own.count() == 0 || base.own.lands_on(&side.own, &motion) {
            return all;
        }
        // A hall whose own lamp stayed while the one room in it went.
        return match base.keeps_some(side, around) {
            true => stands,
            false => Moved::Unsure,
        };
    }
    let own = of(&base.own, &side.own, None, around, false);
    match (own, all) {
        (Moved::By(motion), _) if own != stands => {
            let mut inner = base.inner.iter().flat_map(Parts::all);
            let is_left =
                inner.any(|part| side.all.holds(part, around) && !side.all.holds(part, &motion));
            match is_left {
                true => Moved::Unsure,
                false => own,
            }
        }
        (Moved::Unsure, Moved::By(motion))
            if base.own.all().all(|part| side.own.holds(part, &motion)) =>
        {
            all
        }
        _ => own,
    }
}

/// Whether `motion` takes most of `inner` onto what `side` holds.
fn takes(inner: &Parts<'_>, side: &Held<'_>, motion: &Motion) -> bool {
    let there = inner.all().filter(|part| side.all.holds(part, motion));
    2 * there.count() > inner.count() || inner.count() == 0
}
