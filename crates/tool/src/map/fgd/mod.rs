//! Entity classes as TrenchBroom's definition files (FGDs) declare them:
//! their keys, boxes and models, which an edit checks values and carries
//! entities by.
//!
//! See: context/lib/build_pipeline.md §Custom FGD

mod definitions;
mod merge;
mod reader;
#[cfg(test)]
mod tests;
mod value;

use std::collections::HashMap;

pub(crate) use definitions::{ClassUse, Definitions};
pub(crate) use value::{ValueCheck, check_value};

/// The least and greatest corner of a definition box, from the origin.
type Size = ([f64; 3], [f64; 3]);

/// The point and brush classes some FGDs declare, each with its bases
/// folded in.
#[derive(Debug, Default)]
struct Fgd {
    classes: HashMap<String, Overloads>,
}

/// The classes of one name: a point and a brush class can share it.
#[derive(Debug, Default)]
struct Overloads {
    point: Option<Class>,
    solid: Option<Class>,
}

#[derive(Debug, Clone)]
pub(crate) struct Class {
    pub(crate) kind: ClassKind,
    /// Bases in `base()` order, each resolved the same way, then the class's
    /// own keys, which replace a base's in place. Where two bases declare a
    /// key, the first one's stands.
    pub(crate) keys: Vec<KeyDecl>,
    /// `size(min, max)`: the class's own, else the first base's that has one.
    pub(crate) size: Option<Size>,
    /// The raw text inside `model( … )`, inherited like `size`.
    pub(crate) model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum ClassKind {
    Point,
    Solid,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct KeyDecl {
    pub(crate) name: String,
    pub(crate) ty: KeyType,
    /// The default as written, quotes stripped; `None` when absent or empty.
    pub(crate) default: Option<String>,
    /// For `choices`: each choice's value as written, quotes stripped.
    pub(crate) choices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum KeyType {
    Integer,
    Float,
    Color255,
    String,
    Choices,
    Flags,
    /// The key names another entity's `target_source` key.
    TargetDestination,
    /// Any other type word, as written: `angles`, `origin`, `target_source`…
    Other(String),
}

impl KeyType {
    fn from_word(word: &str) -> Self {
        match word.to_ascii_lowercase().as_str() {
            "integer" => Self::Integer,
            "float" => Self::Float,
            "color255" => Self::Color255,
            "string" => Self::String,
            "choices" => Self::Choices,
            "flags" => Self::Flags,
            "target_destination" => Self::TargetDestination,
            _ => Self::Other(word.to_string()),
        }
    }
}

impl Fgd {
    /// The class of `name` that is of `kind`, else the only one. Base classes
    /// are not returned.
    fn class(&self, name: &str, kind: ClassKind) -> Option<&Class> {
        let named = self.classes.get(name)?;
        let (own, other) = match kind {
            ClassKind::Point => (&named.point, &named.solid),
            ClassKind::Solid => (&named.solid, &named.point),
        };
        own.as_ref().or(other.as_ref())
    }

    fn insert(&mut self, name: &str, class: Class) {
        let named = self.classes.entry(name.to_string()).or_default();
        match class.kind {
            ClassKind::Point => named.point = Some(class),
            ClassKind::Solid => named.solid = Some(class),
        }
    }
}

impl Class {
    pub(crate) fn key(&self, name: &str) -> Option<&KeyDecl> {
        self.keys.iter().find(|key| key.name == name)
    }

    /// Close matches for a key the class does not declare, nearest first.
    pub(crate) fn close_keys(&self, key: &str) -> Vec<String> {
        super::select::suggest::close_matches(key, self.keys.iter().map(|decl| decl.name.as_str()))
    }
}

/// The "did you mean `a`, `b`" text for close matches; `None` when empty.
pub(crate) fn did_you_mean(matches: &[String]) -> Option<String> {
    if matches.is_empty() {
        return None;
    }
    let quoted: Vec<String> = matches.iter().map(|m| format!("`{m}`")).collect();
    Some(format!("did you mean {}", quoted.join(", ")))
}
