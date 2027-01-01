//! Selections: one or more terms, each one shell word. Descriptors select
//! all the objects they name between them; every filter term must match, and
//! narrows, one under `not:` by what it leaves out. Faces are selected only
//! by a face descriptor, `kind:face` or `normal:`.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod advice;
pub(crate) mod bound;
pub(crate) mod glob;
pub(crate) mod matcher;
mod not;
#[cfg(test)]
mod not_tests;
pub(crate) mod suggest;
pub(crate) mod term;
#[cfg(test)]
mod tests;

use matcher::{Told, matches, prepare};
pub(crate) use not::Idle;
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
    /// What the term names: `class`, `key`, `texture`, `region`, `label`,
    /// `name`, `link`, `group`, `layer` or `group or layer`.
    pub(crate) what: &'static str,
    pub(crate) typed: String,
    pub(crate) close: Vec<String>,
    /// For a `label:` holding a wildcard, which it matches literally: the
    /// term that matches labels by glob, in the scope typed.
    pub(crate) by_glob: Option<String>,
}

impl Suggestion {
    fn lacking(&self) -> String {
        format!("no {} `{}` in the map", self.what, self.typed)
    }

    /// The clause that offers the close names, empty when there are none.
    fn did_you_mean(&self) -> String {
        if self.close.is_empty() {
            return String::new();
        }
        let close = self.close.iter().map(|value| format!("`{value}`"));
        format!("; did you mean {}?", close.collect::<Vec<_>>().join(", "))
    }
}

impl std::fmt::Display for Suggestion {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{}{}", self.lacking(), self.did_you_mean())?;
        if let Some(term) = &self.by_glob {
            write!(
                formatter,
                "; `label:` takes no wildcard, so select {}",
                shell_word(term)
            )?;
        }
        if self.what == "group"
            && let Some(terms) = term::inside_by_name(&self.typed)
        {
            write!(formatter, "; {terms}")?;
        }
        Ok(())
    }
}

/// What one descriptor term of a selection names.
#[derive(Debug, PartialEq)]
pub(crate) struct Named {
    /// The term's place in the selection.
    pub(crate) term: usize,
    /// The objects it names in this map.
    pub(crate) named: usize,
    /// Those the filter terms keep.
    pub(crate) kept: usize,
    /// Whether it is a recipe's name for what one line made, which stands
    /// for all of it.
    pub(crate) together: bool,
}

#[derive(Debug, Default, PartialEq)]
pub(crate) struct Selection {
    /// File order. Where a descriptor names nothing, still what the others
    /// select: over several maps, another may hold what it names.
    pub(crate) objects: Vec<ObjectId>,
    /// Each descriptor term, in order.
    pub(crate) descriptors: Vec<Named>,
    pub(crate) suggestions: Vec<Suggestion>,
    /// Each `not:` term that leaves nothing out.
    pub(crate) idle: Vec<Idle>,
}

fn admits_faces(term: &Term) -> bool {
    match term {
        Term::Kind(Kind::Face) | Term::Normal(_) | Term::Descriptor(Address::Face { .. }) => true,
        Term::Printed(objects) | Term::Bound(objects) => objects
            .iter()
            .any(|object| matches!(object, ObjectId::Face(_))),
        Term::Scoped { inner, .. } => admits_faces(inner),
        _ => false,
    }
}

fn is_descriptor(term: &Term) -> bool {
    match term {
        Term::Printed(_) | Term::Descriptor(_) | Term::Bound(_) => true,
        Term::Scoped { inner, .. } => is_descriptor(inner),
        _ => false,
    }
}

/// Whether a filter term selects groups or layers themselves. Beside one,
/// `in:` and `bounds:` reach a container through what it holds; without one
/// they match none, so `in:hall` never takes a group that reaches outside
/// the hall.
fn selects_containers(term: &Term) -> bool {
    match term {
        Term::Group(_) | Term::Layer(_) | Term::Link(_) | Term::Kind(Kind::Group | Kind::Layer) => {
            true
        }
        Term::Scoped { inner, .. } => selects_containers(inner),
        _ => false,
    }
}

/// Run a selection.
pub(crate) fn select(index: &Index<'_>, terms: &[Term]) -> Result<Selection, Ambiguous> {
    let holders = terms.iter().any(selects_containers);
    let faces = terms.iter().any(admits_faces);
    let mut selection = Selection::default();
    let mut told = Told::default();
    let mut descriptors = Vec::new();
    let mut filters = Vec::new();
    for (place, term) in terms.iter().enumerate() {
        let known = told.idle.len();
        let matcher = prepare(index, term, None, holders, &mut told)?;
        if !faces && not::turns_on_faces(term) {
            told.idle.push(Idle {
                term: place,
                missed: false,
                why: "the selection takes no face by itself; add kind:face to select faces"
                    .to_string(),
            });
        }
        for idle in &mut told.idle[known..] {
            idle.term = place;
        }
        if is_descriptor(term) {
            descriptors.push((place, matcher));
        } else {
            filters.push(matcher);
        }
    }
    selection.suggestions = told.suggestions;
    selection.idle = told.idle;
    let kept = |object: &ObjectId| {
        filters
            .iter()
            .all(|matcher| matches(index, matcher, *object))
    };
    if descriptors.is_empty() {
        selection.objects = index
            .objects()
            .filter(|object| match object {
                ObjectId::Face(_) => faces,
                ObjectId::Region(_) => false,
                _ => true,
            })
            .filter(kept)
            .collect();
    }
    for (term, matcher) in descriptors {
        let mut objects = matcher.named(index);
        let named = objects.len();
        objects.retain(kept);
        selection.descriptors.push(Named {
            term,
            named,
            kept: objects.len(),
            together: matches!(terms[term], Term::Bound(_)),
        });
        selection.objects.extend(objects);
    }
    selection
        .objects
        .sort_by_key(|&object| index.file_order(object));
    selection.objects.dedup();
    Ok(selection)
}
