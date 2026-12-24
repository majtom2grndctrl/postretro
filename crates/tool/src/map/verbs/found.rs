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
use crate::map::select::term::Word;
use crate::map::select::{self, Suggestion};
use crate::map::view::ObjectId;

/// A selection's words; one the grammar cannot read and no map prints as
/// a descriptor exits 2.
pub(super) fn read_words(
    input: &Input,
    indices: &[Index<'_>],
    typed: &[String],
) -> Result<Vec<Word>, Refusal> {
    let words = select::term::words(typed);
    select::term::check(&words, indices).map_err(|malformed| {
        Refusal::failure(Some(input.typed.clone()), Failure::Input(malformed.0))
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
    }
}

/// The objects a selection names across every map read, with the
/// suggestions every map gave.
pub(super) struct Found {
    /// `(map, object)`, in path then file order.
    pub(super) objects: Vec<(usize, ObjectId)>,
    pub(super) suggestions: Vec<Suggestion>,
}

pub(super) fn find_all(
    input: &Input,
    indices: &[Index<'_>],
    words: &[Word],
) -> Result<Found, Refusal> {
    let mut objects = Vec::new();
    let mut suggestions: Option<Vec<Suggestion>> = None;
    for (map, index) in indices.iter().enumerate() {
        let terms = select::term::terms(index, words);
        let selection = select::select(index, &terms)
            .map_err(|refused| ambiguous(input, map, index, refused))?;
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
    }
    Ok(Found {
        objects,
        suggestions: suggestions.unwrap_or_default(),
    })
}

pub(super) fn suggestions_text(suggestions: &[Suggestion]) -> String {
    suggestions
        .iter()
        .map(|suggestion| format!("postretro map: {suggestion}\n"))
        .collect()
}

pub(super) fn suggestions_json(suggestions: &[Suggestion]) -> Json {
    Json::Array(
        suggestions
            .iter()
            .map(|suggestion| Json::Str(suggestion.to_string()))
            .collect(),
    )
}

/// A selection that must name exactly one object, or any number with
/// `--all`. `all` is `None` for a verb that takes no `--all`.
pub(super) fn exactly_one(
    input: &Input,
    indices: &[Index<'_>],
    found: &Found,
    words: &[String],
    all: Option<bool>,
) -> Result<(), Refusal> {
    if found.objects.is_empty() {
        let mut message = format!("nothing matches `{}`", words.join(" "));
        for suggestion in &found.suggestions {
            let _ = write!(message, "; {suggestion}");
        }
        return Err(Refusal::failure(
            Some(input.typed.clone()),
            Failure::Refused(message),
        ));
    }
    if found.objects.len() > 1 && all != Some(true) {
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
        });
    }
    Ok(())
}
