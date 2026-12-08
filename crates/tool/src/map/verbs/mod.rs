//! The read verbs' front end: arguments, which maps to read, and output in
//! text or `--json`, following `merge-brushes`' contract. Nothing here
//! writes a map.
//!
//! See: context/lib/build_pipeline.md §Map editing

pub(crate) mod args;
#[cfg(test)]
mod changes_tests;
#[cfg(test)]
mod guide_tests;
pub(crate) mod help;
pub(crate) mod json;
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
use crate::map::query::{self, kind_name};
use crate::map::select::{self, Suggestion, Word};
use crate::map::view::ObjectId;

/// Every read verb, for dispatch and help.
pub(crate) const VERBS: &[&str] = &[
    "ls", "show", "get", "find", "textures", "stats", "measure", "notes", "refs", "diff",
    "changes", "render",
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

/// Run one read verb.
pub(crate) fn execute(verb: &str, args: Vec<OsString>) -> Output {
    let json = args.iter().any(|arg| arg == "--json");
    let spec = spec(verb);
    let args = match args::parse(verb, args, &spec) {
        Ok(args) => args,
        Err(message) => return Output::failure(None, &Failure::Usage(message), json),
    };
    if args.help {
        return Output {
            code: 0,
            stdout: format!("{}\n", help::verb(verb)),
            stderr: String::new(),
        };
    }
    let result = match verb {
        "ls" => ls(&args),
        "find" => find(&args),
        "show" => show(&args),
        "get" => get(&args),
        "textures" => textures(&args),
        "stats" => stats(&args),
        "measure" => measure(&args),
        "notes" => notes(&args),
        "refs" => refs(&args),
        "diff" => diff(&args),
        "changes" => changes(&args),
        "render" => render::render(&args),
        _ => Err(Refusal::failure(
            None,
            Failure::Usage(format!("unknown map command `{verb}`")),
        )),
    };
    match result {
        Ok(output) => output,
        Err(refusal) => refusal.output(args.json),
    }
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

fn ls(args: &Args) -> Result<Output, Refusal> {
    let (path, rest) = path_and_terms(args, "ls", false)?;
    if !rest.is_empty() {
        return Err(usage("ls takes a map or a directory and no selection"));
    }
    let input = loaded(&path, true)?;
    let files: Vec<Json> = input
        .maps
        .iter()
        .map(|map| {
            let index = Index::build(&map.document);
            let mut fields = Fields::new().with("file", map.file.as_str());
            if let Json::Object(more) = query::ls::ls(&index).build() {
                for (key, value) in more {
                    fields.push(&key, value);
                }
            }
            fields.build()
        })
        .collect();
    Ok(files_output(args.json, files))
}

/// `{"files":[…]}`, or each file's block in text.
fn files_output(json: bool, files: Vec<Json>) -> Output {
    if json {
        return printed(
            0,
            Fields::new()
                .with("files", Json::Array(files))
                .build()
                .to_json(),
            String::new(),
        );
    }
    let text = files
        .iter()
        .map(Json::to_text)
        .collect::<Vec<_>>()
        .join("\n");
    printed(0, text, String::new())
}

fn find(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "find", false)?;
    let input = loaded(&path, true)?;
    let indices = indices(&input);
    let words = read_words(&input, &indices, &typed)?;
    let found = find_all(&input, &indices, &words)?;
    if args.json {
        let objects: Vec<Json> = found
            .objects
            .iter()
            .map(|&(map, object)| {
                Fields::new()
                    .with("file", input.maps[map].file.as_str())
                    .with(
                        "descriptor",
                        Json::descriptor(indices[map].descriptor(object)),
                    )
                    .with("kind", kind_name(object))
                    .build()
            })
            .collect();
        let out = Fields::new()
            .with("objects", Json::Array(objects))
            .with("suggestions", suggestions_json(&found.suggestions))
            .build();
        return Ok(printed(0, out.to_json(), String::new()));
    }
    let mut out = String::new();
    for &(map, object) in &found.objects {
        let descriptor = indices[map].shell_descriptor(object);
        if input.is_directory {
            let _ = writeln!(out, "{}: {descriptor}", input.maps[map].file);
        } else {
            let _ = writeln!(out, "{descriptor}");
        }
    }
    Ok(printed(0, out, suggestions_text(&found.suggestions)))
}

fn show(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "show", true)?;
    let input = loaded(&path, true)?;
    let indices = indices(&input);
    let words = read_words(&input, &indices, &typed)?;
    let found = find_all(&input, &indices, &words)?;
    exactly_one(&input, &indices, &found, &typed, Some(args.all))?;
    let objects: Vec<Json> = found
        .objects
        .iter()
        .map(|&(map, object)| {
            let mut fields = Fields::new().with("file", input.maps[map].file.as_str());
            if let Json::Object(more) = query::show::show(&indices[map], object).build() {
                for (key, value) in more {
                    fields.push(&key, value);
                }
            }
            fields.build()
        })
        .collect();
    if args.json {
        return Ok(printed(
            0,
            Fields::new()
                .with("objects", Json::Array(objects))
                .build()
                .to_json(),
            String::new(),
        ));
    }
    let text = objects
        .iter()
        .map(Json::to_text)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(printed(0, text, String::new()))
}

fn get(args: &Args) -> Result<Output, Refusal> {
    let (path, mut typed) = path_and_terms(args, "get", true)?;
    let key = typed.pop().expect("terms are required");
    if typed.is_empty() {
        return Err(usage("get needs a selection and a key"));
    }
    let input = loaded(&path, true)?;
    let indices = indices(&input);
    let words = read_words(&input, &indices, &typed)?;
    let found = find_all(&input, &indices, &words)?;
    exactly_one(&input, &indices, &found, &typed, Some(args.all))?;
    let mut values = Vec::new();
    let mut lacking = Vec::new();
    for &(map, object) in &found.objects {
        let index = &indices[map];
        let entity = match object {
            ObjectId::Entity(entity) => Some(index.view.entity(entity)),
            ObjectId::Worldspawn => index.view.worldspawn_entity(),
            _ => None,
        };
        let file = input.maps[map].file.clone();
        let descriptor = index.descriptor(object).to_string();
        match entity.and_then(|entity| entity.property(&key)) {
            Some(value) => values.push((file, descriptor, value.to_string())),
            None => {
                let close = entity
                    .map(|entity| {
                        select::suggest::close_matches(
                            &key,
                            entity.properties.iter().map(|(name, _)| name.as_str()),
                        )
                    })
                    .unwrap_or_default();
                lacking.push((file, descriptor, close));
            }
        }
    }
    if !args.all
        && let Some((file, descriptor, close)) = lacking.first()
    {
        let mut message = format!("{} has no key `{key}`", shell_word(descriptor));
        if !close.is_empty() {
            let quoted: Vec<String> = close.iter().map(|name| format!("`{name}`")).collect();
            let _ = write!(message, "; did you mean {}?", quoted.join(", "));
        }
        return Err(Refusal::failure(
            Some(file.clone()),
            Failure::Refused(message),
        ));
    }
    let code = i32::from(!lacking.is_empty());
    if args.json {
        let values: Vec<Json> = values
            .iter()
            .map(|(file, descriptor, value)| {
                Fields::new()
                    .with("file", file.as_str())
                    .with("descriptor", Json::descriptor(descriptor))
                    .with("value", value.as_str())
                    .build()
            })
            .collect();
        let lacking: Vec<Json> = lacking
            .iter()
            .map(|(file, descriptor, _)| {
                Fields::new()
                    .with("file", file.as_str())
                    .with("descriptor", Json::descriptor(descriptor))
                    .build()
            })
            .collect();
        let out = Fields::new()
            .with("key", key.as_str())
            .with("values", Json::Array(values))
            .with("lacking", Json::Array(lacking))
            .build();
        return Ok(printed(code, out.to_json(), String::new()));
    }
    let mut out = String::new();
    if !args.all {
        let _ = writeln!(out, "{}", values[0].2);
        return Ok(printed(0, out, String::new()));
    }
    for (file, descriptor, value) in &values {
        let descriptor = shell_word(descriptor);
        if input.is_directory {
            let _ = writeln!(out, "{file}: {descriptor}: {value}");
        } else {
            let _ = writeln!(out, "{descriptor}: {value}");
        }
    }
    let mut stderr = String::new();
    for (file, descriptor, _) in &lacking {
        let _ = writeln!(
            stderr,
            "postretro map: {file}: {} has no key `{key}`",
            shell_word(descriptor)
        );
    }
    Ok(printed(code, out, stderr))
}

fn textures(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "textures", false)?;
    let input = loaded(&path, true)?;
    let indices = indices(&input);
    let words = read_words(&input, &indices, &typed)?;
    let mut rows = Vec::new();
    let mut text = String::new();
    let selected = if words.is_empty() {
        None
    } else {
        Some(find_all(&input, &indices, &words)?)
    };
    let suggestions = selected
        .as_ref()
        .map_or(&[][..], |found| found.suggestions.as_slice());
    for (map, index) in indices.iter().enumerate() {
        let faces: Vec<usize> = match &selected {
            None => (0..index.view.faces.len()).collect(),
            Some(found) => {
                let mut faces: Vec<usize> = found
                    .objects
                    .iter()
                    .filter(|(at, _)| *at == map)
                    .flat_map(|&(_, object)| match object {
                        ObjectId::Face(face) => vec![face],
                        other => query::brushes_of(index, other)
                            .into_iter()
                            .flat_map(|brush| index.view.brushes[brush].faces.clone())
                            .collect(),
                    })
                    .collect();
                faces.sort_unstable();
                faces.dedup();
                faces
            }
        };
        let counts = query::stats::textures(index, faces.into_iter());
        let file = &input.maps[map].file;
        for (texture, count) in &counts {
            if input.is_directory {
                let _ = writeln!(text, "{file}: {count:>6}  {texture}");
            } else {
                let _ = writeln!(text, "{count:>6}  {texture}");
            }
        }
        rows.extend(query::stats::texture_rows(file, counts));
    }
    if args.json {
        return Ok(printed(
            0,
            Fields::new()
                .with("textures", Json::Array(rows))
                .with("suggestions", suggestions_json(suggestions))
                .build()
                .to_json(),
            String::new(),
        ));
    }
    Ok(printed(0, text, suggestions_text(suggestions)))
}

fn stats(args: &Args) -> Result<Output, Refusal> {
    let (path, rest) = path_and_terms(args, "stats", false)?;
    if !rest.is_empty() {
        return Err(usage("stats takes a map or a directory and no selection"));
    }
    let input = loaded(&path, true)?;
    let files: Vec<Json> = input
        .maps
        .iter()
        .map(|map| {
            let index = Index::build(&map.document);
            let mut fields = Fields::new().with("file", map.file.as_str());
            if let Json::Object(more) = query::stats::stats(&index).build() {
                for (key, value) in more {
                    fields.push(&key, value);
                }
            }
            fields.build()
        })
        .collect();
    Ok(files_output(args.json, files))
}

fn measure(args: &Args) -> Result<Output, Refusal> {
    let (path, words) = path_and_terms(args, "measure", true)?;
    let input = loaded(&path, false)?;
    let indices = indices(&input);
    let operand = |typed: &[String]| -> Result<ObjectId, Refusal> {
        let words = read_words(&input, &indices, typed)?;
        let found = find_all(&input, &indices, &words)?;
        exactly_one(&input, &indices, &found, typed, None)?;
        Ok(found.objects[0].1)
    };
    let a = operand(&words)?;
    let b = match &args.second {
        Some(second) if second.is_empty() => {
            return Err(usage("measure needs a selection after `--`"));
        }
        Some(second) => Some(operand(second)?),
        None => None,
    };
    let index = &indices[0];
    let mut fields = Fields::new().with("file", input.maps[0].file.as_str());
    if let Json::Object(more) = query::measure::measure(index, a, b).build() {
        for (key, value) in more {
            fields.push(&key, value);
        }
    }
    let out = fields.build();
    if args.json {
        return Ok(printed(0, out.to_json(), String::new()));
    }
    Ok(printed(0, out.to_text(), String::new()))
}

fn notes(args: &Args) -> Result<Output, Refusal> {
    let (path, rest) = path_and_terms(args, "notes", false)?;
    if !rest.is_empty() {
        return Err(usage("notes takes a map or a directory and no selection"));
    }
    let input = loaded(&path, true)?;
    let mut notes = Vec::new();
    for map in &input.maps {
        let index = Index::build(&map.document);
        notes.extend(query::notes::notes(&index, &map.file));
    }
    if args.json {
        return Ok(printed(
            0,
            Fields::new()
                .with("notes", Json::Array(notes))
                .build()
                .to_json(),
            String::new(),
        ));
    }
    let text = notes
        .iter()
        .map(Json::to_text)
        .collect::<Vec<_>>()
        .join("\n");
    Ok(printed(0, text, String::new()))
}

fn refs(args: &Args) -> Result<Output, Refusal> {
    let [path, name] = args.positionals.as_slice() else {
        return Err(usage("refs needs a map or a directory, and a name"));
    };
    if name.is_empty() {
        return Err(usage("refs needs a name that is not empty"));
    }
    let input = loaded(path, true)?;
    let mut keys = Vec::new();
    let mut scripts = std::collections::BTreeMap::new();
    for map in &input.maps {
        let index = Index::build(&map.document);
        keys.extend(query::refs::key_matches(&index, &map.file, name));
        query::refs::scripts_for(Path::new(&map.file), &index, &mut scripts);
    }
    let lines = query::refs::script_matches(&scripts, name);
    if args.json {
        let out = Fields::new()
            .with("name", name.as_str())
            .with("keys", Json::Array(keys))
            .with("scripts", Json::Array(lines))
            .build();
        return Ok(printed(0, out.to_json(), String::new()));
    }
    let field = |row: &Json, key: &str| -> String {
        match row {
            Json::Object(fields) => fields
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| match value {
                    Json::Str(text) => text.clone(),
                    Json::Descriptor(text) => shell_word(text).into_owned(),
                    Json::Int(number) => number.to_string(),
                    _ => String::new(),
                })
                .unwrap_or_default(),
            _ => String::new(),
        }
    };
    let mut out = String::new();
    for row in &keys {
        if input.is_directory {
            let _ = write!(out, "{}: ", field(row, "file"));
        }
        // A dropped group or layer has no descriptor; its row names it.
        let mut owner = field(row, "descriptor");
        if owner.is_empty() {
            owner = field(row, "container");
        }
        let _ = writeln!(
            out,
            "{owner}: {} = {}",
            field(row, "key"),
            field(row, "value")
        );
    }
    for row in &lines {
        let _ = writeln!(
            out,
            "{}:{}: {}",
            field(row, "file"),
            field(row, "line"),
            field(row, "text")
        );
    }
    Ok(printed(0, out, String::new()))
}

fn diff(args: &Args) -> Result<Output, Refusal> {
    let [old_path, new_path] = args.positionals.as_slice() else {
        return Err(usage("diff needs two maps"));
    };
    let old = loaded(old_path, false)?;
    let new = loaded(new_path, false)?;
    let (old_index, new_index) = (
        Index::build(&old.maps[0].document),
        Index::build(&new.maps[0].document),
    );
    let old_sizes = query::diff::textures::TextureSizes::for_map(Path::new(old_path));
    let new_sizes = query::diff::textures::TextureSizes::for_map(Path::new(new_path));
    let sizes = query::diff::report::Sizes {
        old: &old_sizes,
        new: &new_sizes,
    };
    let entries = query::diff::diff(&old_index, &new_index, &sizes);
    let mut fields = Fields::new()
        .with("old", old.maps[0].file.as_str())
        .with("new", new.maps[0].file.as_str());
    if let Json::Object(more) = query::diff::entries_json(&old_index, &new_index, &entries).build()
    {
        for (key, value) in more {
            fields.push(&key, value);
        }
    }
    let out = fields.build();
    if args.json {
        return Ok(printed(0, out.to_json(), String::new()));
    }
    Ok(printed(
        0,
        diff_text(&old_index, &new_index, &entries),
        String::new(),
    ))
}

/// One line per object, its reports indented under it.
pub(crate) fn diff_text(
    old: &Index<'_>,
    new: &Index<'_>,
    entries: &[query::diff::report::Entry],
) -> String {
    let mut out = String::new();
    for entry in entries {
        let json = query::diff::entry_json(old, new, entry);
        let Json::Object(fields) = json else { continue };
        let text = |key: &str| {
            fields
                .iter()
                .find(|(name, _)| name == key)
                .and_then(|(_, value)| match value {
                    Json::Descriptor(text) => Some(shell_word(text).into_owned()),
                    _ => None,
                })
                .unwrap_or_default()
        };
        match (entry.old, entry.new) {
            (Some(_), Some(_)) => {
                let _ = writeln!(out, "changed: {} -> {}", text("old"), text("new"));
                let reports = Json::Object(fields.iter().skip(3).cloned().collect());
                for line in reports.to_text().lines() {
                    let _ = writeln!(out, "  {line}");
                }
            }
            (Some(_), None) => {
                let _ = writeln!(out, "removed: {}", text("old"));
            }
            _ => {
                let _ = writeln!(out, "added: {}", text("new"));
            }
        }
    }
    if entries.is_empty() {
        out.push_str("no changes\n");
    }
    out
}

fn changes(args: &Args) -> Result<Output, Refusal> {
    let [path] = args.positionals.as_slice() else {
        return Err(usage("changes needs one map"));
    };
    let since = args.value("--since").unwrap_or("HEAD").to_string();
    let input = loaded(path, false)?;
    let file = input.maps[0].file.clone();
    let committed = query::changes::committed(Path::new(path), &since)
        .map_err(|message| Refusal::failure(Some(file.clone()), Failure::Input(message)))?;
    let new_index = Index::build(&input.maps[0].document);
    let sizes_tree = query::diff::textures::TextureSizes::for_map(Path::new(path));
    let sizes = query::diff::report::Sizes {
        old: &sizes_tree,
        new: &sizes_tree,
    };
    let old_document = match committed {
        query::changes::Committed::Text(text) => Some(Document::parse(text).map_err(|error| {
            Refusal::failure(
                Some(file.clone()),
                Failure::Input(format!("{since}:{file}: {error}")),
            )
        })?),
        query::changes::Committed::Absent => None,
    };
    let old_index = old_document.as_ref().map(Index::build);
    let entries = match &old_index {
        Some(old) => query::diff::diff(old, &new_index, &sizes),
        None => query::changes::all_added(&new_index),
    };
    let groups = query::changes::grouped(old_index.as_ref(), &new_index, &entries);
    // An absent old side never prints a descriptor; the new file stands in.
    let old_for_print = old_index.as_ref().unwrap_or(&new_index);
    let regions: Vec<Json> = groups
        .iter()
        .map(|(key, members)| {
            let chosen: Vec<query::diff::report::Entry> =
                members.iter().map(|&at| entries[at].clone()).collect();
            let mut fields = Fields::new().with("region", key.as_deref().map(Json::descriptor));
            if let Json::Object(more) =
                query::diff::entries_json(old_for_print, &new_index, &chosen).build()
            {
                for (name, value) in more {
                    fields.push(&name, value);
                }
            }
            fields.build()
        })
        .collect();
    let warnings = query::warnings_json(&new_index);
    if args.json {
        let out = Fields::new()
            .with("file", file.as_str())
            .with("since", since.as_str())
            .with("regions", Json::Array(regions))
            .with("warnings", warnings)
            .build();
        return Ok(printed(0, out.to_json(), String::new()));
    }
    let mut out = String::new();
    for (key, members) in &groups {
        let chosen: Vec<query::diff::report::Entry> =
            members.iter().map(|&at| entries[at].clone()).collect();
        let heading = key
            .as_deref()
            .map_or("no region".to_string(), |key| shell_word(key).into_owned());
        let _ = writeln!(out, "{heading}:");
        for line in diff_text(old_for_print, &new_index, &chosen).lines() {
            let _ = writeln!(out, "  {line}");
        }
    }
    if groups.is_empty() {
        let _ = writeln!(out, "no changes since {since}");
    }
    let mut stderr = String::new();
    for warning in &new_index.view.warnings {
        let _ = writeln!(stderr, "postretro map: {file}: {warning}");
    }
    Ok(printed(0, out, stderr))
}
