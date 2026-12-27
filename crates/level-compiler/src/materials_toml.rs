// The mod's `materials.toml`: content-owned per-texture material values, read
// only by the bake. A broken file warns and never stops the compile.
// See: context/lib/resource_management.md §4.5 · build_pipeline.md §Compiler pipeline step 9

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use postretro_level_format::emissive::clamp_authored;
use postretro_level_format::sky::is_sky_name;
use postretro_level_format::surface_class::SurfaceRule;
use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::texture_mips::normalize_map_texture_name;

/// The file's name under the mod root (`content_root_for_map`).
pub(crate) const MATERIALS_TOML: &str = "materials.toml";

/// The `emissive` key: a texture's glow strength.
const EMISSIVE_KEY: &str = "emissive";
/// The `sky` key: the sky a texture's faces show.
const SKY_KEY: &str = "sky";
/// The `surface` key: the class an author sets over the diffuse's alpha.
const SURFACE_KEY: &str = "surface";
/// The `shots` and `sight` keys: a see-through texture's rules.
const SHOTS_KEY: &str = "shots";
const SIGHT_KEY: &str = "sight";

/// The classes `surface` can set. Cutout is not one: only alpha holes cut.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthoredSurface {
    Opaque,
    Translucent,
}

const SURFACE_VALUES: [(&str, AuthoredSurface); 2] = [
    ("opaque", AuthoredSurface::Opaque),
    ("translucent", AuthoredSurface::Translucent),
];
const RULE_VALUES: [(&str, SurfaceRule); 2] =
    [("pass", SurfaceRule::Pass), ("stop", SurfaceRule::Stop)];

/// A `shots` or `sight` value and the 1-based line that sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AuthoredRule {
    pub rule: SurfaceRule,
    pub line: usize,
}

/// The sky a texture names, and the 1-based line that names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AuthoredSky {
    pub name: String,
    pub line: usize,
}

/// One texture table, keyed in [`MaterialsToml`] by its normalized name.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct MaterialEntry {
    /// The table's key as written.
    pub key: String,
    /// 1-based line of the key.
    pub line: usize,
    /// The fixed `emissive` value; `None` when the table sets none or its
    /// value reads as the texture's default.
    pub emissive: Option<f32>,
    /// The authored sky; it wins over the three keys below.
    pub sky: Option<AuthoredSky>,
    /// The authored class; `None` leaves it to the diffuse's alpha.
    pub surface: Option<AuthoredSurface>,
    /// The authored rules; `None` takes the class's default.
    pub shots: Option<AuthoredRule>,
    pub sight: Option<AuthoredRule>,
}

/// What an unreadable file leaves every texture with, as its warning says.
const EVERY_DEFAULT: &str = "every texture takes its default emissive strength, takes its class \
                             from its alpha alone, so none is translucent or sky, and takes its \
                             class's shots and sight rules";

/// A parsed `materials.toml`. Absent or unreadable, it holds no entry and
/// every texture takes its default.
#[derive(Debug, Clone)]
pub(crate) struct MaterialsToml {
    path: PathBuf,
    entries: HashMap<String, MaterialEntry>,
}

impl MaterialsToml {
    /// `<content_root>/materials.toml`. No file is silent; an unreadable one
    /// warns, naming it.
    pub(crate) fn load(content_root: &Path) -> Self {
        let path = content_root.join(MATERIALS_TOML);
        match std::fs::read(&path).map(String::from_utf8) {
            Ok(Ok(text)) => Self::parse(path, &text),
            Ok(Err(error)) => {
                // Name the line holding the first byte that is not UTF-8.
                let bad = error.utf8_error().valid_up_to();
                let line = error.as_bytes()[..bad]
                    .iter()
                    .filter(|&&byte| byte == b'\n')
                    .count()
                    + 1;
                log::warn!(
                    "[prl-build] {}:{line}: cannot read: not valid UTF-8 (byte {bad}); \
                     {EVERY_DEFAULT}",
                    path.display()
                );
                Self::empty(path)
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Self::empty(path),
            Err(error) => {
                log::warn!(
                    "[prl-build] {}: cannot read: {error}; {EVERY_DEFAULT}",
                    path.display()
                );
                Self::empty(path)
            }
        }
    }

    pub(crate) fn empty(path: PathBuf) -> Self {
        Self {
            path,
            entries: HashMap::new(),
        }
    }

    /// Parse `text` as the file at `path`. Each warning names the file and
    /// the line it concerns.
    pub(crate) fn parse(path: PathBuf, text: &str) -> Self {
        let mut parsed = Self::empty(path);
        let root = match DeTable::parse(text) {
            Ok(root) => root,
            Err(error) => {
                let line = error.span().map_or_else(
                    || "?".to_owned(),
                    |span| line_of(text, span.start).to_string(),
                );
                log::warn!(
                    "[prl-build] {}:{line}: syntax error: {}; {EVERY_DEFAULT}",
                    parsed.path.display(),
                    error.message().trim_end()
                );
                return parsed;
            }
        };
        for (key, value) in in_file_order(root.get_ref()) {
            let key_text: &str = key.get_ref();
            let line = line_of(text, key.span().start);
            let DeValue::Table(table) = value.get_ref() else {
                log::warn!(
                    "[prl-build] {}:{line}: top-level key '{key_text}' is not a texture table; \
                     ignored",
                    parsed.path.display()
                );
                continue;
            };
            let normalized = normalize_map_texture_name(key_text);
            // Map names resolve only as `collection/name`, so a bare key could
            // reach only an unresolved face and point its warnings at the
            // wrong cause. Dropped here, it reaches nothing.
            if !normalized.contains('/') {
                log::warn!(
                    "[prl-build] {}:{line}: [\"{key_text}\"] is a bare name, and bare names match \
                     no texture; ignored. Name it collection/name, as TrenchBroom shows it",
                    parsed.path.display()
                );
                continue;
            }
            let entry = parsed.read_table(text, key_text, line, table);
            if let Some(earlier) = parsed.entries.get(&normalized) {
                log::warn!(
                    "[prl-build] {}: [\"{}\"] (line {}) and [\"{key_text}\"] (line {line}) name \
                     the same texture '{normalized}'; the later, line {line}, wins",
                    parsed.path.display(),
                    earlier.key,
                    earlier.line,
                );
            }
            parsed.entries.insert(normalized, entry);
        }
        parsed
    }

    /// The table keyed `texture` at `table_line`, every unknown key warned and
    /// ignored.
    fn read_table(
        &self,
        text: &str,
        texture: &str,
        table_line: usize,
        table: &DeTable<'_>,
    ) -> MaterialEntry {
        let mut entry = MaterialEntry {
            key: texture.to_owned(),
            line: table_line,
            emissive: None,
            sky: None,
            surface: None,
            shots: None,
            sight: None,
        };
        for (field, value) in in_file_order(table) {
            let field_name: &str = field.get_ref();
            let line = line_of(text, field.span().start);
            let value = value.get_ref();
            match field_name {
                EMISSIVE_KEY => entry.emissive = self.read_emissive(line, texture, value),
                SKY_KEY => entry.sky = self.read_sky(line, texture, value),
                SURFACE_KEY => {
                    entry.surface =
                        self.read_choice(line, texture, SURFACE_KEY, SURFACE_VALUES, value);
                }
                SHOTS_KEY => entry.shots = self.read_rule(line, texture, SHOTS_KEY, value),
                SIGHT_KEY => entry.sight = self.read_rule(line, texture, SIGHT_KEY, value),
                _ => log::warn!(
                    "[prl-build] {}:{line}: unknown key '{field_name}' in [\"{texture}\"]; ignored",
                    self.path.display()
                ),
            }
        }
        entry
    }

    fn read_sky(&self, line: usize, texture: &str, value: &DeValue<'_>) -> Option<AuthoredSky> {
        let found = match value {
            DeValue::String(name) if is_sky_name(name) => {
                return Some(AuthoredSky {
                    name: name.to_string(),
                    line,
                });
            }
            DeValue::String(name) => format!("\"{}\"", name.escape_debug()),
            other => value_kind(other).to_owned(),
        };
        log::warn!(
            "[prl-build] {}:{line}: [\"{texture}\"] sky must be a sky's name, up to 64 letters, \
             digits and _ . : -, found {found}; the key is ignored",
            self.path.display()
        );
        None
    }

    fn read_rule(
        &self,
        line: usize,
        texture: &str,
        key: &str,
        value: &DeValue<'_>,
    ) -> Option<AuthoredRule> {
        self.read_choice(line, texture, key, RULE_VALUES, value)
            .map(|rule| AuthoredRule { rule, line })
    }

    /// A key that takes one of two words. Anything else warns and reads as the
    /// key absent.
    fn read_choice<T: Copy>(
        &self,
        line: usize,
        texture: &str,
        key: &str,
        choices: [(&str, T); 2],
        value: &DeValue<'_>,
    ) -> Option<T> {
        let found = match value {
            DeValue::String(word) => {
                if let Some(&(_, choice)) = choices.iter().find(|(name, _)| *name == &**word) {
                    return Some(choice);
                }
                format!("\"{}\"", word.escape_debug())
            }
            other => value_kind(other).to_owned(),
        };
        // The one wrong word an author has reason to expect.
        let hint = if key == SURFACE_KEY && found == "\"cutout\"" {
            ". Alpha holes in the diffuse make a cutout; no key does"
        } else {
            ""
        };
        let [(first, _), (second, _)] = choices;
        log::warn!(
            "[prl-build] {}:{line}: [\"{texture}\"] {key} must be \"{first}\" or \"{second}\", \
             found {found}; the key is ignored{hint}",
            self.path.display()
        );
        None
    }

    /// The `emissive` value, fixed as the volume keys are: negative reads 0,
    /// non-finite reads the default, past the ceiling reads the ceiling.
    fn read_emissive(&self, line: usize, texture: &str, value: &DeValue<'_>) -> Option<f32> {
        let at = || format!("{}:{line}", self.path.display());
        // `shown` is what the warnings print: the number, or the literal when
        // it is too large to hold.
        let (number, shown) = match value {
            DeValue::Integer(integer) => {
                let text = integer.as_str().replace('_', "");
                match i128::from_str_radix(&text, integer.radix()) {
                    Ok(v) => (v as f64, v.to_string()),
                    // Out of range: reads by its sign, as past the ceiling or
                    // below zero.
                    Err(_) if text.starts_with('-') => (-f64::MAX, text),
                    Err(_) => (f64::MAX, text),
                }
            }
            DeValue::Float(float) => {
                let text = float.as_str().replace('_', "");
                let number = text.parse::<f64>().unwrap_or(f64::NAN);
                let keyword = text
                    .trim_start_matches(['+', '-'])
                    .eq_ignore_ascii_case("inf");
                if number.is_infinite() && !keyword {
                    // A decimal literal that overflows f64 is a finite number
                    // past the ceiling, not TOML's `inf`.
                    (number.signum() * f64::MAX, text)
                } else {
                    (number, number.to_string())
                }
            }
            other => {
                log::warn!(
                    "[prl-build] {}: [\"{texture}\"] emissive must be a number, found {}; the \
                     texture takes its default",
                    at(),
                    value_kind(other)
                );
                return None;
            }
        };
        if !number.is_finite() {
            log::warn!(
                "[prl-build] {}: [\"{texture}\"] emissive {shown} is not finite; the texture \
                 takes its default",
                at()
            );
            return None;
        }
        let (strength, clamped) = clamp_authored(number, &shown);
        if let Some((problem, read)) = clamped {
            log::warn!(
                "[prl-build] {}: [\"{texture}\"] emissive {problem}; {read}",
                at()
            );
        }
        Some(strength)
    }

    /// The entry for a texture whose name normalizes to `normalized`.
    pub(crate) fn entry(&self, normalized: &str) -> Option<&MaterialEntry> {
        self.entries.get(normalized)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }
}

type Entry<'a, 'i> = (
    &'a Spanned<std::borrow::Cow<'i, str>>,
    &'a Spanned<DeValue<'i>>,
);

/// A table's entries in the order the file writes them: the parser stores
/// them by key, and "the later wins" means later in the file.
fn in_file_order<'a, 'i>(table: &'a DeTable<'i>) -> Vec<Entry<'a, 'i>> {
    let mut entries: Vec<Entry<'a, 'i>> = table.iter().collect();
    entries.sort_by_key(|(key, _)| key.span().start);
    entries
}

/// The 1-based line holding byte `offset`.
fn line_of(text: &str, offset: usize) -> usize {
    let offset = offset.min(text.len());
    text.as_bytes()[..offset]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
        + 1
}

fn value_kind(value: &DeValue<'_>) -> &'static str {
    match value {
        DeValue::String(_) => "a string",
        DeValue::Integer(_) | DeValue::Float(_) => "a number",
        DeValue::Boolean(_) => "a boolean",
        DeValue::Datetime(_) => "a date-time",
        DeValue::Array(_) => "an array",
        DeValue::Table(_) => "a table",
    }
}

#[cfg(test)]
#[path = "materials_toml_tests.rs"]
mod tests;
