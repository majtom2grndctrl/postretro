// The map's teleport destinations: teleporters, ghost links and seams name them.
// See: context/lib/build_pipeline.md §Map groups

use anyhow::{Result, bail};

use crate::name_scope::{GroupId, GroupTree, Lookup, NameTable};

/// A resolved `teleport_destination`.
pub(super) struct Destination {
    pub(super) origin: [f32; 3],
    pub(super) yaw: f32,
    pub(super) group: Option<GroupId>,
    /// How a diagnostic points at the entity in the source map.
    pub(super) source_label: String,
}

/// Complete once every entity is read, so a reference may come first in the map.
#[derive(Default)]
pub(super) struct Destinations {
    all: Vec<Destination>,
    names: NameTable,
}

/// The entity that names a destination: its diagnostic label, and the group its
/// lookups start in.
#[derive(Clone, Copy)]
pub(super) struct Referrer<'a> {
    pub(super) entity: &'a str,
    pub(super) group: Option<GroupId>,
}

impl Destinations {
    pub(super) fn insert(&mut self, groups: &GroupTree, name: &str, destination: Destination) {
        self.names
            .insert(groups, name, destination.group, self.all.len());
        self.all.push(destination);
    }

    /// The destination `target` means. It may sit in another copy of the
    /// referrer's group: joining two copies is what a teleporter is for.
    pub(super) fn target(
        &self,
        groups: &GroupTree,
        from: Referrer,
        name: &str,
    ) -> Result<&Destination> {
        self.closest(groups, from, "target", name)
    }

    /// The destination `landmark` means. It marks a spot in the referrer's own
    /// copy, so one found in another copy is a spot its own copy lost, and
    /// would put the player down in the wrong place.
    pub(super) fn landmark(
        &self,
        groups: &GroupTree,
        from: Referrer,
        name: &str,
    ) -> Result<&Destination> {
        let landmark = self.closest(groups, from, "landmark", name)?;
        if let Some((own, other)) = groups.copies_between(from.group, landmark.group) {
            bail!(
                "{} landmark `{name}` is not in its own copy, {}; the closest one, {}, is in another copy, {}",
                from.entity,
                groups.label(own),
                landmark.source_label,
                groups.label(other)
            );
        }
        Ok(landmark)
    }

    fn closest(
        &self,
        groups: &GroupTree,
        from: Referrer,
        key: &str,
        name: &str,
    ) -> Result<&Destination> {
        match self.names.closest(groups, from.group, name) {
            Lookup::Found(index) => Ok(&self.all[index]),
            Lookup::Missing => bail!("{} unknown {key} `{name}`", from.entity),
            Lookup::Ambiguous(matches) => {
                let matches: Vec<String> = matches
                    .iter()
                    .map(|&index| {
                        let destination = &self.all[index];
                        format!(
                            "{} {}",
                            destination.source_label,
                            groups.describe(destination.group)
                        )
                    })
                    .collect();
                bail!(
                    "{} {key} `{name}` is ambiguous; these are equally close: {}",
                    from.entity,
                    matches.join("; ")
                )
            }
        }
    }
}
