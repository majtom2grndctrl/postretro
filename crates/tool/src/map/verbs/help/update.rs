//! `--help` for `update-prefabs`.
//!
//! See: context/lib/build_pipeline.md §Checks and prefabs

pub(super) const UPDATE_PREFABS: &str = "\
Bring every instance of a prefab to what the prefab holds now, in every map
the paths reach: each path a map, or a directory walked as the read commands
walk one. Name the prefab, or give --all for every prefab.

An outdated instance is rebuilt where it stands. Its place, its group id and
its own values for the keys the prefab protects all stay. A key the prefab
protects since takes the prefab's value, and the report names each instance,
for `set` to give it another. It also names each value it could not keep.

An instance a project's own hand or script made, whose version is not one of
this tool's, keeps its value for each key the prefab protects, whether or not
it protects the key itself. Its entities are told by label, else by class,
keys and place.

The copies of an instance on one link, and those in linked rooms, are written
together or not at all. The rest of the run goes on past a link it leaves
alone, and the report gives the reason and the way out. It leaves alone:
  an edited instance, unless --overwrite drops the edit
  one with no usable prefab: no file, one `place` refuses, or one in the
  other map format
  one scaled or sheared, or whose place is lost
  one on a link with a copy named for another prefab
  one in a locked region, without --force-lock
  one on a link that nests in another
  one holding entities that nothing tells apart, where a guess would decide
  whose value goes where; the reason names the `set` of a label that does
  one whose rebuild another edit verb would refuse, such as one that takes a
  name a trigger refers to, or that holds a protected value which cuts a
  reference inside it

Every map is planned before any is written. A map that does not read, is
read-only or changed on disk since stops the run, and nothing is written. Then
each changed map is replaced atomically on its own. When a write fails
partway, the same command finishes the rest. The report names each script line
that looks a group up by a name the run takes away. TrenchBroom does not
reload a map changed on disk: reopen each one written before saving there.

USAGE:
  postretro map update-prefabs <prefab> <map or directory>… [--overwrite]
      [--dry-run] [--force-lock] [--json]
  postretro map update-prefabs --all <map or directory>… [--overwrite]
      [--dry-run] [--force-lock] [--json]

OPTIONS:
  --all      every prefab, in place of a name
  --overwrite
             rebuild edited instances too, dropping each edit; the report
             gives each copy's bounds before and after. `extract --overwrite`
             first saves an edit to the prefab
  --dry-run  print the report and write nothing
  --force-lock
             write instances inside a locked region, flagging each. Pass it
             only when the author asks for it
  --json     print one JSON object on stdout: the report, with one entry
             per map, and any refusal or failed write under error, with the
             maps it names; a bad argument prints the failure alone. Ignored
             beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done, whether or not a link was left alone, or nothing to change
  1  refused, and nothing written in any map: no prefab file and no instance
     has the name; a map the run changes is read-only or changed on disk; a
     postretro.toml the reader refuses. Also a write that failed partway,
     after the maps the report names as written
  2  bad arguments (neither a name nor --all, no path, or --resolve), or a
     map that cannot be read";
