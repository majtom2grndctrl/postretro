//! The `extract --adopt` that makes a prefab's missing file, for a message to
//! name: the same one for every instance of the prefab, so that a reader who
//! runs what each message says makes one file.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::path::Path;

use crate::map::document::{Document, Entity};
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::merge::linked::{Motion, parse_placement};
use crate::map::prefab::content::{Misplaced, protected_keys, stands_square};
use crate::map::prefab::holders::Holders;
use crate::map::prefab::library::{Library, prefab_of_file, shown};
use crate::map::prefab::name::InstanceName;
use crate::map::prefab::refused::{LABEL, refused_in};
use crate::map::prefab::state::{found, instances};
use crate::map::prefab::values::protecting;
use crate::map::view::{ObjectId, View};

/// The instance to make the file from, and what has to go before.
#[derive(Debug, Clone)]
pub(crate) struct Adopt {
    /// The map and the group, as words of a command.
    map: String,
    group: String,
    /// What no prefab may hold, each with the command that mends it.
    first: Vec<String>,
}

impl Adopt {
    /// From an instance of `prefab` in the map `file`, or, where none there
    /// will do, in the first other map of the mod that has one.
    pub(crate) fn of(
        index: &Index<'_>,
        file: &str,
        library: &Library,
        prefab: &str,
    ) -> Option<Self> {
        Self::within(index, file, prefab).or_else(|| Self::in_mod(library, prefab))
    }

    /// From an instance of `prefab` in any map of the mod.
    pub(crate) fn in_mod(library: &Library, prefab: &str) -> Option<Self> {
        let holders = Holders::of(library).ok()?;
        holders.paths(prefab).find_map(|map| {
            let document = Document::parse(std::fs::read_to_string(map).ok()?).ok()?;
            Self::within(&Index::build(&document), &shown(map), prefab)
        })
    }

    /// From an instance of `prefab` in the map `file`, the best of those
    /// `extract` takes.
    fn within(index: &Index<'_>, file: &str, prefab: &str) -> Option<Self> {
        if prefab_of_file(Path::new(file)).is_some() {
            return None;
        }
        let view = &index.view;
        let instances = instances(view);
        let protecting = protecting(view);
        let named = |group: usize| {
            let name = InstanceName::read(&view.groups[group].name);
            name.is_some_and(|name| name.prefab == prefab)
        };
        let fits = |group: usize| {
            let alone = instance_around(view, &instances, group).is_none();
            named(group) && alone && stands_square(view, group)
        };
        let mut fit = Vec::new();
        for link in found(view) {
            let groups = link.groups;
            if !groups.iter().all(|&group| place(view, group).is_ok()) {
                continue;
            }
            let apart = !groups.iter().all(|&group| named(group));
            for group in groups.into_iter().filter(|&group| fits(group)) {
                let held = protecting.get(&group).map_or(&[][..], Vec::as_slice);
                let keys: usize = held.iter().map(|held| protected_keys(held).len()).sum();
                let no_label = |held: &&&Entity| {
                    let label = held.property(LABEL).unwrap_or_default();
                    label.trim().is_empty()
                };
                let bare = held.iter().filter(no_label).count();
                // A copy under another name has to be unlinked first. What
                // the instance does not protect is no parameter of the
                // prefab, so the one that protects most comes next.
                fit.push((apart, Reverse(keys), bare, group));
            }
        }
        fit.sort_unstable();
        fit.into_iter().find_map(|(.., group)| {
            let refused = refused_in(index, file, group);
            // Only the author can take a locked region out.
            let regions = &index.meta.regions;
            let is_region = |object| regions.iter().any(|region| region.object == object);
            let mut objects = refused.iter().flat_map(|held| &held.objects);
            if objects.any(|&object| is_region(object)) {
                return None;
            }
            let named = index.shell_descriptor(ObjectId::Group(group));
            Some(Self {
                map: shell_word(file).into_owned(),
                group: named.into_owned(),
                first: refused.into_iter().map(|held| held.message).collect(),
            })
        })
    }

    /// Whether it makes the file from `group` of the map `map`, both as words
    /// of a command.
    pub(super) fn is_from(&self, map: &str, group: &str) -> bool {
        self.map == map && self.group == group
    }

    /// The command, after what has to go before it; `makes` ends the sentence.
    pub(crate) fn says(&self, makes: &str) -> String {
        let Self { map, group, first } = self;
        let command = format!("`extract {map} {group} --adopt` {makes}");
        match first.is_empty() {
            true => command,
            false => format!("{}; then {command}", first.join("; ")),
        }
    }
}

/// The instance, one of `instances`, around `group`: the nearest.
pub(crate) fn instance_around(
    view: &View<'_>,
    instances: &BTreeSet<usize>,
    group: usize,
) -> Option<usize> {
    let mut around = view.enclosing_groups(ObjectId::Group(group));
    around.find(|around| instances.contains(around))
}

/// Why nothing can be rebuilt where `group` says it stands, if so.
pub(crate) fn place(view: &View<'_>, group: usize) -> Result<(), Misplaced> {
    let entity = &view.document.entities[view.groups[group].source];
    let Some(text) = entity.property("_tb_transformation") else {
        return Ok(());
    };
    let placed = parse_placement(text).ok_or(Misplaced::Unread)?;
    Motion::placed(&placed).ok_or(Misplaced::Scaled).map(drop)
}
