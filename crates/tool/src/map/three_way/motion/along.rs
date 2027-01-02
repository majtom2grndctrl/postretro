//! What one motion took from one container to another: a room that was
//! ungrouped and moved, or loose things that were grouped and turned.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{HashMap, HashSet};

use super::STILL;
use super::named::named;
use super::parts::{Part, Parts};
use crate::map::merge_brushes::linked::Motion;
use crate::map::view::ObjectId;

/// A thing of the base, and what it became.
type Took = (ObjectId, ObjectId);

/// What a motion took along.
pub(in crate::map::three_way) struct Along {
    pub(in crate::map::three_way) motion: Motion,
    /// Each thing with what it became, one with other keys or textures too.
    pub(in crate::map::three_way) took: Vec<Took>,
    /// How many of them are as they were.
    pub(in crate::map::three_way) alike: usize,
}

/// The things in `parts`, each with its parts.
struct Objects<'p, 'd>(Vec<(ObjectId, Vec<&'p Part<'d>>)>);

impl<'p, 'd> Objects<'p, 'd> {
    fn of(parts: &'p Parts<'d>) -> Self {
        let mut objects: Vec<(ObjectId, Vec<&Part<'_>>)> = Vec::new();
        for part in parts.all() {
            match objects.last_mut() {
                Some((object, held)) if *object == part.object => held.push(part),
                _ => objects.push((part.object, vec![part])),
            }
        }
        Self(objects)
    }
}

/// The motion that took most of `lost`, which left a container, onto `new`,
/// which came into another. `None` where it took no two, or left much of both
/// over: two rooms may share a floor and where the lamp hangs. `None` too where
/// it takes something in `kept`, which stayed, onto one: that is a copy.
pub(in crate::map::three_way) fn along<'d>(
    lost: &Parts<'_>,
    new: &Parts<'_>,
    kept: impl FnOnce() -> Parts<'d>,
) -> Option<Along> {
    let (left, came) = (Objects::of(lost), Objects::of(new));
    let sizes: HashMap<ObjectId, usize> =
        came.0.iter().map(|(at, held)| (*at, held.len())).collect();
    let motions = std::iter::once(STILL).chain(named(lost, new, &STILL).motions);
    let mut best: Option<(usize, Motion, Vec<Took>)> = None;
    for motion in motions {
        let took = taken(
            &left,
            new,
            &sizes,
            |part, other| part.lands(&motion, other),
            &motion,
        );
        // A lamp fits with any turn, and a floor with some. Its lines do not.
        let traced = took.iter().filter(|(_, is_traced)| *is_traced).count();
        if !motion.is_shift() && traced == 0 {
            continue;
        }
        let weight = took.len() + traced;
        let is_better = best.as_ref().is_none_or(|(most, held, _)| {
            let length = |motion: &Motion| motion.translation.length_squared();
            weight > *most
                || weight == *most
                    && (motion.is_shift(), -length(&motion)) > (held.is_shift(), -length(held))
        });
        if is_better {
            let took = took.into_iter().map(|(pair, _)| pair).collect();
            best = Some((weight, motion, took));
        }
    }
    let (_, motion, mut took) = best?;
    let alike = took.len();
    let over = left.0.len().min(came.0.len()) - alike;
    if alike < 2 || 2 * over >= alike {
        return None;
    }
    let held: HashSet<ObjectId> = took.iter().map(|&(_, to)| to).collect();
    let is_copied = kept().all().any(|part| {
        let mut there = new.near(motion.point(part.centre)).map(|at| new.at(at));
        there.any(|other| !held.contains(&other.object) && part.lands(&motion, other))
    });
    if is_copied {
        return None;
    }
    let from: HashSet<ObjectId> = took.iter().map(|&(from, _)| from).collect();
    let covered = taken(
        &left,
        new,
        &sizes,
        |part, other| part.covers(&motion, other),
        &motion,
    );
    let covered = covered.into_iter().map(|(pair, _)| pair);
    took.extend(covered.filter(|(a, b)| !from.contains(a) && !held.contains(b)));
    Some(Along {
        motion,
        took,
        alike,
    })
}

/// What of `left` each part of which `lands` on a part of one thing in `new`,
/// with that, and whether the lines of a brush did too.
fn taken(
    left: &Objects<'_, '_>,
    new: &Parts<'_>,
    sizes: &HashMap<ObjectId, usize>,
    lands: impl Fn(&Part<'_>, &Part<'_>) -> bool,
    motion: &Motion,
) -> Vec<(Took, bool)> {
    let mut held = HashSet::new();
    let mut took = Vec::new();
    for (object, parts) in &left.0 {
        let there = |part: &Part<'_>| {
            let near = new.near(motion.point(part.centre)).map(|at| new.at(at));
            let near = near.filter(|other| lands(part, other));
            near.map(|other| other.object).collect::<Vec<_>>()
        };
        let found = there(parts[0]).into_iter().find(|to| {
            let is_of_kind =
                matches!(object, ObjectId::Entity(_)) == matches!(to, ObjectId::Entity(_));
            is_of_kind
                && !held.contains(to)
                && sizes[to] == parts.len()
                && parts[1..].iter().all(|part| there(part).contains(to))
        });
        if let Some(to) = found {
            held.insert(to);
            let is_traced = parts.iter().all(|part| new.traces(part, motion));
            took.push(((*object, to), is_traced));
        }
    }
    took
}
