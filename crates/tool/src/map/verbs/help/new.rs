//! `--help` for `new`, which takes no selection and none of the options the
//! edit verbs share.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(super) const NEW: &str = "\
Write an empty map: the header and the bare worldspawn TrenchBroom writes,
with no brush in it, where TrenchBroom's New Map puts one. `brush room` and
`add` fill it. The header names the game TrenchBroom opens the map with: the
[trenchbroom] game of the postretro.toml found by walking up from the new
file's folder, or Postretro without one. A postretro.toml that does not read
refuses the run.

The header also states the format. A new brush takes it while the map has no
face; from then on, the format most of the map's faces hold.

Nothing is ever replaced: a path that exists refuses, and so does one another
program takes during the run. new makes no folder.

USAGE:
  postretro map new <map> [--format <valve|standard>] [--dry-run] [--json]

OPTIONS:
  --format <valve|standard>
             the map format: Valve 220 (the default), whose faces state
             their texture axes, or Standard
  --dry-run  run every test, print the report and write nothing
  --json     print one JSON object on stdout: the report, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done
  1  refused, and nothing written: the path exists; a postretro.toml above
     it that does not read, or whose game name holds a line break; a folder
     that refuses the file
  2  bad arguments, a file name that does not end in .map, or a folder that
     does not exist";
