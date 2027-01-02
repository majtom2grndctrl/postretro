//! Copies of one link that a merge leaves unlike, as where one side edits the
//! link and the other adds a copy of what it held before, or changes what the
//! first then links. The next edit in
//! TrenchBroom would overwrite one with the other.
//!
//! See: context/lib/build_pipeline.md §Merge

use std::collections::BTreeMap;

use super::after::After;
use super::instance::Library;
use super::plan::Plan;
use super::subject::Who;
use crate::map::index::Index;
use crate::map::prefab::{InstanceName, hold_alike};
use crate::map::view::ObjectId;

/// The copies of each link that the result holds unlike, and no side did.
pub(super) fn unlike(after: &After<'_, '_>, plan: &Plan, library: &Library<'_>) -> Vec<Vec<usize>> {
    let subjects = after.subjects;
    let mut links: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for subject in 0..subjects.all.len() {
        if let Some(ObjectId::Group(group)) = after.object(subject)
            && let Some(link) = after.index.view.groups[group].link_id.as_deref()
        {
            links.entry(link).or_default().push(subject);
        }
    }
    let alike = |index: &Index<'_>, a: Option<ObjectId>, b: Option<ObjectId>| match (a, b) {
        (Some(ObjectId::Group(a)), Some(ObjectId::Group(b))) => {
            // An instance beside a copy that no update would reach.
            let names = [a, b].map(|group| &index.view.groups[group].name);
            let is_instance = names.iter().any(|name| InstanceName::read(name).is_some());
            if is_instance && names[0] != names[1] {
                return Some(false);
            }
            library.read(|reads| hold_alike(&index.view, a, b, reads))
        }
        _ => None,
    };
    let mut found = Vec::new();
    for copies in links.into_values().filter(|copies| copies.len() > 1) {
        // What one side alone touched is as that side had it.
        let touched = |who: Who| !plan.changed_of(subjects, who, &copies).is_empty();
        if !Who::BOTH.into_iter().all(touched) {
            continue;
        }
        let first = copies[0];
        let parts = copies[1..].iter().any(|&copy| {
            let now = alike(after.index, after.object(first), after.object(copy));
            now == Some(false)
                && Who::BOTH.into_iter().all(|who| {
                    let held = |subject: usize| subjects.all[subject].of(who);
                    alike(subjects.side(who).file, held(first), held(copy)) != Some(false)
                })
        });
        if parts {
            found.push(copies);
        }
    }
    found
}
