//! What only looks like a thing of the base, moved.
//!
//! See: context/lib/build_pipeline.md §Merge

use super::things::meets;
use crate::map::index::Index;
use crate::map::prefab::InstanceName;
use crate::map::query::diff::pair::{Matches, Pairs};
use crate::map::view::{Bounds, ObjectId, Owner, View};

/// Part what stands elsewhere and in another group or layer than what it
/// pairs with: a lamp that was taken out, and one like it in a new room. But
/// for an entity by whose name or label it is the same. Each instance of a
/// prefab has a part of each label, so there they say nothing.
pub(super) fn part_strangers(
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
        if !is_named_alike((base, was), (side, is))
            && !are_held_alike(&base.view, &side.view, (was, is), pairs)
            && !meets(&stands(&base.view, was), &stands(&side.view, is))
        {
            of(pairs).forward[from] = None;
            of(pairs).back[to] = None;
        }
    }
}

fn is_named_alike((base, was): (&Index<'_>, ObjectId), (side, is): (&Index<'_>, ObjectId)) -> bool {
    let (ObjectId::Entity(was), ObjectId::Entity(is)) = (was, is) else {
        return false;
    };
    let in_instance = |view: &View<'_>, entity: usize| {
        let mut around = view.enclosing_groups(ObjectId::Entity(entity));
        around.any(|group| InstanceName::read(&view.groups[group].name).is_some())
    };
    if in_instance(&base.view, was) && in_instance(&side.view, is) {
        return false;
    }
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
