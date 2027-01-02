//! The read verbs: list, find, show, measure, diff, each writing no map.
//!
//! See: context/lib/build_pipeline.md §Read surface

use std::cell::OnceCell;
use std::fmt::Write;
use std::path::Path;

use super::args::Args;
use super::found::{exactly_one, find_all, read_words, suggestions_json, suggestions_text};
use super::input::{Loaded, indices, loaded, path_and_terms};
use super::json::{Fields, Json};
use super::printed;
use super::refusal::{Refusal, usage};
use crate::map::document::Document;
use crate::map::fgd::Definitions;
use crate::map::index::Index;
use crate::map::index::descriptor::shell_word;
use crate::map::output::{Failure, Output};
use crate::map::prefab::{InstanceLink, holds_instance, instance_links, prefab_of_file};
use crate::map::query::diff::textures::TextureSizes;
use crate::map::query::{self, kind_name};
use crate::map::select;
use crate::map::view::ObjectId;
use crate::project::Project;

pub(super) fn ls(args: &Args) -> Result<Output, Refusal> {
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
            let instances = instances(map, &index)?;
            if let Some(name) = prefab_of_file(Path::new(&map.file)) {
                fields.push("prefab", query::ls::prefab(&index, &name));
            }
            if let Json::Object(more) = query::ls::ls(&index, &instances).build() {
                for (key, value) in more {
                    fields.push(&key, value);
                }
            }
            Ok(fields.build())
        })
        .collect::<Result<_, Refusal>>()?;
    Ok(files_output(args.json, files))
}

/// Each link of `map` that holds a prefab instance.
fn instances(map: &Loaded, index: &Index<'_>) -> Result<Vec<InstanceLink>, Refusal> {
    let file = Path::new(&map.file);
    if !holds_instance(&index.view) {
        return Ok(Vec::new());
    }
    let project = Project::above(file)
        .map_err(|message| Refusal::failure(Some(map.file.clone()), Failure::Refused(message)))?;
    let definitions = Definitions::of(project.as_ref());
    Ok(instance_links(index, file, &definitions))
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

pub(super) fn find(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "find", false)?;
    let input = loaded(&path, true)?;
    let indices = indices(&input);
    let words = read_words(&input, &indices, &typed)?;
    let found = find_all(&input, &indices, &words)?;
    let suggestions = found.suggestions(&typed);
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
            .with("suggestions", suggestions_json(&suggestions))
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
    Ok(printed(0, out, suggestions_text(&suggestions)))
}

pub(super) fn show(args: &Args) -> Result<Output, Refusal> {
    let (path, typed) = path_and_terms(args, "show", true)?;
    let input = loaded(&path, true)?;
    let indices = indices(&input);
    let words = read_words(&input, &indices, &typed)?;
    let found = find_all(&input, &indices, &words)?;
    exactly_one(&input, &indices, &found, &typed, Some(args.all))?;
    // Each map's textures, read when a face is shown.
    let sizes: Vec<OnceCell<TextureSizes>> = input.maps.iter().map(|_| OnceCell::new()).collect();
    let objects: Vec<Json> = found
        .objects
        .iter()
        .map(|&(map, object)| {
            let file = input.maps[map].file.as_str();
            let sizes = || sizes[map].get_or_init(|| TextureSizes::for_map(Path::new(file)));
            let mut fields = Fields::new().with("file", file);
            if let Json::Object(more) = query::show::show(&indices[map], object, sizes).build() {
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
                .with("suggestions", suggestions_json(&found.idle))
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
    Ok(printed(0, text, suggestions_text(&found.idle)))
}

pub(super) fn get(args: &Args) -> Result<Output, Refusal> {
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
    // Descriptors that each name one object select several without --all.
    let several = args.all || found.objects.len() > 1;
    if !several && let Some((file, descriptor, close)) = lacking.first() {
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
            .with("suggestions", suggestions_json(&found.idle))
            .build();
        return Ok(printed(code, out.to_json(), String::new()));
    }
    let mut out = String::new();
    if !several {
        let _ = writeln!(out, "{}", values[0].2);
        return Ok(printed(0, out, suggestions_text(&found.idle)));
    }
    for (file, descriptor, value) in &values {
        let descriptor = shell_word(descriptor);
        if input.is_directory {
            let _ = writeln!(out, "{file}: {descriptor}: {value}");
        } else {
            let _ = writeln!(out, "{descriptor}: {value}");
        }
    }
    let mut stderr = suggestions_text(&found.idle);
    for (file, descriptor, _) in &lacking {
        let _ = writeln!(
            stderr,
            "postretro map: {file}: {} has no key `{key}`",
            shell_word(descriptor)
        );
    }
    Ok(printed(code, out, stderr))
}

pub(super) fn textures(args: &Args) -> Result<Output, Refusal> {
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
        .map_or_else(Vec::new, |found| found.suggestions(&typed));
    for (map, index) in indices.iter().enumerate() {
        let faces: Vec<usize> = match &selected {
            None => (0..index.view.faces.len()).collect(),
            Some(found) => {
                let mut faces: Vec<usize> = found
                    .objects
                    .iter()
                    .filter(|(at, _)| *at == map)
                    .flat_map(|&(_, object)| query::faces_of(index, object))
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
                .with("suggestions", suggestions_json(&suggestions))
                .build()
                .to_json(),
            String::new(),
        ));
    }
    Ok(printed(0, text, suggestions_text(&suggestions)))
}

pub(super) fn stats(args: &Args) -> Result<Output, Refusal> {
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

pub(super) fn measure(args: &Args) -> Result<Output, Refusal> {
    let (path, words) = path_and_terms(args, "measure", true)?;
    let input = loaded(&path, false)?;
    let indices = indices(&input);
    let mut idle = Vec::new();
    let mut operand = |typed: &[String]| -> Result<ObjectId, Refusal> {
        let words = read_words(&input, &indices, typed)?;
        let found = find_all(&input, &indices, &words)?;
        exactly_one(&input, &indices, &found, typed, None)?;
        idle.extend(found.idle);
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
    if args.json {
        let out = fields.with("suggestions", suggestions_json(&idle)).build();
        return Ok(printed(0, out.to_json(), String::new()));
    }
    let text = fields.build().to_text();
    Ok(printed(0, text, suggestions_text(&idle)))
}

pub(super) fn notes(args: &Args) -> Result<Output, Refusal> {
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

pub(super) fn refs(args: &Args) -> Result<Output, Refusal> {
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
        query::refs::scripts_for(Path::new(&map.file), &index, &mut scripts)
            .map_err(|error| Refusal::failure(Some(map.file.clone()), Failure::Refused(error)))?;
    }
    let lines = query::refs::ScriptLines::read(&scripts).matches(name);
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

pub(super) fn diff(args: &Args) -> Result<Output, Refusal> {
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
                // The first three fields are `kind`, `old` and `new`; the rest are reports.
                if fields.len() > 3 {
                    let reports = Json::Object(fields.iter().skip(3).cloned().collect());
                    for line in reports.to_text().lines() {
                        let _ = writeln!(out, "  {line}");
                    }
                }
            }
        }
    }
    if entries.is_empty() {
        out.push_str("no changes\n");
    }
    out
}

pub(super) fn changes(args: &Args) -> Result<Output, Refusal> {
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
