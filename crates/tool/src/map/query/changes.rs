//! `changes`: the working map against its version at a git revision, in the
//! repository that holds the map wherever the tool runs from, grouped by
//! region.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::diff::report::{Entry, Report};
use crate::map::index::Index;
use crate::map::view::ObjectId;

/// The map's version at a revision, as `git` read it.
pub(crate) enum Committed {
    /// The file's text at the revision.
    Text(String),
    /// The revision holds no file at the map's path.
    Absent,
}

/// Variables `git rev-parse --local-env-vars` lists: each one redirects which
/// repository, object store, index or config git reads. A hook or wrapper can
/// set them, so `git` clears all of them and finds the repository from the
/// map's own folder.
const GIT_LOCAL_ENV_VARS: [&str; 15] = [
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

/// `git` run against the repository holding `directory`, with the caller's
/// repository variables cleared so they cannot point it elsewhere.
fn git(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command.arg("-C").arg(directory);
    for name in GIT_LOCAL_ENV_VARS {
        command.env_remove(name);
    }
    command
}

/// Read `map` as it stood at `revision`. Errors name what is wrong: the
/// map is outside a work tree, or the revision does not resolve.
pub(crate) fn committed(map: &Path, revision: &str) -> Result<Committed, String> {
    if revision.is_empty() || revision.starts_with('-') {
        return Err(format!("`{revision}` is not a revision"));
    }
    let real = std::fs::canonicalize(map).map_err(|error| error.to_string())?;
    let folder = real.parent().unwrap_or(Path::new("/")).to_path_buf();
    let top = git(&folder)
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !top.status.success() {
        return Err("the map is not inside a git work tree".to_string());
    }
    let root = PathBuf::from(String::from_utf8_lossy(&top.stdout).trim_end_matches(['\n', '\r']));
    let root = std::fs::canonicalize(&root).unwrap_or(root);
    let relative = real
        .strip_prefix(&root)
        .map_err(|_| "the map is not inside its git work tree".to_string())?;
    // `<rev>:<path>` reads the path from the repository root; `/` on every
    // platform.
    let relative: Vec<String> = relative
        .components()
        .map(|part| part.as_os_str().to_string_lossy().into_owned())
        .collect();
    let object = format!("{revision}:{}", relative.join("/"));
    let verified = git(&root)
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{revision}^{{commit}}"))
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !verified.status.success() {
        return Err(format!(
            "`{revision}` is not a revision of the repository at {}",
            root.display()
        ));
    }
    let present = git(&root)
        .args(["cat-file", "-e", "--end-of-options"])
        .arg(&object)
        // Absence is a normal answer; git's own `fatal:` text is not ours to print.
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !present.success() {
        return Ok(Committed::Absent);
    }
    let blob = git(&root)
        .args(["cat-file", "blob", "--end-of-options"])
        .arg(&object)
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !blob.status.success() {
        return Err(format!(
            "git could not read {object}: {}",
            String::from_utf8_lossy(&blob.stderr).trim()
        ));
    }
    String::from_utf8(blob.stdout)
        .map(Committed::Text)
        .map_err(|_| format!("{object} is not UTF-8 text"))
}

/// Every object of a map, as `diff` would list them all added.
pub(crate) fn all_added(index: &Index<'_>) -> Vec<Entry> {
    let mut objects: Vec<ObjectId> = index
        .objects()
        .filter(|object| !matches!(object, ObjectId::Face(_) | ObjectId::Region(_)))
        .collect();
    objects.sort_by_key(|&object| index.file_order(object));
    objects
        .into_iter()
        .map(|object| Entry {
            old: None,
            new: Some(object),
            reports: Vec::new(),
        })
        .collect()
}

/// A region group: the region's descriptor, or `None` for objects in no
/// region.
pub(crate) type RegionKey = Option<String>;

fn regions(index: &Index<'_>, object: ObjectId) -> Vec<RegionKey> {
    let found: Vec<RegionKey> = index
        .meta
        .regions_of(&index.view, object)
        .into_iter()
        .map(|region| {
            Some(
                index
                    .descriptor(index.meta.regions[region].object)
                    .to_string(),
            )
        })
        .collect();
    if found.is_empty() { vec![None] } else { found }
}

/// The region groups an entry lists under: removed objects by the old
/// file's regions, others by the new file's, and a paired object with a
/// report whose regions changed under both.
pub(crate) fn groups_of(old: Option<&Index<'_>>, new: &Index<'_>, entry: &Entry) -> Vec<RegionKey> {
    match (entry.old, entry.new) {
        (Some(from), None) => old
            .map(|old| regions(old, from))
            .unwrap_or_else(|| vec![None]),
        (None, Some(to)) => regions(new, to),
        (Some(from), Some(to)) => {
            let after = regions(new, to);
            let before = old.map(|old| regions(old, from)).unwrap_or_default();
            let reports = entry
                .reports
                .iter()
                .any(|report| !matches!(report, Report::Readdressed));
            if !reports || before == after {
                return after;
            }
            let mut both = before;
            for key in after {
                if !both.contains(&key) {
                    both.push(key);
                }
            }
            both
        }
        (None, None) => vec![None],
    }
}

/// Entries grouped by region: named and unnamed regions in the order they
/// first appear, objects in no region last.
pub(crate) fn grouped(
    old: Option<&Index<'_>>,
    new: &Index<'_>,
    entries: &[Entry],
) -> Vec<(RegionKey, Vec<usize>)> {
    let mut groups: Vec<(RegionKey, Vec<usize>)> = Vec::new();
    for (at, entry) in entries.iter().enumerate() {
        for key in groups_of(old, new, entry) {
            match groups.iter_mut().find(|(held, _)| *held == key) {
                Some((_, members)) => members.push(at),
                None => groups.push((key, vec![at])),
            }
        }
    }
    groups.sort_by_key(|(key, _)| key.is_none());
    groups
}
