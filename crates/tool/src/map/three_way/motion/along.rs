//! What one motion took from a container into others: a room that was
//! ungrouped and moved, or loose things that were grouped and turned.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::STILL;
use super::named::{named, rounded};
use super::parts::{Part, Parts};
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::ObjectId;

/// A thing of the base, and what it became.
pub(in crate::map::three_way) type Took = (ObjectId, ObjectId);

/// What a motion took along.
pub(in crate::map::three_way) struct Along {
    pub(in crate::map::three_way) motion: Motion,
    /// Each thing with one just like it.
    pub(in crate::map::three_way) took: Vec<Took>,
    /// How many it took, those brushes twice whose lines went along.
    pub(in crate::map::three_way) weight: usize,
    /// Whether it took all, the lines of each brush too.
    is_whole: bool,
}

impl Along {
    /// The motion, to find it again by.
    pub(in crate::map::three_way) fn key(&self) -> [i64; 12] {
        rounded(&self.motion)
    }

    pub(in crate::map::three_way) fn goes_to(&self) -> HashSet<ObjectId> {
        self.took.iter().map(|&(_, to)| to).collect()
    }
}

/// The things that left a container, each with its parts.
pub(in crate::map::three_way) struct Left<'p, 'd> {
    parts: &'p Parts<'d>,
    objects: Vec<(ObjectId, Vec<&'p Part<'d>>)>,
}

/// The things that came into others.
pub(in crate::map::three_way) struct Came<'d> {
    pub(in crate::map::three_way) parts: Parts<'d>,
    /// How many parts each has.
    sizes: HashMap<ObjectId, usize>,
}

impl<'d> Came<'d> {
    pub(in crate::map::three_way) fn of(parts: Parts<'d>) -> Self {
        let mut sizes: HashMap<ObjectId, usize> = HashMap::new();
        for part in parts.all() {
            *sizes.entry(part.object).or_default() += 1;
        }
        Self { parts, sizes }
    }
}

impl<'p, 'd> Left<'p, 'd> {
    pub(in crate::map::three_way) fn of(parts: &'p Parts<'d>) -> Self {
        let mut objects: Vec<(ObjectId, Vec<&Part<'_>>)> = Vec::new();
        for part in parts.all() {
            match objects.last_mut() {
                Some((object, held)) if *object == part.object => held.push(part),
                _ => objects.push((part.object, vec![part])),
            }
        }
        Self { parts, objects }
    }

    /// The motions that took most onto what came and is `free`, and those that
    /// took less onto other things: the heaviest first, then the shortest.
    /// Where one of `known`, by which other containers went, took all, no other
    /// is asked about.
    pub(in crate::map::three_way) fn along(
        &self,
        came: &Came<'_>,
        free: &dyn Fn(ObjectId) -> bool,
        known: &[Motion],
    ) -> Vec<Along> {
        let by = |motion: &Motion| self.by(motion, came, free);
        let whole: Vec<Along> = known.iter().filter_map(by).collect();
        let whole: Vec<Along> = whole.into_iter().filter(|along| along.is_whole).collect();
        if !whole.is_empty() {
            return whole;
        }
        let named = named(self.parts, &came.parts, &STILL).motions;
        let motions = std::iter::once(STILL).chain(named);
        let mut found: Vec<Along> = motions.filter_map(|motion| by(&motion)).collect();
        found.sort_by(|one, other| {
            let length = |along: &Along| along.motion.translation.length_squared();
            let order = |along: &Along| (Reverse(along.weight), !along.motion.is_shift());
            let by_order = order(one).cmp(&order(other));
            by_order.then(length(one).total_cmp(&length(other)))
        });
        // A motion onto what a heavier one took part of says no more.
        let mut kept: Vec<(Along, HashSet<ObjectId>)> = Vec::new();
        for along in found {
            let to = along.goes_to();
            let is_another = kept.iter().all(|(other, others)| {
                let is_as_good = other.weight == along.weight
                    && other.motion.is_shift() == along.motion.is_shift();
                match is_as_good {
                    true => other.took != along.took,
                    false => others.is_disjoint(&to),
                }
            });
            if is_another {
                kept.push((along, to));
            }
        }
        kept.into_iter().map(|(along, _)| along).collect()
    }

    /// What `motion` took. `None` for less than two things.
    fn by(
        &self,
        motion: &Motion,
        came: &Came<'_>,
        free: &dyn Fn(ObjectId) -> bool,
    ) -> Option<Along> {
        let lands = |part: &Part<'_>, other: &Part<'_>| part.lands(motion, other);
        let took = self.taken(motion, came, free, &lands);
        let is_traced = |object: &ObjectId| {
            let mut held = self.objects.iter().filter(|(at, _)| at == object);
            held.all(|(_, parts)| parts.iter().all(|part| came.parts.traces(part, motion)))
        };
        // A lamp fits with any turn, and a floor with some. Its lines do not.
        let traced = took.iter().filter(|(object, _)| is_traced(object)).count();
        if took.len() < 2 || !motion.is_shift() && traced == 0 {
            return None;
        }
        let has_lines = |parts: &[&Part<'_>]| parts.iter().any(|part| part.is_brush());
        let lined = self.objects.iter().filter(|(_, parts)| has_lines(parts));
        Some(Along {
            motion: *motion,
            weight: took.len() + traced,
            is_whole: took.len() == self.objects.len() && traced > 0 && traced == lined.count(),
            took,
        })
    }

    /// What `motion` takes onto one of its kind and size that holds other keys
    /// or textures, but for what `along` took.
    pub(in crate::map::three_way) fn covered(
        &self,
        along: &Along,
        came: &Came<'_>,
        free: &dyn Fn(ObjectId) -> bool,
    ) -> Vec<Took> {
        let from: HashSet<ObjectId> = along.took.iter().map(|&(from, _)| from).collect();
        let to = along.goes_to();
        let free = |object: ObjectId| free(object) && !to.contains(&object);
        let covers = |part: &Part<'_>, other: &Part<'_>| part.covers(&along.motion, other);
        let mut took = self.taken(&along.motion, came, &free, &covers);
        took.retain(|(object, _)| !from.contains(object));
        took
    }

    /// Whether `motion` leaves its middle within `step` of where it was.
    pub(in crate::map::three_way) fn stays_within(&self, step: f64, motion: &Motion) -> bool {
        let (low, high) = self.parts.span();
        let middle = (low + high) / 2.0;
        middle.distance(motion.point(middle)) <= step
    }

    /// The things each part of which `lands` on a part of one `free` thing,
    /// with that.
    fn taken(
        &self,
        motion: &Motion,
        came: &Came<'_>,
        free: &dyn Fn(ObjectId) -> bool,
        lands: &dyn Fn(&Part<'_>, &Part<'_>) -> bool,
    ) -> Vec<Took> {
        let mut held = HashSet::new();
        let mut took = Vec::new();
        for (object, parts) in &self.objects {
            let there = |part: &Part<'_>| {
                let near = came.parts.near(motion.point(part.centre));
                let near = near.map(|at| came.parts.at(at));
                let near = near.filter(|other| lands(part, other));
                near.map(|other| other.object).collect::<Vec<_>>()
            };
            let is_entity = |object: &ObjectId| matches!(object, ObjectId::Entity(_));
            let found = there(parts[0]).into_iter().find(|to| {
                is_entity(object) == is_entity(to)
                    && came.sizes[to] == parts.len()
                    && !held.contains(to)
                    && free(*to)
                    && parts[1..].iter().all(|part| there(part).contains(to))
            });
            if let Some(to) = found {
                held.insert(to);
                took.push((*object, to));
            }
        }
        took
    }
}

/// Whether `motion` takes something in `kept`, which stayed, onto one that
/// came and is `free`: then it made a copy.
pub(in crate::map::three_way) fn copies(
    kept: &Parts<'_>,
    motion: &Motion,
    came: &Came<'_>,
    free: &dyn Fn(ObjectId) -> bool,
) -> bool {
    kept.all().any(|part| {
        let near = came.parts.near(motion.point(part.centre));
        let mut there = near.map(|at| came.parts.at(at));
        there.any(|other| free(other.object) && part.lands(motion, other))
    })
}
