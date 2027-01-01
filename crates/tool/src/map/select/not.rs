//! `not:<filter>`, which leaves out what the filter matches: what may follow
//! it, what to write where it is malformed, and whether its filter names
//! anything.
//!
//! See: context/lib/build_pipeline.md §Read surface

use super::advice::in_members;
use super::glob::{Glob, holds_wildcard};
use super::matcher::{Matcher, matches};
use super::term::{self, Printed, Term, Word};
use super::{Kind, Suggestion, is_descriptor, kinds};
use crate::map::index::Index;
use crate::map::index::descriptor::{self, Address, Malformed, shell_word};

pub(super) const PREFIX: &str = "not:";

/// A `not:` term that leaves nothing out, and why.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Idle {
    /// The term's place in the selection.
    pub(crate) term: usize,
    /// Whether the filter names one thing, and the map lacks it: the
    /// selection would take what it was to spare, so the run refuses.
    pub(crate) missed: bool,
    pub(crate) why: String,
}

/// Read `word`, which is `not:` and then `filter`.
pub(super) fn read(word: &str, filter: &str, printed: Printed<'_>) -> Result<Term, Malformed> {
    if filter.is_empty() {
        return Err(Malformed(
            "`not:` says nothing to leave out; write a filter after it, as not:class:light"
                .to_string(),
        ));
    }
    of(word, filter, term::read_inside(word, filter, printed)?)
}

/// The term `word` is, `inner` being what its `filter` reads as.
pub(super) fn of(word: &str, filter: &str, inner: Term) -> Result<Term, Malformed> {
    if is_descriptor(&inner) {
        return Err(Malformed(format!(
            "`{word}` names an object, and `not:` takes a filter; {}",
            instead(filter)
        )));
    }
    if holds_not(&inner) {
        let once = filter.replacen(PREFIX, "", 1);
        return Err(Malformed(format!(
            "`{word}` says `not:` twice; write {} to select, or {} to leave out",
            shell_word(&once),
            shell_word(&format!("{PREFIX}{once}"))
        )));
    }
    Ok(Term::Not {
        filter: filter.to_string(),
        inner: Box::new(inner),
    })
}

/// Whether a fault in `text` says what to write instead, as one in a `not:`
/// does, and so is told as it is.
pub(super) fn explains(text: &str) -> bool {
    text.starts_with(PREFIX) || text.contains("/not:")
}

fn holds_not(term: &Term) -> bool {
    match term {
        Term::Not { .. } => true,
        Term::Scoped { inner, .. } => holds_not(inner),
        _ => false,
    }
}

/// What to write in place of `not:` before the descriptor `typed`: a filter
/// that matches what it names.
fn instead(typed: &str) -> String {
    let mut address = descriptor::parse(typed).ok();
    while let Some(Address::Scoped { inner, .. }) = address {
        address = Some(*inner);
    }
    // The scope typed, if any, stands before the filter too.
    let write = |spelled: String, filter: String| {
        let scope = typed.strip_suffix(&spelled).unwrap_or_default();
        format!("write {}", shell_word(&format!("{PREFIX}{scope}{filter}")))
    };
    match address {
        Some(Address::Label(label)) => {
            write(format!("label:{label}"), format!("key:label={label}"))
        }
        Some(Address::Name(name)) => write(format!("name:{name}"), format!("key:name={name}")),
        Some(Address::Region(name)) => {
            let members = write(format!("region:{name}"), format!("in:{name}"));
            format!("{members} for what lies in the region")
        }
        Some(Address::Worldspawn) => {
            write("worldspawn".to_string(), "class:worldspawn".to_string())
        }
        Some(Address::Group(_)) => {
            "write `not:members:<name>` for what the group holds, or `not:group:<name>` for the \
             group itself"
                .to_string()
        }
        Some(Address::LayerId(_) | Address::DefaultLayer) => {
            "write `not:members:<name>` for what the layer holds, or `not:layer:<name>` for the \
             layer itself"
                .to_string()
        }
        _ if typed.starts_with('@') && !typed.contains([':', '/']) => {
            format!("write `not:{typed}/<filter>` for what lies in the group it holds")
        }
        _ => "write one that matches the object, as `not:key:label=<label>` for an entity or \
              `not:bounds:<x,y,z..x,y,z>` for a brush"
            .to_string(),
    }
}

/// Why `words`, each a `not:` term, select nothing.
pub(super) fn alone(words: &[Word]) -> Malformed {
    let words: Vec<_> = words.iter().map(|word| shell_word(&word.text)).collect();
    let typed = words.join(" ");
    Malformed(format!(
        "{typed} only leaves out; write what to select beside it, as kind:entity {typed}"
    ))
}

/// Why `filter`, read as `inner` and made ready as `held`, leaves nothing
/// out, if the map holds nothing it names. `suggestions` are those its
/// making ready gave.
pub(super) fn idle(
    index: &Index<'_>,
    filter: &str,
    (inner, held): (&Term, &Matcher),
    suggestions: &[Suggestion],
) -> Option<Idle> {
    let because = |missed: bool, why: String| {
        Some(Idle {
            // `select` knows the place, and gives it.
            term: 0,
            missed,
            why,
        })
    };
    if let Some(unknown) = suggestions.first() {
        // `key:`, `link:` and `in:` read no wildcard in the name they take.
        let by_glob = !matches!(unknown.what, "key" | "link" | "region");
        let close = unknown.did_you_mean();
        return if by_glob && holds_wildcard(&unknown.typed) {
            because(false, format!("`{filter}` names nothing in the map{close}"))
        } else {
            because(true, format!("{}{close}", unknown.lacking()))
        };
    }
    if let Some(scope) = missing_scope(inner, held) {
        return because(true, format!("no group `{scope}` in the map"));
    }
    let holds_value = matches!(innermost(inner), Term::Key { value: Some(_), .. });
    if holds_value && !index.objects().any(|object| matches(index, held, object)) {
        return because(false, format!("`{filter}` matches nothing in the map"));
    }
    None
}

/// The kinds of object a selection's other terms take.
pub(super) struct Taken {
    kinds: Vec<Kind>,
    /// Whether `kind:face` beside the other terms would select faces.
    faces_by_kind: bool,
}

impl Taken {
    /// Those every filter among `terms` can match.
    pub(super) fn by(terms: &[Term], holders: bool) -> Self {
        let mut taken = vec![
            Kind::Entity,
            Kind::Brush,
            Kind::Face,
            Kind::Group,
            Kind::Layer,
        ];
        for term in terms {
            let matched = kinds(term, holders);
            taken.retain(|kind| matched.contains(kind));
        }
        Self {
            kinds: taken,
            faces_by_kind: false,
        }
    }

    /// For a selection with no descriptor, which takes a face only where a
    /// term asks for faces.
    pub(super) fn leave_faces_unless(&mut self, asked: bool) {
        if !asked {
            self.faces_by_kind = self.kinds.contains(&Kind::Face);
            self.kinds.retain(|&kind| kind != Kind::Face);
        }
    }

    /// For one with descriptors, which name objects of the kinds `named`.
    pub(super) fn keep_named(&mut self, named: Vec<Kind>) {
        self.kinds.retain(|kind| named.contains(kind));
    }
}

/// Why `term`, if it is a `not:`, leaves nothing out of a selection that
/// takes `taken`: its filter matches only other kinds.
pub(super) fn beside(
    index: &Index<'_>,
    term: &Term,
    taken: &Taken,
    holders: bool,
) -> Option<String> {
    let (scope, filter, inner) = opened(term)?;
    let matched = kinds(inner, holders);
    // A selection that can take nothing is told so by its own message.
    if taken.kinds.is_empty() || matched.iter().any(|kind| taken.kinds.contains(kind)) {
        return None;
    }
    let inside = |kind: Kind| kinds(&Term::Members(Glob::new("*")), holders).contains(&kind);
    let asked = in_members(index, inner).filter(|_| taken.kinds.iter().copied().any(inside));
    let (but, instead) = match innermost(inner) {
        Term::Group(_) | Term::Layer(_) | Term::Link(_) => {
            let members = asked.map(|asked| {
                let members = asked
                    .choices
                    .iter()
                    .map(|(text, _)| shell_word(&format!("{scope}{PREFIX}{text}")).into_owned());
                let members: Vec<_> = members.collect();
                format!("; to leave that out, write {}", members.join(" "))
            });
            (", not what they hold", members.unwrap_or_default())
        }
        Term::Class(_) | Term::Key { .. }
            if taken.kinds.contains(&Kind::Brush) || taken.kinds.contains(&Kind::Face) =>
        {
            (", not their brushes", String::new())
        }
        Term::Normal(_) if taken.faces_by_kind => {
            ("", "; add kind:face to select faces".to_string())
        }
        _ => ("", String::new()),
    };
    Some(format!(
        "`{filter}` matches only {}{but}, and the selection takes only {}{instead}",
        listed(matched),
        listed(&taken.kinds)
    ))
}

/// The scope before a `not:`, its filter as typed, and the filter; `None`
/// for a term that is no `not:`.
fn opened(term: &Term) -> Option<(String, &str, &Term)> {
    match term {
        Term::Not { filter, inner } => Some((String::new(), filter, inner)),
        Term::Scoped { typed, inner, .. } => {
            let (scope, filter, inner) = opened(inner)?;
            Some((format!("{typed}{scope}"), filter, inner))
        }
        _ => None,
    }
}

fn listed(kinds: &[Kind]) -> String {
    let words: Vec<_> = kinds.iter().map(|kind| kind.plural()).collect();
    match words.split_last() {
        Some((last, rest)) if !rest.is_empty() => format!("{} and {last}", rest.join(", ")),
        _ => words.concat(),
    }
}

fn innermost(term: &Term) -> &Term {
    match term {
        Term::Scoped { inner, .. } => innermost(inner),
        other => other,
    }
}

/// The group a scope of `term` names and the map lacks, as typed.
fn missing_scope<'t>(term: &'t Term, held: &Matcher) -> Option<&'t str> {
    match (term, held) {
        (Term::Scoped { typed, .. }, Matcher::Nothing) => Some(typed.trim_end_matches('/')),
        (Term::Scoped { inner, .. }, Matcher::Scoped { inner: held, .. }) => {
            missing_scope(inner, held)
        }
        _ => None,
    }
}
