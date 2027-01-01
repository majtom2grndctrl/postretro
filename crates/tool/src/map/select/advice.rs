//! The advice for a selection that asks a group or layer for what only its
//! members have, as `group:lamp class:light` does: `group:`, `layer:` and
//! `link:` select the containers themselves, and `members:` what they hold.
//! Beside a group's own descriptor, the term goes inside its scope instead.
//!
//! See: context/lib/build_pipeline.md §Read surface

use super::glob::Glob;
use super::matcher::containers;
use super::select;
use super::term::{self, Term, Word, check, terms};
use crate::map::index::descriptor::{Address, shell_word};
use crate::map::index::{Ambiguous, Index};
use crate::map::view::ObjectId;

/// At most this many `members:` terms tried for one `link:`, whose groups may
/// each have a name of their own.
const LIMIT: usize = 3;

/// A term that names groups or layers, and what selects something in its
/// place.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Advice {
    /// The `members:` terms to type instead.
    Members {
        typed: String,
        /// What the term selects: `groups` or `layers`.
        containers: &'static str,
        members: Vec<String>,
    },
    /// A group's descriptor, and the other words scoped to it.
    Scoped { typed: String, words: Vec<String> },
}

impl std::fmt::Display for Advice {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let quoted = |terms: &[String], between: &str| {
            let terms: Vec<_> = terms.iter().map(|term| shell_word(term)).collect();
            terms.join(between)
        };
        match self {
            Self::Members {
                typed,
                containers,
                members,
            } => write!(
                formatter,
                "`{typed}` selects {containers}, not what they hold; for that, select {}",
                quoted(members, " or ")
            ),
            Self::Scoped { typed, words } => write!(
                formatter,
                "`{typed}` selects the group, not what it holds; for that, select {}",
                quoted(words, " ")
            ),
        }
    }
}

/// For a selection that matches nothing: each term naming a group or layer
/// that would match by what it holds.
pub(crate) fn advice(index: &Index<'_>, words: &[Word]) -> Result<Vec<Advice>, Ambiguous> {
    let terms = &terms(index, words)[..];
    let mut advice = Vec::new();
    for (place, term) in terms.iter().enumerate() {
        if names_group(term) && terms.len() > 1 {
            let typed = &words[place].text;
            let others = words.iter().enumerate().filter(|(at, _)| *at != place);
            let scoped: Vec<String> = others
                .map(|(_, word)| format!("{typed}/{}", word.text))
                .collect();
            let read = term::words(&scoped);
            if check(&read, std::slice::from_ref(index)).is_ok()
                && !select(index, &term::terms(index, &read))?
                    .objects
                    .is_empty()
            {
                advice.push(Advice::Scoped {
                    typed: typed.clone(),
                    words: scoped,
                });
            }
            continue;
        }
        let Some(asked) = in_members(index, term) else {
            continue;
        };
        let mut members = Vec::new();
        for (text, choice) in asked.choices.into_iter().take(LIMIT) {
            let mut tried = terms.to_vec();
            tried[place] = choice;
            if !select(index, &tried)?.objects.is_empty() {
                members.push(text);
            }
        }
        if !members.is_empty() {
            advice.push(Advice::Members {
                typed: asked.typed,
                containers: asked.containers,
                members,
            });
        }
    }
    Ok(advice)
}

/// Whether a term is one group's descriptor.
fn names_group(term: &Term) -> bool {
    match term {
        Term::Descriptor(Address::Group(_)) => true,
        Term::Printed(objects) | Term::Bound(objects) => {
            matches!(objects[..], [ObjectId::Group(_)])
        }
        _ => false,
    }
}

/// A term that names groups or layers.
pub(super) struct Asked {
    typed: String,
    containers: &'static str,
    /// The `members:` terms for what they hold, each as text and read.
    pub(super) choices: Vec<(String, Term)>,
}

/// A `group:`, `layer:` or `link:` term and its `members:` terms: a glob as
/// typed, a link's groups by their names. `None` for any other term.
pub(super) fn in_members(index: &Index<'_>, term: &Term) -> Option<Asked> {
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
