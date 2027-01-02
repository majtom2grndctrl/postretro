//! `--help` for the verbs that change what holds and follows what.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::edit::Entry;

/// `layer`'s whole page: it takes no selection.
pub(super) const LAYER: &str = "\
Make an empty layer, last in TrenchBroom's list. put fills it, and so do
add and brush --into. Its _tb_id is the next one free, which layers and
groups share.

USAGE:
  postretro map layer <map> --name <name> [--dry-run]
      [--resolve <note>] [--force-lock] [--json]

OPTIONS:
  --name <name>
             the layer's name. TrenchBroom lets two layers share one, but
             layer:<name> then names both
  --dry-run  print the report and write nothing
  --resolve <note>
             remove that map_note in the same write
  --force-lock
             let --resolve remove a note in a locked region. Pass it only
             when the author asks for it
  --json     print one JSON object on stdout: the report, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done
  1  refused, and nothing written: a --resolve that names no one map_note;
     the file changed on disk or is read-only; a postretro.toml above the
     map that does not read
  2  bad arguments, a missing or blank name, a selection, or a map that
     cannot be read";

/// `place`'s exit statuses: it takes no selection.
pub(super) const PLACE_EXIT: &str = "\
EXIT STATUS:
  0  done
  1  refused, and nothing written: no such prefab, or one the map cannot
     hold; a word that names no parameter; a value the key or a reference
     inside cannot take; an instance there already; a locked region; a light
     the compiler would refuse; a corner off the grid; the file changed on
     disk or is read-only; a postretro.toml above the map that does not read
  2  bad arguments, a selection, or a map that cannot be read";

/// `extract`'s exit statuses: it takes one group, and writes two files.
pub(super) const EXTRACT_EXIT: &str = "\
EXIT STATUS:
  0  done, or nothing to save
  1  refused, and nothing written: nothing matches; the selection names more
     than one object; a group, name or instance refused above; either file
     changed on disk or is read-only; a postretro.toml above the map that
     does not read. Also a map write that failed after its prefab's: the
     message says what was written and what to do
  2  bad arguments, a malformed term, or a map that cannot be read";

pub(super) fn entry(name: &str) -> Option<Entry> {
    Some(match name {
        "group" => (
            "postretro map group <map> [<term>…] --name <name>\n      \
             [--into <group or layer>] [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Put entities, brushes and groups in a new group. It stands in the group\n\
             or layer that holds the first of them in the file, or in --into. With no\n\
             selection the group is empty, in the default layer or --into: brush and\n\
             add --into fill it.\n\
             \n\
             One brush of a brush entity brings the whole entity, and the report says\n\
             so. A group left with nothing in it is removed, as TrenchBroom does.\n\
             \n\
             Refused: an object inside a linked copy, and an --into that is one or is\n\
             inside one; a whole copy goes in and stays linked. An object in a locked\n\
             region, without --force-lock. An --into that is a selected group or is\n\
             inside one. Worldspawn, layers and faces.",
            "\x20 --name <name>\n\
             \x20            the group's name\n\
             \x20 --into <group or layer>\n\
             \x20            where the new group stands",
        ),
        "put" => (
            "postretro map put <map> <term>… --into <group or layer> [--all]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Move entities, brushes and groups into another group or layer, out of the\n\
             one that holds them. Nothing moves in space. --into layer#default takes\n\
             them out of every group and layer. What is there already stays as it is,\n\
             and the report says so.\n\
             \n\
             One brush of a brush entity brings the whole entity, and the report says\n\
             so. A group left with nothing in it is removed, as TrenchBroom does.\n\
             \n\
             Refused: an object inside a linked copy, and an --into that is one or is\n\
             inside one; a whole copy moves and stays linked. An object in a locked\n\
             region, without --force-lock. A group into itself or into one it holds.\n\
             Worldspawn, layers and faces.",
            "\x20 --into <group or layer>\n\
             \x20            where the objects go",
        ),
        "place" => (
            "postretro map place <map> <prefab> --at <x,y,z> [--rotate 0|90|180|270]\n      \
             [<label>.<key>=<value>]… [--grid <n>|none] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Write an instance of a prefab of the mod: a group that holds all the prefab\n\
             does, with the prefab's pivot at --at. <prefab> is what its file\n\
             `prefabs/<prefab>.prefab.map` is called. `ls` on that file gives its bounds\n\
             from the pivot, and each parameter with the prefab's value in the form\n\
             this takes. A value is read in the prefab's frame, so a facing turns with\n\
             the instance. `set` changes one later.\n\
             \n\
             The instance goes into the default layer, on a link of its own; `put` moves\n\
             it, and `clone --linked` makes copies that follow it. Groups linked to each\n\
             other in the prefab are not linked in an instance, and the report says so.\n\
             \n\
             Refused: a key the prefab does not protect; an instance of the prefab with\n\
             that pivot and turn already; a prefab in the other map format, or one that\n\
             `check` warns of; a map that is itself a prefab's file; a landing in a\n\
             locked region, without --force-lock; a value that changes what a\n\
             reference inside the instance reaches, as a tag that takes a door from\n\
             the switch beside it. The message names the reference and the ways out:\n\
             keep the old tag beside the new one, or protect the other key too and\n\
             give both. An ai_attack_pool shares its tag with no other, so there\n\
             only the second way is open.",
            "\x20 --at <x,y,z>\n\
             \x20            where the prefab's pivot goes\n\
             \x20 --rotate 0|90|180|270\n\
             \x20            turn it about the pivot, counterclockwise from above; 0, no\n\
             \x20            turn, without it\n\
             \x20 --grid <n>|none\n\
             \x20            refuse a corner this takes off the grid; 1 without it",
        ),
        "extract" => (
            "postretro map extract <map> <group> --name <name> --pivot <x,y,z> [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]\n  \
             postretro map extract <map> <instance> --overwrite|--adopt [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Make a prefab of a group. The run writes `prefabs/<name>.prefab.map` in the\n\
             mod, with --pivot at its origin, and makes the group and every copy on its\n\
             link an instance of it, where they stand. Both files are tested before\n\
             either is written. A key any copy protects becomes a parameter, and each\n\
             copy keeps its own value; `protect` a key first to make it one.\n\
             \n\
             With --overwrite, save an edited instance over its own prefab, in that\n\
             prefab's frame. The prefab keeps its own value for each parameter. Other\n\
             links and maps then read as outdated.\n\
             \n\
             With --adopt, make the missing file of the prefab an instance is named for,\n\
             from what the instance holds: one a project's own tool named\n\
             `prefab:<name>`, or one whose file is lost and not in git. The pivot is\n\
             where the instance has it, so no other instance will shift, and the report\n\
             says where that lies. `protect` each key whose value is the instance's own\n\
             first: only those become parameters. The instance and its copies take the\n\
             new version, and the report names the `update-prefabs` that brings the\n\
             others to the prefab, each with its own values.\n\
             \n\
             Groups linked to each other inside stay linked in a new prefab; in the map\n\
             that link is cut, and the report says so. The report also names each script\n\
             line that looks the group up by the name it loses.\n\
             \n\
             Refused: a map that is itself a prefab's file; a name a prefab file has,\n\
             or that instances in a map of the mod carry; any name, while a map of the\n\
             mod cannot be read; a group in an instance; one turned off the quarter\n\
             turns; one on a link with a scaled or sheared copy; copies that name a\n\
             group inside differently; a group with an inner link that leads outside\n\
             it; a protected key on an entity with no label of its own; a locked\n\
             region, without --force-lock. With --overwrite: a group that is no\n\
             instance; an outdated one, or one whose prefab changed since; a protected\n\
             value that changes what a reference inside an instance reaches. With\n\
             --adopt: a group that is no instance; a prefab that has its file; a copy\n\
             on the link named for another prefab.",
            "\x20 --name <name>\n\
             \x20            what the prefab is called: ASCII letters, digits, _ and -\n\
             \x20 --pivot <x,y,z>\n\
             \x20            the point of the map that `place` puts at its --at\n\
             \x20 --overwrite\n\
             \x20            save an instance over its own prefab\n\
             \x20 --adopt\n\
             \x20            make the missing file of an instance's prefab",
        ),
        "ungroup" => (
            "postretro map ungroup <map> <term>… [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Dissolve each selected group: what it holds goes to the group or layer\n\
             around it. Groups inside stay groups, unless they are selected too.\n\
             \n\
             Dissolving one linked copy leaves the others linked. A link inside the\n\
             copy that reaches past it is cut: groups linked to each other inside\n\
             stay so, on a new link, and the report names each link cut.\n\
             \n\
             Refused: a group inside a linked copy; one that holds an object in a\n\
             locked region, without --force-lock; anything but a group.",
            "",
        ),
        "unlink" => (
            "postretro map unlink <map> <term>… [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Give each selected copy of a linked group a link of its own, so an edit\n\
             in it lands there alone. What it holds stays as it is, and the copies\n\
             not selected still follow each other. Each selected copy gets its own\n\
             link: none stays linked to another.\n\
             \n\
             A link inside the copy that reaches past it is cut at its edge: groups\n\
             linked to each other inside stay so, on a new link, and the report\n\
             names each link cut. A group inside a linked copy is unlinked in every\n\
             copy alike, and then follows only the group around it. That is the way\n\
             past a refusal that says a link nests.\n\
             \n\
             A group that already follows only the linked group around it, or that\n\
             shares its link with no other, is left as it is and the report says so,\n\
             unless a group inside it follows one outside: then that link is cut.",
            "",
        ),
        _ => return None,
    })
}
