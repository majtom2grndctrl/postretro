//! What a group or a prefab file holds, written again somewhere else: a
//! prefab into an instance, and an instance into a prefab.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

use crate::map::document::{Brush, Entity, NodeId};
use crate::map::edit::Transaction;
use crate::map::fgd::Definitions;
use crate::map::merge::linked::Motion;
use crate::map::prefab::{Reads, same_brush, same_entity};
use crate::map::protected::PROTECTED;
use crate::map::query::diff::textures::TextureSizes;
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY};
use crate::map::view::{Container, ObjectId, Owner, View};

/// The `_tb_id` and the link id a group takes.
pub(super) type Ids = (u64, String);

/// What stood where the contents go, by the node of the source that takes its
/// place: a node stays the one it was, and keeps its text where nothing in it
/// changed.
#[derive(Default)]
pub(super) struct Kept {
    pub(super) entities: HashMap<NodeId, Entity>,
    pub(super) brushes: HashMap<NodeId, Brush>,
}

/// All that lies in one group, or in a prefab file, the worldspawn and the
/// layers aside.
#[derive(Clone, Copy)]
pub(super) struct Contents<'s, 'd> {
    pub(super) view: &'s View<'d>,
    /// `None` for all a prefab file holds.
    pub(super) group: Option<usize>,
}

impl Contents<'_, '_> {
    pub(super) fn holds(&self, object: ObjectId) -> bool {
        let mut around = self.view.enclosing_groups(object);
        self.group
            .is_none_or(|group| around.any(|held| held == group))
    }

    /// The group inside that `container` is; `None` for what lies directly in
    /// the contents.
    pub(super) fn inner(&self, container: Container) -> Option<usize> {
        match container {
            Container::Group(group) if Some(group) != self.group => Some(group),
            _ => None,
        }
    }

    pub(super) fn groups(&self) -> impl Iterator<Item = usize> + '_ {
        let groups = 0..self.view.groups.len();
        groups.filter(|&group| self.holds(ObjectId::Group(group)))
    }

    pub(super) fn entities(&self) -> impl Iterator<Item = usize> + '_ {
        let entities = 0..self.view.entities.len();
        entities.filter(|&entity| self.holds(ObjectId::Entity(entity)))
    }

    /// The brushes of no entity but the group, a layer or worldspawn.
    pub(super) fn loose(&self) -> impl Iterator<Item = usize> + '_ {
        let brushes = 0..self.view.brushes.len();
        brushes.filter(|&brush| {
            let held = &self.view.brushes[brush];
            held.owner == Owner::World
                && self.inner(held.container).is_none()
                && self.holds(ObjectId::Brush(brush))
        })
    }

    /// The nodes to take out to leave the group, or the file, empty.
    pub(super) fn nodes(&self) -> (Vec<NodeId>, Vec<NodeId>) {
        let document = self.view.document;
        let entities = self.entities().map(|at| self.view.entities[at].source);
        let groups = self.groups().map(|at| self.view.groups[at].source);
        let entities = entities.chain(groups).map(|at| document.entities[at].id);
        let brushes = self.loose().map(|at| {
            let (entity, held) = self.view.brushes[at].source;
            document.entities[entity].brushes[held].id
        });
        (entities.collect(), brushes.collect())
    }
}

/// Take all of `contents`, as they stand in `run`, out of it.
pub(super) fn empty(
    run: &mut Transaction<'_>,
    (entities, brushes): (Vec<NodeId>, Vec<NodeId>),
) -> Result<(), String> {
    for entity in entities {
        run.remove_entity(entity)?;
    }
    for brush in brushes {
        run.remove_brush(brush)?;
    }
    Ok(())
}

/// Where contents go, and what of them the place decides.
pub(super) struct Goes<'s> {
    /// From where they stand to where they go.
    pub(super) motion: Motion,
    /// The ids each group takes, by its view index in the source.
    pub(super) ids: &'s HashMap<usize, Ids>,
    pub(super) kept: &'s Kept,
    /// The entity that takes a loose brush, by the brush's node.
    pub(super) home: &'s dyn Fn(NodeId) -> NodeId,
    /// The container key and id of what lies directly in the contents, by
    /// what stood in its place.
    pub(super) around: &'s Around<'s>,
    /// Entities go in after this position, those with a rank in its order
    /// and the rest after the one before them in the source.
    pub(super) after: usize,
    pub(super) rank: &'s dyn Fn(NodeId) -> Option<usize>,
    /// Leave an entity with the values it does not take from its source. It
    /// has the node given, is a copy of the entity given, and stands for what
    /// was kept.
    pub(super) own: &'s Own<'s>,
    /// What still holds what was kept is left as it was, whatever corners
    /// state it now. An instance states its faces as its prefab does, so one
    /// is not.
    pub(super) alike: bool,
}

type Around<'s> = dyn Fn(Option<&Entity>) -> Option<(&'static str, u64)> + 's;

type Own<'s> =
    dyn Fn(&mut Transaction<'_>, NodeId, &Entity, Option<&Entity>) -> Result<(), String> + 's;

/// One thing written.
pub(super) enum Wrote {
    Brush(NodeId),
    Point(NodeId),
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Point,
    Solid,
    Group(usize),
}

/// Write `contents` into `run`, and say which brushes and point entities
/// that made.
pub(super) fn write(
    run: &mut Transaction<'_>,
    contents: &Contents<'_, '_>,
    goes: &Goes<'_>,
    sizes: &TextureSizes,
    definitions: &Definitions,
) -> Result<Vec<Wrote>, String> {
    let view = contents.view;
    let document = view.document;
    let mut brushes = Vec::new();
    for at in contents.loose() {
        let (entity, held) = view.brushes[at].source;
        let source = &document.entities[entity].brushes[held];
        let kept = goes.kept.brushes.get(&source.id);
        let id = kept.map(|kept| kept.id);
        let copy = run.copy_brush_as(id, (goes.home)(source.id), source)?;
        brushes.push((copy, kept));
    }

    let mut wrote = Vec::new();
    let mut entities = Vec::new();
    let mut position = goes.after;
    for (source, container, kind) in in_order(contents, goes) {
        let source = &document.entities[source];
        let mut copy = run.doc.copy_entity(source);
        let kept = goes.kept.entities.get(&source.id);
        if let Some(kept) = kept {
            copy.id = kept.id;
        }
        let id = copy.id;
        for (at, source) in source.brushes.iter().enumerate() {
            let kept = goes.kept.brushes.get(&source.id);
            if let Some(kept) = kept {
                copy.edit().brushes[at].id = kept.id;
            }
            brushes.push((copy.brushes[at].id, kept));
        }
        let within = match contents.inner(container) {
            Some(group) => Some((GROUP_KEY, goes.ids[&group].0)),
            None => (goes.around)(kept),
        };
        contained(&mut copy, within);
        if let Kind::Group(group) = kind {
            let (id, link) = &goes.ids[&group];
            copy.edit().set_property(ID_KEY, &id.to_string());
            copy.edit().set_property(LINK_KEY, link);
        }
        position += 1;
        run.insert_entity(position, copy);
        if let Kind::Group(_) = kind {
            run.transform_group(id, &goes.motion)?;
        } else {
            carry(run, id, kind == Kind::Point, &goes.motion, definitions)?;
            (goes.own)(run, id, source, kept)?;
        }
        if kind == Kind::Point {
            wrote.push(Wrote::Point(id));
        }
        entities.extend(kept.map(|kept| (id, kept)));
    }
    let size = |texture: &str| sizes.size(texture);
    let wraps = |texture: &str| sizes.wraps(texture);
    let reads = Reads {
        definitions,
        wraps: &wraps,
    };
    for (id, kept) in brushes {
        run.transform_brush(id, &goes.motion, size)?;
        if let Some(kept) = kept {
            run.keep_brush(id, kept, |a, b| goes.alike && same_brush(a, b, &reads));
        }
        wrote.push(Wrote::Brush(id));
    }
    for (id, kept) in entities {
        run.keep_entity(id, kept, |a, b| goes.alike && same_entity(a, b, &reads));
    }
    Ok(wrote)
}

/// The entities and groups of `contents`, by their place in the document, in
/// the order they go in.
fn in_order(contents: &Contents<'_, '_>, goes: &Goes<'_>) -> Vec<(usize, Container, Kind)> {
    let view = contents.view;
    let entities = contents.entities().map(|at| {
        let kind = match view.entities[at].is_brush_entity() {
            true => Kind::Solid,
            false => Kind::Point,
        };
        (view.entities[at].source, view.entities[at].container, kind)
    });
    let groups = contents.groups().map(|at| {
        let group = &view.groups[at];
        (group.source, group.parent, Kind::Group(at))
    });
    let mut held: Vec<_> = entities.chain(groups).collect();
    held.sort_unstable_by_key(|&(source, ..)| source);
    let mut last = 0;
    let mut ranked: Vec<_> = held
        .into_iter()
        .map(|item| {
            last = (goes.rank)(view.document.entities[item.0].id).unwrap_or(last);
            (last, item)
        })
        .collect();
    ranked.sort_by_key(|&(rank, _)| rank);
    ranked.into_iter().map(|(_, item)| item).collect()
}

/// Carry entity `id` of `run` by `motion`: a point entity's origin, and
/// either kind's facing.
fn carry(
    run: &mut Transaction<'_>,
    id: NodeId,
    point: bool,
    motion: &Motion,
    definitions: &Definitions,
) -> Result<(), String> {
    let facing = run.turned_facing(id, motion, definitions)?;
    if point {
        run.carry_origin(id, motion, definitions)?;
    }
    if let Some((key, value)) = facing {
        run.set_key(id, &key, &value)?;
    }
    Ok(())
}

/// Leave entity `id` with `value` for `key`, or without the key.
pub(super) fn give(
    run: &mut Transaction<'_>,
    id: NodeId,
    key: &str,
    value: Option<&str>,
) -> Result<(), String> {
    let held = run.entity(id).and_then(|entity| entity.property(key));
    if held == value {
        return Ok(());
    }
    match value {
        Some(value) => run.set_key(id, key, value).map(drop),
        None => run.unset_key(id, key).map(drop),
    }
}

/// Put `entity` in the one container `within` names, by the key that names it
/// and its `_tb_id`, wherever its source was.
fn contained(entity: &mut Entity, within: Option<(&str, u64)>) {
    let body = entity.edit();
    body.remove_property(LAYER_KEY);
    body.remove_property(GROUP_KEY);
    // TrenchBroom writes the protected keys last of all.
    let protected = body.remove_property(PROTECTED);
    if let Some((key, id)) = within {
        body.set_property(key, &id.to_string());
    }
    if let Some(keys) = protected {
        body.set_property(PROTECTED, &keys);
    }
}
