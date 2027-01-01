//! What a reference can reach, listed once per map: the compiler's own name
//! tables, and what carries each tag a key reads.
//!
//! See: context/lib/build_pipeline.md §Map groups

use std::collections::{HashMap, HashSet};

use postretro_level_compiler::name_scope::{Lookup, NameTable};

use crate::map::carried_lights::MOVER_CLASS;
use crate::map::document::{Document, Entity, NodeId};
use crate::map::edit::ops::parse_vector;
use crate::map::fgd::Definitions;
use crate::map::query::refs::SPAWNED_TAGS_KEY;
use crate::map::scopes::Scopes;
use crate::map::view::containers::GROUP_CLASS;

/// The class whose tag no other of its kind may share.
pub(crate) const POOL_CLASS: &str = "ai_attack_pool";
pub(super) const SPAWNER_CLASS: &str = "entity_spawner";
/// What a trigger's command drives, movers aside.
const DRIVEN_CLASSES: [&str; 4] = ["projectile_trap", SPAWNER_CLASS, POOL_CLASS, "item_spawn"];

/// Entities by a tag they carry, in file order.
type ByTag<'d> = HashMap<&'d str, Vec<usize>>;

/// Entities are named by their place in the document.
pub(super) struct Targets<'d> {
    document: &'d Document,
    scopes: &'d Scopes<'d>,
    waypoints: NameTable,
    destinations: NameTable,
    seams: HashMap<&'d str, Vec<usize>>,
    driven: ByTag<'d>,
    ghosted: ByTag<'d>,
    members: ByTag<'d>,
}

impl<'d> Targets<'d> {
    pub(super) fn of(
        document: &'d Document,
        definitions: &Definitions,
        scopes: &'d Scopes<'d>,
    ) -> Self {
        let mut targets = Self {
            document,
            scopes,
            waypoints: NameTable::default(),
            destinations: NameTable::default(),
            seams: HashMap::new(),
            driven: ByTag::new(),
            ghosted: ByTag::new(),
            members: ByTag::new(),
        };
        for (at, entity) in document.entities.iter().enumerate() {
            let solid = !entity.brushes.is_empty();
            let placed = || entity.property("origin").and_then(parse_vector).is_some();
            let name = entity.property("name").map(str::trim);
            let name = name.filter(|name| !name.is_empty());
            let scope = scopes.around(entity);
            let class = entity.classname();
            match (class, name) {
                // A mover without brushes is none to the compiler.
                (MOVER_CLASS, _) if solid => {
                    tag(&mut targets.driven, entity, "_tags", at);
                    tag(&mut targets.ghosted, entity, "_tags", at);
                }
                ("kinematic_waypoint", Some(name)) if placed() => {
                    targets.waypoints.insert(&scopes.tree, name, scope, at);
                }
                ("teleport_destination", Some(name)) if !solid && placed() => {
                    targets.destinations.insert(&scopes.tree, name, scope, at);
                }
                ("level_seam", Some(name)) if solid => {
                    targets.seams.entry(name).or_default().push(at);
                }
                (class, _) if DRIVEN_CLASSES.contains(&class) => {
                    tag(&mut targets.driven, entity, "_tags", at);
                }
                _ => {}
            }
            // A map does not say which of a project's classes is an enemy.
            if class == SPAWNER_CLASS {
                tag(&mut targets.members, entity, SPAWNED_TAGS_KEY, at);
            } else if class != GROUP_CLASS && !definitions.is_engines(class) {
                tag(&mut targets.members, entity, "_tags", at);
            }
        }
        targets
    }

    fn entity(&self, at: usize) -> &'d Entity {
        &self.document.entities[at]
    }

    fn closest(&self, names: &NameTable, from: usize, name: &str) -> Lookup {
        let scope = self.scopes.around(self.entity(from));
        names.closest(&self.scopes.tree, scope, name)
    }

    pub(super) fn waypoint(&self, from: usize, name: &str) -> Lookup {
        self.closest(&self.waypoints, from, name)
    }

    pub(super) fn destination(&self, from: usize, name: &str) -> Lookup {
        self.closest(&self.destinations, from, name)
    }

    /// The seam called `name`, anywhere: seam names are the whole map's.
    pub(super) fn seam(&self, name: &str) -> Lookup {
        match self.seams.get(name).map_or(&[][..], Vec::as_slice) {
            [] => Lookup::Missing,
            [seam] => Lookup::Found(*seam),
            seams => Lookup::Ambiguous(seams.to_vec()),
        }
    }

    /// Whether `to` stands in a copy of a group around entity `from`.
    pub(super) fn in_other_copy(&self, from: usize, to: NodeId) -> bool {
        let to = self.document.entity_position(to);
        let around = |at: usize| self.scopes.around(self.entity(at));
        let crossed = |to| self.scopes.tree.copies_between(around(from), around(to));
        to.and_then(crossed).is_some()
    }

    /// What the command of entity `from` drives by `tag`: the whole map's, or
    /// under `target_scope` those in its own group.
    pub(super) fn driven(&self, from: usize, tag: &str) -> Vec<usize> {
        let from = self.entity(from);
        let mut driven = self.driven.get(tag).cloned().unwrap_or_default();
        let scoped = from.property("target_scope").map(str::trim) == Some("group");
        // In no group, the compiler lets it reach the whole map.
        if scoped && let Some(group) = self.scopes.around(from) {
            driven.retain(|&target| self.scopes.holds(group, self.entity(target)));
        }
        driven
    }

    pub(super) fn ghosted(&self, tag: &str) -> Vec<usize> {
        self.ghosted.get(tag).cloned().unwrap_or_default()
    }

    pub(super) fn members(&self, tag: &str) -> Vec<usize> {
        self.members.get(tag).cloned().unwrap_or_default()
    }

    /// The waypoints on the path of `mover`, as far as the lookup follows it:
    /// each step from the group of the one before.
    pub(super) fn path(&self, mover: usize) -> Vec<usize> {
        let mut path = Vec::new();
        let mut seen = HashSet::new();
        let (mut from, mut key) = (mover, "path");
        while let Some(name) = self.entity(from).property(key).map(str::trim)
            && let Lookup::Found(next) = self.waypoint(from, name)
            && seen.insert(next)
        {
            path.push(next);
            (from, key) = (next, "next");
        }
        path
    }
}

fn tag<'d>(by_tag: &mut ByTag<'d>, entity: &'d Entity, key: &str, at: usize) {
    for tag in entity.property(key).unwrap_or_default().split_whitespace() {
        let held = by_tag.entry(tag).or_default();
        if held.last() != Some(&at) {
            held.push(at);
        }
    }
}
