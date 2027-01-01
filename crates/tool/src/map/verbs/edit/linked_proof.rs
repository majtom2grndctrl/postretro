//! Whether the instances of a link are copies: every member of one carried
//! onto its counterpart in the next by one motion.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;

use glam::DVec3;

use super::linked::{Instance, Link, Proof};
use crate::map::blocked::Blocked;
use crate::map::document::{Document, Entity};
use crate::map::edit::facing::{self, carried_origin};
use crate::map::edit::ops::parse_vector;
use crate::map::fgd::{ClassUse, Definitions};
use crate::map::merge_brushes::linked::{
    Motion, is_scaled_copy, match_instances_where, placed_out_of_shape,
};
use crate::map::protected;
use crate::map::scope::LinkSet;
use crate::map::view::containers::{GROUP_CLASS, GROUP_KEY, ID_KEY, parse_id};

/// Slack on an origin carried from one instance to another.
const ORIGIN_EPSILON: f64 = 0.01;

/// The motions proving `link`'s instances copies of each other, or the
/// refusal naming those that are not.
pub(super) fn prove(
    document: &Document,
    link: &Link,
    definitions: &Definitions,
) -> Result<Proof, String> {
    let instances: Vec<&Instance> = link.instances.iter().collect();
    let strict = Undeclared::Fails;
    copies(document, link, &instances, definitions, strict).ok_or_else(|| {
        let id = link.id.clone();
        let differ = odd(document, link, definitions, Undeclared::Passes);
        let why = if differ.is_empty() {
            undeclared(document, link, definitions)
        } else {
            None
        };
        match why {
            Some(why) => Blocked::UnknownClass {
                link: id,
                why,
                odd: names(&odd(document, link, definitions, strict)),
            },
            None => Blocked::UnprovedLink {
                link: id,
                odd: names(&differ),
            },
        }
        .to_string()
    })
}

/// What a proof makes of a point entity of a class no FGD in force declares,
/// in a copy turned or flipped against the other: where it belongs there is
/// unknown.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Undeclared {
    /// Not proved in place, as an edit needs.
    Fails,
    /// No difference anyone can point at.
    Passes,
}

/// The first point class in `link` that no FGD in force declares, and what
/// was left out that may declare it.
fn undeclared(document: &Document, link: &Link, definitions: &Definitions) -> Option<String> {
    link.instances
        .iter()
        .flat_map(|instance| &instance.members)
        .map(|&member| &document.entities[member])
        .filter(|entity| entity.brushes.is_empty() && entity.classname() != GROUP_CLASS)
        .map(|entity| definitions.of_entity(entity))
        .find(|class| class.found.is_none())
        .map(|class| class.undeclared_since())
}

fn names(odd: &[Odd<'_>]) -> String {
    let names: Vec<&str> = odd.iter().map(|odd| odd.instance.name.as_str()).collect();
    names.join(" ")
}

/// An instance that is no copy of the most of its link.
pub(super) struct Odd<'l> {
    pub(super) instance: &'l Instance,
    /// It is one of them scaled or sheared, and otherwise a copy.
    pub(super) scaled: bool,
}

/// The instances of `link` outside its largest set of copies, in file order.
/// Of sets as large, the one kept is the first that no scale or shear placed,
/// so the scaled copy of a pair is the odd one whichever comes first.
pub(super) fn odd<'l>(
    document: &Document,
    link: &'l Link,
    definitions: &Definitions,
    unknown: Undeclared,
) -> Vec<Odd<'l>> {
    let mut alike: Vec<Vec<&Instance>> = Vec::new();
    for instance in &link.instances {
        let set = alike.iter_mut().find(|set| {
            copies(document, link, &[set[0], instance], definitions, unknown).is_some()
        });
        match set {
            Some(set) => set.push(instance),
            None => alike.push(vec![instance]),
        }
    }
    let rank = |set: &[&Instance]| {
        let group = &document.entities[set[0].members[0]];
        (set.len(), !placed_out_of_shape(group))
    };
    let mut largest = 0;
    for set in 1..alike.len() {
        if rank(&alike[set]) > rank(&alike[largest]) {
            largest = set;
        }
    }
    let kept = alike.remove(largest)[0];
    let mut odd: Vec<Odd> = alike
        .into_iter()
        .flatten()
        .map(|instance| Odd {
            instance,
            scaled: is_scaled_copy(document, &kept.members, &instance.members),
        })
        .collect();
    odd.sort_unstable_by_key(|odd| odd.instance.group);
    odd
}

/// Proof that `instances` of `link` are copies of the first of them.
fn copies(
    document: &Document,
    link: &Link,
    instances: &[&Instance],
    definitions: &Definitions,
    unknown: Undeclared,
) -> Option<Proof> {
    let set = LinkSet {
        link_id: link.id.clone(),
        instances: instances
            .iter()
            .map(|instance| instance.members.clone())
            .collect(),
    };
    let reference = &instances[0].members;
    let brushless = instances
        .iter()
        .flat_map(|instance| &instance.members)
        .all(|&member| document.entities[member].brushes.is_empty());
    let holders = holders(document, reference);
    let accept = |place: usize, motion: &Motion| {
        // Tidied as `counterparts` tidies, so a quarter turn from a product
        // of placements meets the exact identity tests downstream.
        let motion = motion.tidy();
        let members = &instances[place].members;
        members.len() == reference.len()
            && self::holders(document, members) == holders
            && members.iter().zip(reference).all(|(&copy, &original)| {
                carries(
                    &motion,
                    &document.entities[copy],
                    &document.entities[original],
                    brushless,
                    definitions,
                    unknown,
                )
            })
    };
    match_instances_where(document, &set, accept).map(|matches| Proof {
        motions: matches.iter().map(|found| found.motion).collect(),
        orders: matches.into_iter().map(|found| found.order).collect(),
    })
}

/// Per member of one instance, the place among them of the group directly
/// around it; `None` for the instance itself, which is held outside. Copies
/// that hold a member in different groups TrenchBroom unlinks on load.
fn holders(document: &Document, members: &[usize]) -> Vec<Option<usize>> {
    let id = |member: usize, key: &str| document.entities[member].property(key).and_then(parse_id);
    let places: HashMap<u64, usize> = members
        .iter()
        .enumerate()
        .filter(|&(_, &member)| document.entities[member].classname() == GROUP_CLASS)
        .filter_map(|(place, &member)| Some((id(member, ID_KEY)?, place)))
        .collect();
    let holder = |&member: &usize| places.get(&id(member, GROUP_KEY)?).copied();
    members.iter().map(holder).collect()
}

/// Whether `motion` carries `copy` onto `original`: the same class, and a
/// point entity's origin onto the other's. In a link with no brush to
/// prove its placements, the facing too.
fn carries(
    motion: &Motion,
    copy: &Entity,
    original: &Entity,
    brushless: bool,
    definitions: &Definitions,
    unknown: Undeclared,
) -> bool {
    if copy.classname() != original.classname() {
        return false;
    }
    if !copy.brushes.is_empty() || copy.classname() == GROUP_CLASS {
        return true;
    }
    let origin = |entity: &Entity| {
        entity
            .property("origin")
            .and_then(parse_vector)
            .unwrap_or(DVec3::ZERO)
    };
    let class = definitions.of_entity(copy);
    let passes = class.found.is_none() && unknown == Undeclared::Passes;
    let Some(carried) = carried_origin(motion, &class, origin(copy)) else {
        return passes;
    };
    if (carried - origin(original)).abs().max_element() > ORIGIN_EPSILON {
        return false;
    }
    !brushless || passes || faces_alike(motion, &class, copy, original)
}

/// Whether `motion` turns `copy`'s facing onto `original`'s. A facing key
/// either side lacks reads as unturned on both, so the answer does not
/// hang on which instance comes first in the file. The key TrenchBroom
/// turns is compared after the turn; any other facing key stays as it is. A
/// key either protects is each copy's own, so it says nothing of the motion;
/// nor does an `angle` TrenchBroom gave one of them alone.
fn faces_alike(motion: &Motion, class: &ClassUse<'_>, copy: &Entity, original: &Entity) -> bool {
    let mut keys: Vec<String> = [copy, original]
        .into_iter()
        .flat_map(facing_keys)
        .map(str::to_string)
        .collect();
    keys.sort_unstable();
    keys.dedup();
    let own = [copy, original].map(protected::keys).concat();
    let both = |key: &str| copy.property(key).is_some() && original.property(key).is_some();
    keys.retain(|key| both(key) || !facing::means_nothing(class, key));
    let mut filled = copy.properties.clone();
    for key in &keys {
        if copy.property(key).is_none() {
            filled.push((key.clone(), facing::unturned(key).to_string()));
        }
    }
    let Ok(turned) = facing::turned(class, &filled, motion.rotation) else {
        return false;
    };
    if let Some((key, _)) = &turned
        && !keys.contains(key)
        && !facing::means_nothing(class, key)
    {
        keys.push(key.clone());
    }
    let held = |entity: &Entity, key: &str| -> String {
        entity
            .property(key)
            .unwrap_or_else(|| facing::unturned(key))
            .to_string()
    };
    keys.iter().filter(|key| !own.contains(key)).all(|key| {
        let carried = match &turned {
            Some((turned_key, value)) if turned_key == key => value.clone(),
            _ => held(copy, key),
        };
        let wanted = held(original, key);
        wanted == carried || close_angles(class.name, key, &wanted, &carried)
    })
}

fn facing_keys(entity: &Entity) -> impl Iterator<Item = &str> {
    entity
        .properties
        .iter()
        .map(|(key, _)| key.as_str())
        .filter(|key| facing::is_facing_key(key))
}

/// Two values of facing key `key` on class `classname` within a degree,
/// each number, yaw taken round the circle. Where the class reads an
/// `angle` of -1 or -2 as up or down, not a yaw, that value matches only
/// itself; a light's `angle` is a yaw, so its -1 is 359.
fn close_angles(classname: &str, key: &str, a: &str, b: &str) -> bool {
    let numbers = |text: &str| -> Option<Vec<f64>> {
        text.split_whitespace().map(|t| t.parse().ok()).collect()
    };
    let up_down = key == "angle" && facing::angle_reads_up_or_down(classname);
    let up_or_down = |value: f64| up_down && (value == -1.0 || value == -2.0);
    match (numbers(a), numbers(b)) {
        (Some(a), Some(b)) if a.len() == b.len() => a.iter().zip(&b).all(|(&x, &y)| {
            if up_or_down(x) || up_or_down(y) {
                return x == y;
            }
            let gap = (x - y).rem_euclid(360.0);
            gap.min(360.0 - gap) <= 1.0
        }),
        _ => false,
    }
}
