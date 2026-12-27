//! The one writer of an instance's contents: a prefab's brushes, entities
//! and groups, carried to where the instance stands.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use glam::DVec3;

use super::super::Session;
use super::super::group_ids::GroupIds;
use super::super::rigid::warn_of_unsized;
use super::super::session::inside_lock;
use crate::map::document::{Entity, Face, NodeId};
use crate::map::edit::lock::{Hit, shape_of};
use crate::map::edit::ops::parse_vector;
use crate::map::geometry::MAX_COORDINATE;
use crate::map::merge::linked::Motion;
use crate::map::protected::PROTECTED;
use crate::map::view::containers::{GROUP_KEY, ID_KEY, LAYER_KEY, LINK_KEY};
use crate::map::view::{Container, Owner, View};

/// The `_tb_id` and the link id a group inside an instance takes.
pub(super) type Ids = (u64, String);

/// Where one instance stands and what its groups are known by.
pub(super) struct Stand<'s> {
    /// The instance's own group, in the working tree.
    pub(super) node: NodeId,
    pub(super) id: u64,
    /// The prefab's frame onto the map.
    pub(super) frame: Motion,
    /// Per group of the prefab, its counterpart's ids.
    pub(super) inner: &'s [Ids],
}

/// Fresh ids for each group of `prefab`. Two linked to each other there take
/// a link each, since a copy of the instance would nest a shared one.
pub(super) fn fresh_ids(ids: &mut GroupIds<'_>, prefab: &View<'_>) -> Result<Vec<Ids>, String> {
    let groups = prefab.groups.iter();
    groups
        .map(|_| Ok((ids.next("group inside a prefab instance")?, ids.link())))
        .collect()
}

/// Each link that ties groups of `prefab` to each other, with their names.
pub(super) fn links_inside(prefab: &View<'_>) -> Vec<(String, Vec<String>)> {
    let mut links: Vec<(String, Vec<String>)> = Vec::new();
    for group in &prefab.groups {
        let Some(link) = group.link_id.as_ref().filter(|id| !id.is_empty()) else {
            continue;
        };
        let name = format!("\"{}\"", group.name);
        match links.iter_mut().find(|(held, _)| held == link) {
            Some((_, names)) => names.push(name),
            None => links.push((link.clone(), vec![name])),
        }
    }
    links.retain(|(_, names)| names.len() > 1);
    links
}

/// Fill the group at `stand` with what `prefab` holds: its brushes in the
/// group's own entity, and each entity after it in the prefab's order.
/// `named` is the instance as a refusal names it.
pub(super) fn fill(
    session: &mut Session<'_>,
    prefab: &View<'_>,
    stand: &Stand<'_>,
    named: &str,
) -> Result<(), String> {
    let sizes = session.opening.sizes();
    if !stand.frame.is_still() {
        let brushes = prefab.document.entities.iter().flat_map(|e| &e.brushes);
        let faces: Vec<&Face> = brushes.flat_map(|brush| &brush.faces).collect();
        warn_of_unsized(session, sizes, &faces);
    }
    let parent_of = |container: Container| match container {
        Container::Group(group) => stand.inner[group].0,
        Container::Layer(_) => stand.id,
    };

    let mut brushes = Vec::new();
    let loose = prefab.brushes.iter().filter(|brush| {
        brush.owner == Owner::World && matches!(brush.container, Container::Layer(_))
    });
    for brush in loose {
        let (entity, held) = brush.source;
        let source = &prefab.document.entities[entity].brushes[held];
        brushes.push(session.run.copy_brush(stand.node, source)?);
    }

    let mut written: Vec<(usize, Written)> = Vec::new();
    for entity in &prefab.entities {
        let parent = parent_of(entity.container);
        let kind = match entity.is_brush_entity() {
            true => Written::Solid(parent),
            false => Written::Point(parent),
        };
        written.push((entity.source, kind));
    }
    for (at, group) in prefab.groups.iter().enumerate() {
        written.push((group.source, Written::Group(at, parent_of(group.parent))));
    }
    written.sort_unstable_by_key(|&(source, _)| source);

    let mut position = session
        .run
        .entity_position(stand.node)
        .ok_or("the group the prefab goes into is gone")?;
    for (source, kind) in written {
        let mut copy = session
            .run
            .doc
            .copy_entity(&prefab.document.entities[source]);
        let id = copy.id;
        brushes.extend(copy.brushes.iter().map(|brush| brush.id));
        let (Written::Point(parent) | Written::Solid(parent) | Written::Group(_, parent)) = kind;
        contained(&mut copy, parent);
        if let Written::Group(group, _) = kind {
            let (id, link) = &stand.inner[group];
            copy.edit().set_property(ID_KEY, &id.to_string());
            copy.edit().set_property(LINK_KEY, link);
        }
        position += 1;
        session.run.insert_entity(position, copy);
        let definitions = &session.opening.definitions;
        match kind {
            Written::Group(..) => session.run.transform_group(id, &stand.frame)?,
            Written::Point(_) | Written::Solid(_) => {
                let facing = session.run.turned_facing(id, &stand.frame, definitions)?;
                if matches!(kind, Written::Point(_)) {
                    session.run.carry_origin(id, &stand.frame, definitions)?;
                    land_point(session, id, named);
                }
                if let Some((key, value)) = facing {
                    session.run.set_key(id, &key, &value)?;
                }
            }
        }
    }
    for id in brushes {
        let size = |texture: &str| sizes.size(texture);
        session.run.transform_brush(id, &stand.frame, size)?;
        land_brush(session, id, named);
    }
    Ok(())
}

/// What an entity of the prefab becomes, with the `_tb_id` of the group
/// around it.
#[derive(Clone, Copy)]
enum Written {
    Point(u64),
    Solid(u64),
    /// Which of the prefab's groups it is.
    Group(usize, u64),
}

/// Put `entity` in the group `parent`, wherever the prefab held it.
fn contained(entity: &mut Entity, parent: u64) {
    let body = entity.edit();
    body.remove_property(LAYER_KEY);
    body.remove_property(GROUP_KEY);
    // TrenchBroom writes the protected keys last of all.
    let protected = body.remove_property(PROTECTED);
    body.set_property(GROUP_KEY, &parent.to_string());
    if let Some(keys) = protected {
        body.set_property(PROTECTED, &keys);
    }
}

fn land_point(session: &mut Session<'_>, id: NodeId, named: &str) {
    let entity = session.run.entity(id);
    let origin = entity.and_then(|entity| entity.property("origin"));
    if let Some(origin) = origin.and_then(parse_vector) {
        let hits = session.locks.point(origin);
        landed(session, named, hits, [origin]);
    }
}

fn land_brush(session: &mut Session<'_>, id: NodeId, named: &str) {
    if let Some(shape) = session.run.brush(id).and_then(shape_of) {
        let hits = session.locks.solid(&shape);
        landed(session, named, hits, shape.vertices());
    }
}

/// The tests on a place something of the instance lands: the locked regions
/// there, and the farthest coordinate the tool reads. Each says so once.
fn landed(
    session: &mut Session<'_>,
    named: &str,
    hits: Vec<Hit>,
    points: impl IntoIterator<Item = DVec3>,
) {
    let mut problems = Vec::new();
    let past = |point: DVec3| point.abs().max_element() > MAX_COORDINATE;
    if points.into_iter().any(past) {
        problems.push(format!(
            "{named} would land past {MAX_COORDINATE}, the farthest coordinate the tool reads a \
             solid at"
        ));
    }
    for hit in hits {
        if session.common.force_lock {
            let note = format!("{named}: written into {hit} (--force-lock)");
            if !session.notes.notes.contains(&note) {
                session.notes.notes.push(note);
            }
        } else {
            problems.push(inside_lock(named, "would land into", &hit));
        }
    }
    problems.retain(|problem| !session.problems.contains(problem));
    session.problems.append(&mut problems);
}
