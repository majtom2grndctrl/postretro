//! The shared front end for the read and edit verbs: arguments, which maps to
//! read, refusals, dispatch, and the lost-write warning. The edit verbs'
//! writes live in `edit/`.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod args;
#[cfg(test)]
mod changes_tests;
pub(crate) mod edit;
#[cfg(test)]
mod guide_tests;
pub(crate) mod help;
pub(crate) mod json;
mod leaks;
mod read;
#[cfg(test)]
mod refs_tests;
mod render;
#[cfg(test)]
mod tests;
mod walk;

use std::ffi::OsString;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use args::{Args, Spec};
use json::{Fields, Json};

use crate::map::document::Document;
use crate::map::index::descriptor::shell_word;
use crate::map::index::{Ambiguous, Index, Several};
use crate::map::output::{Failure, Output};
use crate::map::select::{self, Suggestion, Word};
use crate::map::view::ObjectId;

/// Every read verb, for dispatch and help. Edit verbs are in
/// [`edit::EDIT_VERBS`].
pub(crate) const VERBS: &[&str] = &[
    "ls", "show", "get", "find", "textures", "stats", "measure", "notes", "refs", "diff",
    "changes", "render", "leaks",
];

/// One map as read, and how to name it.
pub(crate) struct Loaded {
    /// The path as the walk reached it, from what the caller typed.
    pub(crate) file: String,
    pub(crate) document: Document,
}

/// What a run read: one map, or a directory's maps.
pub(crate) struct Input {
    /// The path as typed.
    pub(crate) typed: String,
    pub(crate) is_directory: bool,
    pub(crate) maps: Vec<Loaded>,
}

/// Read the map, or every map under the directory. One that cannot be read
/// as an editable map fails the whole run, naming it.
pub(crate) fn load(
    path: &Path,
    directory_allowed: bool,
) -> Result<Input, (Option<String>, Failure)> {
    let typed = path.display().to_string();
    let is_directory = path.is_dir();
    if is_directory && !directory_allowed {
        return Err((
            Some(typed),
            Failure::Input("this verb reads one map, not a directory".to_string()),
        ));
    }
    let paths: Vec<PathBuf> = if is_directory {
        walk::maps_under(path).map_err(|message| (Some(typed.clone()), Failure::Input(message)))?
    } else {
        vec![path.to_path_buf()]
    };
    let mut maps = Vec::with_capacity(paths.len());
    for path in paths {
        let file = path.display().to_string();
        let read = std::fs::read(&path)
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                String::from_utf8(bytes)
                    .map_err(|_| "not UTF-8 text; the compiler refuses it too".to_string())
            })
            .and_then(|text| Document::parse(text).map_err(|error| error.to_string()));
        match read {
            Ok(document) => maps.push(Loaded { file, document }),
            Err(message) => return Err((Some(file), Failure::Input(message))),
        }
    }
    Ok(Input {
        typed,
        is_directory,
        maps,
    })
}

/// Run one read or edit verb.
pub(crate) fn execute(verb: &str, args: Vec<OsString>) -> Output {
    execute_with(verb, args, &edit::Seams::system())
}

/// [`execute`] with the run's reach outside the map given.
pub(crate) fn execute_with(verb: &str, args: Vec<OsString>, seams: &edit::Seams<'_>) -> Output {
    let json = args.iter().any(|arg| arg == "--json");
    let spec = spec(verb);
    let args = match args::parse(verb, args, &spec) {
        Ok(args) => args,
        Err(message) => return Output::failure(None, &Failure::Usage(message), json),
    };
    if args.help {
        // `face set --help` and `face align --help` have their own text.
        let name = match (verb, args.positionals.first()) {
            ("face", Some(command)) if edit::FACE_COMMANDS.contains(&command.as_str()) => {
                format!("face {command}")
            }
            _ => verb.to_string(),
        };
        return Output {
            code: 0,
            stdout: format!("{}\n", help::verb(&name)),
            stderr: String::new(),
        };
    }
    // A lost write is reported before the run reads anything, so a refusal
    // carries it too, and a write cannot hide it.
    let lost = lost_writes(verb, &args, seams);
    let result = match verb {
        verb if edit::EDIT_VERBS.contains(&verb) => edit::execute(verb, &args, seams),
        "ls" => read::ls(&args),
        "find" => read::find(&args),
        "show" => read::show(&args),
        "get" => read::get(&args),
        "textures" => read::textures(&args),
        "stats" => read::stats(&args),
        "measure" => read::measure(&args),
        "notes" => read::notes(&args),
        "refs" => read::refs(&args),
        "diff" => read::diff(&args),
        "changes" => read::changes(&args),
        "render" => render::render(&args),
        "leaks" => leaks::leaks(&args, seams),
        _ => Err(Refusal::failure(
            None,
            Failure::Usage(format!("unknown map command `{verb}`")),
        )),
    };
    let mut output = match result {
        Ok(output) => output,
        Err(refusal) => refusal.output(args.json),
    };
    output.stderr.insert_str(0, &lost);
    output
}

/// The lost-write warning for each map the run names, as stderr lines.
fn lost_writes(verb: &str, args: &Args, seams: &edit::Seams<'_>) -> String {
    let Some(root) = &seams.cache else {
        return String::new();
    };
    let paths = match verb {
        // It reads each map's record itself, once per map however many
        // paths reach it; its first two words are texture names.
        "rename-texture" => return String::new(),
        "diff" => &args.positionals[..args.positionals.len().min(2)],
        // `brush <shape> <map>`, `face <command> <map>`.
        "brush" | "face" => {
            &args.positionals[args.positionals.len().min(1)..args.positionals.len().min(2)]
        }
        _ => &args.positionals[..args.positionals.len().min(1)],
    };
    let mut out = String::new();
    for typed in paths {
        let path = Path::new(typed);
        let maps: Vec<PathBuf> = if path.is_dir() {
            walk::maps_under(path).unwrap_or_default()
        } else {
            vec![path.to_path_buf()]
        };
        for map in maps {
            if let Some(loss) = crate::map::lost_write::lost_on_disk(root, &map) {
                out.push_str(&loss.warning(&map.display().to_string()));
            }
        }
    }
    out
}

fn spec(verb: &str) -> Spec {
    match verb {
        "show" | "get" => Spec {
            all: true,
            ..Spec::default()
        },
        "measure" => Spec {
            second: true,
            ..Spec::default()
        },
        "changes" => Spec {
            valued: &["--since"],
            ..Spec::default()
        },
        "render" => Spec {
            valued: &["--plan", "--section", "--elevation", "-o"],
            switches: &["--marks"],
            ..Spec::default()
        },
        "leaks" => Spec {
            valued: &["--from", "--prl-build"],
            switches: &["--pointfile"],
            ..Spec::default()
        },
        // Every face named the old name is renamed: no selection, no --all.
        "rename-texture" => Spec {
            switches: edit::switches(verb),
            valued: edit::valued(verb),
            ..Spec::default()
        },
        verb if edit::EDIT_VERBS.contains(&verb) => Spec {
            all: true,
            switches: edit::switches(verb),
            valued: edit::valued(verb),
            ..Spec::default()
        },
        _ => Spec::default(),
    }
}

/// A run that did not finish: why, and for an ambiguous selection, the
/// candidates.
pub(crate) struct Refusal {
    file: Option<String>,
    failure: Failure,
    /// `(file, descriptor)`.
    candidates: Vec<(String, String)>,
    /// Whether candidates print their file.
    with_files: bool,
    /// Counts by class, for a render refused over its mark ceiling.
    counts: Vec<(String, usize)>,
}

impl Refusal {
    pub(crate) fn failure(file: Option<String>, failure: Failure) -> Self {
        Self {
            file,
            failure,
            candidates: Vec::new(),
            with_files: false,
            counts: Vec::new(),
        }
    }

    pub(crate) fn with_counts(mut self, counts: Vec<(String, usize)>) -> Self {
        self.counts = counts;
        self
    }

    /// The refusal as one of a run's problems, its candidates after it;
    /// `None` for bad input or arguments, which fail the run alone with
    /// exit status 2.
    pub(crate) fn as_problem(&self) -> Option<String> {
        let Failure::Refused(message) = &self.failure else {
            return None;
        };
        let mut problem = message.clone();
        if !self.candidates.is_empty() {
            let names: Vec<String> = self
                .candidates
                .iter()
                .map(|(_, descriptor)| shell_word(descriptor).into_owned())
                .collect();
            let _ = write!(problem, ": {}", names.join(", "));
        }
        Some(problem)
    }

    pub(crate) fn output(self, json: bool) -> Output {
        let mut output = Output::failure(self.file.as_deref(), &self.failure, false);
        for (file, descriptor) in &self.candidates {
            let descriptor = shell_word(descriptor);
            if self.with_files {
                let _ = writeln!(output.stderr, "  {file}: {descriptor}");
            } else {
                let _ = writeln!(output.stderr, "  {descriptor}");
            }
        }
        if json {
            let (kind, message) = match &self.failure {
                Failure::Usage(message) | Failure::Input(message) => ("input", message),
                Failure::Refused(message) => ("refused", message),
            };
            let mut error = Fields::new()
                .with("kind", kind)
                .with("message", message.as_str());
            if !self.candidates.is_empty() {
                let candidates: Vec<Json> = self
                    .candidates
                    .iter()
                    .map(|(file, descriptor)| {
                        Fields::new()
                            .with("file", file.as_str())
                            .with("descriptor", Json::descriptor(descriptor))
                            .build()
                    })
                    .collect();
                error.push("candidates", Json::Array(candidates));
            }
            if !self.counts.is_empty() {
                let mut counts = Fields::new();
                for (class, count) in &self.counts {
                    counts.push(class, *count);
                }
                error.push("counts", counts);
            }
            output.stdout = Fields::new()
                .with("file", self.file.clone())
                .with("error", error)
                .build()
                .to_json();
        }
        output
    }
}

fn usage(message: impl Into<String>) -> Refusal {
    Refusal::failure(None, Failure::Usage(message.into()))
}

fn loaded(path: &str, directory_allowed: bool) -> Result<Input, Refusal> {
    load(Path::new(path), directory_allowed)
        .map_err(|(file, failure)| Refusal::failure(file, failure))
}

/// A selection's words; one the grammar cannot read and no map prints as
/// a descriptor exits 2.
fn read_words(
    input: &Input,
    indices: &[Index<'_>],
    typed: &[String],
) -> Result<Vec<Word>, Refusal> {
    let words = select::words(typed);
    select::check(&words, indices).map_err(|malformed| {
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

fn printed(code: i32, stdout: String, stderr: String) -> Output {
    Output {
        code,
        stdout,
        stderr,
    }
}

/// The objects a selection names across every map read, with the
/// suggestions every map gave.
struct Found {
    /// `(map, object)`, in path then file order.
    objects: Vec<(usize, ObjectId)>,
    suggestions: Vec<Suggestion>,
}

fn find_all(input: &Input, indices: &[Index<'_>], words: &[Word]) -> Result<Found, Refusal> {
    let mut objects = Vec::new();
    let mut suggestions: Option<Vec<Suggestion>> = None;
    for (map, index) in indices.iter().enumerate() {
        let terms = select::terms(index, words);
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

fn indices(input: &Input) -> Vec<Index<'_>> {
    input
        .maps
        .iter()
        .map(|map| Index::build(&map.document))
        .collect()
}

fn suggestions_text(suggestions: &[Suggestion]) -> String {
    suggestions
        .iter()
        .map(|suggestion| format!("postretro map: {suggestion}\n"))
        .collect()
}

fn suggestions_json(suggestions: &[Suggestion]) -> Json {
    Json::Array(
        suggestions
            .iter()
            .map(|suggestion| Json::Str(suggestion.to_string()))
            .collect(),
    )
}

/// A selection that must name exactly one object, or any number with
/// `--all`. `all` is `None` for a verb that takes no `--all`.
fn exactly_one(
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

fn path_and_terms(
    args: &Args,
    verb: &str,
    terms_required: bool,
) -> Result<(String, Vec<String>), Refusal> {
    let mut positionals = args.positionals.iter();
    let path = positionals
        .next()
        .ok_or_else(|| usage(format!("{verb} needs a map or a directory")))?
        .clone();
    let terms: Vec<String> = positionals.cloned().collect();
    if terms_required && terms.is_empty() {
        return Err(usage(format!("{verb} needs a selection")));
    }
    Ok((path, terms))
}
