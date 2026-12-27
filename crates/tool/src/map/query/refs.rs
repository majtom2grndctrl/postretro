//! `refs <name>`: where a name is used — key values in the map, then the
//! data script and, inside a project, every script under the mod root.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::map::document::Entity;
use crate::map::index::Index;
use crate::map::meta::{NAME_KEY, NOTE_CLASS};
use crate::map::verbs::json::{Fields, Json};
use crate::map::view::ObjectId;
use crate::map::view::containers::{ContainerKind, Warning};
use crate::project::Project;

/// Extensions the compiler accepts for a worldspawn `data_script`.
const DATA_SCRIPT_EXTENSIONS: [&str; 3] = ["ts", "js", "luau"];

pub(crate) const TAGS_KEY: &str = "_tags";

/// The key by which a spawner tags what it spawns.
pub(crate) const SPAWNED_TAGS_KEY: &str = "spawned_tags";

/// Whether `value` is `name`, space around it aside, or holds it as a
/// space-delimited token. An empty name matches nothing.
pub(crate) fn holds_token(value: &str, name: &str) -> bool {
    !name.is_empty()
        && (value.trim() == name || value.split_whitespace().any(|token| token == name))
}

/// The space-separated tokens of `entity`'s `_tags`.
pub(crate) fn tags(entity: &Entity) -> Vec<&str> {
    entity
        .property(TAGS_KEY)
        .map(|value| value.split(' ').filter(|token| !token.is_empty()).collect())
        .unwrap_or_default()
}

/// `entity`'s `name`, unless empty.
pub(crate) fn name(entity: &Entity) -> Option<&str> {
    entity.property(NAME_KEY).filter(|name| !name.is_empty())
}

/// Whether a key that holds a name can refer to what carries it. Not so:
/// `classname`, TrenchBroom's `_tb_*` keys, a `label`, a note's `text`, and
/// an entity's own `name` and `_tags`, which carry names.
pub(crate) fn is_reference(entity: &Entity, key: &str) -> bool {
    !(key == "classname"
        || key.starts_with("_tb_")
        || key == "label"
        || key == NAME_KEY
        || key == TAGS_KEY
        || entity.classname() == NOTE_CLASS && key == "text")
}

/// Every key value in the map that holds `name`, in file order.
pub(crate) fn key_matches(index: &Index<'_>, file: &str, name: &str) -> Vec<Json> {
    let view = &index.view;
    // A group or layer the view drops has no object and no descriptor, but
    // its keys are still in the file: name it by kind, name and id instead.
    let dropped: Vec<(usize, String)> = view
        .warnings
        .iter()
        .filter_map(|warning| match warning {
            Warning::Dropped {
                kind,
                entity,
                name,
                id,
                ..
            } => {
                let noun = match kind {
                    ContainerKind::Group => "group",
                    ContainerKind::Layer => "layer",
                };
                Some((
                    *entity,
                    format!("dropped {noun} \"{name}\" (_tb_id \"{id}\")"),
                ))
            }
            Warning::SharedId { .. } => None,
        })
        .collect();
    let mut owners: Vec<(usize, Option<ObjectId>)> = Vec::new();
    owners.extend(
        view.worldspawn
            .map(|source| (source, Some(ObjectId::Worldspawn))),
    );
    owners.extend(
        view.entities
            .iter()
            .enumerate()
            .map(|(at, entity)| (entity.source, Some(ObjectId::Entity(at)))),
    );
    owners.extend(
        view.groups
            .iter()
            .enumerate()
            .map(|(at, group)| (group.source, Some(ObjectId::Group(at)))),
    );
    owners.extend(view.layers.iter().enumerate().filter_map(|(at, layer)| {
        layer
            .source
            .map(|source| (source, Some(ObjectId::Layer(at))))
    }));
    owners.extend(dropped.iter().map(|(source, _)| (*source, None)));
    owners.sort_unstable_by_key(|(source, _)| *source);
    let mut rows = Vec::new();
    for (source, object) in owners {
        for (key, value) in &view.document.entities[source].properties {
            if holds_token(value, name) {
                let row = Fields::new().with("file", file);
                let row = match object {
                    Some(object) => {
                        row.with("descriptor", Json::descriptor(index.descriptor(object)))
                    }
                    None => {
                        let label = dropped
                            .iter()
                            .find(|(entity, _)| *entity == source)
                            .map_or("", |(_, label)| label.as_str());
                        row.with("descriptor", Json::Null).with("container", label)
                    }
                };
                rows.push(
                    row.with("key", key.as_str())
                        .with("value", value.as_str())
                        .build(),
                );
            }
        }
    }
    rows
}

/// The scripts a map's references reach: its worldspawn `data_script`, as
/// the compiler resolves it beside the map, and inside a project every
/// `.ts` and `.luau` under the mod root, plus each `.js` with no `.ts` of
/// the same stem beside it. Keyed by the real path, so each is read once.
///
/// A map with no `postretro.toml` above it has no mod scripts, and that is no
/// error. A manifest that is found but does not read is the reader's refusal.
pub(crate) fn scripts_for(
    map_path: &Path,
    index: &Index<'_>,
    into: &mut BTreeMap<PathBuf, PathBuf>,
) -> Result<(), String> {
    let map_dir = map_path
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut add = |path: PathBuf| {
        if let Ok(real) = fs::canonicalize(&path) {
            into.entry(real).or_insert(path);
        }
    };
    if let Some(script) = index
        .view
        .worldspawn_entity()
        .and_then(|world| world.property("data_script"))
        .filter(|script| !script.is_empty())
    {
        let path = map_dir.join(script);
        let accepted = path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                DATA_SCRIPT_EXTENSIONS.contains(&extension.to_ascii_lowercase().as_str())
            });
        if accepted && path.is_file() {
            add(path);
        }
    }
    // The project that holds the map, wherever the tool runs from.
    let Ok(start) = fs::canonicalize(map_dir) else {
        return Ok(());
    };
    let Some(project) = Project::discover_if_any(&start)? else {
        return Ok(());
    };
    let mut pending = vec![project.mod_root()];
    let mut seen = std::collections::HashSet::new();
    while let Some(directory) = pending.pop() {
        let Ok(real) = fs::canonicalize(&directory) else {
            continue;
        };
        if !seen.insert(real) {
            continue;
        }
        let Ok(entries) = fs::read_dir(&directory) else {
            continue;
        };
        for path in entries.filter_map(|entry| entry.ok().map(|entry| entry.path())) {
            if path.is_dir() {
                pending.push(path);
                continue;
            }
            match path.extension().and_then(|extension| extension.to_str()) {
                Some("ts" | "luau") => add(path),
                Some("js") if !path.with_extension("ts").is_file() => add(path),
                _ => {}
            }
        }
    }
    Ok(())
}

/// Whether the character can be part of a script identifier.
fn word_character(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

/// Whether `line` holds `name` as a whole word.
pub(crate) fn holds_word(line: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let mut from = 0;
    while let Some(found) = line[from..].find(name) {
        let start = from + found;
        let end = start + name.len();
        let before = line[..start].chars().next_back();
        let after = line[end..].chars().next();
        let bounded = |edge: Option<char>, inner: Option<char>| {
            // A boundary only matters where the name itself starts or ends
            // with a word character.
            !(edge.is_some_and(word_character) && inner.is_some_and(word_character))
        };
        if bounded(before, name.chars().next()) && bounded(after, name.chars().next_back()) {
            return true;
        }
        from = start + line[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// The text of a map's scripts, read once for any number of names.
pub(crate) struct ScriptLines(Vec<(PathBuf, String)>);

impl ScriptLines {
    /// One that does not read holds no name.
    pub(crate) fn read(scripts: &BTreeMap<PathBuf, PathBuf>) -> Self {
        let mut shown: Vec<&PathBuf> = scripts.values().collect();
        shown.sort();
        let read = |path: &PathBuf| Some((path.clone(), fs::read_to_string(path).ok()?));
        Self(shown.into_iter().filter_map(read).collect())
    }

    /// Each line of each script that holds `name` as a whole word.
    pub(crate) fn matches(&self, name: &str) -> Vec<Json> {
        let mut rows = Vec::new();
        for (path, text) in self.0.iter().filter(|(_, text)| text.contains(name)) {
            for (number, line) in text.lines().enumerate() {
                if holds_word(line, name) {
                    rows.push(
                        Fields::new()
                            .with("file", path.display().to_string())
                            .with("line", number + 1)
                            .with("text", line.trim())
                            .build(),
                    );
                }
            }
        }
        rows
    }
}

/// `file:line: text` of a row of [`ScriptLines::matches`].
pub(crate) fn script_line(row: &Json) -> String {
    let Json::Object(fields) = row else {
        return String::new();
    };
    let field = |key: &str| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| match value {
                Json::Str(text) => text.clone(),
                Json::Int(number) => number.to_string(),
                _ => String::new(),
            })
            .unwrap_or_default()
    };
    format!("{}:{}: {}", field("file"), field("line"), field("text"))
}
