//! What a side moved from one group or layer into another along with the rest
//! of its room. Of several lamps alike, the motion of the room tells which is
//! which.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

use super::contents::Contents;
use super::motion::{Parts, along};
use super::strangers::{is_in_instance, is_named_apart};
use crate::map::index::Index;
use crate::map::merge_brushes::linked::Motion;
use crate::map::query::diff::pair::Pairs;
use crate::map::view::{Container, ObjectId, Owner};

/// An entity of the base, what it became, and the motion that took it along.
pub(super) type Went = (usize, usize, Motion);

/// What one container holds itself, and whether the one it pairs with holds
/// the same there.
#[derive(Default)]
struct Own {
    kept: Vec<ObjectId>,
    apart: Vec<ObjectId>,
}

impl Own {
    fn has_entity(&self) -> bool {
        let mut apart = self.apart.iter();
        apart.any(|object| matches!(object, ObjectId::Entity(_)))
    }
}

/// The entities that went along with others from a container of the base into
/// one of `side` that is another. `pairs` pairs the containers.
pub(super) fn went_along(
    (base, base_held): (&Index<'_>, &Contents),
    side: &Index<'_>,
    pairs: &Pairs,
    new: &HashSet<ObjectId>,
) -> Vec<Went> {
    let side_held = Contents::of(side);
    let partner = |container: Container| match container {
        Container::Group(at) => pairs.groups.forward[at].map(Container::Group),
        Container::Layer(at) => pairs.layers.forward[at].map(Container::Layer),
    };
    let back = |container: Container| match container {
        Container::Group(at) => pairs.groups.back[at].map(Container::Group),
        Container::Layer(at) => pairs.layers.back[at].map(Container::Layer),
    };
    let lost = by_container((base, base_held), (side, &side_held), partner);
    let came = by_container((side, &side_held), (base, base_held), back);
    let of_entities = |held: &HashMap<Container, Own>| {
        let held = held.iter().filter(|(_, own)| own.has_entity());
        let mut held: Vec<Container> = held.map(|(at, _)| *at).collect();
        held.sort_unstable();
        held
    };
    let classes = |index: &Index<'_>, own: &Own| -> HashSet<String> {
        let entities = own.apart.iter().filter_map(|object| match *object {
            ObjectId::Entity(entity) => Some(index.view.entity(entity).classname().to_string()),
            _ => None,
        });
        entities.collect()
    };
    let (from, into) = (of_entities(&lost), of_entities(&came));
    let into: Vec<(Container, HashSet<String>, Parts<'_>)> = match from.is_empty() {
        true => Vec::new(),
        false => into
            .into_iter()
            .map(|at| {
                let own = &came[&at];
                let held = own.apart.iter().copied();
                let held: Vec<ObjectId> = held.filter(|object| !new.contains(object)).collect();
                (at, classes(side, own), Parts::of(side, &held))
            })
            .collect(),
    };
    let mut found = Vec::new();
    for from in from {
        let own = &lost[&from];
        let left = classes(base, own);
        let parts = Parts::of(base, &own.apart);
        let home = partner(from);
        let beside = home.and_then(|home| came.get(&home));
        let beside = beside.map(|own| classes(side, own)).unwrap_or_default();
        for (to, came, new) in &into {
            if home == Some(*to) || left.is_disjoint(came) {
                continue;
            }
            let Some(along) = along(&parts, new, || Parts::of(base, &own.kept)) else {
                continue;
            };
            let took = along.took.iter().filter_map(|&pair| match pair {
                (ObjectId::Entity(was), ObjectId::Entity(is)) => Some((was, is)),
                _ => None,
            });
            let is_told = |&(was, is): &(usize, usize)| {
                let both = (ObjectId::Entity(was), ObjectId::Entity(is));
                // One like it that was moved about in its own room is it.
                (along.alike > 2 || !beside.contains(base.view.entity(was).classname()))
                    && !is_named_apart(base.view.entity(was), side.view.entity(is))
                    && !(is_in_instance(&base.view, both.0) && is_in_instance(&side.view, both.1))
            };
            let took: Vec<(usize, usize)> = took.filter(is_told).collect();
            found.push((along.alike, along.motion, took));
        }
    }
    // Where two take one thing, the one that takes more.
    found.sort_by_key(|(alike, _, _)| Reverse(*alike));
    let (mut gone, mut held) = (HashSet::new(), HashSet::new());
    let mut all = Vec::new();
    for (_, motion, took) in found {
        for (was, is) in took {
            if !gone.contains(&was) && !held.contains(&is) {
                gone.insert(was);
                held.insert(is);
                all.push((was, is, motion));
            }
        }
    }
    all
}

/// What each container of the first holds itself, set apart from what the one
/// that `partner` names in the second holds too, where it stands.
fn by_container(
    (index, held): (&Index<'_>, &Contents),
    (other, other_held): (&Index<'_>, &Contents),
    partner: impl Fn(Container) -> Option<Container>,
) -> HashMap<Container, Own> {
    let all = |index: &Index<'_>, held: &Contents| {
        let view = &index.view;
        let entities = view.entities.iter().enumerate();
        let entities = entities
            .map(|(at, entity)| (ObjectId::Entity(at), entity.container, held.entities[at]));
        let brushes = view.brushes.iter().enumerate();
        let brushes = brushes.filter(|(_, brush)| matches!(brush.owner, Owner::World));
        let brushes =
            brushes.map(|(at, brush)| (ObjectId::Brush(at), brush.container, held.brushes[at]));
        entities.chain(brushes).collect::<Vec<_>>()
    };
    let mut there: HashMap<(Container, u64), usize> = HashMap::new();
    for (_, container, holds) in all(other, other_held) {
        *there.entry((container, holds)).or_default() += 1;
    }
    let mut own: HashMap<Container, Own> = HashMap::new();
    for (object, container, holds) in all(index, held) {
        let twins = partner(container).and_then(|home| there.get_mut(&(home, holds)));
        let own = own.entry(container).or_default();
        match twins.filter(|twins| **twins > 0) {
            Some(twins) => {
                *twins -= 1;
                own.kept.push(object);
            }
            None => own.apart.push(object),
        }
    }
    own
}
