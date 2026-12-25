//! Which `kinematic_mover` each light rides, by the compiler's rule: the one
//! its `carrier` names, else the one mover directly in its own group. Either
//! name means the closest mover that has it, by the compiler's own lookup.
//! Its group is the compiler's, not the view's: TrenchBroom drops a group with
//! no name, and the compiler drops one whose id a group or layer shares.
//! `tests/map_carried_lights.rs` holds this against a compiled level.
//!
//! See: context/lib/build_pipeline.md §Edit verbs, §Map groups

use std::collections::{HashMap, HashSet};

use postretro_level_compiler::format::quake_map::light::{is_light_classname, translate_light};
use postretro_level_compiler::name_scope::{Group, GroupId, GroupTree, Lookup, NameTable};

use super::document::{Document, Entity};
use super::edit::ops::parse_vector;
use super::view::View;
use super::view::containers::{GROUP_CLASS, GROUP_KEY, ID_KEY, TYPE_KEY};

const MOVER_CLASS: &str = "kinematic_mover";

/// The mover a light rides, by its entity's view index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Ride {
    pub(crate) mover: usize,
    /// Whether the light's own `carrier` names it, or its group holds it.
    pub(crate) by_carrier: bool,
}

/// Why a light rides nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unbound {
    /// A baked or bake-only light, or one the compiler refuses.
    NotDynamic,
    /// No `carrier`, and no mover in its group, if it is in one.
    NoMover,
    /// The one mover in its group has no name to find it by.
    Nameless(usize),
    /// Its group holds several movers.
    Several(Vec<usize>),
    /// No mover has the name its `carrier` gives.
    Missing(String),
    /// Several movers have the name, and none is closer than the others.
    SameName(String, Vec<usize>),
}

/// Each light of the map, by view index in file order, and what it rides.
pub(crate) fn carried_lights(view: &View<'_>) -> Vec<(usize, Result<Ride, Unbound>)> {
    let name = |mover: usize| view.entity(mover).property("name").unwrap_or("").trim();
    // A mover without brushes is none to the compiler.
    let movers: Vec<usize> = (0..view.entities.len())
        .filter(|&entity| {
            view.entity(entity).classname() == MOVER_CLASS
                && view.entities[entity].is_brush_entity()
        })
        .collect();
    let scopes = Scopes::of(view.document);
    let mut by_name = NameTable::default();
    let groups = marker_ids(view.document);
    let group = |entity: usize| {
        let id = view.entity(entity).property(GROUP_KEY)?.trim();
        groups.contains(id).then_some(id)
    };
    let mut by_group: HashMap<&str, Vec<usize>> = HashMap::new();
    for &mover in &movers {
        let scope = scopes.around(view.entity(mover));
        by_name.insert(&scopes.tree, name(mover), scope, mover);
        if let Some(group) = group(mover) {
            by_group.entry(group).or_default().push(mover);
        }
    }
    let ride = |light: usize| {
        let Some(carrier) = dynamic_carrier(view.entity(light)) else {
            return Err(Unbound::NotDynamic);
        };
        let by_carrier = !carrier.is_empty();
        let wanted = if by_carrier {
            carrier.as_str()
        } else {
            let beside = group(light).and_then(|group| by_group.get(group));
            match beside.map_or(&[][..], Vec::as_slice) {
                [] => return Err(Unbound::NoMover),
                [mover] if name(*mover).is_empty() => return Err(Unbound::Nameless(*mover)),
                [mover] => name(*mover),
                movers => return Err(Unbound::Several(movers.to_vec())),
            }
        };
        let scope = scopes.around(view.entity(light));
        match by_name.closest(&scopes.tree, scope, wanted) {
            Lookup::Missing => Err(Unbound::Missing(wanted.to_string())),
            Lookup::Found(mover) => Ok(Ride { mover, by_carrier }),
            Lookup::Ambiguous(movers) => Err(Unbound::SameName(wanted.to_string(), movers)),
        }
    };
    (0..view.entities.len())
        .filter(|&entity| is_light_classname(view.entity(entity).classname()))
        .map(|light| (light, ride(light)))
        .collect()
}

/// The groups a name is looked up through, as the compiler builds them. A
/// layer is none.
struct Scopes<'d> {
    tree: GroupTree,
    by_id: HashMap<&'d str, GroupId>,
}

impl<'d> Scopes<'d> {
    fn of(document: &'d Document) -> Self {
        let ids = marker_ids(document);
        let groups: Vec<(&str, &Entity)> = document
            .entities
            .iter()
            .filter(|entity| entity.classname() == GROUP_CLASS)
            .filter(|entity| {
                let kind = entity.property(TYPE_KEY).map(str::trim);
                kind != Some("_tb_layer")
            })
            .filter_map(|entity| {
                let id = entity.property(ID_KEY)?.trim();
                ids.contains(id).then_some((id, entity))
            })
            .collect();
        let ids = groups.iter().map(|(id, _)| *id);
        let by_id = ids.enumerate().map(|(at, id)| (id, GroupId(at))).collect();
        // What a lookup needs: a group's name and link id only tell copies.
        let tree = groups.iter().map(|(_, marker)| Group {
            parent: stated_group(marker, &by_id),
            ..Group::default()
        });
        Self {
            tree: GroupTree::new(tree.collect()),
            by_id,
        }
    }

    /// The innermost group that holds `entity`.
    fn around(&self, entity: &Entity) -> Option<GroupId> {
        stated_group(entity, &self.by_id)
    }
}

fn stated_group(entity: &Entity, by_id: &HashMap<&str, GroupId>) -> Option<GroupId> {
    by_id.get(entity.property(GROUP_KEY)?.trim()).copied()
}

/// The ids that lead a member to a group in the compiler: those one marker
/// alone holds.
fn marker_ids(document: &Document) -> HashSet<&str> {
    let mut once = HashSet::new();
    let mut again = HashSet::new();
    let ids = document
        .entities
        .iter()
        .filter(|entity| entity.classname() == GROUP_CLASS)
        .filter_map(|entity| entity.property(ID_KEY));
    for id in ids.map(str::trim).filter(|id| !id.is_empty()) {
        if !once.insert(id) {
            again.insert(id);
        }
    }
    &once - &again
}

/// The `carrier` of a light the compiler lets ride, empty when it names
/// none; `None` for one that cannot.
fn dynamic_carrier(light: &Entity) -> Option<String> {
    let keys: HashMap<String, String> = light.properties.iter().cloned().collect();
    let origin = light.property("origin").and_then(parse_vector)?;
    let translated = translate_light(&keys, origin, light.classname()).ok()?;
    (translated.is_dynamic && !translated.bake_only).then_some(translated.carrier)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::test_maps::parse;

    /// The table `tests/map_carried_lights.rs` holds a compiled level
    /// against.
    #[test]
    fn carried_lights_match_the_table_the_compiler_is_held_to() {
        let document = parse(include_str!("../../tests/fixtures/map/carried-lights.map"));
        let view = View::of(&document);
        let movers: Vec<usize> = (0..view.entities.len())
            .filter(|&entity| view.entity(entity).classname() == MOVER_CLASS)
            .collect();
        let mut table = String::new();
        for (light, ride) in carried_lights(&view) {
            let origin = view.entity(light).property("origin").expect("an origin");
            let rides = ride.map_or("-".to_string(), |ride| {
                let place = movers.iter().position(|&mover| mover == ride.mover);
                place.expect("a mover").to_string()
            });
            table.push_str(&format!("{origin}\t{rides}\n"));
        }
        let expected = include_str!("../../tests/fixtures/map/carried-lights.tsv");
        let rows: Vec<&str> = expected.lines().filter(|l| !l.starts_with('#')).collect();
        assert_eq!(table.lines().collect::<Vec<_>>(), rows);
    }
}
