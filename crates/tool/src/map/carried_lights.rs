//! Which `kinematic_mover` each light rides, by the compiler's rule: the one
//! its `carrier` names, else the one mover directly in its own group. Either
//! is then found by name through the compiler's own lookup, which takes the
//! closest and finds none where several are as close.
//! `tests/map_carried_lights.rs` holds this against a compiled level.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::{HashMap, HashSet};

use postretro_level_compiler::format::quake_map::light::{is_light_classname, translate_light};
use postretro_level_compiler::name_scope::{Lookup, NameTable};

use super::document::Entity;
use super::edit::ops::parse_vector;
use super::scopes::{Scopes, marker_ids};
use super::view::View;
use super::view::containers::GROUP_KEY;

pub(crate) const MOVER_CLASS: &str = "kinematic_mover";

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
    /// Several movers have the name, and none is closer than another.
    SameName(String, Vec<usize>),
}

/// Each light of the map, by view index in file order, and what it rides.
pub(crate) fn carried_lights(view: &View<'_>) -> Vec<(usize, Result<Ride, Unbound>)> {
    let scopes = Scopes::of(view.document);
    let movers = Movers::of(view, &scopes);
    (0..view.entities.len())
        .filter(|&entity| is_light_classname(view.entity(entity).classname()))
        .map(|light| (light, movers.ride(light)))
        .collect()
}

/// The movers a light can ride, as its lookup finds them.
pub(super) struct Movers<'v> {
    view: &'v View<'v>,
    scopes: &'v Scopes<'v>,
    by_name: NameTable,
    /// The ids that name a group to the compiler's own-group rule.
    groups: HashSet<&'v str>,
    by_group: HashMap<&'v str, Vec<usize>>,
}

impl<'v> Movers<'v> {
    pub(super) fn of(view: &'v View<'v>, scopes: &'v Scopes<'v>) -> Self {
        let mut movers = Self {
            view,
            scopes,
            by_name: NameTable::default(),
            groups: marker_ids(view.document),
            by_group: HashMap::new(),
        };
        // A mover without brushes is none to the compiler.
        let all = (0..view.entities.len()).filter(|&entity| {
            view.entity(entity).classname() == MOVER_CLASS
                && view.entities[entity].is_brush_entity()
        });
        for mover in all {
            let scope = scopes.around(view.entity(mover));
            let name = movers.name(mover);
            movers.by_name.insert(&scopes.tree, name, scope, mover);
            if let Some(group) = movers.group(mover) {
                movers.by_group.entry(group).or_default().push(mover);
            }
        }
        movers
    }

    fn name(&self, mover: usize) -> &'v str {
        self.view
            .entity(mover)
            .property("name")
            .unwrap_or("")
            .trim()
    }

    fn group(&self, entity: usize) -> Option<&'v str> {
        let id = self.view.entity(entity).property(GROUP_KEY)?.trim();
        self.groups.contains(id).then_some(id)
    }

    /// The movers directly in the group of `light`.
    pub(super) fn beside(&self, light: usize) -> &[usize] {
        let beside = self.group(light).and_then(|group| self.by_group.get(group));
        beside.map_or(&[], Vec::as_slice)
    }

    /// What `light` rides.
    pub(super) fn ride(&self, light: usize) -> Result<Ride, Unbound> {
        let Some(carrier) = dynamic_carrier(self.view.entity(light)) else {
            return Err(Unbound::NotDynamic);
        };
        let by_carrier = !carrier.is_empty();
        let wanted = if by_carrier {
            carrier.as_str()
        } else {
            match self.beside(light) {
                [] => return Err(Unbound::NoMover),
                [mover] if self.name(*mover).is_empty() => {
                    return Err(Unbound::Nameless(*mover));
                }
                [mover] => self.name(*mover),
                movers => return Err(Unbound::Several(movers.to_vec())),
            }
        };
        let scope = self.scopes.around(self.view.entity(light));
        match self.by_name.closest(&self.scopes.tree, scope, wanted) {
            Lookup::Missing => Err(Unbound::Missing(wanted.to_string())),
            Lookup::Found(mover) => Ok(Ride { mover, by_carrier }),
            Lookup::Ambiguous(movers) => Err(Unbound::SameName(wanted.to_string(), movers)),
        }
    }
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
