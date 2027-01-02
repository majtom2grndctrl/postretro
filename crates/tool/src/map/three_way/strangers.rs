//! What may only look like a thing of the base, moved.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::HashMap;

use glam::DVec3;

use super::things::meets;
use crate::map::index::Index;
use crate::map::prefab::{InstanceName, ORIGIN};
use crate::map::query::diff::pair::{Matches, Pairs};
use crate::map::view::{Bounds, Container, ObjectId, Owner, View};

/// How far one steps a thing about in its room, in units.
const STEP: f64 = 128.0;

/// Part what pairs across two instances of a prefab that are not one: they
/// hold the same, and so does every other.
pub(super) fn part_instances(
    base: &Index<'_>,
    side: &Index<'_>,
    pairs: &mut Pairs,
    of: impl Fn(&mut Pairs) -> &mut Matches,
    object: fn(usize) -> ObjectId,
) {
    for from in 0..of(pairs).forward.len() {
        let Some(to) = of(pairs).forward[from] else {
            continue;
        };
        let (was, is) = (object(from), object(to));
        if is_in_instance(&base.view, was)
            && is_in_instance(&side.view, is)
            && !are_held_alike(&base.view, &side.view, (was, is), pairs)
            && !meets(&stands(&base.view, was), &stands(&side.view, is))
        {
            of(pairs).forward[from] = None;
            of(pairs).back[to] = None;
        }
    }
}

/// The entities of the base that may be gone, and one like each added
/// elsewhere in another group or layer: a lamp taken out of one room, and its
/// twin in a new one. `side` is as its file has it, and `framed` with what it
/// moved whole put back.
pub(super) fn maybe_others(
    base: &Index<'_>,
    side: &Index<'_>,
    framed: &Index<'_>,
    pairs: &Pairs,
) -> Vec<usize> {
    let paired = pairs.entities.forward.iter().enumerate();
    let paired = paired.filter_map(|(from, to)| Some((from, (*to)?)));
    let mut far: Vec<(usize, usize)> = paired
        .filter(|&(from, to)| {
            let (was, is) = (ObjectId::Entity(from), ObjectId::Entity(to));
            !are_held_alike(&base.view, &side.view, (was, is), pairs)
                && !is_named_alike((base, from), (side, to))
                && ![side, framed]
                    .iter()
                    .any(|side| is_near(&base.view, &side.view, (was, is)))
        })
        .collect();
    if far.is_empty() {
        return Vec::new();
    }
    // What goes along with others of its room is no twin.
    let went = went(base, side, pairs);
    far.retain(|&(from, to)| {
        let (was, is) = (&base.view.entities[from], &side.view.entities[to]);
        let others = went.get(&(was.container, is.container));
        let way = is.stands().min - was.stands().min;
        let is_gone = match was.container {
            Container::Group(group) => pairs.groups.forward[group].is_none(),
            Container::Layer(layer) => pairs.layers.forward[layer].is_none(),
        };
        // It is among them itself.
        let along = others.into_iter().flatten();
        along
            .filter(|other| is_gone || other.abs_diff_eq(way, ORIGIN))
            .count()
            < 2
    });
    far.into_iter().map(|(from, _)| from).collect()
}

/// How far each thing went, by what held it and what holds it.
fn went(
    base: &Index<'_>,
    side: &Index<'_>,
    pairs: &Pairs,
) -> HashMap<(Container, Container), Vec<DVec3>> {
    let all = |matches: &Matches, object: fn(usize) -> ObjectId| {
        let pairs = matches.forward.iter().enumerate();
        let pairs = pairs.filter_map(|(from, to)| Some((object(from), object((*to)?))));
        pairs.collect::<Vec<_>>()
    };
    let loose = all(&pairs.brushes, ObjectId::Brush).into_iter();
    let loose = loose.filter(|(_, is)| match is {
        ObjectId::Brush(brush) => matches!(side.view.brushes[*brush].owner, Owner::World),
        _ => false,
    });
    let mut went: HashMap<(Container, Container), Vec<DVec3>> = HashMap::new();
    for (was, is) in all(&pairs.entities, ObjectId::Entity)
        .into_iter()
        .chain(loose)
    {
        let held = (base.view.container_of(was), side.view.container_of(is));
        if let (Some(from), Some(to)) = held {
            let way = stands(&side.view, is).min - stands(&base.view, was).min;
            went.entry((from, to)).or_default().push(way);
        }
    }
    went
}

/// Whether the one stands about where the other did, or in the room it was in.
fn is_near(base: &View<'_>, side: &View<'_>, (was, is): (ObjectId, ObjectId)) -> bool {
    let (stood, stands) = (stands(base, was), stands(side, is));
    let room = match base.container_of(was) {
        Some(Container::Group(group)) => base.groups[group].bounds,
        _ => None,
    };
    stood.min.distance(stands.min) <= STEP || room.is_some_and(|room| meets(&room, &stands))
}

/// Whether an instance of a prefab holds `object`, at any depth.
pub(super) fn is_in_instance(view: &View<'_>, object: ObjectId) -> bool {
    let mut around = view.enclosing_groups(object);
    around.any(|group| InstanceName::read(&view.groups[group].name).is_some())
}

fn is_named_alike((base, was): (&Index<'_>, usize), (side, is): (&Index<'_>, usize)) -> bool {
    let (was, is) = (base.view.entity(was), side.view.entity(is));
    ["name", "label"].into_iter().any(|key| {
        let name = was.property(key).filter(|name| !name.is_empty());
        name.is_some() && name == is.property(key)
    })
}

/// Whether what holds the one pairs with what holds the other: its brush
/// entity, its group or its layer.
fn are_held_alike(
    base: &View<'_>,
    side: &View<'_>,
    (was, is): (ObjectId, ObjectId),
    pairs: &Pairs,
) -> bool {
    if let (ObjectId::Brush(was), ObjectId::Brush(is)) = (was, is)
        && let (Owner::Entity(was), Owner::Entity(is)) =
            (base.brushes[was].owner, side.brushes[is].owner)
    {
        return pairs.entities.forward[was] == Some(is);
    }
    match (base.container_of(was), side.container_of(is)) {
        (Some(was), Some(is)) => pairs.containers_pair(was, is),
        _ => false,
    }
}

/// Where an entity or a brush stands.
fn stands(view: &View<'_>, object: ObjectId) -> Bounds {
    match object {
        ObjectId::Entity(entity) => view.entities[entity].stands(),
        ObjectId::Brush(brush) => view.brushes[brush].bounds,
        _ => unreachable!("only entities and brushes pair so"),
    }
}
