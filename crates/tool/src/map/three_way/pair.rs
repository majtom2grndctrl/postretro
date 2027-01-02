//! Which group and layer of a side is which of the base's, by what each holds
//! and where it stands. An equal `_tb_id` alone proves nothing: a generator
//! that adds one object mid-file renumbers all that follow.
//!
//! See: context/lib/build_pipeline.md §Merge

mod ids;
mod links;
mod origin;
mod place;

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::Hash;

use links::inside_links;
use place::{bounds_of, place};

use super::contents::{Contents, hashed};
use crate::map::index::Index;
use crate::map::prefab::InstanceName;
use crate::map::query::diff::pair::{Pairs, by_key};
use crate::map::view::View;

/// How many groups may hold one object for it to tell them apart: a texture
/// trim that stands in a hundred stacked groups tells nothing.
const TELLING: usize = 16;

/// The groups and layers of a side, paired.
pub(super) struct Containers {
    pub(super) pairs: Pairs,
    pub(super) doubts: Vec<Mixed>,
}

/// Copies on one link, or groups of one name, that are mixed up with each
/// other: nothing says which became which.
#[derive(Debug, Clone, Default)]
pub(super) struct Mixed {
    /// Groups of the base.
    pub(super) base: Vec<usize>,
    /// Groups of the side, each in a pair with none of those.
    pub(super) side: Vec<usize>,
}

pub(super) fn containers(
    base: &Index<'_>,
    side: &Index<'_>,
    held: (&Contents, &Contents),
) -> Containers {
    let ids = [base, side].map(|index| -> HashSet<u64> {
        let groups = index.view.groups.iter();
        groups.map(|group| group.id).collect()
    });
    let strange = |index: &Index<'_>, others: &HashSet<u64>| -> Vec<bool> {
        let groups = index.view.groups.iter();
        let is = groups
            .map(|group| InstanceName::read(&group.name).is_some() && !others.contains(&group.id));
        is.collect()
    };
    let mut pairing = Pairing {
        base,
        side,
        a: &base.view,
        b: &side.view,
        held,
        pairs: Pairs::none(base, side),
        doubts: Vec::new(),
        strange: [strange(base, &ids[1]), strange(side, &ids[0])],
    };
    pairing.layers();
    pairing.groups();
    Containers {
        pairs: pairing.pairs,
        doubts: pairing.doubts,
    }
}

/// What tells a group in a linked one from the next of its name.
#[derive(Clone, Copy)]
enum By {
    /// What it holds, where that stands.
    Place,
    Id,
    Name,
}

struct Pairing<'x, 'd> {
    base: &'x Index<'d>,
    side: &'x Index<'d>,
    a: &'x View<'d>,
    b: &'x View<'d>,
    held: (&'x Contents, &'x Contents),
    pairs: Pairs,
    doubts: Vec<Mixed>,
    /// Per group of either file, whether it is an instance under an id that
    /// the other file has not.
    strange: [Vec<bool>; 2],
}

impl Pairing<'_, '_> {
    /// A layer pairs by its name, then by its id.
    fn layers(&mut self) {
        let (a, b) = (self.a, self.b);
        self.pairs.layers.join(0, 0);
        let free = |matches: &[Option<usize>]| -> Vec<usize> { unpaired(matches, |_| true) };
        let layers = &mut self.pairs.layers;
        let name = |view: &View<'_>, at: usize| Some(view.layers[at].name.clone());
        for (x, y) in by_key(
            &free(&layers.forward),
            &free(&layers.back),
            |at| name(a, at),
            |at| name(b, at),
            false,
        ) {
            layers.join(x, y);
        }
        for (x, y) in by_key(
            &free(&layers.forward),
            &free(&layers.back),
            |at| a.layers[at].id,
            |at| b.layers[at].id,
            false,
        ) {
            layers.join(x, y);
        }
    }

    fn groups(&mut self) {
        let links = self.links();
        // Copies of one link hold the same, so what a group holds and where it
        // stands tells one from the next only while none has moved.
        let copies = [
            self.copies(self.a, |link| links.iter().any(|(a, _)| *a == link)),
            self.copies(self.b, |link| links.iter().any(|(_, b)| *b == link)),
        ];
        let inside = [inside_links(self.a), inside_links(self.b)];
        self.by_content(&|side: usize, group: usize| {
            !inside[side][group] && !copies[side].contains(&group)
        });
        for (a, b) in &links {
            self.link(a, b, [&inside[0], &inside[1]]);
        }
        let doubted: HashSet<usize> = {
            let held = self.doubts.iter().flat_map(|doubt| &doubt.base);
            held.copied().collect()
        };
        // One of a link whose copies are in doubt pairs with nothing else.
        let stray: HashSet<usize> = self
            .doubts
            .iter()
            .filter_map(|doubt| self.a.groups[doubt.base[0]].link_id.as_deref())
            .filter_map(|link| links.iter().find(|(a, _)| *a == link))
            .flat_map(|(_, b)| self.copies(self.b, |link| link == b))
            .collect();
        self.by_content(&|side: usize, group: usize| {
            !inside[side][group]
                && !match side {
                    0 => doubted.contains(&group),
                    _ => stray.contains(&group),
                }
        });
        self.within();
        self.by_content(&|side: usize, group: usize| match side {
            0 => !doubted.contains(&group),
            _ => !stray.contains(&group),
        });
    }

    /// Pair the groups `is` holds for, by the side (0 is the base) and the
    /// group, each step those the ones before left.
    fn by_content(&mut self, is: &dyn Fn(usize, usize) -> bool) {
        let (a, b) = (self.a, self.b);
        let (ours, theirs) = self.held;
        let free = |pairs: &Pairs| {
            [
                unpaired(&pairs.groups.forward, |at| is(0, at)),
                unpaired(&pairs.groups.back, |at| is(1, at)),
            ]
        };
        // All it holds, where it stands; stacked twins in file order.
        for ids in [true, false] {
            let [x, y] = free(&self.pairs);
            let id = |view: &View<'_>, at: usize| ids.then_some(view.groups[at].id);
            self.join_by(
                &x,
                &y,
                |at| (!ours.members[at].is_empty()).then(|| (ours.groups[at], id(a, at))),
                |at| (!theirs.members[at].is_empty()).then(|| (theirs.groups[at], id(b, at))),
                true,
            );
        }
        self.by_id_and_shape(&free);
        let same = self.same_ids(free(&self.pairs));
        self.share_members(free(&self.pairs), true, &same);
        // What stands as it stood was not moved, whatever holds it now: a group
        // of that name elsewhere, under a new id, is a copy.
        let left = self.left_standing(&free(&self.pairs));
        let free = |pairs: &Pairs| {
            let [mut x, y] = free(pairs);
            x.retain(|at| !left.contains(at));
            [x, y]
        };
        // All instances of a prefab look alike. Where the ids are kept, one
        // under a new id is another, and not the one that is gone, moved.
        let parted = match self.ids_are_kept() {
            true => self.strange.clone(),
            false => Default::default(),
        };
        let free = |pairs: &Pairs| {
            let [mut x, mut y] = free(pairs);
            x.retain(|&at| !parted[0].get(at).is_some_and(|is| *is));
            y.retain(|&at| !parted[1].get(at).is_some_and(|is| *is));
            [x, y]
        };
        let [x, y] = free(&self.pairs);
        self.join_by(
            &x,
            &y,
            |at| a.groups[at].link_id.clone(),
            |at| b.groups[at].link_id.clone(),
            false,
        );
        // What one holds wherever it stands says more than an id.
        let [x, y] = free(&self.pairs);
        let contested = self.by_shape(&x, &y);
        // So does where one stands that had a thing in it edited, but where
        // the ids are all there still.
        let same = self.same_ids(free(&self.pairs));
        let [x, y] = free(&self.pairs);
        let x: Vec<usize> = {
            let x = x.into_iter();
            x.filter(|&at| !same.contains(a.groups[at].name.as_str()))
                .collect()
        };
        self.join_by(
            &x,
            &y,
            |at| Some((a.groups[at].name.clone(), bounds_of(a, at))),
            |at| Some((b.groups[at].name.clone(), bounds_of(b, at))),
            false,
        );
        for (x, held) in contested {
            let held = held.into_iter();
            let side: Vec<usize> = held
                .filter(|&y| self.pairs.groups.back[y].is_none())
                .collect();
            if self.pairs.groups.forward[x].is_none() && !side.is_empty() {
                self.doubts.push(Mixed {
                    base: vec![x],
                    side,
                });
            }
        }
        self.by_lone_name(free(&self.pairs));
        self.by_ids(free(&self.pairs));
        let open = |pairs: &Pairs, doubts: &[Mixed]| {
            let [x, y] = free(pairs);
            let loose = |held: Vec<usize>, of: fn(&Mixed) -> &[usize]| -> Vec<usize> {
                let held = held.into_iter();
                held.filter(|at| doubts.iter().all(|doubt| !of(doubt).contains(at)))
                    .collect()
            };
            [loose(x, |doubt| &doubt.base), loose(y, |doubt| &doubt.side)]
        };
        let [mut x, y] = open(&self.pairs, &self.doubts);
        x.extend(left.iter().copied());
        x.sort_unstable();
        self.share_members([x, y], false, &HashSet::new());
    }

    /// Pair groups that hold some of the same things, each the other's best,
    /// of one name or, with half of either's, of any. Of the names in `same`
    /// the ids tell which is which, and where what they hold tells otherwise,
    /// nothing does.
    fn share_members(&mut self, [x, y]: [Vec<usize>; 2], named: bool, same: &HashSet<String>) {
        let (ours, theirs) = self.held;
        let key = |view: &View<'_>, at: usize, member: u64| match named {
            true => hashed((&view.groups[at].name, member)),
            false => member,
        };
        let mut holders: HashMap<u64, Vec<usize>> = HashMap::new();
        for &at in &x {
            for &member in &ours.members[at] {
                let holders = holders.entry(key(self.a, at, member)).or_default();
                if holders.last() != Some(&at) {
                    holders.push(at);
                }
            }
        }
        let mut shared: HashMap<(usize, usize), usize> = HashMap::new();
        for &at in &y {
            for &member in &theirs.members[at] {
                let holders = holders.get(&key(self.b, at, member));
                for &other in holders.into_iter().flatten().take(TELLING) {
                    *shared.entry((other, at)).or_default() += 1;
                }
            }
        }
        shared.retain(|&(x, y), count| {
            named || *count * 2 >= ours.members[x].len().min(theirs.members[y].len())
        });
        let (a, b) = (self.a, self.b);
        let mut told_apart: BTreeSet<&str> = BTreeSet::new();
        for (x, y) in best(shared) {
            let (from, to) = (&a.groups[x], &b.groups[y]);
            if from.id != to.id && same.contains(&from.name) {
                told_apart.insert(&from.name);
            } else {
                self.pairs.groups.join(x, y);
            }
        }
        for name in told_apart {
            let left = |held: &[usize], view: &View<'_>, pairs: &[Option<usize>]| -> Vec<usize> {
                let held = held.iter().copied();
                held.filter(|&at| pairs[at].is_none() && view.groups[at].name == name)
                    .collect()
            };
            self.doubts.push(Mixed {
                base: left(&x, a, &self.pairs.groups.forward),
                side: left(&y, b, &self.pairs.groups.back),
            });
        }
    }

    /// Pair the groups inside groups that are paired and linked, where the
    /// same things stand in each copy: under their own parents alone.
    fn within(&mut self) {
        let (a, b) = (self.a, self.b);
        let mut queue: VecDeque<(usize, usize)> = (0..a.groups.len())
            .filter_map(|at| Some((at, self.pairs.groups.forward[at]?)))
            .collect();
        while let Some((x, y)) = queue.pop_front() {
            let is = |group: &crate::map::view::Group| group.linked || group.linked_root.is_some();
            if !is(&a.groups[x]) && !is(&b.groups[y]) {
                continue;
            }
            for by in [By::Place, By::Id, By::Name] {
                let children = |held: &[usize], pairs: &[Option<usize>]| -> Vec<usize> {
                    let held = held.iter().copied();
                    held.filter(|&at| pairs[at].is_none()).collect()
                };
                let left = children(&a.groups[x].children, &self.pairs.groups.forward);
                let right = children(&b.groups[y].children, &self.pairs.groups.back);
                // An update gives an instance a name with another version.
                let name = |view: &View<'_>, at: usize| {
                    let name = &view.groups[at].name;
                    InstanceName::read(name).map_or_else(|| name.clone(), |name| name.prefab)
                };
                let key = |view: &View<'_>, held: &Contents, at: usize| {
                    let told = match by {
                        By::Place => Some(held.groups[at]),
                        By::Id => Some(hashed(view.groups[at].id)),
                        By::Name => None,
                    };
                    Some((name(view, at), told))
                };
                // One of a name that is gone may be any of them.
                let count = |view: &View<'_>, held: &[usize], like: &str| {
                    held.iter().filter(|&&at| name(view, at) == like).count()
                };
                let (base, side) = self.held;
                let found = by_key(
                    &left,
                    &right,
                    |at| key(a, base, at),
                    |at| key(b, side, at),
                    true,
                );
                let found = found.into_iter().filter(|&(x, _)| {
                    let like = name(a, x);
                    !matches!(by, By::Name) || count(a, &left, &like) == count(b, &right, &like)
                });
                for (x, y) in found {
                    self.pairs.groups.join(x, y);
                    queue.push_back((x, y));
                }
            }
        }
    }

    fn join_by<K: Hash + Eq>(
        &mut self,
        x: &[usize],
        y: &[usize],
        key_x: impl Fn(usize) -> Option<K>,
        key_y: impl Fn(usize) -> Option<K>,
        ties: bool,
    ) {
        let groups = &mut self.pairs.groups;
        let free = |held: &[usize], pairs: &[Option<usize>]| -> Vec<usize> {
            let held = held.iter().copied();
            held.filter(|&at| pairs[at].is_none()).collect()
        };
        let (x, y) = (free(x, &groups.forward), free(y, &groups.back));
        for (x, y) in by_key(&x, &y, key_x, key_y, ties) {
            groups.join(x, y);
        }
    }
}

fn unpaired(matches: &[Option<usize>], is: impl Fn(usize) -> bool) -> Vec<usize> {
    (0..matches.len())
        .filter(|&at| matches[at].is_none() && is(at))
        .collect()
}

/// The pairs of `scores` that are each one's best, best first. A tie settles
/// nothing.
pub(super) fn best<A, B>(scores: HashMap<(A, B), usize>) -> Vec<(A, B)>
where
    A: Copy + Ord + Hash,
    B: Copy + Ord + Hash,
{
    let mut scores: Vec<((A, B), usize)> = scores.into_iter().collect();
    scores.sort_unstable_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
    let (mut left, mut right) = (HashSet::new(), HashSet::new());
    let mut found = Vec::new();
    let mut rest = scores.as_slice();
    while let Some(&(_, score)) = rest.first() {
        let level = rest.iter().take_while(|(_, other)| *other == score).count();
        let (level, after) = rest.split_at(level);
        rest = after;
        let open: Vec<(A, B)> = level
            .iter()
            .map(|(pair, _)| *pair)
            .filter(|(a, b)| !left.contains(a) && !right.contains(b))
            .collect();
        let (mut of_a, mut of_b) = (HashMap::new(), HashMap::new());
        for (a, b) in &open {
            *of_a.entry(*a).or_insert(0) += 1;
            *of_b.entry(*b).or_insert(0) += 1;
        }
        for (a, b) in open {
            if of_a[&a] == 1 && of_b[&b] == 1 {
                found.push((a, b));
            }
            left.insert(a);
            right.insert(b);
        }
    }
    found
}
