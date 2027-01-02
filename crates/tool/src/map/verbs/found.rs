//! What a selection finds across the maps read: the words, the objects and
//! suggestions, and the refusals over how many there are.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::fmt::Write;

use super::input::Input;
use super::json::Json;
use super::refusal::Refusal;
use crate::map::index::{Ambiguous, Index, Several};
use crate::map::output::Failure;
use crate::map::select::advice::{Advice, advice};
use crate::map::select::bound::Fault;
use crate::map::select::term::Word;
use crate::map::select::{self, Idle, Suggestion};
use crate::map::view::ObjectId;

/// A selection's words; one the grammar cannot read and no map prints as
/// a descriptor exits 2.
pub(super) fn read_words(
    input: &Input,
    indices: &[Index<'_>],
    typed: &[String],
) -> Result<Vec<Word>, Refusal> {
    let words = select::term::words(typed);
    select::term::check(&words, indices).map_err(|fault| {
        let failure = match fault {
            Fault::Malformed(malformed) => Failure::Input(malformed.0),
            Fault::Refused(message) => Failure::Refused(message),
        };
        Refusal::failure(Some(input.typed.clone()), failure)
    })?;
    Ok(words)
}

/// An ambiguous word, refused with exit 1, listing what it names.
fn ambiguous(input: &Input, map: usize, index: &Index<'_>, ambiguous: Ambiguous) -> Refusal {
    let message = match &ambiguous.several {
        Several::Groups => {
            "a path step or scope names several groups; name one of them".to_string()
        }
        Several::Regions(text) => {
            format!("`in:{text}` names several regions; name one of them by its descriptor")
        }
    };
    let file = &input.maps[map].file;
    Refusal {
        file: Some(file.clone()),
        failure: Failure::Refused(message),
        candidates: ambiguous
            .objects
            .iter()
            .map(|&object| (file.clone(), index.descriptor(object).to_string()))
            .collect(),
        with_files: false,
        counts: Vec::new(),
        line: None,
        midway: false,
    }
}

/// The objects a selection names across every map read.
pub(super) struct Found {
    /// `(map, object)`, in path then file order. None when a descriptor
    /// names nothing, whatever the others name.
    pub(super) objects: Vec<(usize, ObjectId)>,
    /// The descriptors, as typed, that name nothing in any map.
    missing: Vec<String>,
    /// Whether each object was named by a descriptor of its own, so that
    /// several need no `--all`.
    one_by_one: bool,
    /// The suggestions every map gave, for a term that names nothing in any.
    suggestions: Vec<Suggestion>,
    /// For a selection that finds nothing, the terms that would.
    advice: Vec<Advice>,
    /// What to say of each `not:` term that left nothing out. A verb that
    /// prints no other suggestion prints these where `find` prints its own.
    pub(super) idle: Vec<String>,
}

impl Found {
    /// Why nothing was found, naming the descriptors that name nothing, or
    /// else the whole selection, with every suggestion.
    pub(super) fn nothing_matches(&self, typed: &[String]) -> String {
        let named = if self.missing.is_empty() {
            typed.join(" ")
        } else {
            self.missing.join("` or `")
        };
        let mut message = format!("nothing matches `{named}`");
        for hint in self.hints() {
            let _ = write!(message, "; {hint}");
        }
        message
    }

    fn hints(&self) -> impl Iterator<Item = String> + '_ {
        let suggestions = self.suggestions.iter().map(Suggestion::to_string);
        suggestions.chain(self.advice.iter().map(Advice::to_string))
    }

    /// What a verb that prints an empty result, and does not refuse, says
    /// beside it. A descriptor that names nothing is named when the
    /// selection holds other terms, since it hides what they match.
    pub(super) fn suggestions(&self, typed: &[String]) -> Vec<String> {
        let missing = self.missing.iter().filter(|_| typed.len() > 1);
        missing
            .map(|word| format!("nothing matches `{word}`, so the selection holds nothing"))
            .chain(self.hints())
            .chain(self.idle.iter().cloned())
            .collect()
    }
}

/// The objects `words` select in every map read. A `not:` that names one
/// thing no map holds refuses, whatever the verb: the rest of the selection
/// would take what it was to spare.
pub(super) fn find_all(
    input: &Input,
    indices: &[Index<'_>],
    words: &[Word],
) -> Result<Found, Refusal> {
    let mut objects = Vec::new();
    let mut suggestions: Option<Vec<Suggestion>> = None;
    let mut idle: Option<Vec<Idle>> = None;
    // Per word: the maps that read it as a descriptor, the objects it names
    // in them all, and those of them the filters keep.
    let mut descriptors = vec![(0, 0, 0); words.len()];
    let mut named_in_each = true;
    for (map, index) in indices.iter().enumerate() {
        let terms = select::term::terms(index, words);
        let selection = select::select(index, &terms)
            .map_err(|refused| ambiguous(input, map, index, refused))?;
        named_in_each &= !selection.descriptors.is_empty();
        for held in &selection.descriptors {
            let (maps, named, kept) = &mut descriptors[held.term];
            *maps += 1;
            *named += held.named;
            // What a recipe's name holds counts as one.
            *kept += if held.together {
                held.kept.min(1)
            } else {
                held.kept
            };
        }
        objects.extend(selection.objects.into_iter().map(|object| (map, object)));
        // A suggestion stands when the term named nothing in any map.
        suggestions = Some(match suggestions {
            None => selection.suggestions,
            Some(kept) => kept
                .into_iter()
                .filter(|kept| {
                    selection
                        .suggestions
                        .iter()
                        .any(|other| other.what == kept.what && other.typed == kept.typed)
                })
                .collect(),
        });
        // So does a `not:` that leaves nothing out, and it missed only when
        // it did in every map.
        idle = Some(match idle {
            None => selection.idle,
            Some(kept) => kept
                .into_iter()
                .filter_map(|kept| {
                    let mut others = selection.idle.iter();
                    let other = others.find(|other| other.term == kept.term)?;
                    Some(if other.missed { kept } else { other.clone() })
                })
                .collect(),
        });
    }
    let (missed, idle): (Vec<Idle>, Vec<Idle>) = idle
        .unwrap_or_default()
        .into_iter()
        .partition(|idle| idle.missed);
    let told = |idle: &[Idle], leaves: &str| -> Vec<String> {
        idle.iter()
            .map(|idle| {
                format!(
                    "`{}` {leaves} nothing out: {}",
                    words[idle.term].text, idle.why
                )
            })
            .collect()
    };
    if !missed.is_empty() {
        return Err(Refusal::failure(
            Some(input.typed.clone()),
            Failure::Refused(told(&missed, "would leave").join("; ")),
        ));
    }
    let missing: Vec<String> = words
        .iter()
        .zip(&descriptors)
        .filter(|(_, (maps, named, _))| *maps == indices.len() && *named == 0)
        .map(|(word, _)| word.text.clone())
        .collect();
    let mut found = Found {
        objects,
        one_by_one: named_in_each && descriptors.iter().all(|(_, _, kept)| *kept <= 1),
        suggestions: suggestions.unwrap_or_default(),
        advice: Vec::new(),
        idle: told(&idle, "leaves"),
        missing,
    };
    if !found.missing.is_empty() {
        found.objects.clear();
    } else if found.objects.is_empty() {
        for (map, index) in indices.iter().enumerate() {
            let given =
                advice(index, words).map_err(|refused| ambiguous(input, map, index, refused))?;
            for advice in given {
                if !found.advice.contains(&advice) {
                    found.advice.push(advice);
                }
            }
        }
    }
    Ok(found)
}

pub(super) fn suggestions_text(suggestions: &[String]) -> String {
    suggestions
        .iter()
        .map(|suggestion| format!("postretro map: {suggestion}\n"))
        .collect()
}

pub(super) fn suggestions_json(suggestions: &[String]) -> Json {
    Json::Array(suggestions.iter().cloned().map(Json::Str).collect())
}

/// A selection that must name exactly one object, or any number with
/// `--all` or by descriptors that each name one. `all` is `None` where the
/// verb takes one object and no `--all`.
pub(super) fn exactly_one(
    input: &Input,
    indices: &[Index<'_>],
    found: &Found,
    words: &[String],
    all: Option<bool>,
) -> Result<(), Refusal> {
    if found.objects.is_empty() {
        return Err(Refusal::failure(
            Some(input.typed.clone()),
            Failure::Refused(found.nothing_matches(words)),
        ));
    }
    let several = all.is_some_and(|all| all || found.one_by_one);
    if found.objects.len() > 1 && !several {
        let advice = if all.is_some() {
            "name one, or pass --all"
        } else {
            "name one"
        };
        return Err(Refusal {
            file: Some(input.typed.clone()),
            failure: Failure::Refused(format!(
                "`{}` matches {} objects; {advice}",
                words.join(" "),
                found.objects.len()
            )),
            candidates: found
                .objects
                .iter()
                .map(|&(map, object)| {
                    (
                        input.maps[map].file.clone(),
                        indices[map].descriptor(object).to_string(),
                    )
                })
                .collect(),
            with_files: input.is_directory,
            counts: Vec::new(),
            line: None,
            midway: false,
        });
    }
    Ok(())
}
