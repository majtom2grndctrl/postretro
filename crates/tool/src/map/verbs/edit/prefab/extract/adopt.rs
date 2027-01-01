//! `extract --adopt`: what it refuses that the other two do not, and what it
//! says of the file it made: where the pivot came to lie, and the run that
//! brings the other instances to it.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::path::Path;

use glam::DVec3;

use super::super::super::Session;
use super::super::twins::{Twin, ties};
use super::{Plan, refuse_place};
use crate::map::index::descriptor::shell_word;
use crate::map::index::number;
use crate::map::prefab::{
    Adopt, Here, Holders, InstanceName, Library, Misplaced, Reason, instance_links_with,
    is_allowed, place, prefab_of_file, shown, stands_square,
};
use crate::map::view::{ObjectId, View};

/// The prefab whose file is to be made from `group`, or why none is.
pub(super) fn adopted(
    session: &Session<'_>,
    group: usize,
    file: &Path,
    map: &str,
    library: &Library,
) -> Result<String, String> {
    let view = &session.index.view;
    let typed = session.opening.input.typed.as_str();
    let named = shell(session, group);
    let inside = match refuse_place(session, group, file, map) {
        Err(reason @ Reason::InsideInstance { .. }) => Some(reason.to_string()),
        placed => {
            placed.map_err(|reason| reason.to_string())?;
            None
        }
    };
    let Some(InstanceName { prefab, .. }) = InstanceName::read(&view.groups[group].name) else {
        let reason = Reason::NoInstance {
            group: named,
            lacks: "names no prefab to make the file of".to_string(),
            map: map.to_string(),
        };
        return Err(reason.to_string());
    };
    if !is_allowed(&prefab) {
        let definitions = &session.opening.definitions;
        let links = instance_links_with(&session.index, file, definitions, &|held| held == group);
        let here = Here::new(&session.index, typed, library, definitions);
        let says = links.first().and_then(|link| link.says(&here, None));
        let bad = || Reason::BadName { name: prefab }.to_string();
        return Err(says.unwrap_or_else(bad));
    }
    // A link that leads nowhere takes the name too.
    if std::fs::symlink_metadata(library.path(&prefab)).is_ok() {
        let reason = Reason::HasFile {
            path: shell_word(&library.shown(&prefab)).into_owned(),
            prefab,
            map: map.to_string(),
        };
        return Err(reason.to_string());
    }
    let why = match (&inside, place(view, group)) {
        (Some(_), _) => "is inside another prefab instance",
        (None, Err(Misplaced::Scaled)) => "is scaled or sheared",
        (None, Err(Misplaced::Unread)) => {
            "has a `_tb_transformation` that does not say where it stands"
        }
        (None, Ok(())) if !stands_square(view, group) => "is turned off the quarter turns",
        (None, Ok(())) => return Ok(prefab),
    };
    let way = match Adopt::of(&session.index, typed, library, &prefab) {
        Some(adopt) => adopt.says(&format!("makes it from another instance of `{prefab}`")),
        None if let Some(inside) = inside => return Err(inside),
        None if stands_square(view, group) => format!(
            "no other instance of `{prefab}` will do, and `extract {map} {named} --name <new \
             name> --pivot <x,y,z>` keeps what this one holds as another prefab"
        ),
        None => format!(
            "no other instance of `{prefab}` will do, and only the author can turn this one back, \
             in TrenchBroom"
        ),
    };
    let reason = Reason::Unadoptable {
        group: named,
        why: why.to_string(),
        way,
    };
    Err(reason.to_string())
}

/// Refuse copies that `prefab` cannot be rebuilt in, or that say they are of
/// another: the first of `twins` is the one the file is made from.
pub(super) fn refuse_copies(
    session: &Session<'_>,
    twins: &[Twin],
    prefab: &str,
    map: &str,
) -> Result<(), String> {
    let view = &session.index.view;
    let group = twins[0].group;
    let name = |twin: &&Twin| view.groups[twin.group].name.as_str();
    let apart = twins.iter().filter(|twin| {
        let named = InstanceName::read(name(twin));
        named.is_none_or(|named| named.prefab != prefab)
    });
    let names: Vec<String> = apart
        .map(|twin| format!("\"{}\" in {}", name(&twin), shell(session, twin.group)))
        .collect();
    if names.is_empty() {
        return Ok(());
    }
    let unlink = ties(session, group, twins).into_iter();
    let unlink: Vec<String> = unlink.map(|group| shell(session, group)).collect();
    let named = shell(session, group);
    let reason = Reason::NamedApart {
        prefab: prefab.to_string(),
        names: names.join(", "),
        unlink: format!("unlink {map} {}", unlink.join(" ")),
        extract: format!("extract {map} {named} --adopt"),
        group: named,
    };
    Err(reason.to_string())
}

fn shell(session: &Session<'_>, group: usize) -> String {
    let named = session.index.shell_descriptor(ObjectId::Group(group));
    named.into_owned()
}

impl Plan {
    /// Say where the pivot of the new prefab lies from what it holds, and
    /// what brings the prefab's other instances to it.
    pub(super) fn say_adopted(&self, session: &mut Session<'_>, file: &Path, library: &Library) {
        let view = &session.index.view;
        let group = self.twins[0].group;
        let named = session.describe(ObjectId::Group(group));
        let pivot = self.frames[0].translation;
        let lies = view.groups[group].bounds.map_or(String::new(), |bounds| {
            let apart = (bounds.min - pivot).max(pivot - bounds.max);
            let apart = apart.max(DVec3::ZERO).length();
            let spans = number::bounds(&bounds);
            match apart > 0.0 {
                true => format!(
                    ", {} units outside {named}, which spans {spans}",
                    number::coordinate(apart)
                ),
                false => format!(", within {named}, which spans {spans}"),
            }
        });
        let prefab = &self.prefab;
        let mut notes = vec![format!(
            "the pivot of prefab `{prefab}` is where the instance had it, at {} in the \
             map{lies}; `place` puts that point at its --at",
            number::point(pivot)
        )];
        notes.extend(self.rest(view, file, library).map(|(count, paths)| {
            let maps = if count == 1 {
                "1 map"
            } else {
                &format!("{count} maps")
            };
            format!(
                "`update-prefabs {prefab} {}` brings the other instances of `{prefab}` to it, in \
                 {maps}",
                shell_word(&paths)
            )
        }));
        session.notes.notes.extend(notes);
    }

    /// How many maps of the mod hold another instance of the prefab, and the
    /// path that reaches them all; `None` where none does.
    fn rest(&self, view: &View<'_>, file: &Path, library: &Library) -> Option<(usize, String)> {
        let is_other = |group: usize| {
            let name = InstanceName::read(&view.groups[group].name);
            name.is_some_and(|name| name.prefab == self.prefab)
                && !self.twins.iter().any(|twin| twin.group == group)
        };
        let here = (0..view.groups.len()).any(is_other);
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        let own = real(file);
        let holders = Holders::of(library).ok()?;
        let mut maps: Vec<&Path> = holders
            .paths(&self.prefab)
            .filter(|map| prefab_of_file(map).is_none())
            .filter(|map| here || real(map) != own)
            .collect();
        let first = maps.pop()?;
        if maps.is_empty() {
            return Some((1, shown(first)));
        }
        let all = |folder: &&Path| maps.iter().all(|map| map.starts_with(folder));
        let folder = first.ancestors().skip(1).find(all)?;
        let folder = shown(folder);
        let folder = if folder.is_empty() {
            ".".to_string()
        } else {
            folder
        };
        Some((maps.len() + 1, folder))
    }
}
