//! `postretro map`: read a TrenchBroom `.map`, and edit one in place. Each
//! verb parses the file losslessly; read verbs write nothing, and an edit
//! rewrites only the bytes it changes, verifies the result and saves
//! atomically. Needs no project.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;

mod document;
#[cfg(test)]
mod document_tests;
mod draw;
mod edit;
mod editor;
mod fgd;
#[cfg(test)]
mod fgd_tests;
mod game_config;
mod geometry;
#[cfg(test)]
mod geometry_tests;
mod index;
mod lost_write;
#[cfg(test)]
mod lost_write_tests;
pub(crate) mod merge;
mod meta;
mod output;
mod query;
mod save;
mod scope;
#[cfg(test)]
mod scope_tests;
mod select;
#[cfg(test)]
mod stress_measure;
mod style;
#[cfg(test)]
mod test_maps;
mod verbs;
mod view;

use output::{Failure, Output};

/// `docs/map-agent-guide.md`, embedded so a bundle's binary and its
/// `docs/` carry one text.
pub(crate) const AGENT_GUIDE: &str = include_str!("../../../../docs/map-agent-guide.md");

pub(crate) const HELP: &str = r"Read a TrenchBroom .map file, or edit one in place

USAGE:
  postretro map <command> <file.map or directory> [<term>…] [--json]
  postretro map set <file.map> <term>… <key>=<value>… [--all] [--dry-run] [--json]
  postretro map unset <file.map> <term>… <key> [--all] [--dry-run] [--json]
  postretro map add <file.map> <class> (--origin x,y,z | <term>…) [<key>=<value>…]
  postretro map remove <file.map> <term>… [--all] [--dry-run] [--json]
  postretro map move <file.map> <term>… <x,y,z> [--all] [--dry-run] [--json]
  postretro map merge-brushes <file.map> [--check] [--linked-groups] [--json]
  postretro map --agent-guide     print the guide for agents and scripts

READ COMMANDS (write no map, and render writes only its -o image; a
directory walks every .map under it, skipping TrenchBroom's autosave/
folders):
  ls        summarize each map: counts, layers, groups, regions, notes
  find      list the descriptor of every object a selection matches
  show      everything the map says about one object
  get       one key's value on one object
  textures  each texture once, with its face count
  stats     counts, and fog volumes against the engine's cap
  measure   bounds and volume of one object, distance and gap to another
  notes     each map_note's text, regions and nearest objects
  refs      where a name is used: key values, the data script, mod scripts
  diff      what changed between two versions of a map
  changes   what changed in a map since a git revision, by region
  render    draw a plan, section or elevation of a map as SVG or PNG
  Every object prints a descriptor that selects it again. Run
  `postretro map <command> --help` for a command's selection terms.

EDIT COMMANDS (one map each; a selection names one object, or any
number with --all; --dry-run prints the report and writes nothing):
  set       set keys: key=value, key*=n, key+=n
  unset     remove one key
  add       add a point entity at an origin, or a brush entity around brushes
  remove    remove entities, brushes, notes, or groups with their members
  move      move entities, brushes or groups by x,y,z, with texture lock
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
  1  refused (nothing matches, a selection names more than one object
     where one is needed, a path step or in: names several groups or
     regions, or get's key is missing), or --check found changes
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
        Some(verb) if verbs::VERBS.contains(&verb) || verbs::edit::EDIT_VERBS.contains(&verb) => {
            let verb = verb.to_string();
            verbs::execute(&verb, args.collect())
        }
        Some("help" | "--help" | "-h") => Output::help(),
        Some("--agent-guide") => Output {
            code: 0,
            stdout: AGENT_GUIDE.to_string(),
            stderr: String::new(),
        },
        Some(other) => usage(format!("unknown map command `{other}`")),
        None => usage("map needs a command".to_string()),
    }
}
