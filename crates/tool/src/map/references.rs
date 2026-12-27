//! Every reference in a map, and what it reaches by the compiler's lookup:
//! a name finds the closest match outward from its own group, and a tag all
//! that carry it, inside the group where `target_scope` says so.
//! `tests/map_references.rs` holds this against compiled levels.
//!
//! See: context/lib/build_pipeline.md §Map groups

mod keys;
mod targets;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};

use postretro_level_compiler::format::quake_map::light::is_light_classname;
use postretro_level_compiler::name_scope::Lookup;

pub(crate) use keys::{Reads, is_needed, reads, tokens};
use keys::{Statement, statements};
pub(crate) use targets::POOL_CLASS;
use targets::Targets;

use super::carried_lights::{MOVER_CLASS, Movers, Unbound, Unbound::NotDynamic};
use super::document::{Document, Entity, NodeId};
use super::fgd::Definitions;
use super::query::refs::{name, tags};
use super::scopes::Scopes;
use super::view::View;

const CARRIER_KEY: &str = "carrier";

/// What a reference is known by across the edits of a run.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct Id {
    /// The entity whose key it is.
    pub(crate) from: NodeId,
    pub(crate) key: String,
    /// The name or tag it states; empty for a light its group alone gives a
    /// mover.
    pub(crate) token: String,
    /// For a node a `go_to_path_node` command names, the mover it is a node
    /// of: the command has one reference per mover it drives.
    pub(crate) mover: Option<NodeId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reach {
    One(NodeId),
    Missing,
    /// Several are equally close, and the lookup takes none.
    Several(Vec<NodeId>),
    /// A landmark whose closest match is in another copy of its group, which
    /// the compiler refuses.
    OtherCopy(NodeId),
    /// All that carry a tag, in file order.
    All(Vec<NodeId>),
}

impl Reach {
    /// What the reference reaches: nothing where the lookup takes none.
    pub(crate) fn targets(&self) -> &[NodeId] {
        match self {
            Self::One(target) => std::slice::from_ref(target),
            Self::All(targets) => targets,
            Self::Missing | Self::Several(_) | Self::OtherCopy(_) => &[],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Reference {
    pub(crate) id: Id,
    pub(crate) reads: Reads,
    pub(crate) reach: Reach,
}

impl Reference {
    /// What it reaches of `members`. A seam counts wherever others share its
    /// name: a `checkpoint` compares names, and finds none of them closer.
    pub(crate) fn within(&self, members: &HashSet<NodeId>) -> Vec<NodeId> {
        let targets = match &self.reach {
            Reach::Several(seams) if self.reads == Reads::Seam => seams,
            reach => reach.targets(),
        };
        let targets = targets.iter().copied();
        targets.filter(|target| members.contains(target)).collect()
    }
}

/// The references of one map, in file order. A key whose rule only a script
/// knows is among them where something carries what it states.
#[derive(Debug, Default)]
pub(crate) struct References {
    all: Vec<Reference>,
    by_id: HashMap<Id, usize>,
}

impl References {
    pub(crate) fn of(document: &Document, definitions: &Definitions) -> Self {
        let carried = carried(document);
        let stated: Vec<(usize, Vec<Statement<'_>>)> = document
            .entities
            .iter()
            .enumerate()
            .map(|(at, entity)| {
                let wanted = |token: &str| carried.contains_key(token);
                (at, statements(entity, definitions, wanted))
            })
            .collect();
        // Most maps state none, and a light its group binds needs a mover.
        let none = stated.iter().all(|(_, stated)| stated.is_empty());
        let mut classes = document.entities.iter().map(|entity| entity.classname());
        if none && !classes.any(|class| class == MOVER_CLASS) {
            return Self::default();
        }
        let scopes = Scopes::of(document);
        let view = View::of(document);
        let movers = Movers::of(&view, &scopes);
        let mut found = Finder {
            document,
            view: &view,
            movers: &movers,
            targets: Targets::of(document, definitions, &scopes),
            carried: &carried,
            all: Vec::new(),
        };
        for (at, stated) in stated {
            for statement in &stated {
                found.take(at, statement);
            }
            found.ride_by_group(at);
        }
        Self::from(found.all)
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = &Reference> {
        self.all.iter()
    }

    pub(crate) fn get(&self, id: &Id) -> Option<&Reference> {
        self.by_id.get(id).map(|&at| &self.all[at])
    }
}

impl From<Vec<Reference>> for References {
    fn from(all: Vec<Reference>) -> Self {
        let by_id = all.iter().enumerate();
        let by_id = by_id.map(|(at, held)| (held.id.clone(), at)).collect();
        Self { all, by_id }
    }
}

/// The members, at any depth, of each group whose own entity is one of
/// `markers`.
pub(crate) fn members(document: &Document, markers: &[NodeId]) -> Vec<HashSet<NodeId>> {
    let scopes = Scopes::of(document);
    let by_id = document.entities_by_id();
    let group = |marker: NodeId| by_id.get(marker).and_then(|marker| scopes.group(marker));
    let held = |marker: &NodeId| {
        let group = group(*marker);
        let entities = document.entities.iter();
        let held = entities.filter(|&entity| group.is_some_and(|at| scopes.holds(at, entity)));
        held.map(|entity| entity.id).collect()
    };
    markers.iter().map(held).collect()
}

/// A key that states a name to find: the entity, the key and how it reads.
pub(crate) type Naming<'d> = (&'d Entity, &'d str, Reads);

/// Every key of `document` that states one of `wanted` as a name to find, by
/// that name, in file order.
pub(crate) fn naming<'d>(
    document: &'d Document,
    definitions: &Definitions,
    wanted: &HashSet<&str>,
) -> HashMap<&'d str, Vec<Naming<'d>>> {
    let mut naming: HashMap<&str, Vec<Naming<'_>>> = HashMap::new();
    for entity in &document.entities {
        let stated = statements(entity, definitions, |stated| wanted.contains(stated));
        for Statement { key, token, reads } in stated {
            if wanted.contains(token) {
                let named = naming.entry(token).or_default();
                named.push((entity, key, reads));
            }
        }
    }
    naming
}

/// The waypoints on the path of each mover of `document`.
pub(crate) fn paths(
    document: &Document,
    definitions: &Definitions,
) -> HashMap<NodeId, HashSet<NodeId>> {
    let scopes = Scopes::of(document);
    let targets = Targets::of(document, definitions, &scopes);
    let node = |at: usize| document.entities[at].id;
    let entities = document.entities.iter().enumerate();
    entities
        .filter(|(_, entity)| entity.classname() == MOVER_CLASS)
        .map(|(at, _)| (node(at), targets.path(at).into_iter().map(node).collect()))
        .collect()
}

/// Each name and tag of the map, and the entities that carry it.
type Carried<'d> = HashMap<&'d str, Vec<NodeId>>;

fn carried(document: &Document) -> Carried<'_> {
    let mut carried: Carried<'_> = HashMap::new();
    for entity in &document.entities {
        for token in name(entity).map(str::trim).into_iter().chain(tags(entity)) {
            let holders = carried.entry(token).or_default();
            if holders.last() != Some(&entity.id) {
                holders.push(entity.id);
            }
        }
    }
    carried
}

struct Finder<'d> {
    document: &'d Document,
    view: &'d View<'d>,
    movers: &'d Movers<'d>,
    targets: Targets<'d>,
    carried: &'d Carried<'d>,
    all: Vec<Reference>,
}

impl Finder<'_> {
    /// Look up what entity `at` states.
    fn take(&mut self, at: usize, statement: &Statement<'_>) {
        let Statement { key, token, reads } = *statement;
        let nodes = |held: Vec<usize>| held.into_iter().map(|at| self.node(at)).collect();
        let reach = match reads {
            Reads::Node => return self.nodes_named(at, key, token),
            Reads::Mover => {
                let light = self.view.entities.partition_point(|held| held.source < at);
                self.ridden(light)
            }
            Reads::Waypoint => self.one(self.targets.waypoint(at, token)),
            Reads::Destination => self.one(self.targets.destination(at, token)),
            Reads::Landmark => match self.one(self.targets.destination(at, token)) {
                Reach::One(node) if self.targets.in_other_copy(at, node) => Reach::OtherCopy(node),
                reach => reach,
            },
            Reads::Seam => self.one(self.targets.seam(token)),
            Reads::Driven => Reach::All(nodes(self.targets.driven(at, token))),
            Reads::Ghosted => Reach::All(nodes(self.targets.ghosted(token))),
            Reads::Member => Reach::All(nodes(self.targets.members(token))),
            Reads::Typed | Reads::Undeclared => {
                Reach::All(self.carried.get(token).cloned().unwrap_or_default())
            }
        };
        self.add(at, key, token, None, reads, reach);
    }

    /// The node `token` of each mover that entity `at` commands.
    fn nodes_named(&mut self, at: usize, key: &str, token: &str) {
        let tag = self.document.entities[at].property("target_tag");
        let tag = tag.unwrap_or_default().trim();
        for mover in self.targets.driven(at, tag) {
            if self.document.entities[mover].classname() != MOVER_CLASS {
                continue;
            }
            let path = self.targets.path(mover);
            let named =
                |&&node: &&usize| name(&self.document.entities[node]).map(str::trim) == Some(token);
            let node = path.iter().find(named);
            let reach = node.map_or(Reach::Missing, |&node| Reach::One(self.node(node)));
            let mover = Some(self.node(mover));
            self.add(at, key, token, mover, Reads::Node, reach);
        }
    }

    /// Entity `at`, where it is a light its group and no `carrier` binds.
    fn ride_by_group(&mut self, at: usize) {
        let entity = &self.document.entities[at];
        if !is_light_classname(entity.classname())
            || entity
                .property(CARRIER_KEY)
                .is_some_and(|carrier| !carrier.trim().is_empty())
        {
            return;
        }
        let light = self.view.entities.partition_point(|held| held.source < at);
        if self.movers.beside(light).is_empty() || self.movers.ride(light) == Err(NotDynamic) {
            return;
        }
        let reach = self.ridden(light);
        self.add(at, CARRIER_KEY, "", None, Reads::Mover, reach);
    }

    /// What `light`, by its place in the view, rides.
    fn ridden(&self, light: usize) -> Reach {
        let node = |mover: usize| self.node(self.view.entities[mover].source);
        match self.movers.ride(light) {
            Ok(ride) => Reach::One(node(ride.mover)),
            Err(Unbound::Several(movers) | Unbound::SameName(_, movers)) => {
                Reach::Several(movers.into_iter().map(node).collect())
            }
            Err(NotDynamic | Unbound::NoMover | Unbound::Nameless(_) | Unbound::Missing(_)) => {
                Reach::Missing
            }
        }
    }

    fn one(&self, found: Lookup) -> Reach {
        match found {
            Lookup::Missing => Reach::Missing,
            Lookup::Found(at) => Reach::One(self.node(at)),
            Lookup::Ambiguous(all) => {
                Reach::Several(all.into_iter().map(|at| self.node(at)).collect())
            }
        }
    }

    fn node(&self, at: usize) -> NodeId {
        self.document.entities[at].id
    }

    fn add(
        &mut self,
        at: usize,
        key: &str,
        token: &str,
        mover: Option<NodeId>,
        reads: Reads,
        reach: Reach,
    ) {
        let id = Id {
            from: self.node(at),
            key: key.to_string(),
            token: token.to_string(),
            mover,
        };
        self.all.push(Reference { id, reads, reach });
    }
}
