//! Selections: one or more terms, each one shell word, all of which must
//! match. Descriptors select the objects they name; filter terms narrow.
//! Faces are selected only by a face descriptor or `kind:face`.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod glob;
pub(crate) mod matcher;
pub(crate) mod suggest;
pub(crate) mod term;
#[cfg(test)]
mod tests;

use matcher::{matches, prepare};
use term::Term;

use crate::map::index::descriptor::{Address, shell_word};
use crate::map::index::{Ambiguous, Index};
use crate::map::view::ObjectId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Entity,
    Brush,
    Face,
    Group,
    Layer,
}

/// A term that names nothing in the map, and the values it may have meant.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Suggestion {
    /// What the term names: `class`, `key`, `texture`, `region`, `label` or
    /// `name`.
    pub(crate) what: &'static str,
    pub(crate) typed: String,
    pub(crate) close: Vec<String>,
    /// For a `label:` holding a wildcard, which it matches literally: the
    /// term that matches labels by glob, in the scope typed.
    pub(crate) by_glob: Option<String>,
}

impl std::fmt::Display for Suggestion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "no {} `{}` in the map", self.what, self.typed)?;
        if !self.close.is_empty() {
            let quoted: Vec<String> = self
                .close
                .iter()
                .map(|value| format!("`{value}`"))
                .collect();
            write!(formatter, "; did you mean {}?", quoted.join(", "))?;
        }
        if let Some(term) = &self.by_glob {
            write!(
                formatter,
                "; `label:` takes no wildcard, so select {}",
                shell_word(term)
            )?;
        }
        Ok(())
    }
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Selection {
    /// File order.
    pub(crate) objects: Vec<ObjectId>,
    pub(crate) suggestions: Vec<Suggestion>,
}

fn admits_faces(term: &Term) -> bool {
    match term {
        Term::Kind(Kind::Face) | Term::Descriptor(Address::Face { .. }) => true,
        Term::Printed(objects) => objects
            .iter()
            .any(|object| matches!(object, ObjectId::Face(_))),
        Term::Scoped { inner, .. } => admits_faces(inner),
        _ => false,
    }
}

fn names_a_set(term: &Term) -> bool {
    match term {
        Term::Printed(_) | Term::Descriptor(_) => true,
        Term::Scoped { inner, .. } => names_a_set(inner),
        _ => false,
    }
}

/// Run a selection.
pub(crate) fn select(index: &Index<'_>, terms: &[Term]) -> Result<Selection, Ambiguous> {
    let face_mode = terms.iter().any(admits_faces);
    let mut selection = Selection::default();
    let mut matchers = Vec::with_capacity(terms.len());
    for term in terms {
        matchers.push(prepare(
            index,
            term,
            None,
            face_mode,
            &mut selection.suggestions,
        )?);
    }
    // A descriptor names the candidates; filters alone start from every
    // object a selection can reach without one.
    let candidates: Vec<ObjectId> = match terms.iter().find(|term| names_a_set(term)) {
        Some(term) => {
            let mut objects = Vec::new();
            collect_scoped(index, term, &mut objects)?;
            objects
        }
        None => index
            .objects()
            .filter(|object| match object {
                ObjectId::Face(_) => face_mode,
                ObjectId::Region(_) => false,
                _ => true,
            })
            .collect(),
    };
    let mut objects: Vec<ObjectId> = candidates
        .into_iter()
        .filter(|&object| {
            matchers
                .iter()
                .all(|matcher| matches(index, matcher, object))
        })
        .collect();
    objects.sort_by_key(|&object| index.file_order(object));
    objects.dedup();
    selection.objects = objects;
    Ok(selection)
}

/// The objects a descriptor term names, scoped or not, before filtering.
fn collect_scoped(
    index: &Index<'_>,
    term: &Term,
    out: &mut Vec<ObjectId>,
) -> Result<(), Ambiguous> {
    match term {
        Term::Printed(objects) => out.extend(objects),
        Term::Descriptor(address) => out.extend(index.resolve(address)?),
        Term::Scoped { inner, .. } => collect_scoped(index, inner, out)?,
        _ => {}
    }
    Ok(())
}
