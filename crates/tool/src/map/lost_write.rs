//! The lost-write record: what a map's last tool write changed, kept in the
//! user cache so a later run can report an editor save or a revert that
//! dropped it. Advisory throughout: a failure loses only the warning.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt::Write;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::document::{Brush, Document, Face, SurfaceField};
use super::index::descriptor::shell_word;
use super::verbs::json::{Fields, Json};

/// Names the cache root in place of the user cache, for tests and the
/// guide's commands.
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

/// Every recorded object `current` no longer holds as the write left it:
/// an added or changed object with fewer equals than the write left, a
/// removed one with more. Objects compare by content, never by text or
/// place, since an editor save renumbers comments and may reorder entities
/// and keys. Reads the record and never changes it: the warning repeats
/// until a write replaces the record.
pub(crate) fn lost(
    root: &Path,
    map: &Path,
    current: &Document,
    current_text: &str,
) -> Option<Loss> {
    let canonical = fs::canonicalize(map).ok()?;
    let record = read(root, &canonical)?;
    if hash(current_text) == record.written {
        return None;
    }
    let texts: Vec<&ObjectText> = record.objects.iter().map(|stored| &stored.object).collect();
    let found = count_in(current, &texts)?;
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
                ObjectText::Entity { .. } => None,
            },
        })
        .collect();
    if objects.is_empty() {
        return None;
    }
    let reverted = objects.len() == record.objects.len();
    Some(Loss { objects, reverted })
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
        let prefix = format!("postretro map: {file}: ");
        let mut out = String::new();
        let headline = if self.reverted {
            "warning: the last write by postretro map is missing or reverted; \
             the file looks saved or checked out from before it. Lost changes:"
        } else {
            "warning: part of the last write by postretro map is missing or reverted; \
             an editor save of an older copy drops it. Lost changes:"
        };
        let _ = writeln!(out, "{prefix}{headline}");
        for object in &self.objects {
            let _ = write!(
                out,
                "  {}: {}",
                object.change.word(),
                shell_word(&object.descriptor)
            );
            if let Some(owner) = &object.owner_classname {
                let _ = write!(out, " in {owner}");
            }
            out.push('\n');
        }
        let _ = writeln!(
            out,
            "{prefix}note: this is information, not an error. Redo any change \
             still wanted; this warning repeats on each run until the next \
             postretro map write."
        );
        out
    }

    /// `{"reverted": …, "objects": [{"change", "descriptor", "owner"}]}`,
    /// change words and descriptors as `diff --json` prints them.
    pub(crate) fn json(&self) -> Json {
        let objects: Vec<Json> = self
            .objects
            .iter()
            .map(|object| {
                Fields::new()
                    .with("change", object.change.word())
                    .with("descriptor", Json::descriptor(&object.descriptor))
                    .with("owner", object.owner_classname.clone())
                    .build()
            })
            .collect();
        Fields::new()
            .with("reverted", self.reverted)
            .with("objects", objects)
            .build()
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

/// How many objects of `document` equal each of `objects`, or `None` when a
/// recorded brush does not parse.
fn count_in(document: &Document, objects: &[&ObjectText]) -> Option<Vec<usize>> {
    let brushes: Vec<Vec<Brush>> = objects
        .iter()
        .map(|object| read_brushes(object))
        .collect::<Option<_>>()?;
    let shapes: Vec<Shape<'_>> = objects
        .iter()
        .zip(&brushes)
        .map(|(object, brushes)| shape(object, brushes))
        .collect::<Option<_>>()?;
    Some(count(document, &shapes))
}

/// A recorded object's brush text read back into faces.
fn read_brushes(object: &ObjectText) -> Option<Vec<Brush>> {
    let texts: Vec<&str> = match object {
        ObjectText::Entity { brushes, .. } => brushes.iter().map(String::as_str).collect(),
        ObjectText::Brush { text, .. } => vec![text.as_str()],
    };
    texts.into_iter().map(read_brush).collect()
}

/// One brush's text, parsed inside a stand-in entity.
fn read_brush(text: &str) -> Option<Brush> {
    let mut wrapped = String::from("{\n");
    wrapped.push_str(text);
    if !text.ends_with('\n') {
        wrapped.push('\n');
    }
    wrapped.push_str("}\n");
    let mut document = Document::parse(wrapped).ok()?;
    let mut entity = document.entities.pop()?;
    if entity.brushes.len() != 1 || !entity.properties.is_empty() {
        return None;
    }
    entity.brushes.pop()
}

/// An object in a form that compares by value and ignores order.
enum Shape<'a> {
    Entity {
        keys: Vec<(&'a str, &'a str)>,
        /// `None`: recorded without brushes, so keys decide alone.
        brushes: Option<Vec<BrushKey<'a>>>,
    },
    Brush(BrushKey<'a>),
}

/// A brush as its set of faces.
#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct BrushKey<'a>(Vec<FaceKey<'a>>);

/// A face by its three points and its surface, numbers by value.
#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
struct FaceKey<'a> {
    points: [[u64; 3]; 3],
    texture: &'a str,
    fields: Vec<FieldKey<'a>>,
}

#[derive(Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
enum FieldKey<'a> {
    Number(u64),
    Word(&'a str),
}

fn shape<'a>(object: &'a ObjectText, brushes: &'a [Brush]) -> Option<Shape<'a>> {
    Some(match object {
        ObjectText::Entity { keys, .. } => Shape::Entity {
            keys: sorted_keys(keys),
            brushes: (!brushes.is_empty()).then(|| brush_set(brushes)),
        },
        ObjectText::Brush { .. } => Shape::Brush(brush_key(brushes.first()?)),
    })
}

fn sorted_keys(properties: &[(String, String)]) -> Vec<(&str, &str)> {
    let mut keys: Vec<(&str, &str)> = properties
        .iter()
        .map(|(key, value)| (key.as_str(), value.as_str()))
        .collect();
    keys.sort_unstable();
    keys
}

fn brush_set(brushes: &[Brush]) -> Vec<BrushKey<'_>> {
    let mut keys: Vec<BrushKey<'_>> = brushes.iter().map(brush_key).collect();
    keys.sort_unstable();
    keys
}

fn brush_key(brush: &Brush) -> BrushKey<'_> {
    let mut faces: Vec<FaceKey<'_>> = brush.faces.iter().map(face_key).collect();
    faces.sort_unstable();
    faces.dedup();
    BrushKey(faces)
}

fn face_key(face: &Face) -> FaceKey<'_> {
    FaceKey {
        points: face
            .points
            .map(|point| [number(point.x), number(point.y), number(point.z)]),
        texture: face.surface.texture.as_str(),
        fields: face
            .surface
            .fields
            .iter()
            .map(|field| match field {
                SurfaceField::Number(value) => FieldKey::Number(number(*value)),
                SurfaceField::Word(word) => FieldKey::Word(word.as_str()),
            })
            .collect(),
    }
}

/// A parsed number's bits, `-0` as `0`. The parser refuses non-finite
/// numbers, so equal bits are equal values.
fn number(value: f64) -> u64 {
    if value == 0.0 { 0 } else { value.to_bits() }
}

/// How many entities or brushes of `document` equal each shape.
fn count<'a>(document: &'a Document, shapes: &[Shape<'a>]) -> Vec<usize> {
    let mut found = vec![0; shapes.len()];
    let mut by_keys: HashMap<&[(&str, &str)], Vec<usize>> = HashMap::new();
    let mut by_brush: HashMap<&BrushKey<'a>, Vec<usize>> = HashMap::new();
    for (at, shape) in shapes.iter().enumerate() {
        match shape {
            Shape::Entity { keys, .. } => by_keys.entry(keys.as_slice()).or_default().push(at),
            Shape::Brush(key) => by_brush.entry(key).or_default().push(at),
        }
    }
    for entity in &document.entities {
        if !by_keys.is_empty()
            && let Some(wanted) = by_keys.get(sorted_keys(&entity.properties).as_slice())
        {
            let mut held: Option<Vec<BrushKey<'a>>> = None;
            for &at in wanted {
                let Shape::Entity { brushes, .. } = &shapes[at] else {
                    continue;
                };
                let same = match brushes {
                    None => true,
                    Some(recorded) => {
                        let current: &Vec<BrushKey<'a>> =
                            held.get_or_insert_with(|| brush_set(&entity.brushes));
                        current == recorded
                    }
                };
                if same {
                    found[at] += 1;
                }
            }
        }
        if !by_brush.is_empty() {
            for brush in &entity.brushes {
                if let Some(wanted) = by_brush.get(&brush_key(brush)) {
                    for &at in wanted {
                        found[at] += 1;
                    }
                }
            }
        }
    }
    found
}
