//! How a motion explains what a side holds of what the base held: what it
//! takes onto one just like it, and what is left as edits.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::HashSet;

use super::parts::{Part, Parts};
use crate::map::merge_brushes::linked::Motion;

/// How many brushes of either file are looked at for a pushed face.
const PUSHES: usize = 64;

/// What a motion makes of one part, the better the higher.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Level {
    /// It went, or moved by itself.
    Gone,
    /// Most faces of it are there, as a push of one leaves it.
    Pushed,
    /// One of its size or class is there, in other textures or keys.
    Dressed,
    /// One just like it is there.
    Exact,
}

pub(super) struct Fit {
    /// Per part of the base, and what of the side it is there.
    levels: Vec<Level>,
    there: Vec<Option<usize>>,
    pub(super) exact: usize,
    /// Of those, the brushes, and those whose lines it takes along too.
    pub(super) brushes: usize,
    pub(super) traced: usize,
    /// The brushes that are there, edited ones too, whose lines mostly tell it.
    pub(super) lines: usize,
    pub(super) dressed: usize,
    pushed: usize,
    gone: usize,
    /// Of those, the ones the side has the like of somewhere else.
    pub(super) strayed: usize,
    /// The brushes that are there, as they were or edited.
    pub(super) walls: usize,
    /// What the side holds besides.
    added: usize,
}

impl Fit {
    pub(super) fn of(base: &Parts<'_>, side: &Parts<'_>, motion: &Motion) -> Self {
        let mut levels = vec![Level::Gone; base.count()];
        let mut there = vec![None; base.count()];
        let mut is_taken = vec![false; side.count()];
        let (mut brushes, mut traced) = (0, 0);
        for level in [Level::Exact, Level::Dressed] {
            for (at, part) in base.all().enumerate() {
                if levels[at] != Level::Gone {
                    continue;
                }
                let found = side.near(motion.point(part.centre)).find(|&held| {
                    !is_taken[held]
                        && match level {
                            Level::Exact => part.lands(motion, side.at(held)),
                            _ => part.covers(motion, side.at(held)),
                        }
                });
                let Some(found) = found else {
                    continue;
                };
                is_taken[found] = true;
                there[at] = Some(found);
                levels[at] = level;
                if level == Level::Exact && part.is_brush() {
                    brushes += 1;
                    traced += usize::from(side.traces(part, motion));
                }
            }
        }
        let gone = (0..base.count()).filter(|&at| levels[at] == Level::Gone);
        let gone = gone.filter(|&at| base.at(at).is_brush()).take(PUSHES);
        for at in gone.collect::<Vec<_>>() {
            let open = (0..side.count()).filter(|&held| !is_taken[held]);
            let mut open = open.filter(|&held| side.at(held).is_brush()).take(PUSHES);
            if let Some(held) = open.find(|&held| base.at(at).is_pushed_to(motion, side.at(held))) {
                is_taken[held] = true;
                there[at] = Some(held);
                levels[at] = Level::Pushed;
            }
        }
        let left = (0..side.count()).filter(|&held| !is_taken[held]);
        let left: HashSet<(u64, [i64; 3])> = left
            .map(|held| side.at(held))
            .map(|part| (part.kind, part.lengths()))
            .collect();
        let parts = || base.all().zip(&levels);
        let strayed = parts().filter(|(part, level)| {
            **level == Level::Gone && left.contains(&(part.kind, part.lengths()))
        });
        let walls = parts().filter(|(part, level)| part.is_brush() && **level > Level::Gone);
        let lines = base.all().zip(&there).filter(|(part, there)| {
            there.is_some_and(|held| part.is_mostly_traced(motion, side.at(held)))
        });
        let count = |level: Level| levels.iter().filter(|held| **held == level).count();
        Self {
            exact: count(Level::Exact),
            brushes,
            traced,
            lines: lines.count(),
            dressed: count(Level::Dressed),
            pushed: count(Level::Pushed),
            gone: count(Level::Gone),
            strayed: strayed.count(),
            walls: walls.count(),
            added: is_taken.iter().filter(|taken| !**taken).count(),
            levels,
            there,
        }
    }

    /// Whether it takes a part of the base to where it is, edited or not.
    pub(super) fn has_some(&self) -> bool {
        self.gone < self.levels.len()
    }

    /// Whether it takes each part of the base onto one just like it.
    pub(super) fn is_whole(&self) -> bool {
        self.exact == self.levels.len()
    }

    /// Whether each part is there, as it was or edited, and no other.
    pub(super) fn is_all_there(&self) -> bool {
        self.gone == 0 && self.added == 0
    }

    /// Whether the brushes may all have moved otherwise than by `motion`,
    /// which this is the fit of: none that is there has kept a line, and one
    /// has its like somewhere.
    pub(super) fn is_shaken(&self, base: &Parts<'_>, side: &Parts<'_>, motion: &Motion) -> bool {
        let is_kept = |at: usize| {
            self.there[at].is_some_and(|held| base.at(at).lines_to(motion, side.at(held)) > 0)
        };
        let has_like = |at: usize| {
            let like = |held: &Part<'_>| held.is_brush() && held.lengths() == base.at(at).lengths();
            self.levels[at] > Level::Gone || side.all().any(like)
        };
        let brushes: Vec<usize> = (0..base.count())
            .filter(|&at| base.at(at).is_brush())
            .collect();
        !brushes.iter().any(|&at| is_kept(at)) && brushes.iter().any(|&at| has_like(at))
    }

    /// How many parts are there, edited.
    pub(super) fn edited(&self) -> usize {
        self.dressed + self.pushed
    }

    /// How many edits it leaves to explain. What went and what came may be
    /// one thing moved.
    pub(super) fn cost(&self) -> usize {
        self.edited() + self.gone.max(self.added)
    }

    /// How many parts `self` explains better than `still`, that it did not
    /// move, and how many `still` explains as well or better. What `self`
    /// takes onto one just like it is no other one edited.
    pub(super) fn beside(&self, still: &Self) -> [usize; 2] {
        let exact = self.there.iter().zip(&self.levels);
        let exact = exact.filter(|(_, level)| **level == Level::Exact);
        let exact: HashSet<usize> = exact.filter_map(|(there, _)| *there).collect();
        let mut found = [0, 0];
        for at in 0..self.levels.len() {
            let stays = still.there[at].filter(|held| !exact.contains(held));
            let level = stays.map_or(Level::Gone, |_| still.levels[at]);
            if self.levels[at] > level {
                found[0] += 1;
            } else if level > Level::Gone {
                found[1] += 1;
            }
        }
        found
    }
}
