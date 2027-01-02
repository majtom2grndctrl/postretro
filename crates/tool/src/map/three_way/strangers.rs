//! What may only look like a thing of the base, moved.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use super::contents::{hashed, sorted_textures};
use super::motion::{STILL, Took};
use super::regrouped::Regrouped;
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
/// twin in a new one. `regrouped` tells of some. `groups` is how each group of
/// `side` moved.
pub(super) fn maybe_others(
    base: &Index<'_>,
    side: &Index<'_>,
    groups: &[Motion],
    pairs: &Pairs,
    regrouped: Regrouped,
) -> Vec<usize> {
    let told = regrouped.went.iter().map(|&(from, _, _)| from);
    let told: HashSet<usize> = told.chain(regrouped.doubts.iter().copied()).collect();
    let paired = pairs.entities.forward.iter().enumerate();
    let paired = paired.filter_map(|(from, to)| Some((from, (*to)?)));
    let far = paired
        .filter(|&(from, to)| {
            let (was, is) = (ObjectId::Entity(from), ObjectId::Entity(to));
            !told.contains(&from)
                && !are_held_alike(&base.view, &side.view, (was, is), pairs)
                && !is_named_alike(base.view.entity(from), side.view.entity(to))
                && !is_near((&base.view, was), (&side.view, is), groups, pairs)
        })
        .map(|(from, _)| from);
    far.chain(regrouped.doubts.iter().copied()).collect()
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

/// A side as its file has it, and read against the base.
type Read<'r, 'd> = (&'r Index<'d>, &'r Framed);

/// What each side holds that it seems to have moved, and that the other added
/// alike while it still has the one that was moved: both added it, and a side
/// took that one out. Each may have taken out another.
pub(super) fn added_by_both(base: &Index<'_>, sides: [Read<'_, '_>; 2]) -> [HashSet<ObjectId>; 2] {
    let none = || [HashSet::new(), HashSet::new()];
    let added = sides.map(|(side, framed)| -> Vec<ObjectId> {
        let objects = side.view.whole_objects();
        let is_new = |object: &ObjectId| match *object {
            ObjectId::Entity(entity) => framed.pairs.entities.back[entity].is_none(),
            ObjectId::Brush(brush) => framed.pairs.brushes.back[brush].is_none(),
            _ => false,
        };
        objects.filter(is_new).collect()
    });
    let moved = [0, 1].map(|at| moved_while_kept(base, sides[at], sides[1 - at].1));
    if moved.iter().all(Vec::is_empty) {
        return none();
    }
    // By what it holds and where, each with what it was taken for.
    let of = |at: usize| {
        let mut held: HashMap<u64, Vec<(Option<ObjectId>, ObjectId)>> = HashMap::new();
        for (was, is) in &moved[at] {
            if let Some(holds) = holds(sides[at], *is) {
                held.entry(holds).or_default().push((Some(*was), *is));
            }
        }
        held
    };
    let [mut ours, mut theirs] = [0, 1].map(of);
    for (at, held) in [&mut ours, &mut theirs].into_iter().enumerate() {
        for &object in &added[at] {
            if let Some(holds) = holds(sides[at], object) {
                held.entry(holds).or_default().push((None, object));
            }
        }
    }
    let mut new = none();
    for (holds, ours) in ours {
        let mut theirs = theirs.remove(&holds).unwrap_or_default();
        for (was, is) in ours {
            // Two that both took for one thing are that thing, moved alike. What
            // neither took for one is known to be new.
            let twin = theirs
                .iter()
                .position(|(other, _)| other != &was && (was.is_some() || other.is_some()));
            let Some(twin) = twin.map(|at| theirs.remove(at)) else {
                continue;
            };
            for (at, (was, is)) in [(was, is), twin].into_iter().enumerate() {
                if was.is_none() {
                    continue;
                }
                new[at].insert(is);
                if let ObjectId::Entity(entity) = is {
                    let brushes = sides[at].0.view.entities[entity].brushes.clone();
                    new[at].extend(brushes.map(ObjectId::Brush));
                }
            }
        }
    }
    new
}

/// What `side` holds elsewhere than the base, or unlike it, of what `other`
/// still holds.
fn moved_while_kept(base: &Index<'_>, (side, framed): Read<'_, '_>, other: &Framed) -> Vec<Took> {
    let paired = |matches: &Matches, other: &Matches| -> Vec<(usize, usize)> {
        let paired = matches.forward.iter().zip(&other.forward).enumerate();
        let paired = paired.filter(|(_, (_, other))| other.is_some());
        paired
            .filter_map(|(from, (to, _))| Some((from, (*to)?)))
            .collect()
    };
    let entities = paired(&framed.pairs.entities, &other.pairs.entities).into_iter();
    let entities = entities.map(|(a, b)| (ObjectId::Entity(a), ObjectId::Entity(b)));
    let brushes = paired(&framed.pairs.brushes, &other.pairs.brushes).into_iter();
    let brushes = brushes.map(|(a, b)| (ObjectId::Brush(a), ObjectId::Brush(b)));
    let stood = |object: ObjectId| held_by(&base.view, base.view.document, object, &STILL);
    let all = entities.chain(brushes);
    all.filter(|&(was, is)| holds((side, framed), is).is_some_and(|held| Some(held) != stood(was)))
        .collect()
}

/// What an entity, or a brush that none owns, holds, and where it stands but
/// for how the group around it moved.
fn holds((side, framed): Read<'_, '_>, object: ObjectId) -> Option<u64> {
    let container = side.view.container_of(object)?;
    let went = framed.of(container);
    // A brush entity that moved whole is back in the document.
    match went.is_still() {
        true => held_by(&side.view, side.view.document, object, &STILL),
        false => held_by(&side.view, &framed.document, object, &went),
    }
}

/// [`holds`], of a thing in `document`, which has the nodes `view` reads. The
/// brushes are those of `view`, carried back by `went`.
fn held_by(view: &View<'_>, document: &Document, object: ObjectId, went: &Motion) -> Option<u64> {
    let back = went.inverse();
    let brush = |at: usize| {
        let (entity, own) = view.brushes[at].source;
        let bounds = carried(&view.brushes[at].bounds, &back);
        let corners = [bounds.min, bounds.max].map(|corner| {
            let steps = (corner * 8.0).round().to_array();
            steps.map(|step| step as i64)
        });
        let faces = &document.entities[entity].brushes[own].faces;
        hashed((corners, sorted_textures(faces)))
    };
    match object {
        ObjectId::Entity(entity) => {
            let held = &view.entities[entity];
            let keys = document.entities[held.source].properties.iter();
            let mut keys: Vec<&(String, String)> =
                keys.filter(|(key, _)| !key.starts_with("_tb_")).collect();
            keys.sort_unstable();
            let mut brushes: Vec<u64> = held.brushes.clone().map(brush).collect();
            brushes.sort_unstable();
            Some(hashed((keys, brushes)))
        }
        ObjectId::Brush(at) if matches!(view.brushes[at].owner, Owner::World) => Some(brush(at)),
        _ => None,
    }
}
