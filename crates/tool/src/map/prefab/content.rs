//! What a prefab or an instance holds: what is drawn and played, and the
//! groups inside. Order, layers, `_tb_*` keys and a prefab's worldspawn keys
//! are no part of it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::{DMat3, DMat4, DVec3};

use crate::map::document::{Brush, Entity};
use crate::map::edit::facing;
use crate::map::fgd::{ClassUse, Definitions};
use crate::map::merge_brushes::linked::{Motion, is_square, parse_placement};
use crate::map::protected;
use crate::map::query::diff::textures::Wraps;
use crate::map::view::{Container, Owner, View};

/// What reading content needs beside the map: the class definitions, and
/// what the offsets of a face with each texture wrap by.
#[derive(Clone, Copy)]
pub(crate) struct Reads<'r> {
    pub(crate) definitions: &'r Definitions,
    pub(crate) wraps: &'r dyn Fn(&str) -> Wraps,
}

/// A prefab, or an instance with where it stands.
pub(crate) struct Content<'d> {
    /// What lies in it directly. It has no name: an instance's gives the
    /// prefab and the version.
    pub(super) held: Held<'d>,
    /// The prefab's frame onto the map.
    pub(crate) frame: Motion,
}

/// Why a group's `_tb_transformation` places no prefab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Misplaced {
    /// It is no placement at all.
    Unread,
    /// It scales or shears.
    Scaled,
}

/// A group's own contents.
#[derive(Default)]
pub(super) struct Held<'d> {
    pub(super) name: &'d str,
    pub(super) brushes: Vec<&'d Brush>,
    pub(super) entities: Vec<Placed<'d>>,
    pub(super) groups: Vec<Held<'d>>,
}

/// An entity and what its place says of it.
pub(super) struct Placed<'d> {
    pub(super) entity: &'d Entity,
    /// Where a point entity stands; `None` for a brush entity.
    pub(super) origin: Option<DVec3>,
    /// The keys it protects, sorted.
    pub(super) protected: Vec<String>,
}

impl<'d> Placed<'d> {
    /// The keys two copies must agree on as text, sorted: not a protected
    /// one, nor TrenchBroom's own, nor those that turn or move with a copy.
    pub(super) fn plain(&self) -> Vec<(&'d str, &'d str)> {
        let own = |key: &str| {
            !key.starts_with("_tb_")
                && !facing::is_facing_key(key)
                && !(key == "origin" && self.origin.is_some())
                && !self.protects(key)
        };
        let mut plain: Vec<_> = self
            .entity
            .properties
            .iter()
            .map(|(key, value)| (key.as_str(), value.as_str()))
            .filter(|(key, _)| own(key))
            .collect();
        plain.sort_unstable();
        plain
    }

    pub(super) fn protects(&self, key: &str) -> bool {
        self.protected.iter().any(|held| held == key)
    }

    pub(super) fn class<'r>(&self, reads: &Reads<'r>) -> ClassUse<'r>
    where
        'd: 'r,
    {
        reads.definitions.of_entity(self.entity)
    }
}

impl<'d> Content<'d> {
    /// The contents of a prefab file, read as the one group it becomes when
    /// placed.
    pub(crate) fn of_prefab(view: &View<'d>) -> Self {
        Self {
            held: held(view, None),
            frame: Motion::shift(DVec3::ZERO),
        }
    }

    /// Group `group` of `view`, as an instance.
    pub(crate) fn of_instance(view: &View<'d>, group: usize) -> Result<Self, Misplaced> {
        let entity = &view.document.entities[view.groups[group].source];
        let placement = match entity.property("_tb_transformation") {
            Some(text) => parse_placement(text).ok_or(Misplaced::Unread)?,
            None => DMat4::IDENTITY,
        };
        let frame = Motion::placed(&placement).ok_or(Misplaced::Scaled)?;
        Ok(Self {
            held: Held {
                name: "",
                ..held(view, Some(group))
            },
            frame: frame.tidy(),
        })
    }
}

/// Whether `group` stands on the quarter turns, scaled or not, as `extract`
/// needs. One whose place does not read is taken to.
pub(crate) fn stands_square(view: &View<'_>, group: usize) -> bool {
    let entity = &view.document.entities[view.groups[group].source];
    let placement = entity
        .property("_tb_transformation")
        .and_then(parse_placement);
    placement.is_none_or(|placed| is_square(&DMat3::from_mat4(placed)))
}

/// The keys `entity` protects, sorted, each once.
pub(crate) fn protected_keys(entity: &Entity) -> Vec<String> {
    let mut keys = protected::keys(entity);
    keys.sort_unstable();
    keys.dedup();
    keys
}

/// What `group` holds, or, for `None`, all that no group of the map holds.
fn held<'d>(view: &View<'d>, group: Option<usize>) -> Held<'d> {
    let here = |container: Container| match (container, group) {
        (Container::Group(held), Some(group)) => held == group,
        (Container::Layer(_), None) => true,
        _ => false,
    };
    let document = view.document;
    let brushes = view
        .brushes
        .iter()
        .filter(|brush| brush.owner == Owner::World && here(brush.container))
        .map(|brush| &document.entities[brush.source.0].brushes[brush.source.1])
        .collect();
    let entities = view
        .entities
        .iter()
        .filter(|entity| here(entity.container))
        .map(|placed| {
            let entity = &document.entities[placed.source];
            Placed {
                entity,
                origin: placed.origin,
                protected: protected_keys(entity),
            }
        })
        .collect();
    let groups = (0..view.groups.len())
        .filter(|&inner| here(view.groups[inner].parent))
        .map(|inner| held(view, Some(inner)))
        .collect();
    let name =
        group.and_then(|group| document.entities[view.groups[group].source].property("_tb_name"));
    Held {
        name: name.unwrap_or_default(),
        brushes,
        entities,
        groups,
    }
}
