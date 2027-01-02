//! The shared front end for the read and edit verbs: the verb list, dispatch,
//! and the warnings on the maps a run reads. `input` holds which maps those
//! are, `found` what a selection names in them, `refusal` how a run fails.
//! The edit verbs' writes live in `edit/`.
//!
//! See: context/lib/build_pipeline.md §Map editing

mod accept;
#[cfg(test)]
mod accept_tests;
pub(crate) mod args;
#[cfg(test)]
mod args_tests;
#[cfg(test)]
mod changes_tests;
mod check;
pub(crate) mod edit;
mod found;
#[cfg(test)]
mod guide_tests;
pub(crate) mod help;
mod input;
pub(crate) mod json;
mod leaks;
mod merge;
mod new;
mod prl_build;
pub(crate) mod read;
#[cfg(test)]
mod refs_tests;
mod refusal;
mod render;
#[cfg(test)]
mod tests;
pub(crate) mod walk;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use args::{Args, Spec};
use refusal::Refusal;

use crate::map::lost_write::lost_on_disk;
use crate::map::output::{Failure, Output};
use crate::map::prefab::{Library, named_in};

/// Every verb that writes no map, for dispatch and help. Edit verbs are in
/// [`edit::EDIT_VERBS`].
pub(crate) const VERBS: &[&str] = &[
    "ls", "show", "get", "find", "textures", "stats", "measure", "notes", "refs", "diff",
    "changes", "render", "leaks", "check", "accept",
];

/// Run one verb.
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
        // Each `face <command> --help` has its own text.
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
    // Said before the run reads anything, so a refusal carries them too, and
    // a write cannot hide a lost one.
    seams.stops.forget();
    let warnings = map_warnings(verb, &args, seams);
    let result = match verb {
        "new" => new::new(&args, seams),
        "merge" => merge::merge(&args, seams),
        verb if edit::EDIT_VERBS.contains(&verb) => edit::execute(verb, args, seams),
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
        "check" => check::check(&args, seams),
        "accept" => accept::accept(&args, seams),
        _ => Err(Refusal::failure(
            None,
            Failure::Usage(format!("unknown map command `{verb}`")),
        )),
    };
    let mut output = match result {
        Ok(output) => output,
        Err(refusal) => refusal.output(json),
    };
    output.stderr.insert_str(0, &warnings);
    output
}

/// What a run is told first of each map it reads, as stderr lines: the last
/// write to it is lost, or git is stopped over it.
fn map_warnings(verb: &str, args: &Args, seams: &edit::Seams<'_>) -> String {
    let mut out = String::new();
    for (path, shown) in maps_read(verb, args) {
        // `accept` reports what was lost, and `merge` what of it no side holds.
        if !matches!(verb, "accept" | "merge")
            && let Some(root) = &seams.cache
            && let Some(loss) = lost_on_disk(root, &path)
        {
            out.push_str(&loss.warning(&shown));
        }
        out.push_str(&seams.stops.warning(&path, &shown));
    }
    out
}

/// Each map the run names, once, with the name its reports give it; for a
/// verb that reads the prefabs of its instances, each of those too.
fn maps_read(verb: &str, args: &Args) -> Vec<(PathBuf, String)> {
    let mut named: Vec<&str> = args.positionals.iter().map(String::as_str).collect();
    let paths = match verb {
        // It says all this of each map itself, once per map however many
        // paths reach it; its first two words are texture names.
        "rename-texture" => return Vec::new(),
        // Over three files it may be what ends git's stop, which over a map
        // alone it is always.
        "merge" => match args.value("-o") {
            Some(out) => {
                named.push(out);
                &named[..]
            }
            None => return Vec::new(),
        },
        "accept" => &named[..],
        "diff" => &named[..named.len().min(2)],
        "update-prefabs" => &named[named.len().min(usize::from(!args.all))..],
        _ => {
            let words = named.len();
            let place = args::map_place(verb).min(words);
            &named[place..words.min(place + 1)]
        }
    };
    let reads_prefabs = matches!(
        verb,
        "ls" | "check" | "place" | "extract" | "update-prefabs"
    );
    let mut read = Vec::new();
    let mut told = BTreeSet::new();
    let mut tell = |path: PathBuf, shown: String| {
        if told.insert(std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone())) {
            read.push((path, shown));
        }
    };
    for typed in paths {
        let path = Path::new(typed);
        let maps: Vec<PathBuf> = if path.is_dir() {
            walk::maps_under(path).unwrap_or_default()
        } else {
            vec![path.to_path_buf()]
        };
        for map in maps {
            tell(map.clone(), map.display().to_string());
            if !reads_prefabs {
                continue;
            }
            let text = std::fs::read(&map).unwrap_or_default();
            let mut prefabs = named_in(&String::from_utf8_lossy(&text));
            if verb == "place" {
                prefabs.extend(args.positionals.get(1).cloned());
            }
            let library = Library::of_map(&map);
            for prefab in prefabs {
                tell(library.path(&prefab), library.shown(&prefab));
            }
        }
    }
    read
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
        "check" => Spec {
            valued: &["--prl-build"],
            ..Spec::default()
        },
        // The file it names does not exist yet: nothing to select in it.
        "new" => Spec {
            switches: new::SWITCHES,
            valued: new::VALUED,
            ..Spec::default()
        },
        // It takes whole maps.
        "merge" => Spec {
            switches: merge::SWITCHES,
            valued: merge::VALUED,
            ..Spec::default()
        },
        // Every face named the old name is renamed, a new layer is empty,
        // `place` names a prefab, `extract` takes one group, and a recipe's
        // lines select: no --all.
        "rename-texture" | "layer" | "place" | "extract" | "apply" => Spec {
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

fn printed(code: i32, stdout: String, stderr: String) -> Output {
    Output {
        code,
        stdout,
        stderr,
    }
}
