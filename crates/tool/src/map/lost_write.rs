//! The lost-write record: what a map's last tool write changed, kept in the
//! user cache so a later run can report an editor save or a revert that
//! dropped it. Advisory throughout: a failure loses only the warning.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

mod compare;

use std::ffi::OsString;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use compare::count_in;

use super::document::Document;
use super::index::descriptor::shell_word;

/// Names the cache root in place of the user cache. The built binary honours
/// it: process tests and measurements point it at a temporary folder.
/// In-process unit tests never write a record (`cache_root` is `None` under
/// `cfg(test)`).
#[cfg_attr(test, allow(dead_code))]
const CACHE_ENV: &str = "POSTRETRO_MAP_CACHE_DIR";

/// The folder under the cache root that holds one record per map.
const RECORDS: &str = "map-writes";

/// A record in any other format reads as no record.
const VERSION: u32 = 1;

/// The tool's cache root: `POSTRETRO_MAP_CACHE_DIR` when set, else
/// `postretro/` in the user cache directory. `BaseDirs`, never the engine's
/// `ProjectDirs`: that identity is the game's (`startup/app_dirs.rs`).
/// Under test, never the user's cache: a test names its own root.
pub(crate) fn cache_root() -> Option<PathBuf> {
    #[cfg(test)]
    return None;
    #[cfg(not(test))]
    cache_root_from(std::env::var_os(CACHE_ENV))
}

pub(super) fn cache_root_from(over: Option<OsString>) -> Option<PathBuf> {
    match over {
        Some(root) if !root.is_empty() => Some(PathBuf::from(root)),
        _ => Some(directories::BaseDirs::new()?.cache_dir().join("postretro")),
    }
}

/// What one write changed, as the transaction reports it.
#[derive(Debug, Clone)]
pub(crate) struct WrittenObject {
    pub(crate) change: Change,
    /// The descriptor the write's report printed: the new one, or the old
    /// one for a removed object.
    pub(crate) descriptor: String,
    /// The object after the write, or before it for a removed object.
    pub(crate) object: ObjectText,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Change {
    Added,
    Changed,
    Removed,
}

impl Change {
    /// The word `diff` and `changes` print for it.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Change::Added => "added",
            Change::Changed => "changed",
            Change::Removed => "removed",
        }
    }
}

/// An object's content. Brush text is a brush as `Document::brush_text`
/// prints it, from its opening brace line through its closing one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ObjectText {
    /// An entity's keys, and its brushes when it owns any. An entity
    /// recorded with no brushes compares by its keys alone, whatever
    /// brushes the file gives it: record a key edit on a brush entity that
    /// way, so an author's later brush edit does not read as a lost write.
    Entity {
        keys: Vec<(String, String)>,
        brushes: Vec<String>,
    },
    /// One brush, with its owner entity's classname for the warning.
    Brush {
        owner_classname: String,
        text: String,
    },
    /// A group whose link alone changed: its `_tb_id`, and the link id it
    /// held before. It compares by what it follows, never by the id it was
    /// given, and an author may still move or rename it.
    Link { group: u64, was: Option<String> },
}

/// The record file: one per map, the last write only.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Record {
    version: u32,
    /// The map's canonical path, which the file name hashes.
    map: String,
    /// blake3 of the whole file as written.
    written: String,
    objects: Vec<Stored>,
}

#[derive(Debug, Serialize, Deserialize)]
struct Stored {
    change: Change,
    descriptor: String,
    /// How many objects equal to this one the written file held. A removed
    /// object's equal twins stay, so presence alone cannot tell it came
    /// back; a count can.
    count: usize,
    object: ObjectText,
}

/// The recorded objects a file no longer holds as the write left them.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Loss {
    pub(crate) objects: Vec<LostObject>,
    /// Every recorded object is lost: the file looks checked out or
    /// reverted to before the write.
    pub(crate) reverted: bool,
}

/// What a map's record says of the map as it is now.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Standing {
    /// No write is on record, or none this tool can compare with.
    Unrecorded,
    /// Everything the last write changed is as it left it.
    Kept,
    Lost(Loss),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LostObject {
    pub(crate) change: Change,
    pub(crate) descriptor: String,
    /// A brush's owner classname; `None` for an entity.
    pub(crate) owner_classname: Option<String>,
}

/// Replace the record for `map` after a successful write. `written` is the
/// tree of the text written, the re-parsed result or the edited tree that
/// printed it: its print is hashed and its objects counted. Any failure
/// removes the old record, since it describes an earlier write this one may
/// have undone.
pub(crate) fn store(root: &Path, map: &Path, written: &Document, objects: Vec<WrittenObject>) {
    let Ok(canonical) = fs::canonicalize(map) else {
        return;
    };
    let path = record_path(root, &canonical);
    if try_store(&path, &canonical, written, objects).is_none() {
        let _ = fs::remove_file(&path);
    }
}

/// Drop `map`'s record, so that no run finds anything of its last write lost
/// again: a new file took the name, or the caller accepts the loss.
pub(crate) fn forget(root: &Path, map: &Path) -> std::io::Result<()> {
    fs::remove_file(record_path(root, &fs::canonicalize(map)?))
}

fn try_store(
    path: &Path,
    canonical: &Path,
    written: &Document,
    objects: Vec<WrittenObject>,
) -> Option<()> {
    let texts: Vec<&ObjectText> = objects.iter().map(|object| &object.object).collect();
    let counts = count_in(written, &texts)?;
    let record = Record {
        version: VERSION,
        map: canonical.to_string_lossy().into_owned(),
        written: hash(&written.print()),
        objects: objects
            .into_iter()
            .zip(counts)
            .map(|(object, count)| Stored {
                change: object.change,
                descriptor: object.descriptor,
                count,
                object: object.object,
            })
            .collect(),
    };
    let text = serde_json::to_string(&record).ok()?;
    replace(path, &text).ok()
}

/// Write beside the record and rename over it, so a reader sees the old
/// record or the new one, and a failed write leaves no stray file.
fn replace(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    let temporary = path.with_extension(format!("json.{}.tmp", std::process::id()));
    let written = fs::write(&temporary, text).and_then(|()| fs::rename(&temporary, path));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// What `map`'s record finds lost in `current`; `None` too where there is no
/// record.
pub(crate) fn lost(
    root: &Path,
    map: &Path,
    current: &Document,
    current_text: &str,
) -> Option<Loss> {
    match standing(root, map, current, current_text) {
        Standing::Lost(loss) => Some(loss),
        Standing::Kept | Standing::Unrecorded => None,
    }
}

/// How the last write to `map` stands in `current`. Lost is every recorded
/// object it no longer holds as the write left it: an added or changed
/// object with fewer equals than the write left, a removed one with more.
/// Objects compare by content, never by text or place, since an editor save
/// renumbers comments and may reorder entities and keys. Reads the record
/// and never changes it: the warning repeats until a write replaces the
/// record, or [`forget`] drops it.
pub(crate) fn standing(
    root: &Path,
    map: &Path,
    current: &Document,
    current_text: &str,
) -> Standing {
    let canonical = fs::canonicalize(map).ok();
    let Some(record) = canonical.and_then(|canonical| read(root, &canonical)) else {
        return Standing::Unrecorded;
    };
    if hash(current_text) == record.written {
        return Standing::Kept;
    }
    let texts: Vec<&ObjectText> = record.objects.iter().map(|stored| &stored.object).collect();
    let Some(found) = count_in(current, &texts) else {
        return Standing::Unrecorded;
    };
    let objects: Vec<LostObject> = record
        .objects
        .iter()
        .zip(found)
        .filter(|(stored, found)| match stored.change {
            Change::Added | Change::Changed => *found < stored.count,
            Change::Removed => *found > stored.count,
        })
        .map(|(stored, _)| LostObject {
            change: stored.change,
            descriptor: stored.descriptor.clone(),
            owner_classname: match &stored.object {
                ObjectText::Brush {
                    owner_classname, ..
                } => Some(owner_classname.clone()),
                ObjectText::Entity { .. } | ObjectText::Link { .. } => None,
            },
        })
        .collect();
    if objects.is_empty() {
        return Standing::Kept;
    }
    let reverted = objects.len() == record.objects.len();
    Standing::Lost(Loss { objects, reverted })
}

/// [`lost`] for the map as it is on disk now, read and parsed only when a
/// record for it exists and the text differs from what the write left.
pub(crate) fn lost_on_disk(root: &Path, map: &Path) -> Option<Loss> {
    let canonical = fs::canonicalize(map).ok()?;
    let record = read(root, &canonical)?;
    let text = fs::read_to_string(map).ok()?;
    if hash(&text) == record.written {
        return None;
    }
    let current = Document::parse(text.clone()).ok()?;
    lost(root, map, &current, &text)
}

impl Loss {
    /// Lines for stderr, each under the tool's prefix and the path as
    /// typed. Information, not an error.
    pub(crate) fn warning(&self, file: &str) -> String {
        let mut out = String::new();
        for message in self.messages(file) {
            let _ = writeln!(out, "postretro map: {file}: {message}");
        }
        out
    }

    /// The warning as `--json` lists it: what is lost, then the note on what
    /// to do about `file`, the path as typed; no prefix.
    pub(crate) fn messages(&self, file: &str) -> Vec<String> {
        vec![
            format!("warning: {}", self.changes()),
            format!(
                "note: this is information, not an error. Redo any change still wanted. If the \
                 file is as it should be, settle it with `postretro map accept {}`; this warning \
                 repeats on each run until then, or until the next postretro map write.",
                shell_word(file)
            ),
        ]
    }

    /// The headline, with one indented line per lost object.
    pub(crate) fn changes(&self) -> String {
        let mut lost = String::from(if self.reverted {
            "the last write by postretro map is missing or reverted; \
             the file looks saved or checked out from before it. Lost changes:"
        } else {
            "part of the last write by postretro map is missing or reverted; \
             an editor save of an older copy drops it. Lost changes:"
        });
        for object in &self.objects {
            let _ = write!(
                lost,
                "\n  {}: {}",
                object.change.word(),
                shell_word(&object.descriptor)
            );
            if let Some(owner) = &object.owner_classname {
                let _ = write!(lost, " in {owner}");
            }
        }
        lost
    }
}

fn hash(text: &str) -> String {
    blake3::hash(text.as_bytes()).to_hex().to_string()
}

fn record_path(root: &Path, canonical: &Path) -> PathBuf {
    let key = blake3::hash(canonical.as_os_str().as_encoded_bytes());
    root.join(RECORDS).join(format!("{}.json", key.to_hex()))
}

/// The record for `canonical`, or `None` when it is missing, unreadable,
/// another format, or another map's.
fn read(root: &Path, canonical: &Path) -> Option<Record> {
    let text = fs::read_to_string(record_path(root, canonical)).ok()?;
    let record: Record = serde_json::from_str(&text).ok()?;
    (record.version == VERSION && record.map == canonical.to_string_lossy()).then_some(record)
}
