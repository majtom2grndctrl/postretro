//! `changes`: the working map against its version at a git revision, in the
//! repository that holds the map wherever the tool runs from, grouped by
//! region.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::path::Path;
use std::process::Stdio;

use super::diff::report::{Entry, Report};
use crate::map::git::Repository;
use crate::map::index::Index;
use crate::map::view::ObjectId;

/// The map's version at a revision, as `git` read it.
pub(crate) enum Committed {
    /// The file's text at the revision.
    Text(String),
    /// The revision holds no file at the map's path.
    Absent,
}

/// Read `map` as it stood at `revision`. Errors name what is wrong: the
/// map is outside a work tree, or the revision does not resolve.
pub(crate) fn committed(map: &Path, revision: &str) -> Result<Committed, String> {
    if revision.is_empty() || revision.starts_with('-') {
        return Err(format!("`{revision}` is not a revision"));
    }
    let real = std::fs::canonicalize(map).map_err(|error| error.to_string())?;
    let (repository, path) = Repository::holding(&real).map_err(|none| none.to_string())?;
    // `<rev>:<path>` reads the path from the top of the work tree.
    let object = format!("{revision}:{path}");
    let verified = repository
        .git()
        .args(["rev-parse", "--verify", "--quiet"])
        .arg(format!("{revision}^{{commit}}"))
        .output()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !verified.status.success() {
        return Err(format!(
            "`{revision}` is not a revision of the repository at {}",
            repository.root.display()
        ));
    }
    let present = repository
        .git()
        .args(["cat-file", "-e", "--end-of-options"])
        .arg(&object)
        // Absence is a normal answer; git's own `fatal:` text is not ours to print.
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("could not run git: {error}"))?;
    if !present.success() {
        return Ok(Committed::Absent);
    }
    let blob = repository
        .git()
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
