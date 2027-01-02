//! What a group of a map that may stand in no file holds: whether an instance
//! is as its name says, and whether two copies are alike.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use super::content::{Content, Reads};
use super::digest::matches_version;
use super::facing::Aims;
use super::name::InstanceName;
use super::same::same_beside;
use crate::map::document::Document;
use crate::map::view::View;

/// Whether `group` of `view` holds the version its name gives. `present` is
/// its prefab as saved, where there is one, by whose facings one that a turn
/// rounded is told.
pub(crate) fn is_as_named(
    view: &View<'_>,
    group: usize,
    present: Option<&Document>,
    reads: &Reads<'_>,
) -> bool {
    let name = InstanceName::read(&view.groups[group].name);
    let Some(version) = name.and_then(|name| name.stamp.version()) else {
        return false;
    };
    let Ok(instance) = Content::of_instance(view, group) else {
        return false;
    };
    let aims = present.map(|prefab| {
        let view = View::of(prefab);
        Aims::of(&Content::of_prefab(&view), reads)
    });
    matches_version(&instance, version, &aims.unwrap_or_default(), reads)
}

/// Whether two groups of `view` hold the same, each in its own place, but for
/// values they protect. `None` where the place of one does not read.
pub(crate) fn hold_alike(view: &View<'_>, a: usize, b: usize, reads: &Reads<'_>) -> Option<bool> {
    let of = |group| Content::of_instance(view, group).ok();
    Some(same_beside(&of(a)?, &of(b)?, reads))
}
