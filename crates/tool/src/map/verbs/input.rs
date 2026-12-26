//! What a run reads: the map, or a directory's maps, from the path typed.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::path::{Path, PathBuf};

use super::args::Args;
use super::refusal::{Refusal, usage};
use super::walk;
use crate::map::document::Document;
use crate::map::index::Index;
use crate::map::output::Failure;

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

impl Input {
    /// The one map at `typed`, already parsed.
    pub(super) fn of(typed: &str, document: Document) -> Self {
        Self {
            typed: typed.to_string(),
            is_directory: false,
            maps: vec![Loaded {
                file: typed.to_string(),
                document,
            }],
        }
    }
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

pub(super) fn loaded(path: &str, directory_allowed: bool) -> Result<Input, Refusal> {
    load(Path::new(path), directory_allowed)
        .map_err(|(file, failure)| Refusal::failure(file, failure))
}

pub(super) fn indices(input: &Input) -> Vec<Index<'_>> {
    input
        .maps
        .iter()
        .map(|map| Index::build(&map.document))
        .collect()
}

pub(super) fn path_and_terms(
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
