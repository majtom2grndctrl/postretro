//! What a group's id and its name tell of which group it is.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::place::shape;
use super::{Mixed, Pairing, Pairs};
use crate::map::index::Index;
use crate::map::query::diff::pair::by_key;
use crate::map::three_way::contents::Contents;
use crate::map::view::View;

impl Pairing<'_, '_> {
    /// Pair the groups that hold the same as they did, wherever they stand,
    /// under the id they had. A row of crates moved by its spacing puts each
    /// where the next one stood. A generator that counts anew gives the ids of
    /// crates to others like them, so either all the ids are there still, or
    /// no other holds the same.
    pub(super) fn by_id_and_shape(&mut self, free: &dyn Fn(&Pairs) -> [Vec<usize>; 2]) {
        let (ours, theirs) = self.held;
        for with_ids in [true, false] {
            let same = self.same_ids(free(&self.pairs));
            let [x, y] = free(&self.pairs);
            let moved = |index: &Index<'_>, held: &Contents, at: usize| {
                let group = &index.view.groups[at];
                let id = with_ids.then_some(group.id);
                let is_told = !with_ids || same.contains(&group.name);
                let shape = shape(index, held, at, true).filter(|_| is_told)?;
                Some((group.name.clone(), id, shape))
            };
            let found = by_key(
                &x,
                &y,
                |at| moved(self.base, ours, at),
                |at| moved(self.side, theirs, at),
                false,
            );
            for (x, y) in found {
                if self.a.groups[x].id == self.b.groups[y].id {
                    self.pairs.groups.join(x, y);
                }
            }
        }
    }

    /// Pair the groups of one name that hold the same wherever they stand,
    /// keys aside. Where the side has one of that name under the very id, and
    /// another holds the same, either may be it: a copy, and the group it was
    /// made of, turned since. Those come back, each with the two.
    pub(super) fn by_shape(&mut self, x: &[usize], y: &[usize]) -> Vec<(usize, [usize; 2])> {
        let (a, b) = (self.a, self.b);
        let (ours, theirs) = self.held;
        let key = |index: &Index<'_>, held: &Contents, at: usize| {
            let shape = shape(index, held, at, false)?;
            Some((index.view.groups[at].name.clone(), shape))
        };
        let found = by_key(
            x,
            y,
            |at| key(self.base, ours, at),
            |at| key(self.side, theirs, at),
            false,
        );
        let ids_stand = self.ids_stand();
        let mut contested = Vec::new();
        for (x, like) in found {
            let group = &a.groups[x];
            let named = y.iter().copied().find(|&at| {
                let other = &b.groups[at];
                at != like && (other.id, &other.name) == (group.id, &group.name)
            });
            match named.filter(|_| ids_stand) {
                Some(named) => contested.push((x, [named, like])),
                None => self.pairs.groups.join(x, like),
            }
        }
        contested
    }

    /// Pair the one group of a name in the base with the one in the side,
    /// whatever became of it and of its id.
    pub(super) fn by_lone_name(&mut self, [x, y]: [Vec<usize>; 2]) {
        let (a, b) = (self.a, self.b);
        let lone = |view: &View<'_>| -> HashSet<String> {
            let mut count: HashMap<&str, usize> = HashMap::new();
            for group in &view.groups {
                *count.entry(&group.name).or_default() += 1;
            }
            let count = count.into_iter().filter(|(_, count)| *count == 1);
            count.map(|(name, _)| name.to_string()).collect()
        };
        let (ours, theirs) = (lone(a), lone(b));
        let name = |view: &View<'_>, lone: &HashSet<String>, at: usize| {
            Some(view.groups[at].name.clone()).filter(|name| lone.contains(name))
        };
        let found = by_key(
            &x,
            &y,
            |at| name(a, &ours, at),
            |at| name(b, &theirs, at),
            false,
        );
        self.join_like(found);
    }

    /// Pair those of `found` that may be one group.
    fn join_like(&mut self, found: Vec<(usize, usize)>) {
        for (x, y) in found {
            if !self.is_another(x, y) {
                self.pairs.groups.join(x, y);
            }
        }
    }

    /// [`Pairing::ids_stand`], where some pair says so.
    pub(super) fn ids_are_kept(&self) -> bool {
        self.pairs.groups.forward.iter().any(Option::is_some) && self.ids_stand()
    }

    /// Whether each group in a pair has the id it had.
    pub(super) fn ids_stand(&self) -> bool {
        let paired = self.pairs.groups.forward.iter().enumerate();
        let mut ids = paired.filter_map(|(x, y)| Some((x, (*y)?)));
        ids.all(|(x, y)| self.a.groups[x].id == self.b.groups[y].id)
    }

    /// The names of the groups `x` and `y` of which the side has those ids
    /// the base had, all of them and no other: such an id says which is which.
    pub(super) fn same_ids(&self, [x, y]: [Vec<usize>; 2]) -> HashSet<String> {
        if !self.ids_stand() {
            return HashSet::new();
        }
        let named = |view: &View<'_>, held: Vec<usize>| {
            let mut named: HashMap<String, Vec<u64>> = HashMap::new();
            for at in held {
                let group = &view.groups[at];
                named.entry(group.name.clone()).or_default().push(group.id);
            }
            named.values_mut().for_each(|ids| ids.sort_unstable());
            named
        };
        let (ours, theirs) = (named(self.a, x), named(self.b, y));
        let same = ours.into_iter().filter(|(name, ids)| {
            let is_told = ids.windows(2).all(|pair| pair[0] != pair[1]);
            is_told && theirs.get(name) == Some(ids)
        });
        same.map(|(name, _)| name).collect()
    }

    /// Pair groups by id and name, where the ids are those the base gave. A
    /// generator that adds a group counts anew from it. So those of one name
    /// have to have the ids they had, or, where a side has more or fewer of
    /// them, a group after them has to have its own yet.
    pub(super) fn by_ids(&mut self, [x, y]: [Vec<usize>; 2]) {
        let (a, b) = (self.a, self.b);
        let paired = self.pairs.groups.forward.iter().enumerate();
        let ids: Vec<[u64; 2]> = paired
            .filter_map(|(x, y)| Some([a.groups[x].id, b.groups[(*y)?].id]))
            .collect();
        let last = ids.iter().map(|[a, _]| *a).max().unwrap_or_default();
        let mut named: BTreeMap<&str, [Vec<usize>; 2]> = BTreeMap::new();
        for (side, view, held) in [(0, a, x), (1, b, y)] {
            for at in held {
                let is_told = |doubt: &Mixed| [&doubt.base, &doubt.side][side].contains(&at);
                if !self.doubts.iter().any(is_told) {
                    named.entry(&view.groups[at].name).or_default()[side].push(at);
                }
            }
        }
        for [x, y] in named.into_values() {
            let highest = x.iter().map(|&at| a.groups[at].id).max();
            let Some(highest) = highest.filter(|_| !y.is_empty()) else {
                continue;
            };
            let ids = |view: &View<'_>, held: &[usize]| -> BTreeSet<u64> {
                held.iter().map(|&at| view.groups[at].id).collect()
            };
            let as_many = x.len() == y.len();
            if self.ids_stand()
                && (as_many && ids(a, &x) == ids(b, &y) || !as_many && last > highest)
            {
                let found = by_key(
                    &x,
                    &y,
                    |at| Some(a.groups[at].id),
                    |at| Some(b.groups[at].id),
                    false,
                );
                self.join_like(found);
            } else {
                self.doubts.push(Mixed { base: x, side: y });
            }
        }
    }
}
