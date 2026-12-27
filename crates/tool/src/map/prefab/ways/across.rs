//! What a run over many maps knows of an instance that one map does not: how
//! many edited links its command would write, and one new prefab for all the
//! instances of a missing one.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::Here;
use super::stood::{Stood, holders};
use crate::map::document::Entity;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::content::{Content, stands_square};
use crate::map::prefab::name::named_in;
use crate::map::prefab::state::{InstanceLink, State};
use crate::map::prefab::values::Labelled;
use crate::map::prefab::{Library, Unusable};
use crate::map::verbs::walk::maps_under;

/// A prefab by its mod's root and its name.
type Of = (PathBuf, String);

/// Every map of a run, as its messages need them.
pub(crate) struct Across {
    /// The paths the run was given, as words of a command.
    paths: String,
    edited: HashMap<Of, usize>,
    anew: HashMap<Of, Anew>,
}

/// The instance the others of its prefab are placed from, once the run's
/// reader has made a prefab of it.
struct Anew {
    /// A name no prefab of the mod has, nor an instance.
    name: String,
    file: String,
    descriptor: String,
    stood: Stood,
    holders: Vec<Entity>,
}

impl Across {
    pub(crate) fn new(paths: &[String]) -> Self {
        let paths: Vec<_> = paths.iter().map(|path| shell_word(path)).collect();
        Self {
            paths: paths.join(" "),
            edited: HashMap::new(),
            anew: HashMap::new(),
        }
    }

    /// Take in a link of a map of the run, first to last.
    pub(crate) fn add(&mut self, link: &InstanceLink, here: &Here<'_>) {
        let of = of(link, here.library);
        if link.state == State::Edited && link.rebuilds() {
            *self.edited.entry(of).or_default() += 1;
        } else if matches!(link.present, Err(Unusable::Missing | Unusable::BadName))
            && !self.anew.contains_key(&of)
            && let Some(anew) = Anew::of(link, here, &self.names(&of.0))
        {
            self.anew.insert(of, anew);
        }
    }

    /// The names this gave in the mod at `root`.
    fn names(&self, root: &Path) -> Vec<String> {
        let given = self.anew.iter().filter(|((held, _), _)| held == root);
        given.map(|(_, anew)| anew.name.clone()).collect()
    }

    /// The command that drops the edit of `link`, and what else it drops.
    pub(super) fn dropping(&self, link: &InstanceLink, library: &Library) -> String {
        let prefab = shell_word(&link.prefab);
        let drops = format!("`update-prefabs {prefab} {} --overwrite`", self.paths);
        match self.edited.get(&of(link, library)) {
            None | Some(1) => format!("{drops} drops the edit, the only one of `{prefab}` there"),
            Some(count) => {
                format!("{drops} drops the edit of every edited link of `{prefab}` there, {count}")
            }
        }
    }

    /// How to put the instances of `link`, whose prefab has no file, on a new
    /// one with the run's others; `None` where no commands do.
    pub(super) fn anew(&self, link: &InstanceLink, here: &Here<'_>) -> Option<String> {
        let first = self.anew.get(&of(link, here.library))?;
        let Anew {
            name,
            file,
            descriptor,
            ..
        } = first;
        let (map, own) = (shell_word(here.file), shell_word(file));
        let copies = || link.copies.iter().map(|copy| copy.group);
        if file == here.file && copies().any(|group| here.named(group) == *descriptor) {
            let pivot = first.stood.pivot_text();
            return Some(format!(
                "`extract {own} {descriptor} --name {name} --pivot {pivot}` makes a prefab of \
                 this instance and its copies"
            ));
        }
        let mut steps = Vec::new();
        for group in copies() {
            if here.in_linked_room(group) {
                return None;
            }
            let stood = Stood::of(&here.index.view, group)?.beside(&first.stood);
            let at = stood.options()?;
            let prefab = Labelled::among(&first.holders);
            let values = Stood::values(
                Some(&stood),
                &here.index.view,
                group,
                &prefab,
                here.definitions,
            );
            steps.push(format!("`place {map} {name}{at}{values}`"));
            steps.push(format!("`remove {map} {}`", here.named(group)));
        }
        Some(format!(
            "once the `extract` named for {descriptor} in {own} has made prefab `{name}`, {} put \
             this one on it",
            steps.join(", then ")
        ))
    }
}

fn of(link: &InstanceLink, library: &Library) -> Of {
    (library.mod_root().to_path_buf(), link.prefab.clone())
}

impl Anew {
    /// `given` are the names its mod's others have.
    fn of(link: &InstanceLink, here: &Here<'_>, given: &[String]) -> Option<Self> {
        let view = &here.index.view;
        let mut copies = link.copies.iter().map(|copy| copy.group);
        // `extract` takes a group on the quarter turns, and copies of it that
        // are not scaled.
        let whole = |group: usize| Content::of_instance(view, group).is_ok();
        if !copies.clone().all(whole) {
            return None;
        }
        let first = copies.find(|&group| stands_square(view, group))?;
        let stood = Stood::of(view, first)?;
        Some(Self {
            name: free(&link.prefab, here.library, given),
            file: here.file.to_string(),
            descriptor: here.named(first),
            stood,
            holders: holders(view, first),
        })
    }
}

/// `prefab_2`, or the next number that neither a prefab file of the mod nor
/// an instance in one of its maps has, and is not among `given`.
fn free(prefab: &str, library: &Library, given: &[String]) -> String {
    let maps = maps_under(library.mod_root()).unwrap_or_default();
    let read = |map: &PathBuf| std::fs::read(map).unwrap_or_default();
    let held = maps.iter().flat_map(|map| {
        let text = read(map);
        named_in(&String::from_utf8_lossy(&text))
    });
    let held: Vec<String> = held.chain(library.names()).chain(given.to_vec()).collect();
    let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-');
    let stem: String = prefab
        .chars()
        .map(|c| if plain(c) { c } else { '_' })
        .collect();
    let mut names = (2..).map(|number| format!("{stem}_{number}"));
    let taken = |name: &String| held.contains(name) || is_file(&library.path(name));
    names.find(|name| !taken(name)).expect("numbers go on")
}

fn is_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}
