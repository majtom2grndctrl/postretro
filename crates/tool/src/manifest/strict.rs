//! The manifest is strict: every table and key `postretro.toml` may hold, and
//! the refusal that names one it may not, with the closest key it may.
//!
//! A misspelled `[trenchbrom]` would otherwise drop a project back to its
//! defaults without a word. Only the shape of the tables is judged here; each
//! value's own rule belongs to its reader.
//!
//! See: context/lib/build_pipeline.md §The project marker

use toml::{Table, Value};

/// What a key holds, as far as strictness cares.
pub(super) enum Shape {
    /// A value its reader judges.
    Value,
    /// A table whose keys are these.
    Table(&'static [Field]),
    /// An array of tables, each holding these keys.
    Tables(&'static [Field]),
}

pub(super) struct Field {
    name: &'static str,
    shape: Shape,
}

const fn value(name: &'static str) -> Field {
    Field {
        name,
        shape: Shape::Value,
    }
}

/// Every key the manifest may hold. A key added to a reader joins this tree,
/// or every manifest that writes it refuses.
const MANIFEST: &[Field] = &[
    Field {
        name: "package",
        shape: Shape::Table(&[value("name"), value("mod")]),
    },
    Field {
        name: "recipes",
        shape: Shape::Tables(&[value("output"), value("source"), value("args")]),
    },
    Field {
        name: "trenchbroom",
        shape: Shape::Table(&[
            value("game"),
            value("definitions"),
            Field {
                name: "face_defaults",
                shape: Shape::Table(&[value("scale"), value("offset"), value("rotation")]),
            },
        ]),
    },
];

/// Refuse the first table or key, in each table's key order, the manifest
/// may not hold.
pub(super) fn check(manifest: &Table) -> Result<(), String> {
    walk(manifest, &[], MANIFEST)
}

fn walk(table: &Table, path: &[&str], fields: &'static [Field]) -> Result<(), String> {
    for (key, found) in table {
        let Some(field) = fields.iter().find(|field| field.name == key) else {
            return Err(unknown(path, key, found, fields));
        };
        let mut inner = path.to_vec();
        inner.push(field.name);
        match (&field.shape, found) {
            (Shape::Value, _) => {}
            (Shape::Table(children), Value::Table(child)) => walk(child, &inner, children)?,
            (Shape::Table(_), _) => {
                return Err(format!(
                    "`{}` must be a table, `[{}]`",
                    inner.join("."),
                    inner.join(".")
                ));
            }
            (Shape::Tables(children), Value::Array(items)) if items.iter().all(Value::is_table) => {
                for item in items {
                    if let Value::Table(child) = item {
                        walk(child, &inner, children)?;
                    }
                }
            }
            (Shape::Tables(_), _) => {
                return Err(format!(
                    "`{}` must be an array of tables, each written `[[{}]]`",
                    inner.join("."),
                    inner.join(".")
                ));
            }
        }
    }
    Ok(())
}

/// The refusal for `key`, which `fields` does not hold: what it is, where,
/// the closest live key, and every key the table may hold.
fn unknown(path: &[&str], key: &str, found: &Value, fields: &[Field]) -> String {
    let spelled = |name: &str, shape: Option<&Shape>| -> String {
        let mut full = path.to_vec();
        full.push(name);
        match shape {
            Some(Shape::Tables(_)) => format!("`[[{}]]`", full.join(".")),
            Some(Shape::Table(_)) => format!("`[{}]`", full.join(".")),
            _ => format!("`{name}`"),
        }
    };
    let is_tables = matches!(found, Value::Array(items)
        if !items.is_empty() && items.iter().all(Value::is_table));
    let what = if found.is_table() {
        format!("unknown table {}", spelled(key, Some(&Shape::Table(&[]))))
    } else if is_tables {
        format!("unknown table {}", spelled(key, Some(&Shape::Tables(&[]))))
    } else {
        let place = match path {
            [] => "at the top level".to_string(),
            ["recipes"] => "in `[[recipes]]`".to_string(),
            _ => format!("in `[{}]`", path.join(".")),
        };
        format!("unknown key `{key}` {place}")
    };
    let live = |field: &Field| spelled(field.name, Some(&field.shape));
    let suggestion = close_match(key, fields.iter().map(|field| field.name))
        .and_then(|name| fields.iter().find(|field| field.name == name))
        .map(|field| format!("; did you mean {}?", live(field)))
        .unwrap_or_else(|| ".".to_string());
    let known: Vec<String> = fields.iter().map(live).collect();
    format!("{what}{suggestion} It may hold only {}.", known.join(", "))
}

/// The live name closest to `unknown`, when one is close enough to be a
/// likely misspelling: a short edit away, or one a prefix of the other.
/// Candidates are live keys only, so a retired key is never suggested.
pub(super) fn close_match<'a>(
    unknown: &str,
    live: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    let unknown_lower = unknown.to_ascii_lowercase();
    live.into_iter()
        .filter_map(|candidate| {
            let lower = candidate.to_ascii_lowercase();
            let distance = edit_distance(&unknown_lower, &lower);
            let longer = unknown_lower.chars().count().max(lower.chars().count());
            let shorter = unknown_lower.chars().count().min(lower.chars().count());
            let prefix = shorter >= 3
                && (unknown_lower.starts_with(&lower) || lower.starts_with(&unknown_lower));
            (distance <= (longer / 3).max(1) || prefix).then_some((distance, candidate))
        })
        .min_by_key(|(distance, _)| *distance)
        .map(|(_, candidate)| candidate)
}

/// Edits between `a` and `b`: insertions, deletions, substitutions and
/// swaps of two neighbours, so `gmae` is one edit from `game`.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut rows = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in rows.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in rows[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (rows[i - 1][j] + 1)
                .min(rows[i][j - 1] + 1)
                .min(rows[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(rows[i - 2][j - 2] + 1);
            }
            rows[i][j] = best;
        }
    }
    rows[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refusal(text: &str) -> String {
        let table: Table = toml::from_str(text).expect("test TOML parses");
        check(&table).expect_err("refuses")
    }

    #[test]
    fn misspelled_tables_and_keys_refuse_by_name_with_the_close_match() {
        for (text, named, suggested) in [
            (
                "[trenchbroom]\ngmae = \"x\"\n",
                "unknown key `gmae` in `[trenchbroom]`",
                "`game`",
            ),
            (
                "[trenchbroom.face_default]\nscale = [2, 2]\n",
                "unknown table `[trenchbroom.face_default]`",
                "`[trenchbroom.face_defaults]`",
            ),
            (
                "[trenchbrom]\ngame = \"x\"\n",
                "unknown table `[trenchbrom]`",
                "`[trenchbroom]`",
            ),
            (
                "[package]\nnaem = \"x\"\n",
                "unknown key `naem` in `[package]`",
                "`name`",
            ),
            (
                "[[recipes]]\noutptu = \"maps/a.prl\"\n",
                "unknown key `outptu` in `[[recipes]]`",
                "`output`",
            ),
        ] {
            let error = refusal(text);
            assert!(error.contains(named), "{text}: {error}");
            assert!(
                error.contains(&format!("did you mean {suggested}?")),
                "{text}: {error}"
            );
        }
    }

    /// The retired key is not live, so it is never offered: `mod_roo` is
    /// closer to `mod_root` by spelling, but `mod` is the key to write.
    #[test]
    fn close_matches_come_from_live_keys_only() {
        let error = refusal("[package]\nmod_roo = \"dev\"\n");
        assert!(error.contains("did you mean `mod`?"), "{error}");
        assert!(!error.contains("mod_root"), "{error}");
    }

    #[test]
    fn a_key_with_no_close_match_lists_what_the_table_may_hold() {
        let error = refusal("[package]\nversion = \"1.0\"\n");
        assert!(
            error.contains("unknown key `version` in `[package]`"),
            "{error}"
        );
        assert!(!error.contains("did you mean"), "{error}");
        assert!(
            error.contains("`[package]`. It may hold only `name`, `mod`."),
            "{error}"
        );
    }

    #[test]
    fn a_misspelled_recipes_table_suggests_the_array_spelling() {
        let error = refusal("[recipe]\noutput = \"maps/a.prl\"\n");
        assert!(error.contains("unknown table `[recipe]`"), "{error}");
        assert!(error.contains("did you mean `[[recipes]]`?"), "{error}");
        let error = refusal("[[recipe]]\noutput = \"maps/a.prl\"\n");
        assert!(error.contains("unknown table `[[recipe]]`"), "{error}");
        assert!(error.contains("did you mean `[[recipes]]`?"), "{error}");
        let error = refusal("zzz = 1\n");
        assert!(error.contains("`[[recipes]]`"), "{error}");
        assert!(!error.contains("`[recipes]`"), "{error}");
    }

    #[test]
    fn a_table_where_a_table_belongs_must_be_one() {
        let error = refusal("trenchbroom = 3\n");
        assert!(error.contains("`trenchbroom` must be a table"), "{error}");
        let error = refusal("[recipes]\noutput = \"maps/a.prl\"\n");
        assert!(error.contains("`[[recipes]]`"), "{error}");
    }
}
