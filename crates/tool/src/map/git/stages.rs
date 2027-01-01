//! What git's index holds of a stopped merge: each path's versions, by the
//! stage git gives them.
//!
//! See: context/lib/build_pipeline.md §Existing maps and merging

use std::collections::BTreeMap;

/// The blobs git holds for one path it stopped over. A side without the file
/// has none, and so has a base neither side started from.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Stages {
    pub(super) base: Option<String>,
    pub(super) ours: Option<String>,
    pub(super) theirs: Option<String>,
}

/// Every path git is stopped over now.
pub(super) const UNMERGED: [&str; 4] = ["ls-files", "--unmerged", "-z", "--full-name"];

/// Every path whose stop a `git add` or `git rm` settled. Git keeps these
/// past the commit, until something rewrites the index.
pub(super) const SETTLED: [&str; 4] = ["ls-files", "--resolve-undo", "-z", "--full-name"];

/// Read what git prints for [`UNMERGED`] or [`SETTLED`]: one
/// `<mode> <blob> <stage>\t<path>` a version.
pub(super) fn read(printed: &[u8]) -> BTreeMap<String, Stages> {
    let mut held: BTreeMap<String, Stages> = BTreeMap::new();
    for entry in String::from_utf8_lossy(printed).split('\0') {
        let Some((about, path)) = entry.split_once('\t') else {
            continue;
        };
        let mut about = about.split(' ').skip(1).map(str::to_string);
        let (blob, stage) = (about.next(), about.next());
        let stages = held.entry(path.to_string()).or_default();
        match stage.as_deref() {
            Some("1") => stages.base = blob,
            Some("2") => stages.ours = blob,
            Some("3") => stages.theirs = blob,
            _ => {}
        }
    }
    held
}
