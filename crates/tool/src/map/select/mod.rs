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

impl Kind {
    /// The kind of an object a filter tests; `None` for a region, which
    /// stands for entities and is tested as none.
    fn of(object: ObjectId) -> Option<Self> {
        match object {
            ObjectId::Entity(_) | ObjectId::Worldspawn => Some(Self::Entity),
            ObjectId::Brush(_) => Some(Self::Brush),
            ObjectId::Face(_) => Some(Self::Face),
            ObjectId::Group(_) => Some(Self::Group),
            ObjectId::Layer(_) => Some(Self::Layer),
            ObjectId::Region(_) => None,
        }
    }

    fn plural(self) -> &'static str {
        match self {
            Self::Entity => "entities",
            Self::Brush => "brushes",
            Self::Face => "faces",
            Self::Group => "groups",
            Self::Layer => "layers",
        }
    }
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

/// The kinds of object a filter term can match, whatever the map holds.
/// `holders` is whether `in:` and `bounds:` reach containers.
fn kinds(term: &Term, holders: bool) -> &'static [Kind] {
    use Kind::{Brush, Entity, Face, Group, Layer};
    match term {
        Term::Class(_) | Term::Key { .. } | Term::Kind(Entity) => &[Entity],
        Term::Kind(Brush) => &[Brush],
        Term::Kind(Face) | Term::Normal(_) => &[Face],
        Term::Group(_) | Term::Link(_) | Term::Kind(Group) => &[Group],
        Term::Layer(_) | Term::Kind(Layer) => &[Layer],
        Term::Texture(_) => &[Brush, Face],
        Term::Members(_) => &[Entity, Brush, Face, Group],
        Term::In(_) | Term::Bounds(_) if !holders => &[Entity, Brush, Face],
        Term::Scoped { inner, .. } => kinds(inner, holders),
        // A descriptor is no filter: what it names says its kind.
        Term::In(_)
        | Term::Bounds(_)
        | Term::Not { .. }
        | Term::Printed(_)
        | Term::Bound(_)
        | Term::Descriptor(_) => &[Entity, Brush, Face, Group, Layer],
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
        for idle in &mut told.idle[known..] {
            idle.term = place;
        }
        if is_descriptor(term) {
            descriptors.push((place, matcher));
        } else {
            filters.push(matcher);
        }
    }
    let mut taken = not::Taken::by(terms, holders);
    if descriptors.is_empty() {
        taken.leave_faces_unless(faces);
    } else {
        let named = descriptors.iter().flat_map(|(_, held)| held.named(index));
        taken.keep_named(named.filter_map(Kind::of).collect());
    }
    for (place, term) in terms.iter().enumerate() {
        if told.idle.iter().all(|idle| idle.term != place) {
            let why = not::beside(index, term, &taken, holders);
            told.idle.extend(why.map(|why| Idle {
                term: place,
                missed: false,
                why,
            }));
        }
    }
    told.idle.sort_by_key(|idle| idle.term);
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
