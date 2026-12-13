//! `[trenchbroom]`: the project's TrenchBroom game name, its own FGDs, and
//! its defaults for new brush faces. One reader for the table, used by
//! `trenchbroom install`; the engine learns nothing of it.
//!
//! See: context/lib/build_pipeline.md §The project marker

use toml::{Table, Value};

use super::slash_components;

/// The game name when a project names none: the name every SDK map's
/// `// Game:` line already selects.
pub(crate) const DEFAULT_GAME: &str = "Postretro";

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct TrenchBroom {
    /// TrenchBroom's name for the project's game: a display name, free to
    /// change without moving a player's saves.
    pub(crate) game: String,
    /// Project-relative `/` paths of FGDs whose classes join Postretro's.
    pub(crate) definitions: Vec<String>,
    pub(crate) face_defaults: FaceDefaults,
}

impl Default for TrenchBroom {
    fn default() -> Self {
        Self {
            game: DEFAULT_GAME.to_string(),
            definitions: Vec::new(),
            face_defaults: FaceDefaults::default(),
        }
    }
}

/// Three of the keys of TrenchBroom's `faceattribs.defaults`, each as the
/// project sets it or absent.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct FaceDefaults {
    /// Texture scale on each axis; neither is zero.
    pub(crate) scale: Option<[f64; 2]>,
    pub(crate) offset: Option<[f64; 2]>,
    /// Texture rotation in degrees.
    pub(crate) rotation: Option<f64>,
}

impl FaceDefaults {
    pub(crate) fn is_empty(&self) -> bool {
        self.scale.is_none() && self.offset.is_none() && self.rotation.is_none()
    }
}

/// Read the table. Strictness has already refused any key it does not hold
/// and any table that is not one.
pub(super) fn read(found: Option<&Value>) -> Result<TrenchBroom, String> {
    let Some(Value::Table(table)) = found else {
        return Ok(TrenchBroom::default());
    };
    let game = match table.get("game") {
        None => DEFAULT_GAME.to_string(),
        Some(Value::String(game)) => game.clone(),
        Some(_) => return Err("`[trenchbroom] game` must be a string".to_string()),
    };
    let definitions = match table.get("definitions") {
        None => Vec::new(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(path) if slash_components(path).is_some() => Ok(path.clone()),
                Value::String(path) => Err(format!(
                    "`[trenchbroom] definitions`: `{path}` must be a path inside the \
                     project, relative to its root, written with `/` and no empty, `.` or \
                     `..` parts"
                )),
                _ => Err(
                    "`[trenchbroom] definitions` must be a list of paths, as in \
                     `definitions = [\"tools/my_game.fgd\"]`"
                        .to_string(),
                ),
            })
            .collect::<Result<_, _>>()?,
        Some(_) => {
            return Err(
                "`[trenchbroom] definitions` must be a list of paths, as in \
                 `definitions = [\"tools/my_game.fgd\"]`"
                    .to_string(),
            );
        }
    };
    let face_defaults = match table.get("face_defaults") {
        Some(Value::Table(faces)) => read_face_defaults(faces)?,
        _ => FaceDefaults::default(),
    };
    Ok(TrenchBroom {
        game,
        definitions,
        face_defaults,
    })
}

fn read_face_defaults(table: &Table) -> Result<FaceDefaults, String> {
    let key = |name: &str| format!("`[trenchbroom.face_defaults] {name}`");
    let scale = table
        .get("scale")
        .map(|found| {
            pair(found)
                .filter(|[u, v]| *u != 0.0 && *v != 0.0)
                .ok_or_else(|| {
                    format!(
                        "{} must be two numbers, neither zero, as in `scale = [2, 2]`",
                        key("scale")
                    )
                })
        })
        .transpose()?;
    let offset = table
        .get("offset")
        .map(|found| {
            pair(found).ok_or_else(|| {
                format!(
                    "{} must be two numbers, as in `offset = [0, 0]`",
                    key("offset")
                )
            })
        })
        .transpose()?;
    let rotation = table
        .get("rotation")
        .map(|found| {
            number(found).ok_or_else(|| {
                format!("{} must be a number, as in `rotation = 0`", key("rotation"))
            })
        })
        .transpose()?;
    Ok(FaceDefaults {
        scale,
        offset,
        rotation,
    })
}

fn pair(found: &Value) -> Option<[f64; 2]> {
    match found.as_array()?.as_slice() {
        [u, v] => Some([number(u)?, number(v)?]),
        _ => None,
    }
}

/// A finite TOML number, integer or float.
fn number(found: &Value) -> Option<f64> {
    let value = match found {
        Value::Integer(integer) => *integer as f64,
        Value::Float(float) => *float,
        _ => return None,
    };
    value.is_finite().then_some(value)
}

#[cfg(test)]
mod tests {
    use crate::manifest::Manifest;

    use super::*;

    const PACKAGE: &str = "[package]\nname = \"game\"\nmod = \"base\"\n";

    fn parse(table: &str) -> Result<TrenchBroom, String> {
        Manifest::parse(&format!("{PACKAGE}{table}")).map(|manifest| manifest.trenchbroom)
    }

    #[test]
    fn every_key_reads() {
        let settings = parse(
            "[trenchbroom]\ngame = \"My Game\"\ndefinitions = [\"tools/my_game.fgd\"]\n\
             [trenchbroom.face_defaults]\nscale = [2, 0.5]\noffset = [0, 8]\nrotation = 90\n",
        )
        .expect("reads");
        assert_eq!(settings.game, "My Game");
        assert_eq!(settings.definitions, ["tools/my_game.fgd"]);
        assert_eq!(settings.face_defaults.scale, Some([2.0, 0.5]));
        assert_eq!(settings.face_defaults.offset, Some([0.0, 8.0]));
        assert_eq!(settings.face_defaults.rotation, Some(90.0));
    }

    #[test]
    fn a_manifest_without_the_table_reads_the_defaults() {
        let settings = parse("").expect("reads");
        assert_eq!(settings, TrenchBroom::default());
        assert_eq!(settings.game, "Postretro");
        assert!(settings.face_defaults.is_empty());
    }

    #[test]
    fn a_value_of_the_wrong_shape_refuses_naming_the_key() {
        for (table, key) in [
            (
                "[trenchbroom.face_defaults]\nscale = [2]\n",
                "`[trenchbroom.face_defaults] scale`",
            ),
            (
                "[trenchbroom.face_defaults]\nscale = [0, 2]\n",
                "`[trenchbroom.face_defaults] scale`",
            ),
            (
                "[trenchbroom.face_defaults]\nscale = [2, nan]\n",
                "`[trenchbroom.face_defaults] scale`",
            ),
            (
                "[trenchbroom.face_defaults]\noffset = \"0 0\"\n",
                "`[trenchbroom.face_defaults] offset`",
            ),
            (
                "[trenchbroom.face_defaults]\nrotation = [0]\n",
                "`[trenchbroom.face_defaults] rotation`",
            ),
            ("[trenchbroom]\ngame = 3\n", "`[trenchbroom] game`"),
            (
                "[trenchbroom]\ndefinitions = \"a.fgd\"\n",
                "`[trenchbroom] definitions`",
            ),
        ] {
            let error = parse(table).expect_err(table);
            assert!(error.contains(key), "{table}: {error}");
        }
    }

    /// Containment is judged on the entry as written, by the recipe path
    /// rule; a link inside the project is the install's to follow.
    #[test]
    fn a_definition_outside_the_project_refuses_naming_it() {
        for entry in [
            "tools\\\\x.fgd",
            "/abs/x.fgd",
            "../x.fgd",
            "tools/../x.fgd",
            "C:/x.fgd",
        ] {
            let error =
                parse(&format!("[trenchbroom]\ndefinitions = [\"{entry}\"]\n")).expect_err(entry);
            let shown = entry.replace("\\\\", "\\");
            assert!(error.contains(&format!("`{shown}`")), "{entry}: {error}");
        }
    }
}
