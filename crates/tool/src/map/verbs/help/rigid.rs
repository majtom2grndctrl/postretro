//! `--help` for the verbs that move, turn, flip and copy objects.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::edit::Entry;

/// What `rotate` and `mirror` do with each object they carry.
pub(super) const TURNED: &str = "\
An entity's angle, angles or mangle turns with it; a class whose facing
rule is unknown refuses, and so does a value that is not finite. A brush
entity's turns only when all its brushes go. A group takes its members
at any depth, and its _tb_transformation and every nested group's
compose the motion. Texture lock is always on, as in move. region:<name>
takes every entity of the region. A whole linked instance goes alone; a
member of one goes in every instance, each in its own frame. An object
in a locked region refuses, and so does one the motion takes into it. A
result past 524288 on an axis refuses, as the tool reads no solid there,
unless the object stood past it already. Worldspawn, layers and faces
refuse.";

const TURN_OPTIONS: &str = "  --about <x,y,z | coordinate>\n\
\x20            the point rotate turns about, or where on its axis mirror's\n\
\x20            plane lies\n\
\x20 --grid <step|none>\n\
\x20            refuse a vertex on this grid that the motion takes off it\n\
\x20            (default 1); one already off it may stay off. none skips the\n\
\x20            test. rotate's default pivot snaps to this grid, or not at\n\
\x20            all under none; mirror's default plane to half of it, or\n\
\x20            to 0.125 under none; to a grid of 0.125 or finer as it is";

pub(super) fn entry(name: &str) -> Option<Entry> {
    Some(match name {
        "move" => (
            "postretro map move <map> <term>… <x,y,z> [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Move entities, brushes and groups by the vector x,y,z, the last word.\n\
             A point entity's origin changes in place; a brush entity moves its\n\
             brushes; a group moves its members at any depth, and its\n\
             _tb_transformation and every nested group's compose the move. Texture\n\
             lock is always on: each moved face keeps its texture where it was in\n\
             the world, as TrenchBroom moves it; a texture not found under the\n\
             map's textures folder, or whose PNG cannot be read, warns and wraps\n\
             its offsets by 1. An object inside a selected group or brush entity\n\
             moves with it, once. Worldspawn, layers and faces refuse.\n\
             region:<name> moves every entity of the region. A move into or out\n\
             of a locked region refuses. A move inside a linked instance gives\n\
             each copy's faces the moved face carried into the copy's frame, and\n\
             notes a copy that drew its texture differently.",
            "",
        ),
        "rotate" => (
            "postretro map rotate <map> <term>… <90|180|270> [--about x,y,z]\n      \
             [--grid <step|none>] [--all] [--dry-run] [--resolve <note>]\n      \
             [--force-lock] [--json]",
            "Turn entities, brushes and groups about the vertical, counter-clockwise\n\
             seen from above: 90 takes +x to +y, the way an entity's angle grows.\n\
             The whole selection turns about one pivot. Without --about it is\n\
             TrenchBroom's: the centre of the selection's bounds snapped to --grid,\n\
             or a lone point entity's own origin; the report names it.",
            TURN_OPTIONS,
        ),
        "mirror" => (
            "postretro map mirror <map> <term>… <x|y|z> [--about <coordinate>]\n      \
             [--grid <step|none>] [--all] [--dry-run] [--resolve <note>]\n      \
             [--force-lock] [--json]",
            "Flip entities, brushes and groups across the plane normal to an axis.\n\
             The whole selection flips across one plane. Without --about it is\n\
             TrenchBroom's: through the centre of the selection's bounds, snapped\n\
             to half of --grid; the report names it.",
            TURN_OPTIONS,
        ),
        "clone" => (
            "postretro map clone <map> <term>… --by <x,y,z> [--count <n>]\n      \
             [--grid <step|none>] [--linked] [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Copy entities, brushes and groups. Copy i stands i steps of --by from\n\
             its source, inside the same group, layer or worldspawn. The report\n\
             lists each copy as added, with its source. For a turned copy, clone,\n\
             then rotate the copy the report names.\n\
             \n\
             A copy holds its source's keys and textures, with texture lock as in\n\
             move. A brush of a brush entity brings a copy of the entity that holds\n\
             the brushes selected. Each copied group takes the ids TrenchBroom's\n\
             Duplicate gives: a fresh _tb_id, and a link id of its own, except that a\n\
             copy of a linked instance is one more instance of its link. With --linked\n\
             the copies of a group share its link id, and the ids of the groups in\n\
             it, so an edit in one lands in all; unlink parts one again. --dry-run\n\
             reports the _tb_ids the run writes. A copy of a member of a linked instance\n\
             lands in every instance, the step turned into each one's frame.\n\
             \n\
             A label now on two entities warns, and so does a name that a reference\n\
             would then find twice. A labelled source loses its label address, and\n\
             the report gives its new one. A copied map_region that has a name joins\n\
             the region of that name.\n\
             \n\
             Refused: a copy that exactly duplicates another object, as a rerun\n\
             would make; a copy of a locked region, whatever the flags; a copy that\n\
             lands in one, without --force-lock; a copy that nests linked groups;\n\
             under --linked, anything but a whole group, a group inside a linked\n\
             instance, and one that holds a group linked to another;\n\
             a copy that passes 524288 on an axis, where the tool reads no solid;\n\
             worldspawn, layers and faces. The source may stand in a locked region.\n\
             A note --resolve removes is not copied.",
            "  --by <x,y,z>\n\
             \x20            the step from each copy to the next\n\
             \x20 --count <n>\n\
             \x20            how many copies (default 1, at most 100000)\n\
             \x20 --linked   make copies of a group that follow it and each other,\n\
             \x20            as TrenchBroom's Create Linked Duplicate does\n\
             \x20 --grid <step|none>\n\
             \x20            refuse a vertex on this grid that a copy takes off it\n\
             \x20            (default 1); none skips the test",
        ),
        _ => return None,
    })
}
