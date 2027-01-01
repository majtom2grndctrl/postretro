//! The one writer of an instance's contents: a prefab's brushes, entities
//! and groups, carried to where the instance stands.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

use glam::DVec3;

use super::super::Session;
use super::super::group_ids::GroupIds;
use super::super::rigid::warn_of_unsized;
use super::super::session::inside_lock;
use super::contents::{self, Contents, Goes, Ids, Kept, Wrote, give};
use crate::map::document::{Entity, Face, NodeId};
use crate::map::edit::Transaction;
use crate::map::edit::lock::{Hit, shape_of};
use crate::map::edit::ops::parse_vector;
use crate::map::geometry::MAX_COORDINATE;
use crate::map::merge::linked::Motion;
use crate::map::prefab::{InstanceName, LABEL, Stamp};
use crate::map::protected;
use crate::map::view::View;
use crate::map::view::containers::GROUP_KEY;

/// Which of its own values an entity keeps from the one it is rebuilt from:
/// one of its label, or of none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Keeps {
    /// Those for the keys it and the prefab both protect.
    Protected,
    /// Those for every key the prefab protects, a missing one too.
    Every,
}

impl Keeps {
    /// What an update keeps of an instance with the group name `name`. One a
    /// project's own hand made holds the project's values, marked or not; in
    /// one this tool made, a key with no mark holds the old prefab's.
    pub(super) fn of(name: &str) -> Self {
        let stamp = InstanceName::read(name).map(|name| name.stamp);
        match stamp {
            Some(Stamp::Project) => Self::Every,
            _ => Self::Protected,
        }
    }
}

/// Where one instance stands and what its groups are known by.
pub(super) struct Stand<'s> {
    /// The instance's own group, in the working tree.
    pub(super) node: NodeId,
    pub(super) id: u64,
    /// The prefab's frame onto the map.
    pub(super) frame: Motion,
    /// The ids of the counterpart of each group of the prefab.
    pub(super) inner: &'s HashMap<usize, Ids>,
    pub(super) kept: &'s Kept,
    pub(super) keeps: Keeps,
}

/// Fresh ids for each group of `prefab`. Two linked to each other there take
/// a link each, since a copy of the instance would nest a shared one.
pub(super) fn fresh_ids(
    ids: &mut GroupIds<'_>,
    prefab: &View<'_>,
) -> Result<HashMap<usize, Ids>, String> {
    let groups = 0..prefab.groups.len();
    groups.map(|group| Ok((group, fresh(ids)?))).collect()
}

/// The ids of one new group inside an instance.
pub(super) fn fresh(ids: &mut GroupIds<'_>) -> Result<Ids, String> {
    Ok((ids.next("group inside a prefab instance")?, ids.link()))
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
/// `named` is the instance as a refusal names it, where its content is new
/// there: `None` for a copy that stood there with the same.
pub(super) fn fill(
    session: &mut Session<'_>,
    prefab: &View<'_>,
    stand: &Stand<'_>,
    named: Option<&str>,
) -> Result<(), String> {
    let sizes = session.opening.sizes();
    if !stand.frame.is_still() {
        let brushes = prefab.document.entities.iter().flat_map(|e| &e.brushes);
        let faces: Vec<&Face> = brushes.flat_map(|brush| &brush.faces).collect();
        warn_of_unsized(session, sizes, &faces);
    }
    let after = session
        .run
        .entity_position(stand.node)
        .ok_or("the group the prefab goes into is gone")?;
    let own = |run: &mut Transaction<'_>, id: NodeId, _: &Entity, kept: Option<&Entity>| match kept
    {
        Some(kept) => own_values(run, id, kept, stand.keeps),
        None => Ok(()),
    };
    let goes = Goes {
        motion: stand.frame,
        ids: stand.inner,
        kept: stand.kept,
        home: &|_| stand.node,
        around: &|_| Some((GROUP_KEY, stand.id)),
        after,
        rank: &|_| None,
        own: &own,
        alike: false,
    };
    let contents = Contents {
        view: prefab,
        group: None,
    };
    let definitions = &session.opening.definitions;
    let wrote = contents::write(&mut session.run, &contents, &goes, sizes, definitions)?;
    if let Some(named) = named {
        for wrote in wrote {
            match wrote {
                Wrote::Point(id) => land_point(session, id, named),
                Wrote::Brush(id) => land_brush(session, id, named),
            }
        }
    }
    Ok(())
}

/// Give entity `id` the values of `kept` that it `keeps`, unless a label says
/// that is another.
fn own_values(
    run: &mut Transaction<'_>,
    id: NodeId,
    kept: &Entity,
    keeps: Keeps,
) -> Result<(), String> {
    let label = run.entity(id).and_then(|entity| entity.property(LABEL));
    let stood = kept.property(LABEL).unwrap_or_default();
    if label.is_none() || !stood.trim().is_empty() && label != Some(stood) {
        return Ok(());
    }
    let own = protected::keys(kept);
    let mut keys = run.entity(id).map(protected::keys).unwrap_or_default();
    keys.retain(|key| keeps == Keeps::Every || own.contains(key));
    for key in keys {
        give(run, id, &key, kept.property(&key))?;
    }
    Ok(())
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
