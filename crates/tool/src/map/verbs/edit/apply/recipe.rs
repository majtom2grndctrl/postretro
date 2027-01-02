//! A recipe's text: one edit verb a line, as typed after `postretro map` and
//! without the map, quoted as a shell quotes. Every line is read, and its
//! arguments checked, before any runs.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use std::collections::HashMap;
use std::ffi::OsString;

use super::super::opening::{Map, MapSource, Opening};
use super::super::{EDIT_VERBS, OPTION_TERMS, Session, plan};
use crate::map::output::Failure;
use crate::map::select::bound::is_name;
use crate::map::verbs::args::{self, Args, map_place};
use crate::map::verbs::refusal::Refusal;
use crate::map::verbs::{VERBS, spec};

/// One line that edits.
#[derive(Debug)]
pub(super) struct Line {
    pub(super) number: usize,
    /// The name it binds to what it makes.
    pub(super) binds: Option<String>,
    pub(super) verb: String,
    pub(super) args: Args,
}

/// Edit verbs that make or span files, and `merge-brushes`: `apply` writes
/// its one map alone.
const ALONE: &[&str] = &[
    "new",
    "rename-texture",
    "merge-brushes",
    "apply",
    "extract",
    "update-prefabs",
    "merge",
];

/// Read the recipe at `path` for `map`, as the caller typed it. A malformed
/// line exits 2, and one that asks for what a recipe does not do exits 1.
pub(super) fn read(path: &str, map: &str) -> Result<Vec<Line>, Refusal> {
    let fail = |failure| Refusal::failure(Some(path.to_string()), failure);
    let bytes = std::fs::read(path)
        .map_err(|error| fail(Failure::Input(format!("the recipe does not read: {error}"))))?;
    let text = String::from_utf8(bytes)
        .map_err(|_| fail(Failure::Input("the recipe is not UTF-8 text".to_string())))?;
    if text.contains('\0') {
        let message = "the recipe holds a NUL character, which no command takes";
        return Err(fail(Failure::Input(message.to_string())));
    }
    if text.contains('\r') && !text.contains('\n') {
        let message = "the recipe's lines end in bare carriage returns (classic Mac OS); \
                       convert them to LF or CRLF";
        return Err(fail(Failure::Input(message.to_string())));
    }
    parse(&text, map).map_err(|(number, failure)| fail(failure).on_line(number))
}

/// The lines of `text`, or the first line at fault: a malformed one before
/// one that asks for what a recipe does not do.
pub(super) fn parse(text: &str, map: &str) -> Result<Vec<Line>, (usize, Failure)> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut lines = Vec::new();
    let mut bound: HashMap<String, usize> = HashMap::new();
    let blank = Opening::blank();
    let mut refused = None;
    for (at, typed) in text.lines().enumerate() {
        let number = at + 1;
        let line = match line(number, typed, map, &blank) {
            Ok(Some(line)) => line,
            Ok(None) => continue,
            Err(failure @ Failure::Refused(_)) => {
                refused.get_or_insert((number, failure));
                continue;
            }
            Err(failure) => return Err((number, failure)),
        };
        if let Some(name) = &line.binds
            && let Some(first) = bound.insert(name.clone(), number)
        {
            let message = format!(
                "line {first} binds `{name}` already; give what this line makes a name of its own"
            );
            refused.get_or_insert((number, Failure::Refused(message)));
        }
        lines.push(line);
    }
    refused.map_or(Ok(lines), Err)
}

/// One line read; `None` for a blank or comment line. `blank` is a map with
/// nothing in it.
fn line(number: usize, typed: &str, map: &str, blank: &Opening) -> Result<Option<Line>, Failure> {
    let malformed = |message: String| Failure::Input(message);
    let mut words = words(typed).map_err(malformed)?;
    let binds = binding(&mut words).map_err(malformed)?;
    if words.is_empty() {
        return match binds {
            Some(name) => Err(malformed(format!("`{name} =` needs an edit verb after it"))),
            None => Ok(None),
        };
    }
    let verb = words.remove(0);
    if ALONE.contains(&verb.as_str()) || VERBS.contains(&verb.as_str()) {
        return Err(Failure::Refused(format!(
            "`{verb}` is no line of a recipe, which only edits its one map; run it alone, as \
             `postretro map {verb}`"
        )));
    }
    if !EDIT_VERBS.contains(&verb.as_str()) {
        return Err(malformed(match verb.as_str() {
            "postretro" | "map" => "a line starts at the verb, without `postretro map`".to_string(),
            _ => format!("unknown map command `{verb}`"),
        }));
    }
    let words = words.into_iter().map(OsString::from).collect();
    let args = args::parse(&verb, words, &spec(&verb)).map_err(malformed)?;
    if args.help {
        return Err(malformed("a recipe line takes no --help".to_string()));
    }
    let of_the_run = match (args.json, args.switch("--dry-run")) {
        (true, _) => Some("--json"),
        (_, true) => Some("--dry-run"),
        _ => None,
    };
    if let Some(option) = of_the_run {
        return Err(malformed(format!(
            "{option} belongs to the whole run: pass it to `apply`, not on a line"
        )));
    }
    let first = args.positionals.get(map_place(&verb));
    if let Some(word) = first.filter(|word| names_map(word, map)) {
        return Err(malformed(format!(
            "`{word}` is a map, and a line names none: every line edits the map given to `apply`"
        )));
    }
    if let Some(fault) = word_fault(&verb, &args, blank) {
        return Err(malformed(fault));
    }
    Ok(Some(Line {
        number,
        binds,
        verb,
        args,
    }))
}

/// What is wrong with a line's words whatever map it runs on: on `blank` a
/// verb gets as far as its words take it.
fn word_fault(verb: &str, args: &Args, blank: &Opening) -> Option<String> {
    let map = Map::of(MapSource::Standing(blank));
    let planned = plan(verb, args, &map).err();
    // A verb that selects nothing reads no option.
    let mut session = Session::new(blank, args);
    let options = OPTION_TERMS.iter().filter_map(|option| {
        let typed = args.value(option)?;
        session.select_option(option, typed).err()
    });
    planned
        .into_iter()
        .chain(options)
        .find_map(|refusal| match refusal.failure {
            Failure::Usage(message) | Failure::Input(message) => Some(message),
            Failure::Refused(_) => None,
        })
}

/// Whether a line's first word is a map's path, where its selection goes.
fn names_map(word: &str, map: &str) -> bool {
    word == map || word.ends_with(".map") && !word.contains([':', '='])
}

/// Take a leading `<name> =` off `words`.
fn binding(words: &mut Vec<String>) -> Result<Option<String>, String> {
    let apart = |name: &str| format!("a binding's `=` stands between blanks: `{name} = <verb> …`");
    let Some(first) = words.first() else {
        return Ok(None);
    };
    if let Some((name, _)) = first.split_once('=')
        && is_name(name)
    {
        return Err(apart(name));
    }
    let Some(second) = words.get(1).filter(|word| word.starts_with('=')) else {
        return Ok(None);
    };
    let name = first.clone();
    if let Some(bare) = name.strip_prefix('@')
        && is_name(bare)
    {
        return Err(format!(
            "a binding takes the bare name, `{bare} = <verb> …`; `@{bare}` selects what it holds"
        ));
    }
    if !is_name(&name) {
        return Err(format!(
            "`{name}` is no name to bind: a letter, then letters, digits or `_`"
        ));
    }
    if second != "=" {
        return Err(apart(&name));
    }
    words.drain(..2);
    Ok(Some(name))
}

/// The words of one line, split as a shell splits them. A word that starts
/// with `#` opens a comment. What a shell would act on instead of passing
/// along is malformed, since a recipe has no shell to act on it.
pub(super) fn words(line: &str) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut chars = line.chars().peekable();
    while let Some(next) = chars.next() {
        match next {
            ' ' | '\t' => words.extend(word.take()),
            '#' if word.is_none() => break,
            '\'' => {
                let held = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some('\'') => break,
                        Some(inner) => held.push(inner),
                        None => return Err("a `'` is never closed on its line".to_string()),
                    }
                }
            }
            '"' => {
                let held = word.get_or_insert_default();
                loop {
                    match chars.next() {
                        Some('"') => break,
                        Some('\\') => match chars.next() {
                            Some(escaped @ ('"' | '\\' | '$' | '`')) => held.push(escaped),
                            Some(other) => held.extend(['\\', other]),
                            None => return Err("a `\"` is never closed on its line".to_string()),
                        },
                        Some(active @ ('$' | '`')) => return Err(inactive(active, &mut chars)),
                        Some(inner) => held.push(inner),
                        None => return Err("a `\"` is never closed on its line".to_string()),
                    }
                }
            }
            '\\' => match chars.next() {
                Some(escaped) => word.get_or_insert_default().push(escaped),
                None => {
                    return Err(
                        "a line ends in `\\`, and a recipe's line is one command: type it on one \
                         line"
                            .to_string(),
                    );
                }
            },
            '$' | '`' | ';' | '&' | '|' | '<' | '>' | '(' | ')' => {
                return Err(inactive(next, &mut chars));
            }
            other => word.get_or_insert_default().push(other),
        }
    }
    words.extend(word);
    Ok(words)
}

/// Why `character`, which a shell acts on, is malformed in a recipe.
fn inactive(character: char, rest: &mut impl Iterator<Item = char>) -> String {
    let name: String = rest
        .take_while(|next| next.is_ascii_alphanumeric() || *next == '_')
        .collect();
    if character == '$' && is_name(&name) {
        return format!(
            "a recipe has no variables: `@{name}` selects what a line bound to `{name}` made, and \
             '${name}' in single quotes is the text"
        );
    }
    format!(
        "`{character}` does nothing in a recipe; put the word in single quotes to mean the text"
    )
}
