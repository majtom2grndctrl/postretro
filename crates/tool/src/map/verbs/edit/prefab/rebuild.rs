//! An instance emptied and filled again from its prefab, where it stands:
//! its own group, the groups inside and the values it keeps all stay.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;

use glam::DVec3;

use super::super::Session;
use super::contents::{Contents, Ids, empty};
use super::doubts::{self, Doubt};
use super::instance::{self, Keeps, Stand};
use super::pairs::{Pairs, Side};
use crate::map::document::NodeId;
use crate::map::merge::linked::Motion;
use crate::map::view::{ObjectId, View};

type GiveIds<'r> = dyn FnMut(usize, Option<(u64, Option<&str>)>) -> Result<Ids, String> + 'r;

/// How one instance is rebuilt.
pub(super) struct Rebuild<'r> {
    /// Its group.
    pub(super) node: NodeId,
    /// Where the prefab's frame goes.
    pub(super) frame: Motion,
    pub(super) keeps: Keeps,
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
    let view = View::of(&session.run.doc);
    let Some(ObjectId::Group(group)) = view.object_at(how.node) else {
        return Err("the instance to rebuild is gone".to_string());
    };
    let source = Contents {
        view: prefab,
        group: None,
    };
    let held = Contents {
        view: &view,
        group: Some(group),
    };
    let pairs = pairs(&view, prefab, group, &how.frame);
    let kept = pairs.kept(&source, &held);
    let mut inner = HashMap::new();
    for own in 0..prefab.groups.len() {
        let stood = pairs.groups.get(&own).map(|&held| {
            let held = &view.groups[held];
            let link = held.link_id.as_deref().filter(|link| !link.is_empty());
            (held.id, link)
        });
        inner.insert(own, (how.ids)(own, stood)?);
    }
    let id = view.groups[group].id;
    let nodes = held.nodes();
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

/// The group of instance `group` that stands for each group of `prefab`, whose
/// frame goes to `frame`: the one a [`rebuild`] leaves it as.
pub(super) fn counterparts(
    view: &View<'_>,
    prefab: &View<'_>,
    group: usize,
    frame: &Motion,
) -> HashMap<usize, usize> {
    pairs(view, prefab, group, frame).groups
}

/// What a [`rebuild`] of instance `group` would have to guess.
pub(super) fn doubts(
    view: &View<'_>,
    prefab: &View<'_>,
    group: usize,
    frame: &Motion,
) -> Vec<Doubt> {
    let keeps = Keeps::of(&view.groups[group].name);
    doubts::doubts(&pairs(view, prefab, group, frame), prefab, view, keeps)
}

fn pairs(view: &View<'_>, prefab: &View<'_>, group: usize, frame: &Motion) -> Pairs {
    let ours = Side {
        contents: Contents {
            view: prefab,
            group: None,
        },
        back: Motion::shift(DVec3::ZERO),
    };
    let theirs = Side {
        contents: Contents {
            view,
            group: Some(group),
        },
        back: frame.inverse(),
    };
    Pairs::of(&ours, &theirs)
}
