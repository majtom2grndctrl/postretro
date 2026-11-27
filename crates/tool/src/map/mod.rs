//! `postretro-tool map`: edit a TrenchBroom `.map` in place. Each verb parses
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
mod merge;
mod save;
mod selection;
#[cfg(test)]
mod selection_tests;
#[cfg(test)]
mod test_maps;

/// Why a verb did not finish. Exit status follows: 2 for input the tool
/// cannot act on, 1 for a refusal.
#[derive(Debug, PartialEq)]
pub(crate) enum Failure {
    /// The command line is wrong.
    Usage(String),
    /// The file is missing, unreadable, or not a map this tool edits.
    Input(String),
    /// The edit was not made, and the message says what to change.
    Refused(String),
}

pub(crate) const HELP: &str = r"Edit a TrenchBroom .map file in place

USAGE:
  postretro-tool map merge-brushes <file.map> [--check] [--linked-groups] [--json]

COMMANDS:
  merge-brushes  Merge adjacent brushes whose union is one convex brush and
                 whose faces draw the same afterwards. Fewer brushes compile
                 to fewer cells, portals and faces. Only worldspawn and
                 func_group brushes merge, never across entities; every
                 other brush entity is left alone.
                   --check          write nothing; exit 1 if anything would
                                    change
                   --linked-groups  also merge inside TrenchBroom linked
                                    groups, every instance of a link alike
                   --json           print the report as one JSON object

An edit changes only the lines it must: comments, key order, number text and
line endings stay as they were, except that an entity's `// brush N` comments
are renumbered the way TrenchBroom's next save would. The file is replaced
atomically. Save and close the map in TrenchBroom first, and reopen it after:
TrenchBroom does not reload a file changed on disk.

EXIT STATUS:
  0  done, or --check found nothing to change
  1  refused, or --check found changes
  2  bad arguments, or a file that is not a Standard or Valve 220 map
";

pub(crate) fn run(args: Vec<OsString>) -> Result<i32, String> {
    let mut args = args.into_iter();
    let verb = args.next();
    let result = match verb.as_ref().and_then(|verb| verb.to_str()) {
        Some("merge-brushes") => merge::run(args.collect()),
        Some("help" | "--help" | "-h") => {
            println!("{HELP}");
            return Ok(0);
        }
        Some(other) => Err(Failure::Usage(format!("unknown map command `{other}`"))),
        None => Err(Failure::Usage("map needs a command".to_string())),
    };
    match result {
        Ok(code) => Ok(code),
        Err(Failure::Usage(message)) => {
            eprintln!(
                "postretro-tool map: {message}\n\nRun `postretro-tool map --help` for usage."
            );
            Ok(2)
        }
        Err(Failure::Input(message)) => {
            eprintln!("postretro-tool map: {message}");
            Ok(2)
        }
        Err(Failure::Refused(message)) => Err(message),
    }
}
