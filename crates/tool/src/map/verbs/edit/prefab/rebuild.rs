//! An instance emptied and filled again from its prefab, where it stands:
//! its own group, the groups inside and the values it keeps all stay.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

use super::super::Session;
use super::contents::{Ids, empty};
use super::instance::{self, Stand};
use crate::map::document::NodeId;
use crate::map::merge_brushes::linked::Motion;
use crate::map::prefab::{Contents, Keeps, Pairs};
use crate::map::view::{ObjectId, View};

type GiveIds<'r> = dyn FnMut(usize, Option<(u64, Option<&str>)>) -> Result<Ids, String> + 'r;

/// How one instance is rebuilt.
pub(super) struct Rebuild<'r> {
    /// Its group.
    pub(super) node: NodeId,
    /// Where the prefab's frame goes.
    pub(super) frame: Motion,
    pub(super) keeps: Keeps,
    /// What each thing of the prefab is in the instance, as the session read
    /// it.
    pub(super) pairs: &'r Pairs,
    /// The ids of a group of the prefab (view index), given the `_tb_id` and
    /// the link id its counterpart in the instance holds, if it has one.
    pub(super) ids: &'r mut GiveIds<'r>,
    /// As [`instance::fill`] takes it.
    pub(super) named: Option<&'r str>,
}

pub(super) fn rebuild(
    session: &mut Session<'_>,
    prefab: &View<'_>,
    how: Rebuild<'_>,
) -> Result<(), String> {
    let gone = || "the instance to rebuild is gone".to_string();
    let now = View::of(&session.run.doc);
    let Some(ObjectId::Group(group)) = now.object_at(how.node) else {
        return Err(gone());
    };
    // Another rebuild of the run may have changed what it holds since.
    let nodes = Contents {
        view: &now,
        group: Some(group),
    }
    .nodes();
    let view = &session.index.view;
    let Some(ObjectId::Group(group)) = view.object_at(how.node) else {
        return Err(gone());
    };
    let source = Contents {
        view: prefab,
        group: None,
    };
    let held = Contents {
        view,
        group: Some(group),
    };
    let kept = how.pairs.kept(&source, &held);
    let mut inner = HashMap::new();
    for own in 0..prefab.groups.len() {
        let stood = how.pairs.groups.get(&own).map(|&held| {
            let held = &view.groups[held];
            let link = held.link_id.as_deref().filter(|link| !link.is_empty());
            (held.id, link)
        });
        inner.insert(own, (how.ids)(own, stood)?);
    }
    let id = view.groups[group].id;
    empty(&mut session.run, nodes)?;
    let stand = Stand {
        node: how.node,
        id,
        frame: how.frame,
        inner: &inner,
        kept: &kept,
        keeps: how.keeps,
    };
    instance::fill(session, prefab, &stand, how.named)
}
