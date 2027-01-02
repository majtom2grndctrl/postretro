//! What a side moved from one group or layer into another along with the rest
//! of its room. Of several lamps alike, the motion of the room tells which is
//! which.
//!
//! What stands as it stood is settled first, whatever holds it now. Of the
//! rest, each container tells by what motion most of it went. Of two rooms
//! alike, one moved and the other cloned, either may be either, unless a
//! motion is that of other rooms too or leaves the room about where it was.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::cell::OnceCell;
use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::contents::Contents;
use super::motion::{Along, Came, Left, Parts, STILL, Took, copies};
use super::strangers::{is_in_instance, is_named_apart};
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::pair::Pairs;
use crate::map::view::{Container, ObjectId, Owner};

/// How often what is left of a container is asked about again: of things that
/// lay loose, some were grouped and moved one way, and some another.
const ROUNDS: usize = 8;

/// How far the middle of a room may have gone for it to be where it was. One
/// like it may have come to stand close by.
const IN_PLACE: f64 = 32.0;

/// How many motions of other containers one is tried against.
const KNOWN: usize = 16;

#[derive(Default)]
pub(super) struct Regrouped {
    /// Entities of the base, what each became, and the motion that took it.
    pub(super) went: Vec<(usize, usize, Motion)>,
    /// Entities of the base that either of two may be.
    pub(super) doubts: Vec<usize>,
}

/// What a container of the base holds itself.
#[derive(Default)]
struct Room {
    /// What the one it pairs with holds too, there, or another one does.
    kept: Vec<ObjectId>,
    lost: Vec<ObjectId>,
}

/// Where one of the containers asked about may have gone.
struct Claim {
    room: usize,
    along: Along,
    comes_from: HashSet<ObjectId>,
    goes_to: HashSet<ObjectId>,
    /// How many containers may have gone by this motion.
    count: usize,
    /// Whether it is where it was, turned perhaps.
    is_near: bool,
}

impl Claim {
    fn rank(&self) -> (usize, usize, bool) {
        (self.along.weight, self.count, self.is_near)
    }

    fn is_level_with(&self, other: &Claim) -> bool {
        self.rank() >= other.rank()
    }
}

/// Something in a side that the base does not have where it is.
struct Arrival {
    container: Container,
    holds: u64,
}

struct Regrouping<'x, 'd> {
    base: &'x Index<'d>,
    side: &'x Index<'d>,
    pairs: &'x Pairs,
    rooms: BTreeMap<Container, Room>,
    came: BTreeMap<ObjectId, Arrival>,
    /// How many came into each container.
    counts: HashMap<Container, usize>,
    /// The classes of the entities that came into each.
    classes: HashMap<Container, HashSet<&'d str>>,
    found: Regrouped,
}

/// The entities that went along with others from a container of the base into
/// one of `side` that is another. `pairs` pairs the containers. The base has
/// none of what is in `new`.
pub(super) fn regrouped<'d>(
    (base, base_held): (&Index<'d>, &Contents),
    side: &Index<'d>,
    pairs: &Pairs,
    new: &HashSet<ObjectId>,
) -> Regrouped {
    let side_held = Contents::of(side);
    let mut regrouping = Regrouping {
        base,
        side,
        pairs,
        rooms: BTreeMap::new(),
        came: BTreeMap::new(),
        counts: HashMap::new(),
        classes: HashMap::new(),
        found: Regrouped::default(),
    };
    regrouping.compare(base_held, &side_held, new);
    regrouping.keep_still(base_held);
    for _ in 0..ROUNDS {
        if !regrouping.ask() {
            break;
        }
    }
    regrouping.found
}

impl<'x, 'd> Regrouping<'x, 'd> {
    /// Tell what each container of the base lost, and what came into others.
    fn compare(&mut self, base_held: &Contents, side_held: &Contents, new: &HashSet<ObjectId>) {
        let mut there: HashMap<(Container, u64), Vec<ObjectId>> = HashMap::new();
        for (object, container, holds) in all_own(self.side, side_held) {
            if !new.contains(&object) {
                there.entry((container, holds)).or_default().push(object);
            }
        }
        for (object, container, holds) in all_own(self.base, base_held) {
            let twins = self
                .partner(container)
                .and_then(|home| there.get_mut(&(home, holds)));
            let is_kept = twins.and_then(Vec::pop).is_some();
            let room = self.rooms.entry(container).or_default();
            match is_kept {
                true => room.kept.push(object),
                false => room.lost.push(object),
            }
        }
        for ((container, holds), objects) in there {
            for object in objects {
                *self.counts.entry(container).or_default() += 1;
                if let ObjectId::Entity(entity) = object {
                    let class = self.side.view.entity(entity).classname();
                    self.classes.entry(container).or_default().insert(class);
                }
                self.came.insert(object, Arrival { container, holds });
            }
        }
    }

    /// Settle what stands as it stood in another container, where most of its
    /// room does: by its brushes, or, without any, if all does. Two lamps in a
    /// room that turned may stand each where the other did.
    fn keep_still(&mut self, base_held: &Contents) {
        let holds = |object: ObjectId| match object {
            ObjectId::Entity(entity) => base_held.entities[entity],
            ObjectId::Brush(brush) => base_held.brushes[brush],
            _ => unreachable!("a room holds entities and brushes"),
        };
        let mut there: HashMap<u64, Vec<ObjectId>> = HashMap::new();
        for (&object, arrival) in self.came.iter().rev() {
            there.entry(arrival.holds).or_default().push(object);
        }
        let asked: Vec<Container> = self.rooms.keys().copied().collect();
        for container in asked {
            let lost = &self.rooms[&container].lost;
            let home = self.partner(container);
            let mut took: Vec<Took> = Vec::new();
            for &object in lost {
                let twins = there.get_mut(&holds(object));
                let at = twins.as_ref().and_then(|twins| {
                    twins
                        .iter()
                        .rposition(|twin| Some(self.came[twin].container) != home)
                });
                if let Some((twins, at)) = twins.zip(at) {
                    took.push((object, twins.remove(at)));
                }
            }
            let brushes = |held: &mut dyn Iterator<Item = ObjectId>| {
                held.filter(|object| matches!(object, ObjectId::Brush(_)))
                    .count()
            };
            let walls = brushes(&mut lost.iter().copied());
            let is_still = match walls {
                0 => took.len() == lost.len(),
                _ => 2 * brushes(&mut took.iter().map(|&(from, _)| from)) > walls,
            };
            if is_still {
                self.settle(container, &took, &STILL);
                let room = self.rooms.get_mut(&container).expect("it was asked");
                room.kept.extend(took.iter().map(|&(from, _)| from));
            } else {
                for (object, twin) in took {
                    there.entry(holds(object)).or_default().push(twin);
                }
            }
        }
    }

    /// Ask each container of the base by what motion most of what it lost
    /// went, and settle those that say. Whether one did.
    fn ask(&mut self) -> bool {
        let asked: Vec<Container> = self
            .rooms
            .iter()
            .filter(|(at, room)| room.lost.len() > 1 && self.may_have_gone(**at, room))
            .map(|(at, _)| *at)
            .collect();
        if asked.is_empty() {
            return false;
        }
        let objects: Vec<ObjectId> = self.came.keys().copied().collect();
        let came = Came::of(Parts::of(self.side, &objects));
        let lost: Vec<Parts<'_>> = asked
            .iter()
            .map(|at| Parts::of(self.base, &self.rooms[at].lost))
            .collect();
        let left: Vec<Left<'_, '_>> = lost.iter().map(Left::of).collect();
        // How many containers each motion may have taken.
        let mut named: HashMap<[i64; 12], (usize, Motion)> = HashMap::new();
        let mut all: Vec<Claim> = Vec::new();
        for (at, left) in left.iter().enumerate() {
            let known = known(&named);
            for along in left.along(&came, &self.free(asked[at]), &known) {
                if self.is_most(asked[at], &along) {
                    named.entry(along.key()).or_insert((0, along.motion)).0 += 1;
                    let is_near = left.stays_within(IN_PLACE, &along.motion);
                    all.push(Claim {
                        room: at,
                        comes_from: along.took.iter().map(|&(from, _)| from).collect(),
                        goes_to: along.goes_to(),
                        is_near,
                        count: 0,
                        along,
                    });
                }
            }
        }
        for claim in &mut all {
            claim.count = named[&claim.along.key()].0;
        }
        all.sort_by_key(|claim| Reverse(claim.rank()));
        let mut of_room: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut onto: HashMap<ObjectId, Vec<usize>> = HashMap::new();
        for (number, claim) in all.iter().enumerate() {
            of_room.entry(claim.room).or_default().push(number);
            for &object in &claim.goes_to {
                onto.entry(object).or_default().push(number);
            }
        }
        let kept: Vec<OnceCell<Parts<'_>>> = asked.iter().map(|_| OnceCell::new()).collect();
        let is_copy = |claim: &Claim| {
            let at = claim.room;
            let kept = kept[at].get_or_init(|| Parts::of(self.base, &self.rooms[&asked[at]].kept));
            let free = self.free(asked[at]);
            copies(kept, &claim.along.motion, &came, &|object| {
                free(object) && !claim.goes_to.contains(&object)
            })
        };
        // Of each room, what is settled, and what nothing tells. One container
        // may have held several rooms that went each its way.
        let mut gone: HashSet<ObjectId> = HashSet::new();
        let mut unsure: HashSet<ObjectId> = HashSet::new();
        let mut taken: HashSet<ObjectId> = HashSet::new();
        let mut settled: Vec<(usize, Vec<Took>, Motion)> = Vec::new();
        for (number, claim) in all.iter().enumerate() {
            let (at, along) = (claim.room, &claim.along);
            let is_open = |claim: &Claim| {
                claim.goes_to.is_disjoint(&taken) && claim.comes_from.is_disjoint(&gone)
            };
            if !claim.comes_from.is_disjoint(&unsure) || !is_open(claim) || is_copy(claim) {
                continue;
            }
            // Another place where this room may be, or another room that may be
            // here. What another room has a copy of says less than a part of
            // this one.
            let mut elsewhere = of_room[&at].iter().filter(|other| {
                let rival = &all[**other];
                **other != number && !rival.comes_from.is_disjoint(&claim.comes_from)
            });
            let here: BTreeSet<usize> = claim
                .goes_to
                .iter()
                .flat_map(|object| onto[object].iter().copied())
                .filter(|&other| all[other].room != at)
                .collect();
            let is_rival = |other: &usize| {
                let rival = &all[*other];
                rival.is_level_with(claim) && is_open(rival) && !is_copy(rival)
            };
            let is_part = |other: &usize| {
                let rival = &all[*other];
                rival.along.weight < along.weight
                    && is_open(rival)
                    && !is_copy(rival)
                    && self.is_copied(asked[at], claim)
            };
            if elsewhere.any(|other| is_rival(other) || is_part(other)) || here.iter().any(is_rival)
            {
                unsure.extend(&claim.comes_from);
                continue;
            }
            let free = self.free(asked[at]);
            let free = |object: ObjectId| free(object) && !taken.contains(&object);
            let mut took = along.took.clone();
            let covered = left[at].covered(along, &came, &free);
            took.extend(covered.into_iter().filter(|(from, _)| !gone.contains(from)));
            let took = self.sure(asked[at], took, along.took.len());
            taken.extend(took.iter().map(|&(_, to)| to));
            gone.extend(took.iter().map(|&(from, _)| from));
            settled.push((at, took, along.motion));
        }
        let has_settled = !settled.is_empty();
        for (at, took, motion) in settled {
            self.settle(asked[at], &took, &motion);
        }
        // Nothing later tells of those either.
        for room in self.rooms.values_mut() {
            room.lost.retain(|object| !unsure.contains(object));
        }
        let unsure = unsure.into_iter().filter_map(|object| match object {
            ObjectId::Entity(entity) => Some(entity),
            _ => None,
        });
        self.found.doubts.extend(unsure);
        has_settled
    }

    /// Whether another room that still stands, if not all of it, had all that
    /// `claim` goes to, and so may have been cloned there.
    fn is_copied(&self, container: Container, claim: &Claim) -> bool {
        let objects: Vec<ObjectId> = claim.goes_to.iter().copied().collect();
        let came = Came::of(Parts::of(self.side, &objects));
        self.rooms.iter().any(|(at, room)| {
            let held = room.kept.len() + room.lost.len();
            *at != container && !room.kept.is_empty() && held >= claim.along.took.len() && {
                let held: Vec<ObjectId> = room.kept.iter().chain(&room.lost).copied().collect();
                let held = Parts::of(self.base, &held);
                let found = Left::of(&held).along(&came, &|_| true, &[]);
                let most = found.first().map(|along| along.weight);
                most.is_some_and(|weight| weight >= claim.along.weight)
            }
        })
    }

    /// Whether `along` leaves little of what `container` lost or of what came
    /// where it took it: two rooms may share a floor and where the lamp hangs.
    fn is_most(&self, container: Container, along: &Along) -> bool {
        let to: HashSet<Container> = along
            .took
            .iter()
            .map(|(_, to)| self.came[to].container)
            .collect();
        let came: usize = to.iter().map(|at| self.counts[at]).sum();
        let over = self.rooms[&container].lost.len().min(came) - along.took.len();
        2 * over < along.took.len()
    }

    /// Those of `took` that nothing says are two. With but one other thing it
    /// went along with, one like it that was moved about in its own room is it.
    fn sure(&self, container: Container, took: Vec<Took>, alike: usize) -> Vec<Took> {
        let home = self.partner(container);
        let beside = home.and_then(|home| self.classes.get(&home));
        let (base, side) = (&self.base.view, &self.side.view);
        let is_sure = |&(was, is): &Took| {
            let (ObjectId::Entity(from), ObjectId::Entity(to)) = (was, is) else {
                return true;
            };
            let (from, to) = (base.entity(from), side.entity(to));
            (alike > 2 || beside.is_none_or(|classes| !classes.contains(from.classname())))
                && !is_named_apart(from, to)
                && !(is_in_instance(base, was) && is_in_instance(side, is))
        };
        took.into_iter().filter(is_sure).collect()
    }

    fn settle(&mut self, container: Container, took: &[Took], motion: &Motion) {
        let gone: HashSet<ObjectId> = took.iter().map(|&(from, _)| from).collect();
        let room = self.rooms.get_mut(&container).expect("it is a room");
        room.lost.retain(|object| !gone.contains(object));
        for &(from, to) in took {
            let arrival = self.came.remove(&to).expect("nothing else took it");
            *self.counts.get_mut(&arrival.container).expect("it came") -= 1;
            if let (ObjectId::Entity(from), ObjectId::Entity(to)) = (from, to) {
                self.found.went.push((from, to, *motion));
            }
        }
    }

    /// Whether `container` lost an entity of a class that came elsewhere.
    fn may_have_gone(&self, container: Container, room: &Room) -> bool {
        let home = self.partner(container);
        room.lost.iter().any(|object| match *object {
            ObjectId::Entity(entity) => {
                let class = self.base.view.entity(entity).classname();
                let mut classes = self.classes.iter();
                classes.any(|(at, classes)| {
                    Some(*at) != home && self.counts[at] > 0 && classes.contains(class)
                })
            }
            _ => false,
        })
    }

    /// What came, and not into the container that `container` is now.
    fn free(&self, container: Container) -> impl Fn(ObjectId) -> bool + '_ {
        let home = self.partner(container);
        move |object| {
            let arrival = self.came.get(&object);
            arrival.is_some_and(|arrival| Some(arrival.container) != home)
        }
    }

    fn partner(&self, container: Container) -> Option<Container> {
        match container {
            Container::Group(at) => self.pairs.groups.forward[at].map(Container::Group),
            Container::Layer(at) => self.pairs.layers.forward[at].map(Container::Layer),
        }
    }
}

/// The entities and the brushes that none owns, each with what holds it and
/// what it holds, where it stands.
fn all_own(index: &Index<'_>, held: &Contents) -> Vec<(ObjectId, Container, u64)> {
    let view = &index.view;
    let entities = view.entities.iter().enumerate();
    let entities =
        entities.map(|(at, entity)| (ObjectId::Entity(at), entity.container, held.entities[at]));
    let brushes = view.brushes.iter().enumerate();
    let brushes = brushes.filter(|(_, brush)| matches!(brush.owner, Owner::World));
    let brushes =
        brushes.map(|(at, brush)| (ObjectId::Brush(at), brush.container, held.brushes[at]));
    entities.chain(brushes).collect()
}

/// The motions by which more than one container may have gone, those of most
/// first.
fn known(named: &HashMap<[i64; 12], (usize, Motion)>) -> Vec<Motion> {
    let mut known: Vec<&(usize, Motion)> = named.values().filter(|(count, _)| *count > 1).collect();
    known.sort_by(|(a, one), (b, other)| {
        let length = |motion: &Motion| motion.translation.length_squared();
        b.cmp(a).then(length(one).total_cmp(&length(other)))
    });
    let known = known.iter().take(KNOWN);
    known.map(|(_, motion)| *motion).collect()
}
