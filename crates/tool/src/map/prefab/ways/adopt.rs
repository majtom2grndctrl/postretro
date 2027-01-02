//! The `extract --adopt` that makes a prefab's missing file, for a message to
//! name: the same one for every instance of the prefab, so that a reader who
//! runs what each message says makes one file.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::path::Path;
use std::rc::Rc;

use glam::DVec3;

use crate::map::document::{Document, Entity};
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::merge_brushes::linked::{Motion, parse_placement};
use crate::map::prefab::content::{Misplaced, protected_keys, stands_square};
use crate::map::prefab::holders::Holders;
use crate::map::prefab::library::{Library, prefab_of_file, shown};
use crate::map::prefab::name::InstanceName;
use crate::map::prefab::refused::{LABEL, refused_in};
use crate::map::prefab::state::{found, instances};
use crate::map::prefab::values::protecting;
use crate::map::prefab::{Side, Unprotected};
use crate::map::verbs::edit::Takes;
use crate::map::view::{ObjectId, View};

/// The instance to make the file from, and what has to go before.
#[derive(Debug, Clone)]
pub(crate) struct Adopt {
    /// The map and the group, as words of a command.
    map: String,
    group: String,
    /// What no prefab may hold, each with the command that mends it.
    first: Vec<String>,
    /// What an instance the file leaves edited would need, if any would.
    lacks: Option<String>,
}

impl Adopt {
    /// From an instance of `prefab` in the map `file`, or, where none there
    /// will do, in the first other map of the mod that has one.
    pub(crate) fn of(
        index: &Index<'_>,
        file: &str,
        library: &Library,
        definitions: &Rc<Definitions>,
        prefab: &str,
    ) -> Option<Self> {
        Self::within(index, file, definitions, prefab).or_else(|| {
            let holders = Holders::of(library).ok()?;
            Self::in_mod(&holders, definitions, prefab)
        })
    }

    /// From an instance of `prefab` in any map of the mod, which `holders` lists.
    pub(crate) fn in_mod(
        holders: &Holders,
        definitions: &Rc<Definitions>,
        prefab: &str,
    ) -> Option<Self> {
        holders.paths(prefab).find_map(|map| {
            let document = Document::parse(std::fs::read_to_string(map).ok()?).ok()?;
            Self::within(&Index::build(&document), &shown(map), definitions, prefab)
        })
    }

    /// From an instance of `prefab` in the map `file`, the best of those
    /// `extract` takes, or where it takes none as it stands, the best of those
    /// it names a way on for.
    fn within(
        index: &Index<'_>,
        file: &str,
        definitions: &Rc<Definitions>,
        prefab: &str,
    ) -> Option<Self> {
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
            if !groups.iter().all(|&group| placed(view, group).is_ok()) {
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
        let regions = &index.meta.regions;
        let is_region = |object| regions.iter().any(|region| region.object == object);
        // Only the author can take a locked region out.
        let mut fit = fit.into_iter().filter_map(|(.., group)| {
            let refused = refused_in(index, file, group);
            let mut objects = refused.iter().flat_map(|held| &held.objects);
            let whole = !objects.any(|&object| is_region(object));
            whole.then_some((group, refused))
        });
        // Each test may solve the faces of a whole link.
        let takes = Takes::new(index, file, definitions);
        let mut passed = None;
        let best = fit.find(|(group, _)| {
            let taken = takes.takes(*group);
            if !taken {
                passed.get_or_insert(*group);
            }
            taken
        });
        let (group, refused) = best.or_else(|| {
            let group = passed?;
            Some((group, refused_in(index, file, group)))
        })?;
        let named = index.shell_descriptor(ObjectId::Group(group));
        Some(Self {
            map: shell_word(file).into_owned(),
            group: named.into_owned(),
            first: refused.into_iter().map(|held| held.message).collect(),
            lacks: lacks(index, group, prefab),
        })
    }

    /// Whether it makes the file from `group` of the map `map`, both as words
    /// of a command.
    pub(super) fn is_from(&self, map: &str, group: &str) -> bool {
        self.map == map && self.group == group
    }

    /// The command, after what has to go before it; `makes` ends the sentence.
    pub(crate) fn says(&self, makes: &str) -> String {
        let Self {
            map, group, first, ..
        } = self;
        let lacks = self.lacks.as_deref().unwrap_or_default();
        let command = format!("`extract {map} {group} --adopt` {makes}{lacks}");
        match first.is_empty() {
            true => command,
            false => format!("{}; then {command}", first.join("; ")),
        }
    }
}

/// What to do before a prefab is made of the instance `group`, for the others
/// of its name in the map to keep what sets them apart from it.
fn lacks(index: &Index<'_>, group: usize, prefab: &str) -> Option<String> {
    let view = &index.view;
    let own = Side::instance(view, group, &placed(view, group).ok()?);
    let protects = |at: usize| protected_keys(view.entity(at));
    let link = view.groups[group].link_id.as_deref();
    let link = link.filter(|link| !link.is_empty());
    // A copy holds the same, but for what it protects itself.
    let copies = (0..view.groups.len())
        .filter(|&at| at == group || link.is_some() && view.groups[at].link_id.as_deref() == link);
    let keys = apart(&own, view, prefab, &copies.collect::<Vec<_>>(), &protects);
    if !keys.is_empty() {
        return Some(format!(
            " (others differ from it in {}: `protect` in it first what each is to have its own of)",
            keys.listed(index)
        ));
    }
    let bare = own.contents.entities().all(|at| protects(at).is_empty());
    bare.then(|| {
        " (it protects no key, so no instance could have a value of its own: `protect` in it \
         first what is to differ)"
            .to_string()
    })
}

/// The keys `own` does not protect, by `protects`, in which the instances of
/// `prefab` in `view` differ from it: all but the groups `but`.
pub(crate) fn apart(
    own: &Side<'_, '_>,
    view: &View<'_>,
    prefab: &str,
    but: &[usize],
    protects: &dyn Fn(usize) -> Vec<String>,
) -> Unprotected {
    let mut keys = Unprotected::default();
    for (group, held) in view.groups.iter().enumerate() {
        let name = InstanceName::read(&held.name);
        if but.contains(&group) || name.is_none_or(|name| name.prefab != prefab) {
            continue;
        }
        if let Ok(frame) = placed(view, group) {
            keys.add(own, &Side::instance(view, group, &frame), protects);
        }
    }
    keys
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

/// The prefab's frame onto the map, for an instance whose place reads and a
/// rebuild keeps.
pub(crate) fn placed(view: &View<'_>, group: usize) -> Result<Motion, Misplaced> {
    let entity = &view.document.entities[view.groups[group].source];
    let Some(text) = entity.property("_tb_transformation") else {
        return Ok(Motion::shift(DVec3::ZERO));
    };
    let placed = parse_placement(text).ok_or(Misplaced::Unread)?;
    let placed = Motion::placed(&placed).ok_or(Misplaced::Scaled)?;
    Ok(placed.tidy())
}
