//! A container that no one motion carries whole: whether a side moved it and
//! edited parts of it too, or edited parts of it where it stands.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::DVec3;

use super::{Kind, Moved, Part, Parts, SHIFTS_TRIED, STANDS, STILL, TURNS_TRIED, alike, snapped};
use crate::map::merge_brushes::linked::{Motion, motions_between};

/// How many parts are asked where they went, and how many of those for a
/// turn.
const ASKED: usize = 64;
const TURNS_ASKED: usize = 8;

/// How many motions, those most parts name first, are then tried on all.
const TRIED: usize = 8;

/// How a motion explains what a side holds of the parts of the base.
#[derive(Default)]
struct Tally {
    /// Parts it takes onto one just like them.
    carried: usize,
    /// Of those, brushes whose lines it carries too.
    traced: usize,
    /// Parts it takes onto one of their size, as a retexture leaves them.
    dressed: usize,
    /// The rest that have one of their size where they stood.
    left: usize,
    is_shift: bool,
}

impl Tally {
    /// What tells the better of two, a shift before a turn: a box looks the
    /// same mirrored.
    fn rank(&self) -> [usize; 4] {
        let shift = usize::from(self.is_shift);
        [self.carried, self.traced, self.dressed, shift]
    }
}

/// What became of a container that no motion carries whole. `stands` is
/// whether a part of it stands where it stood. `None` where the parts say
/// nothing of a move.
pub(super) fn moved(
    base: &Parts<'_>,
    side: &Parts<'_>,
    stands: bool,
    whole: bool,
) -> Option<Moved> {
    let named = named(base, side, stands);
    if stands {
        // Parts that stand are where the move took others like them, or it
        // was none.
        let still = cost(base, side, &STILL);
        let fits =
            |motion: &Motion| leaves_none(base, side, motion) && cost(base, side, motion) < still;
        return named.iter().any(fits).then_some(Moved::Unsure);
    }
    let mut tallies: Vec<(Tally, Motion)> = named
        .into_iter()
        .map(|motion| (tally(base, side, &motion), motion))
        .collect();
    tallies.sort_by_key(|(tally, _)| std::cmp::Reverse(tally.rank()));
    let (best, motion) = tallies.first()?;
    let count = base.parts.len();
    let onto = best.carried + best.dressed;
    if best.left > 0 || onto * 2 <= count || (onto < 2 && !whole) {
        return None;
    }
    let mut rest = tallies.iter().skip(1);
    let is_one = rest.all(|(tally, _)| tally.rank() < best.rank());
    // Lamps that moved over a floor made longer are no floor that moved.
    Some(match is_one && !base.nests(side) {
        true => Moved::By(*motion),
        false => Moved::Unsure,
    })
}

/// Whether each part that stands where one like it stood is one that `motion`
/// took there.
pub(super) fn leaves_none(base: &Parts<'_>, side: &Parts<'_>, motion: &Motion) -> bool {
    let back = motion.inverse();
    let mut standing = side.parts.iter().filter(|part| base.holds(part, &STILL));
    standing.all(|part| base.holds(part, &back))
}

/// How many edits to parts are left to explain once `motion` has moved them
/// all.
fn cost(base: &Parts<'_>, side: &Parts<'_>, motion: &Motion) -> usize {
    let back = motion.inverse();
    let edited = base.parts.iter().filter(|part| !side.holds(part, motion));
    let added = side.parts.iter().filter(|part| !base.covers(part, &back));
    edited.count() + added.count()
}

fn tally(base: &Parts<'_>, side: &Parts<'_>, motion: &Motion) -> Tally {
    let mut tally = Tally {
        is_shift: motion.is_shift(),
        ..Tally::default()
    };
    for part in &base.parts {
        if side.holds(part, motion) {
            tally.carried += 1;
            let mut held = side.near(motion.point(part.centre()).x);
            tally.traced += usize::from(held.any(|held| part.traces(motion, held)));
        } else if side.covers(part, motion) {
            tally.dressed += 1;
        } else if side.covers(part, &STILL) {
            tally.left += 1;
        }
    }
    tally
}

impl Parts<'_> {
    /// Whether one of the size of `part` stands where `motion` takes it.
    fn covers(&self, part: &Part<'_>, motion: &Motion) -> bool {
        let at = motion.point(part.centre());
        let turned = motion.rotation * glam::DMat3::from_diagonal(size(part));
        let turned = turned.x_axis.abs() + turned.y_axis.abs() + turned.z_axis.abs();
        self.near(at.x).any(|held| {
            held.centre().abs_diff_eq(at, STANDS)
                && is_brush(held) == is_brush(part)
                && size(held).abs_diff_eq(turned, 2.0 * STANDS)
        })
    }
}

fn size(part: &Part<'_>) -> DVec3 {
    let (low, high) = part.bounds();
    high - low
}

fn is_brush(part: &Part<'_>) -> bool {
    matches!(part, Part::Brush { .. })
}

/// The motions that parts name by where one like them stands, those most name
/// first, and the shorter of two before the longer.
fn named(base: &Parts<'_>, side: &Parts<'_>, stands: bool) -> Vec<Motion> {
    let mut kinds: HashMap<Kind<'_>, Vec<&Part<'_>>> = HashMap::new();
    let mut sizes: HashMap<[i64; 3], Vec<&Part<'_>>> = HashMap::new();
    let sized = |part: &Part<'_>| (size(part) * 16.0).round().to_array().map(|at| at as i64);
    for part in &side.parts {
        kinds.entry(part.kind()).or_default().push(part);
        if is_brush(part) {
            sizes.entry(sized(part)).or_default().push(part);
        }
    }
    // One that stands says nothing of where the others went.
    let asked: Vec<&Part<'_>> = base
        .parts
        .iter()
        .filter(|part| !stands || !side.holds(part, &STILL))
        .collect();
    let every = asked.len().div_ceil(ASKED).max(1);
    let mut votes: BTreeMap<[i64; 12], (usize, Motion)> = BTreeMap::new();
    let mut turned = 0;
    for part in asked.into_iter().step_by(every) {
        let like = kinds.get(&part.kind());
        let of_size = || sizes.get(&sized(part)).filter(|_| is_brush(part));
        let Some(to) = like.or_else(of_size) else {
            continue;
        };
        if to.len() > SHIFTS_TRIED {
            continue;
        }
        let shift = |held: &&Part<'_>| Motion::shift(snapped(held.centre() - part.centre()));
        let mut motions: Vec<Motion> = to.iter().map(shift).collect();
        if like.is_some() && to.len() <= TURNS_TRIED && turned < TURNS_ASKED {
            for held in to {
                let (Part::Brush { faces: a, .. }, Part::Brush { faces: b, .. }) = (part, held)
                else {
                    continue;
                };
                motions.extend(motions_between(a, b).map(Motion::tidy));
            }
            turned += usize::from(is_brush(part));
        }
        let mut own = HashSet::new();
        for motion in motions {
            let key = rounded(&motion);
            if !alike(&motion, &STILL) && own.insert(key) {
                votes.entry(key).or_insert((0, motion)).0 += 1;
            }
        }
    }
    let mut votes: Vec<(usize, Motion)> = votes.into_values().collect();
    let length = |motion: &Motion| motion.translation.length_squared();
    votes.sort_by(|(a, x), (b, y)| b.cmp(a).then(length(x).total_cmp(&length(y))));
    votes.truncate(TRIED);
    votes.into_iter().map(|(_, motion)| motion).collect()
}

/// A motion to count by.
fn rounded(motion: &Motion) -> [i64; 12] {
    let turn = motion.rotation.to_cols_array();
    let shift = motion.translation.to_array();
    std::array::from_fn(|at| match at {
        0..9 => (turn[at] * 1e4).round() as i64,
        _ => (shift[at - 9] * 1e2 + 0.3).round() as i64,
    })
}
