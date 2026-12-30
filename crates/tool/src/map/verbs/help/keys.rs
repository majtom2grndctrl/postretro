//! `--help` for the verbs that set keys and add or remove objects.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::edit::Entry;

pub(super) fn entry(name: &str) -> Option<Entry> {
    Some(match name {
        "set" => (
            "postretro map set <map> <term>… <key>=<value>… [--all] [--undeclared]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Set keys on one entity, or on every match with --all. Each assignment\n\
             is one shell word: key=value writes the value as typed; key*=n and\n\
             key+=n scale or add to the number, or to each number of a\n\
             space-separated value such as _color. One n applies to every number;\n\
             several apply one per number. Results compute exactly from the digits\n\
             written (_light_size*=1.1 on 8 writes 8.8); in a key the FGD types\n\
             integer or color255 they round to whole numbers, halves away from\n\
             zero, and the report notes it. Assignments apply in order, each\n\
             seeing the last. A relative assignment on an entity that lacks the\n\
             key refuses, naming the FGD default; the tool never writes a default.\n\
             \n\
             Keys are checked against the engine FGD and the project's own, those\n\
             [trenchbroom] definitions lists in the postretro.toml above the map: the\n\
             last declaration of a class counts, and a file that does not read warns\n\
             and is left out. On a class they declare, an undeclared key refuses with\n\
             close matches, and a value outside its type's plain form refuses: an\n\
             integer key takes digits with an optional leading minus within 32 bits,\n\
             a float key any finite number, a color255 key three integers 0-255;\n\
             other types are not checked. A value outside a choices list warns and is\n\
             written. A class no FGD declares warns and is written. A value that\n\
             holds a double quote or a line break, or ends in a backslash, is a bad\n\
             argument (exit 2). classname, origin (use move), locked and _tb_* keys\n\
             refuse.\n\
             \n\
             In a prefab instance, a value for a protected key refuses when it\n\
             changes what a reference inside the instance reaches, beside what it\n\
             reaches with the prefab's own value. The message names the reference and\n\
             the ways out.",
            "  --undeclared  write a key the class's FGD entry does not declare; pass\n\
             \x20               it only when the author asks for it",
        ),
        "unset" => (
            "postretro map unset <map> <term>… <key> [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Remove one key from one entity, or from every match with --all. An\n\
             entity that lacks the key refuses the run, with close matches.\n\
             classname, origin, locked and _tb_* keys refuse. So does a protected key\n\
             of a prefab instance that a reference inside it needs, as in set.",
            "",
        ),
        "protect" => (
            "postretro map protect <map> <term>… <key> [--all] [--undeclared]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Mark a key on an entity as each copy's own, as TrenchBroom's protected\n\
             properties do. In a prefab file the key becomes a parameter: place takes\n\
             a value for it, and update-prefabs keeps the one each instance holds. On\n\
             a linked copy that copy alone is marked, and a change to the key in one\n\
             copy no longer reaches the others.\n\
             \n\
             place and update-prefabs find the entity by its label, so one without a\n\
             label of its own in its prefab or group refuses, naming the set that\n\
             gives it. label, classname, origin, locked and _tb_* keys refuse. A key\n\
             the entity lacks and its class does not declare refuses with close\n\
             matches.",
            "  --undeclared  protect a key the entity lacks and its class's FGD entry\n\
             \x20               does not declare",
        ),
        "unprotect" => (
            "postretro map unprotect <map> <term>… <key> [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Take the mark protect made off a key. On a linked copy the key takes\n\
             the value a copy holds unprotected, as in TrenchBroom, turned into this\n\
             copy's frame where it is a facing. Where no copy holds it unprotected,\n\
             the value stays. A key the entity does not protect refuses.",
            "",
        ),
        "add" => (
            "postretro map add <map> <class> (--origin x,y,z | <term>…) [<key>=<value>…]\n      \
             [--into <group or layer>] [--all] [--undeclared]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Add an entity. A point class takes --origin; a brush class takes the\n\
             brushes the selection names (--all for several), which leave their\n\
             owner with their lines unchanged. Taking a brush entity's last brush\n\
             refuses. Keys are checked against the FGDs as set checks them.\n\
             A class name or value that holds a double quote or a line break, or\n\
             ends in a backslash, is a bad argument (exit 2). The entity goes\n\
             into the default layer, or --into a group or layer, after its last\n\
             child.",
            "  --undeclared  write a key the class's FGD entry does not declare; pass\n\
             \x20               it only when the author asks for it",
        ),
        "remove" => (
            "postretro map remove <map> <term>… [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Remove entities, brushes, notes and groups; a group goes with its\n\
             members at any depth; region:<name> removes every entity of the\n\
             region. An object inside a selected group or brush\n\
             entity goes with it, once. Worldspawn, layers, faces and a brush\n\
             entity's last brush refuse.",
            "",
        ),
        _ => return None,
    })
}
