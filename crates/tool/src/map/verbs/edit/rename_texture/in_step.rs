//! What keeps prefab instances in step with a texture's rename, over a whole
//! run: the versions in their names, the prefab files written before the
//! maps, and the refusal where a prefab would keep the old name.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use super::super::Session;
use crate::map::index::descriptor::shell_word;
use crate::map::prefab::{
    Behind, Library, Reason, Rename, Renamed, holds_instance, prefab_of_file, shown,
};
use crate::map::save::batch::Batch;
use crate::map::verbs::args::Args;
use crate::map::verbs::walk::MapId;
use crate::map::view::containers::TB_NAME_KEY;
use crate::map::view::{ObjectId, View};

/// The prefabs of a run, gathered map by map.
pub(super) struct InStep<'r> {
    rename: Rename<'r>,
    /// What the run reads, however each was spelled.
    run: HashSet<MapId>,
    /// The files of the prefabs whose instances the run read.
    prefabs: HashSet<MapId>,
    /// By file, each prefab that keeps the old name, under the first map
    /// with an instance the run would rename in, by position.
    behind: BTreeMap<PathBuf, (usize, String)>,
    /// By file, why each such prefab does not read, under the same map.
    unread: BTreeMap<PathBuf, (usize, String)>,
    /// Whether a name took a version made by the old texture's size, for want
    /// of the new one's file.
    lent_size: bool,
}

impl<'r> InStep<'r> {
    pub(super) fn new(old: &'r str, new: &'r str, maps: &[String]) -> Self {
        let run = maps.iter().map(|map| MapId::of(Path::new(map)));
        Self {
            rename: Rename { old, new },
            run: run.collect(),
            prefabs: HashSet::new(),
            behind: BTreeMap::new(),
            unread: BTreeMap::new(),
            lent_size: false,
        }
    }

    /// Name the instances of the map at position `at` for what they came
    /// from, once `session` has renamed its faces. Gives how many took
    /// another name.
    pub(super) fn keep(&mut self, at: usize, session: &mut Session<'_>) -> usize {
        let view = &session.index.view;
        if !holds_instance(view) {
            return 0;
        }
        let opening = session.opening;
        let library = Library::of_map(Path::new(&opening.input.typed));
        let followed = self.rename.followed(
            &Renamed {
                before: view,
                after: &View::of(&session.run.doc),
                library: &library,
                definitions: &opening.definitions,
                sizes: opening.sizes(),
            },
            &|path| self.run.contains(&MapId::of(path)),
        );
        let ids = followed.prefabs.iter().map(|path| MapId::of(path));
        self.prefabs.extend(ids);
        for behind in followed.behind {
            let instances = instances(session, &behind);
            let first = || (at, instances);
            self.behind.entry(behind.path).or_insert_with(first);
        }
        for unread in followed.unread {
            self.unread.entry(unread.path).or_insert((at, unread.why));
        }
        let count = followed.names.len();
        self.lent_size |= count > 0 && followed.lends_size;
        for (group, name) in followed.names {
            let object = ObjectId::Group(group);
            session.lock(object);
            let node = session.index.view.node_of(object);
            let node = node.expect("a group is an entity");
            if let Err(reason) = session.run.set_key(node, TB_NAME_KEY, &name) {
                let problem = format!("{}: {reason}", session.describe(object));
                session.problems.push(problem);
            }
        }
        count
    }

    /// Put each prefab's file before the maps, so that a run a write stops
    /// leaves instances behind their prefab, where `update-prefabs` finishes
    /// the rename. The other way round it would undo it.
    pub(super) fn put_prefabs_first(&self, batch: &mut Batch) {
        let is_prefab = |name: &str| {
            let path = Path::new(name);
            let real = std::fs::canonicalize(path);
            self.prefabs.contains(&MapId::of(path))
                || prefab_of_file(path).is_some()
                || real.is_ok_and(|real| prefab_of_file(&real).is_some())
        };
        let files = batch.files().iter().enumerate();
        let first: Vec<usize> = files
            .filter(|(_, file)| is_prefab(&file.name))
            .map(|(at, _)| at)
            .collect();
        for at in first {
            batch.put_first(at);
        }
    }

    /// Why the run refuses, a prefab at a time, each with the position of a
    /// map.
    pub(super) fn problems(&self, args: &Args) -> Vec<(usize, String)> {
        let behind = self.behind.keys().map(|path| shown(path));
        let switches = ["--dry-run", "--force-lock"].into_iter();
        let switches = switches.filter(|switch| args.switch(switch));
        let words = args.positionals.iter().cloned().chain(behind);
        let words = words.chain(switches.map(str::to_string));
        let words: Vec<String> = words.map(|word| shell_word(&word).into_owned()).collect();
        let run = format!("rename-texture {}", words.join(" "));
        let behind = self.behind.iter().map(|(path, (at, instances))| {
            let reason = Reason::KeepsOldName {
                instances: instances.clone(),
                path: shell_word(&shown(path)).into_owned(),
                old: self.rename.old.to_string(),
                run: run.clone(),
            };
            (*at, reason.to_string())
        });
        let unread = self.unread.iter().map(|(path, (at, why))| {
            let path = shell_word(&shown(path)).into_owned();
            let why = why.clone();
            (*at, Reason::UnreadPrefab { path, why }.to_string())
        });
        behind.chain(unread).collect()
    }

    /// What the versions count on, where the new texture has no file yet.
    pub(super) fn warning(&self) -> Option<String> {
        let Rename { old, new } = self.rename;
        self.lent_size.then(|| {
            format!(
                "`{new}` has no file here yet, so the versions in the names of prefab instances \
                 take it to be the size of `{old}`; until a file of that size is there, an \
                 instance may read as edited, so put the file in place before `check` or \
                 `update-prefabs`"
            )
        })
    }
}

/// The instances of one prefab the run would rename in, as a message starts.
fn instances(session: &Session<'_>, behind: &Behind) -> String {
    let first = session.describe(ObjectId::Group(behind.groups[0]));
    let prefab = &behind.prefab;
    match behind.groups.len() {
        1 => format!("{first} is an instance of `{prefab}`"),
        count => format!("{first} and {} more are instances of `{prefab}`", count - 1),
    }
}
