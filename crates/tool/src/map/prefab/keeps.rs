//! Which of its own values an instance keeps when it is rebuilt.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use super::name::{InstanceName, Stamp};
use crate::map::view::View;

/// Which of its own values an entity keeps from the one it is rebuilt from:
/// one of its label, or of none.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum Keeps {
    /// Those for the keys it and the prefab both protect.
    Protected,
    /// Those for every key the prefab protects, a missing one too.
    Every,
}

impl Keeps {
    /// What an update keeps of the instance `group`. One a project's own hand
    /// made holds the project's values, marked or not; in one this tool made,
    /// a key with no mark holds the old prefab's. A copy whose own name does
    /// not say which it is, is what the others on its link are.
    pub(crate) fn of(view: &View<'_>, group: usize) -> Self {
        let own = &view.groups[group];
        let stamp = |name: &str| InstanceName::read(name).map(|name| name.stamp);
        let by_project = match stamp(&own.name) {
            Some(stamp) => stamp == Stamp::Project,
            None => {
                let link = own.link_id.as_deref().filter(|link| !link.is_empty());
                let mut others = view.groups.iter();
                link.is_some()
                    && others.any(|other| {
                        other.link_id.as_deref() == link
                            && stamp(&other.name) == Some(Stamp::Project)
                    })
            }
        };
        match by_project {
            true => Self::Every,
            false => Self::Protected,
        }
    }

    /// Whether a value for a key is kept, where the instance has it
    /// `protected` or not.
    pub(crate) fn takes(self, protected: bool) -> bool {
        self == Self::Every || protected
    }
}
