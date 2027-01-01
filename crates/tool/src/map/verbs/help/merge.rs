//! `--help` for `merge`.
//!
//! See: context/lib/build_pipeline.md §Merge

pub(super) const MERGE: &str = "\
Join two versions of a map or a prefab file by what they hold, not by line.

With a map alone, finish the merge git stopped over it: a merge, a squash, a
rebase, a cherry-pick, a revert or a stash. The file on disk is `ours`, so a
conflict can be settled in the map with the other verbs, and merged again.
The report names each side by its commit, since a rebase swaps the two, and
the `git add` to run next, which merge leaves to you. With three files, join
`ours` and `theirs` from `base` into <out>, which may be one of them and
whose folder says which project's textures and classes count.

What one side alone changed is taken. Keys of one entity merge key by key, a
brush whole, and an instance of a prefab as one unit. Work one side does in a
group the other moved goes along with it. A group or layer `theirs` adds
takes a new _tb_id where `ours` holds its own; an id in `ours` never changes.

A conflict writes nothing and lists both sides: one thing changed two ways,
changed on one side and removed on the other, or replaced by each side with
another. So does work in a region the other side newly locked. The report
then also lists what `theirs` changed and the file lacks. merge writes and
warns where two things come to stand in one place, and where a reference
reaches something else than it did.

git stops over a map that both branches changed where the project commits
this line in .gitattributes:
  *.map -merge
Without it git merges the map as text. Run check after that: its shared-id
finding names the way to mend it.

USAGE:
  postretro map merge <file.map> [--prefer ours|theirs] [--force-lock] [--json]
  postretro map merge <base> <ours> <theirs> -o <out>
      [--prefer ours|theirs] [--force-lock] [--json]

OPTIONS:
  --prefer ours|theirs
             settle each conflict by that side of the object, with all that
             replaced it there, and list what this drops
  -o <out>   the map to write, in the form with three files
  --force-lock
             write into a region one side newly locked, flagging each
             object; --prefer does not settle a lock. Pass it only when the
             author asks for it
  --json     print one JSON object on stdout: the report, or the failure
             with its conflicts; ignored beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done, or nothing to change
  1  refused, and nothing written: a conflict; a newly locked region; git is
     not stopped over the map, or holds one side of it alone; the file was
     changed to another version whole since git stopped; two groups or
     layers of a side share a _tb_id; the versions are in two map formats;
     the file is read-only or changed on disk; a postretro.toml above the
     map that does not read
  2  bad arguments, no folder to write <out> in, or a version that cannot
     be read as a map, an empty `ours` or `theirs` among them";
