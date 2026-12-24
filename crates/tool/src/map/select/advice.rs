//! The advice for a selection that asks a group or layer for what only its
//! members have, as `group:lamp class:light` does: `group:`, `layer:` and
//! `link:` select the containers themselves, and `members:` what they hold.
//!
//! See: context/lib/build_pipeline.md §Read surface

use super::glob::Glob;
use super::matcher::containers;
use super::select;
use super::term::Term;
use crate::map::index::descriptor::shell_word;
use crate::map::index::{Ambiguous, Index};
use crate::map::view::ObjectId;

/// At most this many `members:` terms tried for one `link:`, whose groups may
/// each have a name of their own.
const LIMIT: usize = 3;

/// A term that names groups or layers, and the `members:` terms that select
/// something in its place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Advice {
    typed: String,
    /// What the term selects: `groups` or `layers`.
    containers: &'static str,
    members: Vec<String>,
}

impl std::fmt::Display for Advice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let terms: Vec<_> = self.members.iter().map(|term| shell_word(term)).collect();
        write!(
            formatter,
            "`{}` selects {}, not what they hold; for that, select {}",
            self.typed,
            self.containers,
            terms.join(" or ")
        )
    }
}

/// For a selection that matches nothing: each term naming a group or layer
/// that `members:` in its place would make match.
pub(crate) fn advice(index: &Index<'_>, terms: &[Term]) -> Result<Vec<Advice>, Ambiguous> {
    let mut advice = Vec::new();
    for (place, term) in terms.iter().enumerate() {
        let Some(asked) = in_members(index, term) else {
            continue;
        };
        let mut members = Vec::new();
        for (text, choice) in asked.choices {
            let mut tried = terms.to_vec();
            tried[place] = choice;
            if !select(index, &tried)?.objects.is_empty() {
                members.push(text);
            }
        }
        if !members.is_empty() {
            advice.push(Advice {
                typed: asked.typed,
                containers: asked.containers,
                members,
            });
        }
    }
    Ok(advice)
}

/// A term that names groups or layers.
struct Asked {
    typed: String,
    containers: &'static str,
    /// The `members:` terms for what they hold, each as text and read.
    choices: Vec<(String, Term)>,
}

/// A `group:`, `layer:` or `link:` term and its `members:` terms: a glob as
/// typed, a link's groups by their names. `None` for any other term.
fn in_members(index: &Index<'_>, term: &Term) -> Option<Asked> {
    let members = |glob: Glob| (format!("members:{}", glob.text()), Term::Members(glob));
    match term {
        Term::Group(glob) => Some(Asked {
            typed: format!("group:{}", glob.text()),
            containers: "groups",
            choices: vec![members(glob.clone())],
        }),
        Term::Layer(glob) => Some(Asked {
            typed: format!("layer:{}", glob.text()),
            containers: "layers",
            choices: vec![members(glob.clone())],
        }),
        Term::Link(link) => {
            let mut names: Vec<&str> = containers(index, term)
                .into_iter()
                .filter_map(|object| match object {
                    ObjectId::Group(group) => Some(index.view.groups[group].name.as_str()),
                    _ => None,
                })
                .collect();
            names.sort_unstable();
            names.dedup();
            names.truncate(LIMIT);
            Some(Asked {
                typed: format!("link:{link}"),
                containers: "groups",
                choices: names
                    .into_iter()
                    .map(|name| members(Glob::new(name)))
                    .collect(),
            })
        }
        Term::Scoped {
            scope,
            typed,
            inner,
        } => {
            let asked = in_members(index, inner)?;
            let scoped = |(text, choice): (String, Term)| {
                (
                    format!("{typed}{text}"),
                    Term::Scoped {
                        scope: scope.clone(),
                        typed: typed.clone(),
                        inner: Box::new(choice),
                    },
                )
            };
            Some(Asked {
                typed: format!("{typed}{}", asked.typed),
                containers: asked.containers,
                choices: asked.choices.into_iter().map(scoped).collect(),
            })
        }
        _ => None,
    }
}
