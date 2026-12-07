//! `postretro map`: edit a TrenchBroom `.map` in place. Each verb parses
//! the file losslessly, rewrites only the bytes it changes, verifies the
//! result and saves atomically. Needs no project.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;

mod document;
#[cfg(test)]
mod document_tests;
mod edit;
mod geometry;
#[cfg(test)]
mod geometry_tests;
mod index;
mod merge;
mod meta;
mod output;
mod save;
mod scope;
#[cfg(test)]
mod scope_tests;
mod select;
#[cfg(test)]
mod test_maps;
mod view;

use output::{Failure, Output};

pub(crate) const HELP: &str = r"Edit a TrenchBroom .map file in place

USAGE:
  postretro map merge-brushes <file.map> [--check] [--linked-groups] [--json]

COMMANDS:
  merge-brushes  Merge adjacent brushes whose union is one convex brush and
                 whose faces draw the same afterwards. Fewer brushes compile
                 to fewer cells, portals and faces. Only worldspawn and
                 func_group brushes merge, never across entities; every
                 other brush entity is left alone.
                   -h, --help       print this help
                   --check          write nothing; exit 1 if anything would
                                    change
                   --linked-groups  also merge inside TrenchBroom linked
                                    groups, every instance of a link alike
                   --json           print one JSON object on stdout: the
                                    report, or the failure

An edit changes only the lines it must: comments, key order, number text and
line endings stay as they were, except that an entity's `// brush N` comments
are renumbered the way TrenchBroom's next save would. The file is replaced
atomically; a read-only file is refused. Save and close the map in TrenchBroom
first, and reopen it after: TrenchBroom does not reload a file changed on disk.

EXIT STATUS:
  0  done, or --check found nothing to change
  1  refused, or --check found changes
  2  bad arguments, or a file that cannot be read as an editable map
     (the format is Standard or Valve 220)
";

pub(crate) fn run(args: Vec<OsString>) -> Result<i32, String> {
    let output = execute(args);
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    Ok(output.code)
}

fn execute(args: Vec<OsString>) -> Output {
    let mut args = args.into_iter();
    let verb = args.next();
    let usage = |message: String| Output::failure(None, &Failure::Usage(message), false);
    match verb.as_ref().and_then(|verb| verb.to_str()) {
        Some("merge-brushes") => merge::execute(args.collect()),
        Some("help" | "--help" | "-h") => Output::help(),
        Some(other) => usage(format!("unknown map command `{other}`")),
        None => usage("map needs a command".to_string()),
    }
}
