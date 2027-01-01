//! `--help` for the read verbs.
//!
//! See: context/lib/build_pipeline.md §Read surface

use super::SELECTION;

const COMMON: &str = "\
OPTIONS:
  --json     print one JSON object on stdout: the result, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help";

const EXIT: &str = "\
EXIT STATUS:
  0  done
  1  refused: nothing matches, a descriptor names nothing, or the selection
     names more than one object where one is needed; get's key is missing (with --all, on any match);
     a path step or group scope names several groups, or an in: names
     several regions; a not: names a class, key, region or the like that
     the map lacks; render --marks would draw more than 64 marks
  2  bad arguments, a malformed term, or a map that cannot be read";

const LEAKS: &str = "\
Find where the outside reaches into a map. The compiler floods the void
around the map through its open space; every point entity the build keeps,
and every --from point, that the flood reaches leaks. Each leak prints its
seed (the entity's descriptor, or the point), the regions it lies in, and
its path out: the centres of the openings a shortest route crosses, from
the seed to the map's bounds. A seed outside the map's brushes leaks marked
outside, with no path; one in the void just inside them can leak with none,
and so does every seed of a map whose brushes are all see-through.
map_note and map_region are not seeds: the build drops them.

A see-through brush, such as glass or a grate, closes nothing. A leak whose
way out crosses any lists them under see_through, each with its texture.
If one of them is all that closes an opening, put an opaque brush behind it.

leaks finds openings to the void, not holes where the compiler dropped a
face: a dropped face leaves the map sealed. A room no entity stands in can
leak unseen, so test it with --from.

USAGE:
  postretro map leaks <map> [--from x,y,z]… [--pointfile] [--prl-build <path>]
      [--json]

OPTIONS:
  --from x,y,z
             also test this point, in map units; repeatable. A point in solid
             is skipped and noted
  --pointfile
             write <map>.pts beside the map: the path of the first leak that
             has one, from its seed out, for TrenchBroom's File > Load Point
             File. With no path to write it writes none, and leaves an
             earlier one in place. A write that fails is noted; the leaks
             still report
  --prl-build <path>
             the compiler to run (default: prl-build beside this tool)
  --json     print one JSON object on stdout: the leaks, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help

Writes no map, and nothing else unless --pointfile is given.

EXIT STATUS:
  0  no seed leaks
  1  a seed leaks; or refused: the map's outside probe lands in solid, or
     no seed was tested (no point entity, or every seed in solid: pass
     --from). Under --json a refusal carries error.kind refused, a leak the
     records
  2  bad arguments, a map that cannot be read, no prl-build, a map the
     compiler rejects (its message follows), a map saved while the
     compiler read it, or a report from a prl-build of another SDK";

const CHECK: &str = "\
Report what is wrong with a map, or every map under a directory, before it is
handed back: the tool's own findings, and what the compiler says of the map in
its leak-only mode. Each finding prints its rule, the descriptors of the
objects it holds for, what is wrong, and what mends it. Run it last, once a
map is built; an edit never runs it.

ERRORS (the build fails, or what is placed is lost or does nothing):
  rejected            the compiler rejects the map; its message follows
  leak                the void outside the map reaches an entity
  not-solid           a brush is no closed convex solid
  value               a value its key's type does not take
  needed-key          the engine needs a key the compiler does not ask for:
                      archetype and count on entity_spawner, model on
                      prop_mesh, weapon on projectile_trap; or a player_spawn
                      has a blank entity_class
  missing-texture     the build finds no textures/<folder>/<name>.png for a
                      texture on a brush it draws
  fog-cap             more fog volumes than the engine takes
  shared-id           groups or layers with one _tb_id

WARNINGS (probably a mistake):
  unknown-class       no FGD declares the class
  unknown-key         the class declares no such key
  dangling-reference  a key names an object, and nothing answers to it
  buried-light        a light inside a brush
  changed-copy        a linked copy no longer matches the others
  scaled-copy         a linked copy is scaled or sheared
  instance            a prefab instance is outdated or edited, or its prefab
                      cannot be used
  unusable-prefab     a prefab file holds what place refuses, or has a name
                      no prefab may
  dropped-key         TrenchBroom drops a key from a group or layer
  dropped-container   TrenchBroom drops a group or layer
  leaks-untested      nothing in the map could be tested for leaks
  unread-definitions  an FGD the project lists does not read
  compiler-warning    a warning of the compiler's, once with a count

A map under a postretro.toml is read with the FGDs its [trenchbroom]
definitions lists. An archetype, weapon or model is not looked up. Lighting,
the texture bake and scripts are not tested: only a full build finds their
errors. The compiler does not read a prefab file, prefabs/<name>.prefab.map:
every other rule runs on it.

USAGE:
  postretro map check <map or directory> [--prl-build <path>] [--json]

OPTIONS:
  --prl-build <path>
             the compiler to run (default: prl-build beside this tool)
  --json     print one JSON object on stdout: findings (file, rule, severity,
             objects, count, message), maps (each with its counts and
             leaks_tested, and prefab: true for a prefab file), not_tested,
             and error when the compiler could not be asked
  -h, --help print this help

Writes nothing. A directory runs the compiler on one map at a time.

EXIT STATUS:
  0  no finding, or warnings alone
  1  an error; or refused: a postretro.toml above the map does not read
  2  bad arguments; a directory with no map, or a map that cannot be read,
     which ends the run; or the compiler could not be asked: no prl-build, one
     from another SDK, or a map saved while it read it. The tool's own
     findings still print";

const ACCEPT: &str = "\
Settle a lost write that was meant, such as a revert, a checkout of an older
version, or an author's save over an edit they did not want. After an edit,
each run on the map warns while part of it is missing. accept prints what is
missing and drops the record of that write, so the warning ends. What of the
write still stands goes unwatched too, until the next edit.

It settles the files named, not the prefabs of a map: the warning names the
file it is about. Do not run it over a loss nobody asked for: redo the edit,
and that write ends the warning.

USAGE:
  postretro map accept <map or directory>… [--json]

OPTIONS:
  --json     print one JSON object on stdout: files, each with its file,
             outcome (accepted, nothing_lost, no_record or failed), lost
             (change, descriptor, and a brush's owner) and message; or the
             failure. Ignored beside --help, which prints text
  -h, --help print this help

Writes no map. Where nothing is lost it says so and keeps the record, which
guards the last write against a later loss. With no record it says so.

EXIT STATUS:
  0  done, whatever each file's outcome
  1  a record could not be removed, or its map changed meanwhile, so the
     warning goes on; or refused: a directory holds no map
  2  bad arguments, or a map that cannot be read; no record is dropped";

/// The help text for one read verb, empty for a name that is none.
pub(super) fn verb(name: &str) -> String {
    if name == "accept" {
        return ACCEPT.to_string();
    }
    if name == "leaks" {
        return LEAKS.to_string();
    }
    if name == "check" {
        return CHECK.to_string();
    }
    let (usage, about, takes_selection) = match name {
        "ls" => (
            "postretro map ls <map or directory> [--json]",
            "Summarize each map: entity counts by class, brushes, faces, layers,\n\
             groups, regions (flagging unnamed ones), notes, and any group or layer\n\
             TrenchBroom or the compiler reads differently from how it is written.\n\
             A group that is a prefab instance gives the prefab, its state and its\n\
             link's: current, outdated, edited or no usable prefab. A prefab file,\n\
             prefabs/<name>.prefab.map, gives its bounds from the pivot and its\n\
             parameters with their values.",
            false,
        ),
        "find" => (
            "postretro map find <map or directory> [<term>…] [--json]",
            "List the descriptor of every object the selection matches. No match\n\
             prints an empty result and exits 0; a term naming a class, key,\n\
             texture, region, label, name, group, layer or link the map lacks\n\
             suggests close matches.",
            true,
        ),
        "show" => (
            "postretro map show <map or directory> <term>… [--all] [--json]",
            "Print everything the map says about one object: keys, bounds, volume,\n\
             container, layer, link, regions. A face also shows its alignment as\n\
             numbers, per texture axis: the scale as TrenchBroom draws it (0 reads\n\
             as 1), texels per map unit, and repeats across the face, sized as diff\n\
             sizes a texture; a texture not found, or whose PNG cannot be read,\n\
             says so and gives no texel numbers. Descriptors that each name one\n\
             object show them all; --all shows every match of any selection\n\
             instead of refusing more than one.",
            true,
        ),
        "get" => (
            "postretro map get <map or directory> <term>… <key> [--all] [--json]",
            "Print one key's value on one object; exit 1 when it lacks the key.\n\
             --all, or several descriptors that each name one object, prints the\n\
             value on every match and exits 1 naming those that lack the key.",
            true,
        ),
        "textures" => (
            "postretro map textures <map or directory> [<term>…] [--json]",
            "List each texture once with the number of faces that carry it, over\n\
             the whole map or the faces of the selected objects. A term naming a\n\
             class, key, texture, region, label, name, group, layer or link the\n\
             map lacks suggests close matches.",
            true,
        ),
        "stats" => (
            "postretro map stats <map or directory> [--json]",
            "Count brushes, faces, entities by class and reflection volumes, and\n\
             fog volumes against the engine's fog cap, flagging a count over it.",
            false,
        ),
        "measure" => (
            "postretro map measure <map> <term>… [-- <term>…] [--json]",
            "Report one object's bounds and brush volume. Given a second selection\n\
             after `--`, also the distance between their centres and the gap between\n\
             their bounds on each axis; a negative gap means overlap. Each selection\n\
             must name exactly one object.",
            true,
        ),
        "notes" => (
            "postretro map notes <map or directory> [--json]",
            "List each map_note: its text, the regions it sits in, and the three\n\
             entities or world brushes nearest its origin, or the centre of its\n\
             solid brushes when it has no origin; a note with no origin and no\n\
             solid brush lists none.",
            false,
        ),
        "refs" => (
            "postretro map refs <map or directory> <name> [--json]",
            "List where a name is used: every key value in the map that equals it or\n\
             holds it as a space-separated token (a target, a _tags entry), then\n\
             every line naming it as a whole word in the worldspawn data_script and,\n\
             when a postretro.toml sits above the map, in every .ts and .luau under\n\
             the mod root and each .js with no .ts of the same stem beside it. A\n\
             key on a group or layer TrenchBroom will drop prints as `dropped group\n\
             \"x\" (_tb_id \"3\")`; in JSON its descriptor is null and container\n\
             names it.",
            false,
        ),
        "diff" => (
            "postretro map diff <old.map> <new.map> [--json]",
            "Pair the objects of two versions of a map by their data and report what\n\
             changed: keys, moved, reshaped, faces retextured, owner, group or layer,\n\
             renamed, link (a group that shares its link id with other groups than\n\
             before), and readdressed (an object that did not change but prints a\n\
             new descriptor). What pairs with nothing is removed or added. A face\n\
             moved with texture lock reads as moved only.",
            false,
        ),
        "changes" => (
            "postretro map changes <map> [--since <rev>] [--json]",
            "Diff the working map against its version at a git revision (default\n\
             HEAD), in the repository that holds the map wherever you run this.\n\
             Results group by region: removed objects under the old file's regions,\n\
             the rest under the new file's, an object whose regions changed under\n\
             both, and objects in no region last. A map with no version at the\n\
             revision reports every object added. An unknown revision, or a map\n\
             outside a git work tree, exits 2.",
            false,
        ),
        "render" => (
            "postretro map render <map> [<term>…] (--plan <z> | --section x=<n>|y=<n>\n      \
             | --elevation +x|-x|+y|-y=<n>) [--marks] -o <image.svg|image.png> [--json]",
            "Draw an orthographic, unlit view of one map, as SVG or PNG by the -o\n\
             extension; the two show the same drawing, and rerunning writes the same\n\
             bytes. Writes the -o file and nothing else.\n\
             \n\
             --plan <z> cuts at height z looking down (+x right, +y up). --section\n\
             x=<n> or y=<n> cuts vertically looking along +x or +y, the lower side\n\
             near; +z is up and the right is your right (-y looking along +x, +x\n\
             looking along +y). A brush the cut passes through fills in a colour\n\
             from the texture covering most of its face area; one beyond the cut\n\
             draws as an outline; one on the near side, or with no solid, does not\n\
             draw. A brush touching the cut only with a face lies on the side its\n\
             solid occupies. --elevation looks from the line at <n> along the axis\n\
             and outlines what lies beyond it, filling nothing. Classes the SDK's\n\
             TrenchBroom config draws see-through outline instead of filling;\n\
             map_region outlines with its name. Every point entity in the window\n\
             draws as a glyph, one colour per class, whatever its depth; map_note\n\
             as a note glyph. Region names and --marks labels are the only text.\n\
             \n\
             With an in: term the window holds every region the in: terms name,\n\
             whole, plus a margin, whatever else the selection holds; without one it\n\
             is the selection's bounds plus a margin; the whole map when no\n\
             selection is given. Everything the view draws inside the window is\n\
             drawn.\n\
             \n\
             --marks draws a number on each selected object the view draws: a point\n\
             entity, a brush entity, or a world brush. Regions, faces, groups,\n\
             layers and worldspawn take none. Numbers follow find's order; marks\n\
             on one spot share a label, as 3/17. Labels are not moved apart: in a\n\
             dense cluster one can cover or touch another. It needs a selection,\n\
             and draws at most 64 marks: a selection that would draw more exits 1,\n\
             writes no image, and counts them by class (under --json, the error's\n\
             counts); narrow it with class:, bounds: or a smaller in:.\n\
             \n\
             The output's legend gives each mark's number and descriptor, the\n\
             selected objects that drew no mark, and each glyph class's colour.\n\
             --json also lists every object drawn, in find's order, with how it drew\n\
             and its box in image pixels from the top-left corner.",
            true,
        ),
        _ => return String::new(),
    };
    let mut text = format!("{about}\n\nUSAGE:\n  {usage}\n\n");
    if takes_selection {
        text.push_str(SELECTION);
        text.push_str("\n\n");
    }
    text.push_str(COMMON);
    text.push_str("\n\n");
    text.push_str(EXIT);
    text
}
