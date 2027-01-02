//! The motions that may have moved a container: those its parts name by where
//! others like them stand.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use glam::{DMat3, DVec3};

use super::alike;
use super::parts::{Part, Parts, What};
use crate::map::merge_brushes::linked::{Motion, motions_between};

/// How many parts are asked where they went, and how many for a turn: those
/// that the fewest others are like.
const ASKED: usize = 64;
const TURNS_ASKED: usize = 16;

/// How many parts alike one is tried against, for a shift and for a turn.
const SHIFTS_TRIED: usize = 8192;
const TURNS_TRIED: usize = 64;

/// How many brushes are asked for a turn of any angle, which takes longest.
const FREE_TURNS_ASKED: usize = 6;

/// How many shifts, and how many turns, are then tried on all: those most
/// parts name, and as many again that as many name.
const TRIED: usize = 12;

pub(super) struct Named {
    pub(super) motions: Vec<Motion>,
    /// Whether a part had too many like it to ask, or too many motions were
    /// named alike often.
    pub(super) untold: bool,
}

/// Those but for `around`, which what holds it moved by.
pub(super) fn named(base: &Parts<'_>, side: &Parts<'_>, around: &Motion) -> Named {
    let like = Like::of(side);
    // Those fewest others are like say the most. The rest are asked evenly.
    let mut asked: Vec<(&Part<'_>, &[&Part<'_>])> =
        base.all().map(|part| (part, like.to(part))).collect();
    asked.retain(|(_, to)| !to.is_empty());
    asked.sort_by_key(|(_, to)| to.len());
    let (first, rest) = asked.split_at(asked.len().min(TURNS_ASKED));
    let every = rest.len().div_ceil(ASKED - TURNS_ASKED).max(1);
    let mut untold = false;
    let mut shifts = Votes::but(around);
    for &(part, to) in first.iter().chain(rest.iter().step_by(every)) {
        if to.len() > SHIFTS_TRIED {
            untold = true;
            continue;
        }
        let shift = |held: &Part<'_>| Motion::shift(snapped(held.centre - part.centre));
        shifts.take(part, to.iter().map(|&held| (held, shift(held))));
    }
    let mut turns = Votes::but(around);
    let quarters = quarter_turns();
    let mut free = 0;
    for &(part, to) in first {
        if to.len() > TURNS_TRIED {
            untold |= turns.named.is_empty();
            continue;
        }
        let about = |held: &Part<'_>, turn: DMat3| Motion {
            rotation: turn,
            translation: snapped(held.centre - turn * part.centre),
        };
        let fits = |held: &Part<'_>, motion: &Motion| match part.what {
            What::Brush { .. } => part.covers(motion, held),
            What::Point { .. } => true,
        };
        let square = to.iter().flat_map(|&held| {
            let turned = quarters.iter().map(move |&turn| about(held, turn));
            turned
                .filter(move |motion| fits(held, motion))
                .map(move |motion| (held, motion))
        });
        // One with a face pushed has other lengths, and most of its lines.
        let pushed = to
            .iter()
            .filter(|held| held.lengths() != part.lengths())
            .flat_map(|&held| {
                let turned = quarters
                    .iter()
                    .filter_map(move |&turn| part.turned_to(turn, held));
                turned.map(move |motion| (held, motion))
            });
        let mut motions: Vec<(&Part<'_>, Motion)> = square.chain(pushed).collect();
        if part.is_brush() && free < FREE_TURNS_ASKED {
            free += 1;
            for &held in to {
                let (Some(a), Some(b)) = (part.faces(), held.faces()) else {
                    continue;
                };
                let found = motions_between(a, b).map(Motion::tidy);
                let found = found.filter(|motion| !is_quarter(&motion.rotation));
                motions.extend(found.map(|motion| (held, motion)));
            }
        }
        turns.take(part, motions.into_iter());
    }
    let (mut motions, many) = shifts.most();
    let (turns, many_turns) = turns.most();
    motions.extend(turns);
    Named {
        motions,
        untold: untold || many || many_turns,
    }
}

/// What a side holds, by what a part of the base may have become.
struct Like<'s, 'd> {
    kinds: HashMap<u64, Vec<&'s Part<'d>>>,
    /// Brushes by their lengths, whichever way each lies.
    sizes: HashMap<[i64; 3], Vec<&'s Part<'d>>>,
    classes: HashMap<&'d str, Vec<&'s Part<'d>>>,
}

impl<'s, 'd> Like<'s, 'd> {
    fn of(side: &'s Parts<'d>) -> Self {
        let mut like = Self {
            kinds: HashMap::new(),
            sizes: HashMap::new(),
            classes: HashMap::new(),
        };
        for part in side.all() {
            like.kinds.entry(part.kind).or_default().push(part);
            match part.what {
                What::Brush { .. } => like.sizes.entry(part.lengths()).or_default().push(part),
                What::Point { class } => like.classes.entry(class).or_default().push(part),
            }
        }
        like
    }

    /// Those of its kind, or, where it has none, those it may have been
    /// before an edit.
    fn to(&self, part: &Part<'_>) -> &[&'s Part<'d>] {
        let of_kind = self.kinds.get(&part.kind);
        let found = of_kind.or_else(|| match part.what {
            What::Brush { .. } => self.sizes.get(&part.lengths()),
            What::Point { class } => self.classes.get(class),
        });
        found.map(Vec::as_slice).unwrap_or_default()
    }
}

/// What a part's word weighs where its lines tell the motion too: a lamp
/// fits with any turn.
const TRACED: usize = 4;

/// A motion, and how many parts name it.
struct Vote {
    motion: Motion,
    count: usize,
    /// Those whose lines tell it too weigh more.
    weight: usize,
    /// Whether a brush does. Any turn takes one lamp onto another.
    has_wall: bool,
}

/// How many parts name each motion.
struct Votes<'a> {
    /// The motion that is asked about anyway.
    around: &'a Motion,
    named: HashMap<[i64; 12], Vote>,
}

impl<'a> Votes<'a> {
    fn but(around: &'a Motion) -> Self {
        Self {
            around,
            named: HashMap::new(),
        }
    }

    /// Those `part` names, each with what of the side it takes it onto.
    fn take<'p>(&mut self, part: &Part<'_>, motions: impl Iterator<Item = (&'p Part<'p>, Motion)>) {
        let mut own = HashSet::new();
        for (held, motion) in motions {
            let key = rounded(&motion);
            if !alike(&motion, self.around) && own.insert(key) {
                let vote = self.named.entry(key).or_insert(Vote {
                    motion,
                    count: 0,
                    weight: 0,
                    has_wall: false,
                });
                vote.has_wall |= part.is_brush();
                vote.count += 1;
                vote.weight += match part.is_traced(&motion, held) {
                    true => TRACED,
                    false => 1,
                };
            }
        }
    }

    /// Those most parts name, by weight and by count, and the shortest of those
    /// that nearly as many name: a row moved by its spacing may have moved by
    /// any number of it. And whether as many name some left out.
    fn most(self) -> (Vec<Motion>, bool) {
        let around = self.around.translation;
        let mut votes: Vec<([i64; 12], Vote)> = self.named.into_iter().collect();
        let length = |vote: &Vote| (vote.motion.translation - around).length_squared();
        votes.sort_by(|(a, one), (b, other)| {
            let by_length = length(one).total_cmp(&length(other));
            by_length.then(a.cmp(b))
        });
        let votes: Vec<Vote> = votes.into_iter().map(|(_, vote)| vote).collect();
        let mut kept = vec![false; votes.len()];
        let mut many = false;
        for by in [|vote: &Vote| vote.weight, |vote: &Vote| vote.count] {
            let mut order: Vec<usize> = (0..votes.len()).collect();
            order.sort_by_key(|&at| Reverse((by(&votes[at]), votes[at].has_wall)));
            let of = |at: usize| order.get(at).map(|&at| by(&votes[at]));
            let as_many = order
                .iter()
                .filter(|&&at| Some(by(&votes[at])) >= of(TRIED));
            let count = as_many.count().clamp(TRIED, 4 * TRIED);
            let is_wall = order.get(count).is_some_and(|&at| votes[at].has_wall);
            many |= is_wall && of(count) == of(0);
            order.iter().take(count).for_each(|&at| kept[at] = true);
        }
        let top = votes.iter().map(|vote| vote.count).max().unwrap_or(0);
        let near = (0..votes.len()).filter(|&at| 4 * votes[at].count >= 3 * top);
        near.take(TRIED).for_each(|at| kept[at] = true);
        let motions = votes.iter().zip(&kept).filter(|(_, kept)| **kept);
        (motions.map(|(vote, _)| vote.motion).collect(), many)
    }
}

/// A motion to count by.
pub(super) fn rounded(motion: &Motion) -> [i64; 12] {
    let turn = motion.rotation.to_cols_array();
    let shift = motion.translation.to_array();
    std::array::from_fn(|at| match at {
        0..9 => (turn[at] * 1e4).round() as i64,
        _ => (shift[at - 9] * 1e2 + 0.3).round() as i64,
    })
}

/// The turns and mirrors that leave a box along the axes: an editor makes
/// those most. Not the one that turns nothing.
fn quarter_turns() -> Vec<DMat3> {
    let axes = [DVec3::X, DVec3::Y, DVec3::Z];
    let orders = [
        [0, 1, 2],
        [0, 2, 1],
        [1, 0, 2],
        [1, 2, 0],
        [2, 0, 1],
        [2, 1, 0],
    ];
    let signs = (0..8).map(|bits| [0, 1, 2].map(|at| if bits >> at & 1 == 0 { 1.0 } else { -1.0 }));
    let turns = signs.flat_map(|signs: [f64; 3]| {
        orders.map(|order| {
            DMat3::from_cols(
                axes[order[0]] * signs[0],
                axes[order[1]] * signs[1],
                axes[order[2]] * signs[2],
            )
        })
    });
    turns.filter(|turn| *turn != DMat3::IDENTITY).collect()
}

fn is_quarter(turn: &DMat3) -> bool {
    let mut numbers = turn.to_cols_array().into_iter();
    numbers.all(|number| (number - number.round()).abs() < 1e-6)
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
