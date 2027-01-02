//! What may only look like a thing of the base, moved.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::contents::{hashed, sorted_textures};
use super::motion::STILL;
use super::regrouped::Went;
use super::side::{Framed, around};
use super::things::meets;
use crate::map::document::{Document, Entity};
use crate::map::index::{Index, LABEL_KEY};
use crate::map::merge_brushes::linked::Motion;
use crate::map::prefab::InstanceName;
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
/// twin in a new one. Not so of those in `told`. `groups` is how each group of
/// `side` moved.
pub(super) fn maybe_others(
    base: &Index<'_>,
    side: &Index<'_>,
    groups: &[Motion],
    pairs: &Pairs,
    told: &[Went],
) -> Vec<usize> {
    let told: HashSet<usize> = told.iter().map(|&(from, _, _)| from).collect();
    let paired = pairs.entities.forward.iter().enumerate();
    let paired = paired.filter_map(|(from, to)| Some((from, (*to)?)));
    paired
        .filter(|&(from, to)| {
            let (was, is) = (ObjectId::Entity(from), ObjectId::Entity(to));
            !told.contains(&from)
                && !are_held_alike(&base.view, &side.view, (was, is), pairs)
                && !is_named_alike(base.view.entity(from), side.view.entity(to))
                && !is_near((&base.view, was), (&side.view, is), groups, pairs)
        })
        .map(|(from, _)| from)
        .collect()
}

/// Whether the one stands about where the other did, or in the room it was in:
/// as the file has it, or before what holds it moved, or as that room moved.
fn is_near(
    (base, was): (&View<'_>, ObjectId),
    (side, is): (&View<'_>, ObjectId),
    groups: &[Motion],
    pairs: &Pairs,
) -> bool {
    let (stood, now) = (stands(base, was), stands(side, is));
    let held = side
        .container_of(is)
        .expect("it lies in a group or a layer");
    let (room, went) = match base.container_of(was) {
        Some(Container::Group(group)) => {
            let went = pairs.groups.forward[group].map(|at| groups[at]);
            (base.groups[group].bounds, went.unwrap_or(STILL))
        }
        _ => (None, STILL),
    };
    let about = |motion: &Motion, stands: &Bounds| {
        let room = room.map(|room| carried(&room, motion));
        carried(&stood, motion).min.distance(stands.min) <= STEP
            || room.is_some_and(|room| meets(&room, stands))
    };
    about(&STILL, &now)
        || about(&STILL, &carried(&now, &around(groups, held).inverse()))
        || about(&went, &now)
}

/// The space that what fills `bounds` may fill once carried by `motion`.
fn carried(bounds: &Bounds, motion: &Motion) -> Bounds {
    let corners = (0..8).map(|corner| {
        let at = |bit: usize, axis: usize| match corner & bit {
            0 => bounds.min[axis],
            _ => bounds.max[axis],
        };
        motion.point(DVec3::new(at(1, 0), at(2, 1), at(4, 2)))
    });
    Bounds::of_points(corners).expect("a box has corners")
}

/// Whether an instance of a prefab holds `object`, at any depth.
pub(super) fn is_in_instance(view: &View<'_>, object: ObjectId) -> bool {
    let mut around = view.enclosing_groups(object);
    around.any(|group| InstanceName::read(&view.groups[group].name).is_some())
}

const NAMES: [&str; 2] = ["name", LABEL_KEY];

fn is_named_alike(was: &Entity, is: &Entity) -> bool {
    NAMES.into_iter().any(|key| {
        let name = was.property(key).filter(|name| !name.is_empty());
        name.is_some() && name == is.property(key)
    })
}

/// Whether a name or a label says that the two are not one.
pub(super) fn is_named_apart(was: &Entity, is: &Entity) -> bool {
    let named = |entity: &Entity| NAMES.map(|key| entity.property(key).map(str::to_string));
    named(was) != named(is)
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

/// What `side` holds that it seems to have moved, and that `other` added alike
/// while it still has the one that was moved: both added it, and `side` took
/// that one out.
pub(super) fn added_by_both(
    base: &Index<'_>,
    (side, framed): (&Index<'_>, &Framed),
    (other, other_framed): (&Index<'_>, &Framed),
) -> HashSet<ObjectId> {
    let mut added: HashMap<u64, usize> = HashMap::new();
    let (pairs, document) = (&other_framed.pairs, &other_framed.document);
    for object in other.view.whole_objects() {
        let is_new = match object {
            ObjectId::Entity(entity) => pairs.entities.back[entity].is_none(),
            ObjectId::Brush(brush) => pairs.brushes.back[brush].is_none(),
            _ => false,
        };
        if is_new && let Some(holds) = holds(&other.view, document, object) {
            *added.entry(holds).or_default() += 1;
        }
    }
    if added.is_empty() {
        return HashSet::new();
    }
    let mut new = HashSet::new();
    let paired = |matches: &Matches, still: &Matches| -> Vec<(usize, usize)> {
        let paired = matches.forward.iter().zip(&still.forward).enumerate();
        let paired = paired.filter(|(_, (_, still))| still.is_some());
        paired
            .filter_map(|(from, (to, _))| Some((from, (*to)?)))
            .collect()
    };
    let entities = paired(&framed.pairs.entities, &pairs.entities).into_iter();
    let entities = entities.map(|(a, b)| (ObjectId::Entity(a), ObjectId::Entity(b)));
    let brushes = paired(&framed.pairs.brushes, &pairs.brushes).into_iter();
    let brushes = brushes.map(|(a, b)| (ObjectId::Brush(a), ObjectId::Brush(b)));
    for (was, is) in entities.chain(brushes) {
        let Some(key) = holds(&side.view, &framed.document, is) else {
            continue;
        };
        let Some(left) = added.get_mut(&key).filter(|left| **left > 0) else {
            continue;
        };
        if holds(&base.view, base.view.document, was) == Some(key) {
            continue;
        }
        *left -= 1;
        new.insert(is);
        if let ObjectId::Entity(entity) = is {
            let brushes = side.view.entities[entity].brushes.clone();
            new.extend(brushes.map(ObjectId::Brush));
        }
    }
    new
}

/// What an entity, or a brush that none owns, holds in `document`, which has
/// the nodes `view` reads, and where it stands there.
fn holds(view: &View<'_>, document: &Document, object: ObjectId) -> Option<u64> {
    let brush = |(entity, at): (usize, usize)| {
        let brush = &document.entities[entity].brushes[at];
        let bounds = brush.reading().bounds;
        let corners = [bounds.min, bounds.max].map(|corner| {
            let steps = (corner * 8.0).round().to_array();
            steps.map(|step| step as i64)
        });
        hashed((corners, sorted_textures(&brush.faces)))
    };
    match object {
        ObjectId::Entity(entity) => {
            let held = &view.entities[entity];
            let keys = document.entities[held.source].properties.iter();
            let mut keys: Vec<&(String, String)> =
                keys.filter(|(key, _)| !key.starts_with("_tb_")).collect();
            keys.sort_unstable();
            let brushes = held.brushes.clone();
            let mut brushes: Vec<u64> = brushes.map(|at| brush(view.brushes[at].source)).collect();
            brushes.sort_unstable();
            Some(hashed((keys, brushes)))
        }
        ObjectId::Brush(at) if matches!(view.brushes[at].owner, Owner::World) => {
            Some(brush(view.brushes[at].source))
        }
        _ => None,
    }
}
