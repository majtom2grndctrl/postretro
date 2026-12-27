//! `--help` for `apply`, which takes a recipe where the other edit verbs take
//! a selection.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

pub(super) const APPLY: &str = "\
Run a recipe on one map: a text file of edit verbs, one a line, written as
one edit. Each line reads the map the line before it left, and the file ends
as the same commands run one at a time would leave it. A refusal on any line
writes nothing.

USAGE:
  postretro map apply <map> <recipe> [--dry-run] [--json]

RECIPE:
  A line is the command without `postretro map` and without the map:
    # a lamp in a group of its own, then a row of five linked copies
    lamp = group --name sconce
    brush box 0,0,0..8,16,24 --texture metal/plate --into @lamp
    add light --origin 12,8,12 light=300 _falloff_range=512 --into @lamp
    row = clone @lamp --linked --by 128,0,0 --count 5
    move @row 0,0,16
  Words are split and quoted as a shell splits them, and a word starting
  with # opens a comment. A recipe has no shell behind it: no variables,
  loops or line continuations. An unquoted ; & | < > ( or ), and a $ or `
  outside single quotes, is malformed. Put such text in single quotes.

NAMES:
  <name> = <verb> …  binds what the line adds: a letter, then letters,
             digits or _, once a recipe. A line that adds a group binds the
             group, not its members
  @<name>    selects all the name holds, with no --all. A brush a later
             line cuts gives way to its pieces, and a removed object leaves
             the name; one that holds nothing refuses
  @<name>/<term>
             the term's objects inside the one group the name holds, as in
             @lamp/kind:brush
  @<name>:<face>
             that face of each brush the name holds, as in @plate:+z

  Every edit verb is a line but new, merge-brushes, rename-texture, extract
  and update-prefabs, which run alone, as read commands do. --dry-run and --json belong to the run;
  every other option belongs to its line, so --force-lock and --with-refs on
  one line cover that line.

  Three tests wait for the last line: that no rename or removal of the
  recipe took a map reference from what it reached, that no protected value
  it gave a prefab instance changes what a reference inside reaches, and
  that the compiler takes every light. So a line may leave any of them wrong
  for a later one to put right.

OPTIONS:
  --dry-run  run every line and every test, print the report and write
             nothing
  --json     print one JSON object on stdout: the report, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help

The report compares the map as it was with the map as the last line left it,
and starts a line's own note, warning or face count with its number. --json
also gives, under names, the descriptors each name holds at the end, and the
line a failure stopped on in error.line. A refusal names objects as the lines
above its line left them. A refusal by one of those three tests has no
error.line: it begins each problem with the line behind it, and names objects
as the map holds them now. TrenchBroom does not reload a map changed on disk:
reopen it there before saving, or that save undoes the edit.

EXIT STATUS:
  0  done, or nothing to change
  1  refused, and nothing written: a line's edit refuses, a line holds a
     command that runs alone, a name is bound twice or holds nothing, or one
     of the three tests that wait for the last line fails; the file changed
     on disk or is read-only
  2  bad arguments, a malformed line, which stops the run before any line
     does, or a map or recipe that cannot be read";
