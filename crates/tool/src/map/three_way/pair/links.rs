//! Which copies of a link are which of the base's.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{BTreeSet, HashMap, HashSet};

use super::{Mixed, Pairing, best, bounds_of, place};
use crate::map::prefab::InstanceName;
use crate::map::query::diff::pair::by_key;
use crate::map::three_way::contents::hashed;
use crate::map::view::View;

impl Pairing<'_, '_> {
    /// The groups on a link `is` holds for.
    pub(super) fn copies(&self, view: &View<'_>, is: impl Fn(&str) -> bool) -> HashSet<usize> {
        (0..view.groups.len())
            .filter(|&at| view.groups[at].link_id.as_deref().is_some_and(&is))
            .collect()
    }

    /// Each link of several copies in the base with the one it is in the
    /// side. A link's id is only its name: a generator may give it another.
    pub(super) fn links(&self) -> Vec<(String, String)> {
        type Copy<'v> = (&'v str, usize);
        fn linked<'v>(view: &'v View<'_>) -> Vec<Copy<'v>> {
            (0..view.groups.len())
                .filter(|&at| view.groups[at].linked)
                .filter_map(|at| Some((view.groups[at].link_id.as_deref()?, at)))
                .collect()
        }
        let (ours, theirs) = (linked(self.a), linked(self.b));
        let mut votes: HashMap<(&str, &str), usize> = HashMap::new();
        for stood in [true, false] {
            let key = |view: &View<'_>, at: usize| {
                let group = &view.groups[at];
                match stood {
                    true => hashed((&group.name, place(view, at))),
                    false => hashed((&group.name, group.id)),
                }
            };
            let mut by_key: HashMap<u64, Vec<&str>> = HashMap::new();
            for &(link, at) in &ours {
                by_key.entry(key(self.a, at)).or_default().push(link);
            }
            for &(link, at) in &theirs {
                for &other in by_key.get(&key(self.b, at)).into_iter().flatten() {
                    // What stands where it stood says more than an id.
                    *votes.entry((other, link)).or_default() += if stood { 4 } else { 1 };
                }
            }
        }
        // One id, kept, over copies of one name, or over the same copies, made
        // instances of a prefab.
        let names = |view: &View<'_>, link: &str| -> BTreeSet<String> {
            let held = view.groups.iter();
            let held = held.filter(|group| group.link_id.as_deref() == Some(link));
            held.map(|group| group.name.clone()).collect()
        };
        let kept: BTreeSet<&str> = ours.iter().map(|&(link, _)| link).collect();
        for link in kept {
            if theirs.iter().any(|&(other, _)| other == link)
                && (!names(self.a, link).is_disjoint(&names(self.b, link))
                    || self.is_extracted(link, link))
            {
                *votes.entry((link, link)).or_default() += usize::MAX / 2;
            }
        }
        best(votes)
            .into_iter()
            .map(|(a, b)| (a.to_string(), b.to_string()))
            .collect()
    }

    /// Whether the side made the copies of link `a` instances of a prefab, on
    /// link `b`: `extract` leaves each its id, and names it anew.
    fn is_extracted(&self, a: &str, b: &str) -> bool {
        let ids = |view: &View<'_>, link: &str| -> BTreeSet<u64> {
            let held = view.groups.iter();
            let held = held.filter(|group| group.link_id.as_deref() == Some(link));
            held.map(|group| group.id).collect()
        };
        let prefab = |view: &View<'_>, link: &str| {
            let mut held = view.groups.iter();
            let held = held.find(|group| group.link_id.as_deref() == Some(link))?;
            Some(InstanceName::read(&held.name)?.prefab)
        };
        let name = prefab(self.b, b);
        name.is_some() && name != prefab(self.a, a) && ids(self.a, a) == ids(self.b, b)
    }

    /// Pair the copies of link `a` with those of link `b`: by place where the
    /// link still stands in the same places, and by id where it does not.
    pub(super) fn link(&mut self, a: &str, b: &str, inside: [&[bool]; 2]) {
        let outer = |view: &View<'_>, link: &str, inside: &[bool], held: &[Option<usize>]| {
            let on = |at: &usize| view.groups[*at].link_id.as_deref() == Some(link);
            (0..view.groups.len())
                .filter(|at| on(at) && !inside[*at] && held[*at].is_none())
                .collect::<Vec<usize>>()
        };
        let ours = outer(self.a, a, inside[0], &self.pairs.groups.forward);
        let theirs = outer(self.b, b, inside[1], &self.pairs.groups.back);
        let (view_a, view_b) = (self.a, self.b);
        // `extract` states each place anew, by the pivot.
        let place = match self.is_extracted(a, b) {
            true => bounds_of,
            false => place,
        };
        let stand = |view: &View<'_>, copies: &[usize]| -> Vec<String> {
            let mut places: Vec<String> = copies.iter().map(|&at| place(view, at)).collect();
            places.sort_unstable();
            places
        };
        if stand(view_a, &ours) == stand(view_b, &theirs) {
            // Several in one place: the id, then the order in the file.
            for ids in [true, false] {
                let id = |view: &View<'_>, at: usize| ids.then_some(view.groups[at].id);
                self.join_by(
                    &ours,
                    &theirs,
                    |at| Some((place(view_a, at), id(view_a, at))),
                    |at| Some((place(view_b, at), id(view_b, at))),
                    true,
                );
            }
            return;
        }
        if self.keeps_ids(&ours, &theirs) {
            self.join_by(
                &ours,
                &theirs,
                |at| Some(view_a.groups[at].id),
                |at| Some(view_b.groups[at].id),
                false,
            );
            // An id that names one copy and a place that names another.
            let mut stood: HashMap<String, Vec<usize>> = HashMap::new();
            for &at in &ours {
                stood.entry(place(view_a, at)).or_default().push(at);
            }
            for &at in &ours {
                let Some(now) = self.pairs.groups.forward[at] else {
                    continue;
                };
                let there = stood.get(&place(view_b, now));
                let there = there.filter(|there| !there.contains(&at));
                if let Some(there) = there {
                    let mut doubt = vec![at];
                    doubt.extend(there);
                    self.doubts.push(Mixed {
                        base: doubt,
                        side: Vec::new(),
                    });
                }
            }
            return;
        }
        let mut stays = by_key(
            &ours,
            &theirs,
            |at| Some(place(view_a, at)),
            |at| Some(place(view_b, at)),
            false,
        );
        // One whose place nothing states, by what in it stands where it stood.
        let left: Vec<usize> = ours
            .iter()
            .filter(|&at| stays.iter().all(|(x, _)| x != at))
            .copied()
            .collect();
        let right: Vec<usize> = theirs
            .iter()
            .filter(|&at| stays.iter().all(|(_, y)| y != at))
            .copied()
            .collect();
        let (held_a, held_b) = self.held;
        let mut shared = HashMap::new();
        for &x in &left {
            for &y in &right {
                let (a, b) = (&held_a.members[x], &held_b.members[y]);
                let count = a
                    .iter()
                    .filter(|held| b.binary_search(held).is_ok())
                    .count();
                if count > 0 {
                    shared.insert((x, y), count);
                }
            }
        }
        stays.extend(best(shared));
        if stays.len() < ours.len().min(theirs.len()) {
            self.doubts.push(Mixed {
                base: ours,
                side: theirs,
            });
            return;
        }
        for (x, y) in stays {
            self.pairs.groups.join(x, y);
        }
    }

    /// Whether the side left the ids of its groups alone, by those that what
    /// they hold has paired already and by copies `ours` and `theirs` of one
    /// link.
    fn keeps_ids(&self, ours: &[usize], theirs: &[usize]) -> bool {
        let paired = self.pairs.groups.forward.iter().enumerate();
        let mut paired = paired.filter_map(|(x, y)| y.map(|y| (x, y)));
        let held: HashMap<u64, usize> = self
            .b
            .groups
            .iter()
            .enumerate()
            .map(|(at, group)| (group.id, at))
            .collect();
        paired.all(|(x, y)| self.a.groups[x].id == self.b.groups[y].id)
            && ours.iter().all(|&at| {
                let group = &self.a.groups[at];
                held.get(&group.id).is_none_or(|now| {
                    theirs.contains(now) || self.b.groups[*now].name == group.name
                })
            })
    }
}

/// Per group, whether a linked one is around it.
pub(super) fn inside_links(view: &View<'_>) -> Vec<bool> {
    let roots = view.groups.iter().map(|group| group.linked_root.is_some());
    roots.collect()
}
