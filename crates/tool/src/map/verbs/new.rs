//! `new`: write an empty map, the file TrenchBroom 2026.2 saves for a map of
//! that format with nothing in it: its header, then a bare worldspawn.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

#[cfg(test)]
mod tests;

use std::path::Path;

use super::args::Args;
use super::edit::Seams;
use super::json::Fields;
use super::printed;
use super::refusal::{Refusal, usage};
use crate::manifest::DEFAULT_GAME;
use crate::map::dialect::{Dialect, VALVE_VERSION, VERSION_KEY};
use crate::map::lost_write;
use crate::map::output::{Failure, Output};
use crate::map::save::create::{self, Uncreated};
use crate::map::style::property_line;
use crate::map::view::WORLDSPAWN;
use crate::project::Project;

/// `--format`'s words.
const FORMATS: [(&str, Dialect); 2] = [("valve", Dialect::Valve), ("standard", Dialect::Standard)];

pub(super) const SWITCHES: &[&str] = &["--dry-run"];
pub(super) const VALUED: &[&str] = &["--format"];

pub(super) fn new(args: &Args, seams: &Seams<'_>) -> Result<Output, Refusal> {
    let file = match args.positionals.as_slice() {
        [file] => file.as_str(),
        [] => return Err(usage("new needs a file to write, as in maps/hall.map")),
        [_, more, ..] => return Err(usage(format!("new takes one file, not also `{more}`"))),
    };
    let path = Path::new(file);
    // Every verb that walks a folder looks for `.map`, so a map of another
    // name would drop out of sight.
    if !file.ends_with(".map") || path.extension().is_none() {
        return Err(usage(format!(
            "new: a map's file name ends in `.map`, and `{file}` does not"
        )));
    }
    let typed = args.value("--format").unwrap_or(FORMATS[0].0);
    let (format, dialect) = FORMATS
        .into_iter()
        .find(|(name, _)| *name == typed)
        .ok_or_else(|| {
            usage(format!(
                "new: --format takes valve or standard, not `{typed}`"
            ))
        })?;

    let fail = |failure| Refusal::failure(Some(file.to_string()), failure);
    create::check(path).map_err(|reason| fail(uncreated(reason)))?;
    let game = game_of(path).map_err(|message| fail(Failure::Refused(message)))?;
    let dry_run = args.switch("--dry-run");
    if !dry_run {
        create::create(path, &empty_map(&game, dialect))
            .map_err(|reason| fail(uncreated(reason)))?;
        if let Some(root) = &seams.cache {
            // A map that once had the name may have left a record; few did.
            let _ = lost_write::forget(root, path);
        }
    }

    let fields = Fields::new()
        .with("file", file)
        .with("written", !dry_run)
        .with("dry_run", dry_run)
        .with("format", format)
        .with("game", game.as_str())
        .with("notes", Vec::<String>::new())
        .with("warnings", Vec::<String>::new());
    if args.json {
        return Ok(printed(0, fields.build().to_json(), String::new()));
    }
    let outcome = if dry_run {
        format!("Dry run; {file} was not written.")
    } else {
        format!("Wrote {file}.")
    };
    let stdout = format!("format: {format}\ngame: {game}\n{outcome}\n");
    Ok(printed(0, stdout, String::new()))
}

fn uncreated(reason: Uncreated) -> Failure {
    match reason {
        Uncreated::Exists => Failure::Refused(
            "it already exists, and new never replaces a file; nothing written. Name another \
             file, or change this map with the edit commands."
                .to_string(),
        ),
        Uncreated::NoFolder(folder) => Failure::Input(format!(
            "there is no folder `{}` to write it in; make the folder first",
            folder.display()
        )),
        Uncreated::Failed(error) => Failure::Refused(format!("{error}; nothing written")),
    }
}

/// The TrenchBroom game of the project above `map`, which its header names.
pub(super) fn game_of(map: &Path) -> Result<String, String> {
    let Some(project) = Project::above(map)? else {
        return Ok(DEFAULT_GAME.to_string());
    };
    let game = &project.manifest().trenchbroom.game;
    if game.contains(['\n', '\r']) {
        return Err(format!(
            "{}: `[trenchbroom] game` holds a line break, which a map's `// Game:` line cannot; \
             nothing written",
            project.manifest_path().display()
        ));
    }
    Ok(game.clone())
}

/// TrenchBroom writes `mapversion` in a Valve 220 map only, ahead of
/// `classname`. Nothing reads the generator line, which names this tool.
pub(super) fn empty_map(game: &str, dialect: Dialect) -> String {
    let version = match dialect {
        Dialect::Valve => property_line(VERSION_KEY, VALVE_VERSION, "\n"),
        Dialect::Standard => String::new(),
    };
    format!(
        "// Game: {game}\n// Format: {}\n// Generator: postretro {}\n// entity 0\n{{\n{version}{}}}\n",
        dialect.header_name(),
        env!("CARGO_PKG_VERSION"),
        property_line("classname", WORLDSPAWN, "\n"),
    )
}
