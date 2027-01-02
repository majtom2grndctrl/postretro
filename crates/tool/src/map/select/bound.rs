//! The words a recipe adds to a selection: `@lamp` for what the line that
//! bound `lamp` made, `@lamp/<term>` for what lies in the one group it
//! holds, and `@slab:+z` for a face of each brush it holds.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::BTreeMap;

use super::not;
use super::term::{self, Scope, Term};
use crate::map::document::NodeId;
use crate::map::index::Index;
use crate::map::index::descriptor::{self, Malformed};
use crate::map::view::ObjectId;

/// Each name a recipe bound, and the nodes it holds now, in file order.
pub(crate) type Bound = BTreeMap<String, Vec<NodeId>>;

/// Why a word reads as no term.
#[derive(Debug, PartialEq)]
pub(crate) enum Fault {
    Malformed(Malformed),
    /// The word is well formed, and its name holds nothing it can stand for.
    Refused(String),
}

impl From<Malformed> for Fault {
    fn from(malformed: Malformed) -> Self {
        Self::Malformed(malformed)
    }
}

/// A letter, then letters, digits or `_`.
pub(crate) fn is_name(text: &str) -> bool {
    text.starts_with(|first: char| first.is_ascii_alphabetic())
        && text
            .chars()
            .all(|other| other.is_ascii_alphanumeric() || other == '_')
}

/// Read a word that starts with a bound name, or with `not:` and then one;
/// `None` for any other word, and wherever no recipe runs.
pub(super) fn read(index: &Index<'_>, word: &str) -> Option<Result<Term, Fault>> {
    let names = index.bound?;
    if let Some(filter) = word.strip_prefix(not::PREFIX) {
        let inner = read(index, filter)?;
        return Some(inner.and_then(|inner| Ok(not::of(word, filter, inner)?)));
    }
    let typed = word.strip_prefix('@')?;
    let end = typed.find(['/', ':']).unwrap_or(typed.len());
    let (name, rest) = typed.split_at(end);
    if !is_name(name) {
        return None;
    }
    if index.unread {
        // A line before this one may bind it, to anything.
        let none = || Term::Bound(Vec::new());
        let read = match rest.chars().next() {
            None => Ok(none()),
            Some('/') => inner(index, word, &rest[1..]).map(|inner| Term::Scoped {
                // No map has this one, so nothing lies in it.
                scope: Scope::Held(usize::MAX),
                typed: word[..word.len() - rest.len() + 1].to_string(),
                inner: Box::new(inner),
            }),
            Some(_) => descriptor::read_face(word, &rest[1..]).map(|_| none()),
        };
        return Some(read.map_err(Fault::from));
    }
    let Some(held) = names.get(name) else {
        return Some(Err(Fault::Refused(format!(
            "no line before this one binds `{name}`, as `{name} = <verb> \u{2026}` does"
        ))));
    };
    let held: Vec<ObjectId> = held
        .iter()
        .filter_map(|&node| index.view.object_at(node))
        .collect();
    if held.is_empty() {
        return Some(Err(Fault::Refused(format!(
            "`@{name}` holds nothing now: the lines before this one took away all it held"
        ))));
    }
    Some(match rest.chars().next() {
        None => Ok(Term::Bound(held)),
        Some('/') => scoped(index, name, &held, word, &rest[1..]),
        Some(_) => faces(index, name, &held, word, &rest[1..]),
    })
}

/// `@name/<term>`: the term's objects inside the one group `@name` holds.
fn scoped(
    index: &Index<'_>,
    name: &str,
    held: &[ObjectId],
    word: &str,
    rest: &str,
) -> Result<Term, Fault> {
    let [ObjectId::Group(group)] = held else {
        return Err(Fault::Refused(format!(
            "`@{name}/` looks inside one group, and `@{name}` holds {}",
            list(index, held)
        )));
    };
    Ok(Term::Scoped {
        scope: Scope::Held(*group),
        typed: word[..word.len() - rest.len()].to_string(),
        inner: Box::new(inner(index, word, rest)?),
    })
}

/// The term `rest` that `word` ends in, after its `@name/`.
fn inner(index: &Index<'_>, word: &str, rest: &str) -> Result<Term, Malformed> {
    term::read_inside(word, rest, &|text| index.prints(text))
}

/// `@name:<normal>`: that face of each brush `@name` holds.
fn faces(
    index: &Index<'_>,
    name: &str,
    held: &[ObjectId],
    word: &str,
    face: &str,
) -> Result<Term, Fault> {
    let (normal, tie) = descriptor::read_face(word, face)?;
    let tie = tie.map(|tie| format!("~{tie}")).unwrap_or_default();
    let mut faces = Vec::new();
    for &object in held {
        let ObjectId::Brush(brush) = object else {
            return Err(Fault::Refused(format!(
                "`@{name}:{face}` names a face of a brush, and `@{name}` holds {}",
                list(index, held)
            )));
        };
        let typed = format!("{}:{normal}{tie}", index.descriptor(object));
        let of_brush = index.view.brushes[brush].faces.clone();
        faces.extend(
            of_brush
                .map(ObjectId::Face)
                .filter(|&face| index.descriptor(face) == typed),
        );
    }
    Ok(Term::Bound(faces))
}

/// `objects` by descriptor, the first few.
fn list(index: &Index<'_>, objects: &[ObjectId]) -> String {
    const MOST: usize = 4;
    let named: Vec<_> = objects
        .iter()
        .take(MOST)
        .map(|&object| index.shell_descriptor(object).into_owned())
        .collect();
    let more = objects.len().saturating_sub(MOST);
    let rest = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    format!("{}{rest}", named.join(", "))
}
