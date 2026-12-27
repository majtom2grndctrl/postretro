//! An entity's `_tb_protected_properties`: the keys whose value each linked
//! copy keeps for itself, joined by `;` with `;` and `\` in a key escaped by
//! `\`, as TrenchBroom writes them.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

use super::document::Entity;

pub(crate) const PROTECTED: &str = "_tb_protected_properties";

/// The keys `entity` protects, in the order written.
pub(crate) fn keys(entity: &Entity) -> Vec<String> {
    entity.property(PROTECTED).map(read).unwrap_or_default()
}

fn read(list: &str) -> Vec<String> {
    let mut keys = vec![String::new()];
    let mut rest = list.chars().peekable();
    while let Some(character) = rest.next() {
        let last = keys.len() - 1;
        match character {
            '\\' if matches!(rest.peek(), Some(';' | '\\')) => keys[last].extend(rest.next()),
            ';' => keys.push(String::new()),
            _ => keys[last].push(character),
        }
    }
    keys.retain(|key| !key.is_empty());
    keys
}

/// `keys` as [`PROTECTED`] holds them.
pub(crate) fn written(keys: &[String]) -> String {
    let escaped = |key: &String| key.replace('\\', r"\\").replace(';', r"\;");
    keys.iter().map(escaped).collect::<Vec<_>>().join(";")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_list_splits_at_each_separator_no_backslash_escapes() {
        assert_eq!(read("light;mangle"), ["light", "mangle"]);
        assert_eq!(read(r"a\;b;c\\;d"), ["a;b", r"c\", "d"]);
        assert_eq!(read(r"a\b;"), [r"a\b"]);
        assert!(read("").is_empty());
    }

    #[test]
    fn a_written_list_reads_back() {
        let keys = ["light", "a;b", r"c\", r"\;"].map(String::from);
        assert_eq!(written(&keys), r"light;a\;b;c\\;\\\;");
        assert_eq!(read(&written(&keys)), keys);
    }
}
