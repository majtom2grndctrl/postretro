//! What a run over many maps knows of an instance that one map does not: how
//! many edited links its command would write, the one `extract --adopt` for a
//! prefab with no file, and one new prefab for all the instances of a name none
//! may have.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use super::Here;
use super::adopt::Adopt;
use super::given::Given;
use super::stood::Stood;
use crate::map::document::Document;
use crate::map::index::descriptor::shell_word;
use crate::map::merge_brushes::linked::Motion;
use crate::map::prefab::content::{Content, stands_square};
use crate::map::prefab::holders::Holders;
use crate::map::prefab::name::plain;
use crate::map::prefab::state::{InstanceLink, State};
use crate::map::prefab::{Library, Side, Unusable};
use crate::map::view::View;

/// A prefab by its mod's root, links on the way to it followed, and its name.
type Of = (PathBuf, String);

/// Every map of a run, as its messages need them.
pub(crate) struct Across {
    /// The paths the run was given, as words of a command.
    paths: String,
    /// By the prefab's name alone, which is all the command that drops them
    /// goes by: it reaches the like-named prefab of every mod of the run.
    edited: HashMap<String, usize>,
    /// `None` where no instance will do.
    adopts: HashMap<Of, Option<Adopt>>,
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
    /// Its map and its group there, which the prefab will hold as it stands.
    document: Document,
    group: usize,
}

impl Across {
    pub(crate) fn new(paths: &[String]) -> Self {
        let paths: Vec<_> = paths.iter().map(|path| shell_word(path)).collect();
        Self {
            paths: paths.join(" "),
            edited: HashMap::new(),
            adopts: HashMap::new(),
            anew: HashMap::new(),
        }
    }

    /// Take in a link of a map of the run, first to last.
    pub(crate) fn add(&mut self, link: &InstanceLink, here: &Here<'_>) {
        if link.state == State::Edited && link.rebuilds() {
            *self.edited.entry(link.prefab.clone()).or_default() += 1;
            return;
        }
        let of = of(link, here.library);
        match link.present {
            Err(Unusable::Missing) => {
                let adopt = || here.adopt(&link.prefab);
                self.adopts.entry(of).or_insert_with(adopt);
            }
            Err(Unusable::BadName) if !self.anew.contains_key(&of) => {
                let anew = Anew::of(link, here, &self.names(&of.0));
                self.anew.extend(anew.map(|anew| (of, anew)));
            }
            _ => {}
        }
    }

    /// The names this gave in the mod at `root`.
    fn names(&self, root: &Path) -> Vec<String> {
        let given = self.anew.iter().filter(|((held, _), _)| held == root);
        given.map(|(_, anew)| anew.name.clone()).collect()
    }

    /// The run again, for `prefab` alone.
    pub(super) fn update(&self, prefab: &str) -> String {
        format!("update-prefabs {} {}", shell_word(prefab), self.paths)
    }

    /// The command that drops the edit of `link`, and what else it drops.
    pub(super) fn dropping(&self, link: &InstanceLink) -> String {
        let prefab = &link.prefab;
        let drops = format!("`{} --overwrite`", self.update(prefab));
        match self.edited.get(prefab) {
            None | Some(1) => format!("{drops} drops the edit, the only one of `{prefab}` there"),
            Some(count) => {
                format!("{drops} drops the edit of every edited link of `{prefab}` there, {count}")
            }
        }
    }

    /// What makes the missing file of the prefab of `link`.
    pub(super) fn adopt(&self, link: &InstanceLink, here: &Here<'_>) -> Option<Adopt> {
        self.adopts.get(&of(link, here.library))?.clone()
    }

    /// How to put the instances of `link`, whose prefab can have no file under
    /// its name, on a new one with the run's others; `None` where no commands
    /// do.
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
        let (mut steps, mut left) = (Vec::new(), String::new());
        let made = View::of(&first.document);
        let prefab = Side::instance(&made, first.group, &Motion::shift(first.stood.pivot));
        for group in copies() {
            if here.in_linked_room(group) {
                return None;
            }
            let stood = Stood::of(&here.index.view, group)?.beside(&first.stood);
            let at = stood.options()?;
            let given = Given::of(here, group, &prefab, &stood.motion());
            steps.push(format!("`place {map} {name}{at}{}`", given.words));
            left += &given.left_out();
            steps.push(format!("`remove {map} {}`", here.named(group)));
        }
        Some(format!(
            "once the `extract` named for {descriptor} in {own} has made prefab `{name}`, {} put \
             this one on it{}",
            steps.join(", then "),
            left.trim_end_matches(',')
        ))
    }
}

fn of(link: &InstanceLink, library: &Library) -> Of {
    let root = library.mod_root();
    let real = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    (real, link.prefab.clone())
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
            name: free(&link.prefab, here.library, given)?,
            file: here.file.to_string(),
            descriptor: here.named(first),
            stood,
            document: view.document.clone(),
            group: first,
        })
    }
}

/// `prefab_2`, or the next number that neither a prefab file of the mod nor
/// an instance in one of its maps has, and is not among `given`; `None` where
/// a map does not read, which may hold any.
fn free(prefab: &str, library: &Library, given: &[String]) -> Option<String> {
    let holders = Holders::of(library).ok()?;
    if !holders.unread.is_empty() {
        return None;
    }
    let (held, files) = (holders.names(), library.names());
    let stem = plain(prefab);
    let mut names = (2..).map(|number| format!("{stem}_{number}"));
    names.find(|name| {
        let taken = held.contains(name.as_str()) || files.contains(name) || given.contains(name);
        !taken && !is_file(&library.path(name))
    })
}

fn is_file(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok()
}
