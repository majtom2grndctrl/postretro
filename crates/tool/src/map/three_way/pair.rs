//! Which group and layer of a side is which of the base's, by what each holds
//! and where it stands. An equal `_tb_id` alone proves nothing: a generator
//! that adds one object mid-file renumbers all that follow.
//!
//! See: context/lib/build_pipeline.md §Merge

mod links;

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::Hash;

use links::inside_links;

use super::contents::{Contents, hashed, sorted_textures};
use crate::map::edit::ops::TRANSFORMATION_KEY;
use crate::map::index::Index;
use crate::map::index::number;
use crate::map::merge_brushes::linked::parse_placement;
use crate::map::query::diff::content::bounds_text;
use crate::map::query::diff::pair::{Pairs, by_key};
use crate::map::view::{ObjectId, View};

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
    let mut pairing = Pairing {
        a: &base.view,
        b: &side.view,
        held,
        pairs: Pairs::none(base, side),
        doubts: Vec::new(),
    };
    pairing.layers();
    pairing.groups();
    Containers {
        pairs: pairing.pairs,
        doubts: pairing.doubts,
    }
}

struct Pairing<'x, 'd> {
    a: &'x View<'d>,
    b: &'x View<'d>,
    held: (&'x Contents, &'x Contents),
    pairs: Pairs,
    doubts: Vec<Mixed>,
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
        self.share_members(free(&self.pairs), true);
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
        self.join_by(
            &x,
            &y,
            |at| shape(a, ours, at).map(|shape| (a.groups[at].name.clone(), shape)),
            |at| shape(b, theirs, at).map(|shape| (b.groups[at].name.clone(), shape)),
            false,
        );
        // So does where one stands that had a thing in it edited.
        let [x, y] = free(&self.pairs);
        self.join_by(
            &x,
            &y,
            |at| Some((a.groups[at].name.clone(), bounds_of(a, at))),
            |at| Some((b.groups[at].name.clone(), bounds_of(b, at))),
            false,
        );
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
        self.share_members(open(&self.pairs, &self.doubts), false);
    }

    /// Pair groups by id and name, where the ids are those the base gave. A
    /// generator that adds a group counts anew from it. So those of one name
    /// have to have the ids they had, or, where a side has more or fewer of
    /// them, a group after them has to have its own yet.
    fn by_ids(&mut self, [x, y]: [Vec<usize>; 2]) {
        let (a, b) = (self.a, self.b);
        let paired = self.pairs.groups.forward.iter().enumerate();
        let ids: Vec<[u64; 2]> = paired
            .filter_map(|(x, y)| Some([a.groups[x].id, b.groups[(*y)?].id]))
            .collect();
        let kept = ids.iter().all(|[a, b]| a == b);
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
            if kept && (as_many && ids(a, &x) == ids(b, &y) || !as_many && last > highest) {
                self.join_by(
                    &x,
                    &y,
                    |at| Some(a.groups[at].id),
                    |at| Some(b.groups[at].id),
                    false,
                );
            } else {
                self.doubts.push(Mixed { base: x, side: y });
            }
        }
    }

    /// Pair groups that hold some of the same things, each the other's best,
    /// of one name or, with half of either's, of any.
    fn share_members(&mut self, [x, y]: [Vec<usize>; 2], named: bool) {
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
        for (x, y) in best(shared) {
            self.pairs.groups.join(x, y);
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
            for ids in [true, false] {
                let children = |held: &[usize], pairs: &[Option<usize>]| -> Vec<usize> {
                    let held = held.iter().copied();
                    held.filter(|&at| pairs[at].is_none()).collect()
                };
                let left = children(&a.groups[x].children, &self.pairs.groups.forward);
                let right = children(&b.groups[y].children, &self.pairs.groups.back);
                let key = |view: &View<'_>, at: usize| {
                    let group = &view.groups[at];
                    Some((group.name.clone(), ids.then_some(group.id)))
                };
                let found = by_key(&left, &right, |at| key(a, at), |at| key(b, at), true);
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

/// Where a group stands: its placement, or, where it states none, the bounds
/// of what it holds.
fn place(view: &View<'_>, group: usize) -> String {
    let held = &view.groups[group];
    let entity = &view.document.entities[held.source];
    let placement = entity
        .property(TRANSFORMATION_KEY)
        .and_then(parse_placement);
    match placement {
        Some(placement) => {
            let numbers = placement.to_cols_array();
            let numbers = numbers.map(|number| format!("{:.3}", number + 0.0));
            numbers.join(" ")
        }
        None => bounds_of(view, group),
    }
}

fn bounds_of(view: &View<'_>, group: usize) -> String {
    let bounds = view.groups[group].bounds.as_ref();
    bounds.map(bounds_text).unwrap_or_default()
}

/// What a group holds wherever it stands: each thing in it by its class or
/// textures, and where it is from the group's low corner. `None` for one that
/// holds nothing.
fn shape(view: &View<'_>, held: &Contents, group: usize) -> Option<u64> {
    let corner = view.groups[group].bounds?.min;
    let mut parts: Vec<String> = held.inside[group]
        .iter()
        .map(|&object| {
            let (what, bounds) = match object {
                ObjectId::Brush(brush) => {
                    let held = &view.brushes[brush];
                    let (entity, at) = held.source;
                    let faces = &view.document.entities[entity].brushes[at].faces;
                    (sorted_textures(faces).join(","), held.bounds)
                }
                ObjectId::Entity(entity) => {
                    let class = view.entity(entity).classname();
                    (class.to_string(), view.entities[entity].bounds)
                }
                _ => return String::new(),
            };
            let corners = [bounds.min, bounds.max].map(|point| number::point(point - corner));
            format!("{what} {} {}", corners[0], corners[1])
        })
        .collect();
    parts.sort_unstable();
    Some(hashed(parts))
}
