//! Selection terms and the words that spell them: each map reads a word as
//! the descriptor it prints, else by the grammar.
//!
//! See: context/lib/build_pipeline.md §Map editing

use super::bound::{self, Fault};
use super::glob::Glob;
use super::{Kind, not};
use crate::map::index::Index;
use crate::map::index::descriptor::{self, Address, GroupPath, Malformed, shell_word};
use crate::map::index::number;
use crate::map::view::{Bounds, ObjectId};

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Term {
    /// A word equal to a descriptor some map prints: the objects this map
    /// prints it for, none when only another map does.
    Printed(Vec<ObjectId>),
    /// What a recipe's `@name` holds now.
    Bound(Vec<ObjectId>),
    Descriptor(Address),
    Class(Glob),
    Kind(Kind),
    Key {
        key: String,
        value: Option<Glob>,
    },
    Texture(Glob),
    /// The groups holding this link id.
    Link(String),
    /// A region's name or descriptor, read when the selection runs.
    In(String),
    /// The groups of a matching name.
    Group(Glob),
    /// The layers of a matching name.
    Layer(Glob),
    /// What the groups and layers of a matching name hold, at any depth.
    Members(Glob),
    /// Faces whose outward normal prints as this axis, `+x` to `-z`.
    Normal(String),
    Bounds(Bounds),
    /// `<group>/<term>`: the term's objects inside the group.
    Scoped {
        scope: Scope,
        /// The scope as typed, its last `/` included.
        typed: String,
        inner: Box<Term>,
    },
    /// `not:<filter>`: every object but those the filter matches.
    Not {
        /// What follows `not:`, as typed.
        filter: String,
        inner: Box<Term>,
    },
}

/// The group a scoped term looks in.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Scope {
    Path(GroupPath),
    /// The one group a recipe's `@name` holds.
    Held(usize),
}

/// A selection word as typed. Each map reads it in [`terms`], since a
/// descriptor one map prints may be text the grammar cannot read.
#[derive(Debug, Clone)]
pub(crate) struct Word {
    pub(crate) text: String,
}

/// A selection's words, unread until [`check`] and [`terms`].
pub(crate) fn words<S: AsRef<str>>(typed: &[S]) -> Vec<Word> {
    typed
        .iter()
        .map(|word| Word {
            text: word.as_ref().to_string(),
        })
        .collect()
}

/// What a map prints `text` for, when it prints it.
pub(super) type Printed<'p> = &'p dyn Fn(&str) -> Option<Vec<ObjectId>>;

/// The first word at fault: one no map in `indices` reads, by printed text
/// or grammar (exit status 2), or a recipe's `@name` that holds nothing the
/// word can stand for (exit status 1). Words that only leave out are at fault
/// too: a stray one would take the whole map.
pub(crate) fn check(words: &[Word], indices: &[Index<'_>]) -> Result<(), Fault> {
    let printed = |text: &str| indices.iter().find_map(|index| index.prints(text));
    let mut selects = words.is_empty();
    for word in words {
        // A recipe runs on one map.
        let term = match indices
            .first()
            .and_then(|index| bound::read(index, &word.text))
        {
            Some(read) => read?,
            None => read(&word.text, &printed)?,
        };
        selects |= !matches!(term, Term::Not { .. });
    }
    match selects {
        true => Ok(()),
        false => Err(not::alone(words).into()),
    }
}

/// The terms one map reads `words` as. Text equal to a descriptor the map
/// prints selects that object before the grammar reads it, the whole word
/// first and then what follows each `/` of a scope, so every printed
/// descriptor selects its object again, inside a scope too, a classname
/// the grammar cannot parse included. A word only another map reads names
/// nothing here.
pub(crate) fn terms(index: &Index<'_>, words: &[Word]) -> Vec<Term> {
    let printed = |text: &str| index.prints(text);
    words
        .iter()
        .map(|word| {
            let read = match bound::read(index, &word.text) {
                Some(bound) => bound.ok(),
                None => read(&word.text, &printed).ok(),
            };
            read.unwrap_or(Term::Printed(Vec::new()))
        })
        .collect()
}

/// Parse one term by the grammar alone, as no map prints it.
#[cfg(test)]
pub(crate) fn parse(word: &str) -> Result<Term, Malformed> {
    read(word, &|_| None)
}

/// Read one term: printed text first, then the grammar.
pub(super) fn read(word: &str, printed: Printed<'_>) -> Result<Term, Malformed> {
    if let Some(objects) = printed(word) {
        return Ok(Term::Printed(objects));
    }
    if let Some(filter) = word.strip_prefix(not::PREFIX) {
        return not::read(word, filter, printed);
    }
    let malformed = || Malformed(format!("`{word}` is not a descriptor or selection term"));
    let is_term = |text: &str| printed(text).is_some();
    if let Some((path, rest)) = descriptor::split_group_path_where(word, &is_term)? {
        return Ok(match rest {
            None => Term::Descriptor(Address::Group(path)),
            Some(rest) => Term::Scoped {
                scope: Scope::Path(path),
                typed: word[..word.len() - rest.len()].to_string(),
                inner: Box::new(read_inside(word, rest, printed)?),
            },
        });
    }
    let nonempty = |value: &str| {
        (!value.is_empty())
            .then(|| value.to_string())
            .ok_or_else(malformed)
    };
    if let Some(value) = word.strip_prefix("class:") {
        return Ok(Term::Class(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("kind:") {
        return Ok(Term::Kind(match value {
            "entity" => Kind::Entity,
            "brush" => Kind::Brush,
            "face" => Kind::Face,
            "group" => Kind::Group,
            "layer" => Kind::Layer,
            _ => return Err(malformed()),
        }));
    }
    if let Some(value) = word.strip_prefix("key:") {
        let (key, glob) = match value.split_once('=') {
            Some((key, glob)) => (key, Some(Glob::new(glob))),
            None => (value, None),
        };
        return Ok(Term::Key {
            key: nonempty(key)?,
            value: glob,
        });
    }
    if let Some(value) = word.strip_prefix("texture:") {
        return Ok(Term::Texture(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("link:") {
        return Ok(Term::Link(nonempty(value)?));
    }
    if let Some(value) = word.strip_prefix("in:") {
        return Ok(Term::In(nonempty(value)?));
    }
    if let Some(value) = word.strip_prefix("group:") {
        return Ok(Term::Group(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("layer:") {
        return Ok(Term::Layer(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("members:") {
        return Ok(Term::Members(Glob::new(&nonempty(value)?)));
    }
    if let Some(value) = word.strip_prefix("normal:") {
        return ["+x", "-x", "+y", "-y", "+z", "-z"]
            .contains(&value)
            .then(|| Term::Normal(value.to_string()))
            .ok_or_else(malformed);
    }
    if let Some(value) = word.strip_prefix("bounds:") {
        return number::parse_bounds(value)
            .map(Term::Bounds)
            .ok_or_else(malformed);
    }
    descriptor::parse_leaf(word)
        .map(Term::Descriptor)
        .map_err(|Malformed(fault)| match inside_by_name(word) {
            Some(terms) => Malformed(format!("{fault}; {terms}")),
            None => Malformed(fault),
        })
}

/// Read `rest`, the term `word` ends in. The error names the word as typed,
/// what stands before the term and all.
pub(super) fn read_inside(word: &str, rest: &str, printed: Printed<'_>) -> Result<Term, Malformed> {
    read(rest, printed).map_err(|fault| match not::explains(rest) {
        true => fault,
        false => Malformed(format!("`{word}` is not a descriptor or selection term")),
    })
}

/// What to type for a `word` that scopes by a group's name, as only a
/// group's descriptor does: `hall/normal:+z`.
pub(super) fn inside_by_name(word: &str) -> Option<String> {
    let (name, rest) = word.split_once('/')?;
    let is_scoped = descriptor::is_step(name) && read(rest, &|_| None).is_ok();
    is_scoped.then(|| {
        let members = format!("members:{name}");
        format!(
            "`/` looks inside a group's descriptor, so by name select {} {}",
            shell_word(&members),
            shell_word(rest)
        )
    })
}
