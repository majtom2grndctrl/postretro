//! How a key change on a member of a linked instance reaches the other
//! instances' copies, as TrenchBroom's linked sync leaves it but for the
//! fraction of a facing, which that rounds away: the keys each
//! copy keeps, a value in another instance's frame, and the note on a copy
//! that held another value.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use glam::DMat3;

use crate::map::document::Entity;
use crate::map::edit::facing;
use crate::map::fgd::ClassUse;
use crate::map::protected;

/// The union of `_tb_protected_properties` over `copies`, one member in
/// every instance, selected or not: a key any copy protects is left to each
/// copy. TrenchBroom's sync unites only the source's list and the copy's it
/// writes, so it would still write a copy that neither protects.
pub(super) fn protected_keys<'d>(copies: impl Iterator<Item = &'d Entity>) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for entity in copies {
        for key in protected::keys(entity) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }
    keys
}

/// What `key` holds on an entity of `class` with `properties` once carried
/// into a frame `linear` turns to: a facing key turns with it, as a re-clone
/// would.
pub(super) fn in_frame(
    class: &ClassUse<'_>,
    properties: &[(String, String)],
    key: &str,
    linear: DMat3,
) -> Result<Option<String>, String> {
    let value = properties
        .iter()
        .find(|(held, _)| held == key)
        .map(|(_, value)| value.clone());
    if value.is_none() || !facing::is_facing_key(key) {
        return Ok(value);
    }
    match facing::turned(class, properties, linear)? {
        Some((turned, written)) if turned == key => Ok(Some(written)),
        _ => Ok(value),
    }
}

/// Whether a copy that holds `held` for `key` holds the source's, `had` once
/// carried: a facing by its numbers, and as TrenchBroom's sync rounds it.
pub(super) fn same(key: &str, held: Option<&str>, had: Option<&str>) -> bool {
    held == had
        || facing::is_facing_key(key)
            && held
                .zip(had)
                .is_some_and(|(held, had)| facing::rounds_to(had, held))
}

/// A key on a linked copy that held otherwise than the source's, carried.
pub(super) struct Differed<'a> {
    pub(super) copy: &'a str,
    pub(super) source: &'a str,
    pub(super) key: &'a str,
    /// What the copy held as read.
    pub(super) held: Option<&'a str>,
    /// What the source held as read, in the copy's frame.
    pub(super) had: Option<&'a str>,
    /// What the run leaves the copy.
    pub(super) now: Option<&'a str>,
}

impl Differed<'_> {
    pub(super) fn note(&self) -> String {
        let Self {
            copy, source, key, ..
        } = self;
        let was = match self.held {
            Some(value) => format!("held `{key}` {value}"),
            None => format!("had no `{key}`"),
        };
        let had = match self.had {
            Some(value) => format!("{source} held {value}"),
            None => format!("{source} had none"),
        };
        let now = match self.now {
            Some(value) => format!("it now holds {value}"),
            None => "it now has none".to_string(),
        };
        let fraction = self.now.filter(|_| facing::is_facing_key(key));
        let fraction = fraction.is_some_and(|now| now.contains('.'));
        let but = if fraction {
            ", but in whole degrees"
        } else {
            ""
        };
        format!(
            "{copy}: this linked copy {was} where {had}; {now}, as TrenchBroom's next sync from \
             {source} would leave it{but}"
        )
    }
}
