//! Whether a group that holds groups moved: what it holds itself tells. A
//! group in it may have moved besides.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::parts::Parts;
use super::{Moved, Stated, of};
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

/// As [`of`], for a group.
pub(in crate::map::three_way) fn of_group(
    base: &Held<'_>,
    side: &Held<'_>,
    stated: Option<Stated>,
    around: &Motion,
) -> Moved {
    let stated = stated.filter(|stated| stated.is_borne_out(&base.all, &side.all, around));
    let stated = stated.map(|stated| stated.motion);
    let all = of(&base.all, &side.all, stated, around, false);
    let stands = Moved::by(around);
    if stated.is_some() || base.inner.is_empty() && side.inner.is_empty() || all == stands {
        return all;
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
        return match base.own.all().any(|part| side.own.holds(part, around)) {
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
