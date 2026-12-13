//! TrenchBroom's `Preferences.json`: a flat JSON object whose `Games/<name>/Path`
//! key holds a game's path. The install sets its game's key and removes a
//! former name's; every other key stays.
//!
//! See: context/lib/build_pipeline.md §The project marker

use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value};

pub(super) const PREFERENCES_FILE: &str = "Preferences.json";

/// TrenchBroom joins the key with `/` on every platform (`pathAsGenericQString`),
/// which on Windows also turns a `\` inside the name into `/`; so a `game`
/// holding either refuses in `plan`, and this key is TrenchBroom's for every
/// name that reaches it.
pub(super) fn path_key(game: &str) -> String {
    format!("Games/{game}/Path")
}

pub(super) struct Preferences {
    /// Where the file is written: through a link to its target, so a
    /// preferences file kept elsewhere and linked in stays linked.
    pub(super) path: PathBuf,
    values: Map<String, Value>,
}

/// Read the user folder's preferences. A missing file reads as empty and is
/// created on write; a file that does not parse as a JSON object refuses,
/// since TrenchBroom itself stops reading and writing preferences then. The
/// install reads it when it plans and again just before it writes, since
/// TrenchBroom may write the file in between.
pub(super) fn read(user_folder: &Path) -> Result<Preferences, String> {
    let named = user_folder.join(PREFERENCES_FILE);
    let path = match fs::symlink_metadata(&named) {
        Ok(metadata) if metadata.file_type().is_symlink() => fs::canonicalize(&named)
            .map_err(|error| format!("follow {}: {error}", named.display()))?,
        _ => named,
    };
    let text = match fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Ok(Preferences {
                path,
                values: Map::new(),
            });
        }
        Err(error) => return Err(format!("read {}: {error}", path.display())),
    };
    match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(values)) => Ok(Preferences { path, values }),
        Ok(_) => Err(format!(
            "{} is not a JSON object, so TrenchBroom cannot read it either; fix or remove it, \
             then run the install again",
            path.display()
        )),
        Err(error) => Err(format!(
            "{} does not parse ({error}), so TrenchBroom cannot read it either; fix or remove \
             it, then run the install again",
            path.display()
        )),
    }
}

impl Preferences {
    /// The file's bytes with `game`'s path set to `value` and each former
    /// name's removed, or `None` when that changes nothing.
    pub(super) fn updated(&self, game: &str, value: &str, former: &[String]) -> Option<Vec<u8>> {
        let mut values = self.values.clone();
        values.insert(path_key(game), Value::String(value.to_string()));
        for name in former.iter().filter(|name| *name != game) {
            values.remove(&path_key(name));
        }
        if values == self.values && self.path.exists() {
            return None;
        }
        // Four-space indents, as TrenchBroom writes the file; serde_json
        // orders keys as TrenchBroom's Qt writer does.
        let mut bytes = Vec::new();
        let formatter = serde_json::ser::PrettyFormatter::with_indent(b"    ");
        let mut serializer = serde_json::Serializer::with_formatter(&mut bytes, formatter);
        Value::Object(values)
            .serialize(&mut serializer)
            .expect("a JSON value serializes");
        bytes.push(b'\n');
        Some(bytes)
    }
}
