//! `--help` for each read and edit verb.
//!
//! See: context/lib/build_pipeline.md §Map editing

const SELECTION: &str = "\
SELECTION:
  One or more terms, each one shell word; an object matches when every term
  does. A descriptor names objects:
    label:<l>  name:<n>  region:<n>  worldspawn
    group#<id>  group#<id>/<name>  group[…]  layer#<id>  layer#default
    <class>@x,y,z  <class>[x,y,z..x,y,z]  brush[x,y,z..x,y,z]
    <brush>:+z  <brush>:(nx,ny,nz)  <any>~N
  Filters narrow:
    class:<glob>  kind:<entity|brush|face|group|layer>  key:<k>  key:<k>=<glob>
    texture:<glob>  link:<id>  in:<region name or descriptor>
    group:<name glob>  layer:<name glob>  bounds:x,y,z..x,y,z
    <group descriptor>/<term>   the term's objects inside that group
  A word equal to a descriptor the map prints selects that object before
  the grammar reads it. Globs take * and ?. label: takes none and names one
  exact label; key:label=<glob> matches many. Faces are selected by a face
  descriptor or kind:face; the face verbs also take a brush, brush entity,
  group or layer as the faces it holds. Run `postretro map --agent-guide`
  for the full guide.";

const COMMON: &str = "\
OPTIONS:
  --json     print one JSON object on stdout: the result, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help";

const EXIT: &str = "\
EXIT STATUS:
  0  done
  1  refused: nothing matches, or the selection names more than one object
     where one is needed; get's key is missing (with --all, on any match);
     a path step or group scope names several groups, or an in: names
     several regions; render --marks would draw more than 64 marks
  2  bad arguments, a malformed term, or a map that cannot be read";

const EDIT_OPTIONS: &str = "\
OPTIONS:
  --all      edit every object the selection matches, each once
  --dry-run  print the report and write nothing
  --resolve <note>
             remove that map_note in the same write, once, even when the
             run also removes or changes it; a note inside a linked
             instance goes from every instance. Anything but a map_note
             refuses. A --resolve or --into that names nothing or several
             objects refuses along with the run's other refusals
  --force-lock
             edit objects inside a locked region, flagging each; a locked
             region's own entities, brushes and name stay out of reach.
             Pass it only when the author asks for it
  --with-refs
             rewrite a rename's map references. A removal that would
             leave one always refuses
  --json     print one JSON object on stdout: the report, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help";

const EDIT_EXIT: &str = "\
EXIT STATUS:
  0  done, or nothing to change
  1  refused, and nothing written: nothing matches; the selection names
     more than one object without --all; a key, value or object the edit
     cannot take, for any object; a locked region; a map reference a
     rename or removal would leave; a light the compiler would refuse; a
     linked group that cannot be edited alike; a vertex taken off the grid;
     a copy that exactly duplicates another object; the file changed on
     disk or is read-only; a postretro.toml above the map that does not
     read
  2  bad arguments, a malformed term, or a map that cannot be read";

const EDIT_AFTER: &str = "\
The report lists every object the edit changed with its old and new
descriptor, and every untouched object whose ~N descriptor the write shifted
(readdressed). The file is replaced atomically; untouched objects stay byte
for byte, and a changed one prints as TrenchBroom prints it. An entity's
// brush N comments renumber, and // entity N comments too when the file's
were TrenchBroom's exact 0..n sequence (a remove, add or clone shifts them).
TrenchBroom does not reload a map changed on disk: reopen
it there before saving, or that save undoes the edit. The next run warns if
a later save dropped the edit. An edit inside a TrenchBroom linked group
lands in every instance of its link, each in its own frame.";

/// What `rotate` and `mirror` do with each object they carry.
const TURNED: &str = "\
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

const CUT_OPTIONS: &str = "  --texture <name>\n\
\x20            the texture on every face the cut exposes\n\
\x20 --grid <step|none>\n\
\x20            the grid every vertex the cut makes lies on (default 1);\n\
\x20            none skips the test, and an exposed face is written through\n\
\x20            the plane's typed points when no three of its vertices print\n\
\n\
The cut of a selected brush inside a linked group's instance lands in every\n\
instance, turned and mirrored ones included, the plane or cutter carried\n\
into each instance's frame, and --grid holds in each. An instance at any\n\
other angle, or one no exact motion carries onto, refuses and names the\n\
link; so does a selection holding a brush and its copy. A carve or\n\
intersect brush cutter is removed from every instance it sits in, even\n\
when it cut nothing, and the run notes that. A brush that is not a closed\n\
convex solid, read exactly, refuses. The old and new shapes, and a brush\n\
cutter, pass the lock test. An exposed face takes the alignment brush gives\n\
a new face of its texture (`postretro map brush --help`).";

/// What `face set`, `face align` and `face copy` select and how each edit
/// lands.
const FACE_SELECTION: &str = "\
A face descriptor, or kind:face with other terms, selects faces; a brush,
brush entity, group or layer stands for every face it holds. Each face
changes once however many selected objects reach it. A field whose value
does not change keeps its text, and a face whose every field keeps its
value keeps its line. An edit that sets the rotation puts it into
[0, 360), as TrenchBroom does; one that does not leaves it as held. face
align reset is the exception: it writes the rotation a new face of the
texture takes, as the verbs that make faces do, with no reduction.
region:<name> refuses: in:<name> selects the faces of what lies in the
region. A face in a TrenchBroom linked group changes in every instance,
turned and mirrored ones included, carried by texture lock; a copy that
drew its texture differently takes the carried face whole and is noted. A
link whose instances are not proved copies refuses, naming it. A changed face
whose brush, or a linked copy's, lies in a locked region refuses. The
report counts the faces changed and how many took each field: axes,
offset, rotation, scale, and for face copy texture.";

const FACE: &str = "\
Edit the alignment of faces. face set changes their offset, scale and
rotation fields; face align resets them to a new face's alignment or fits
the texture across them; face copy gives them another face's texture and
alignment, wrapped across the edge they share. Run
`postretro map face <command> --help` for each.

USAGE:
  postretro map face set <map> <term>… <field>=<value>… [options]
  postretro map face align <map> <term>… (reset | fit [u,v]) [options]
  postretro map face copy <map> <source> <term>… [--wrap projection|rotation] [options]";

/// The help text for one edit verb, or `None` for a read verb.
fn edit_verb(name: &str) -> Option<String> {
    let (usage, about, extra) = match name {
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
             Keys are checked against the engine FGD: on a class it declares, an\n\
             undeclared key refuses with close matches, and a value outside its\n\
             type's plain form refuses: an integer key takes digits with an\n\
             optional leading minus within 32 bits, a float key any finite\n\
             number, a color255 key three integers 0-255; other types are not\n\
             checked. A value outside a choices list warns and is written. A\n\
             class the FGD does not declare warns and is written. A value that\n\
             holds a double quote or a line break, or ends in a backslash, is a\n\
             bad argument (exit 2). classname, origin (use move), locked and\n\
             _tb_* keys refuse.",
            "  --undeclared  write a key the class's FGD entry does not declare; pass\n\
             \x20               it only when the author asks for it",
        ),
        "unset" => (
            "postretro map unset <map> <term>… <key> [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Remove one key from one entity, or from every match with --all. An\n\
             entity that lacks the key refuses the run, with close matches.\n\
             classname, origin, locked and _tb_* keys refuse.",
            "",
        ),
        "add" => (
            "postretro map add <map> <class> (--origin x,y,z | <term>…) [<key>=<value>…]\n      \
             [--into <group or layer>] [--all] [--undeclared]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--with-refs] [--json]",
            "Add an entity. A point class takes --origin; a brush class takes the\n\
             brushes the selection names (--all for several), which leave their\n\
             owner with their lines unchanged. Taking a brush entity's last brush\n\
             refuses. Keys are checked against the engine FGD as set checks them.\n\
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
             [--grid <step|none>] [--all] [--dry-run] [--resolve <note>]\n      \
             [--force-lock] [--json]",
            "Copy entities, brushes and groups. Copy i stands i steps of --by from\n\
             its source, inside the same group, layer or worldspawn. The report\n\
             lists each copy as added, with its source. For a turned copy, clone,\n\
             then rotate the copy the report names.\n\
             \n\
             A copy holds its source's keys and textures, with texture lock as in\n\
             move. A brush of a brush entity brings a copy of the entity that holds\n\
             the brushes selected. Each copied group takes the ids TrenchBroom's\n\
             Duplicate gives: a fresh _tb_id, and a link id of its own, except that a\n\
             copy of a linked instance is one more instance of its link. --dry-run\n\
             reports the _tb_ids the run writes. A copy of a member of a linked instance\n\
             lands in every instance, the step turned into each one's frame.\n\
             \n\
             A label or name now on two entities warns. A labelled source loses its\n\
             label address, and the report gives its new one. A copied map_region\n\
             that has a name joins the region of that name.\n\
             \n\
             Refused: a copy that exactly duplicates another object, as a rerun\n\
             would make; a copy of a locked region, whatever the flags; a copy that\n\
             lands in one, without --force-lock; a copy that nests linked groups;\n\
             a copy that passes 524288 on an axis, where the tool reads no solid;\n\
             worldspawn, layers and faces. The source may stand in a locked region.\n\
             A note --resolve removes is not copied.",
            "  --by <x,y,z>\n\
             \x20            the step from each copy to the next\n\
             \x20 --count <n>\n\
             \x20            how many copies (default 1, at most 100000)\n\
             \x20 --grid <step|none>\n\
             \x20            refuse a vertex on this grid that a copy takes off it\n\
             \x20            (default 1); none skips the test",
        ),
        "retexture" => (
            "postretro map retexture <map> <term>… <texture> [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Set the texture name on every selected face; the last word is the\n\
             name. A face descriptor, or kind:face with other terms, selects\n\
             faces; a brush, brush entity, group or layer stands for every face\n\
             it holds. So kind:face 'texture:a/*' changes only the faces named\n\
             a/*, while 'texture:a/*' alone changes every face of each brush\n\
             holding one. Each face changes once however many selected objects\n\
             reach it, and only its name changes: the rest of its line, its\n\
             alignment included, keeps its text. A face already holding the name\n\
             is left as it is. The report counts the faces changed by their old\n\
             name; run --dry-run first to see what a selection caught.\n\
             \n\
             region:<name> refuses: in:<name> selects the faces of what lies in\n\
             the region, never the region's own brushes. A selection that\n\
             reaches no face, such as a point entity alone, refuses. A name not\n\
             under the map's textures folder warns, with close matches, and is\n\
             written as typed; one a face line cannot hold, a double quote, line\n\
             break or trailing backslash, or one holding whitespace other than\n\
             spaces and tabs, is a bad argument (exit 2). A face in a TrenchBroom\n\
             linked group changes in every instance, turned and mirrored ones\n\
             included, carried by texture lock; a copy that drew its texture\n\
             differently takes the carried face whole and is noted, and the\n\
             counts include every copy. A link whose instances are not proved\n\
             copies refuses, naming it. A changed face whose brush, or a linked\n\
             copy's, lies in a locked region refuses.",
            "",
        ),
        "face set" => (
            "postretro map face set <map> <term>… <field>=<value>… [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Set alignment fields on every selected face: words field=value after\n\
             the selection, each one shell word. offset and scale take u,v, or one\n\
             number for both axes; rotation takes degrees. field=value writes the\n\
             value; field+=n and field*=n add to or scale the value the face holds.\n\
             They apply in order, each seeing the last, at the float precision\n\
             TrenchBroom keeps. A rotation lands in [0, 360). On a Valve 220 face it\n\
             turns the texture axes about the texture's normal, from the rotation\n\
             the face holds to the new one, so the texture turns with it, as\n\
             TrenchBroom's rotate does; rotation=<held> turns nothing. On a Standard\n\
             face it sets the field. A typed scale within 0.001 of 0, or a *= factor\n\
             of 0, is a bad argument (exit 2): TrenchBroom draws such a scale as 1.\n\
             A scale the map holds there reads as 1 where += or *= reads it; an edit\n\
             that leaves one there refuses (exit 1). So does a rotation so far below\n\
             0 that TrenchBroom never brings it into [0, 360), or past the largest\n\
             number it holds; typed, it is a bad argument, as is any number typed\n\
             past that largest.",
            "",
        ),
        "face align" => (
            "postretro map face align <map> <term>… (reset | fit [u,v]) [--all]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Realign every selected face. reset gives each face the alignment a new\n\
             face of its texture takes: the scale most of the map's faces of that\n\
             texture hold (names case aside, counted in the map as read), else the\n\
             [trenchbroom.face_defaults] scale of the postretro.toml above the map,\n\
             else 1 1; offset and rotation from that table, else 0; and on a Valve\n\
             220 face, axes from the face's normal as TrenchBroom gives a new face.\n\
             The report names each field's source under new faces.\n\
             \n\
             fit scales each face so its texture repeats u times along the texture's\n\
             u axis and v times along its v axis (default 1,1): the face's extent\n\
             along the axis over the texture's size times the count, keeping the\n\
             sign of the scale. No other field of a selected face changes; a linked\n\
             copy takes the fitted face carried into its frame, offsets included. It\n\
             sizes a texture as diff does, from textures/ in the map's content root;\n\
             a texture not found there, or whose PNG cannot be read, refuses, naming\n\
             it or the file. A count of 0 or below is a bad argument (exit 2); a fit\n\
             that needs a scale within 0.001 of 0 refuses (exit 1).",
            "",
        ),
        "face copy" => (
            "postretro map face copy <map> <source> <term>… [--wrap projection|rotation] [--all]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Copy one face's texture onto every selected face, as TrenchBroom's\n\
             Alt-click writes it: <source>, one shell word, selects that face; one\n\
             that selects no face, or more than one, refuses (exit 1), naming the\n\
             count. Each selected face takes the source's texture name, offsets,\n\
             scales and rotation. On a Valve 220 face the source's texture axes\n\
             wrap onto the face across the edge their planes share: by projection,\n\
             turning them a quarter only when the face leans more than 45 degrees\n\
             from the texture's plane; with --wrap rotation, as Alt-Shift-click\n\
             does, by turning them about that edge. The offsets then move so the\n\
             face has the source's texel at its centre projected onto that edge;\n\
             the texture runs on along the whole edge under rotation, and under\n\
             projection when the axes stay. A face parallel to the source keeps\n\
             the source's offsets. A Standard face takes the source's fields. The\n\
             source face, if the selection holds it, keeps its line. A texture\n\
             not under the map's textures folder warns and is copied as named, and\n\
             its offsets wrap by 1.\n\
             \n\
             A selected face in another instance of the source's linked group\n\
             stands for its copy in the source's own instance, which takes the\n\
             copy and carries it to every instance, as TrenchBroom does; one whose\n\
             copy there is the source face is left as it is and noted.",
            "  --wrap projection|rotation\n\
             \x20            wrap a Valve 220 texture by turning it about the shared edge\n\
             \x20            (rotation, Alt-Shift-click) or by projection (the default,\n\
             \x20            Alt-click)",
        ),
        "push" => (
            "postretro map push <map> <face term>… (<distance> | --by x,y,z) [--all]\n      \
             [--grid <step|none>] [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Move brush faces along their normals: a face descriptor such as\n\
             brush[0,0,0..64,64,64]:+z, or kind:face with other terms. An axial face\n\
             takes a distance along its outward normal, negative inward. Any face\n\
             takes --by x,y,z, which translates its plane; an oblique face needs\n\
             it. Under --by the brush's other faces trim the moved plane, so an\n\
             oblique face's slope stays and its texture does not slide: the pushed\n\
             face keeps its texture where it was in the world, as `move` keeps it for\n\
             a move along the face's normal; the face line's three points each\n\
             move along the largest axis of the face's normal, by exactly the\n\
             plane's move along that axis, unsnapped. Every other face keeps its\n\
             line byte for byte; another face the push leaves with no part of the\n\
             brush is dropped and noted. A push that carries the pushed face past\n\
             the brush's other faces, leaving it no part of the brush, refuses, as\n\
             does a push to or past the opposite side: use remove. Several faces of one\n\
             brush push in selection order, each reading what the last left; a\n\
             face an earlier push erased refuses. A face in a linked group pushes\n\
             in every instance, turned and mirrored ones included, each once; an\n\
             instance at any other angle, or one no exact motion carries onto,\n\
             refuses and names the link. Every vertex the push makes lies on --grid\n\
             (default 1; none skips the test), or the run refuses and names it. A\n\
             brush that is not a closed convex solid, read exactly, refuses.",
            "  --by x,y,z  translate each selected face's plane by this vector\n\
             \x20 --grid <step|none>\n\
             \x20            the grid every vertex the push makes lies on (default 1)",
        ),
        "clip" => (
            "postretro map clip <map> <term>… (x=<n> | y=<n> | z=<n> | x,y,z x,y,z x,y,z)\n      \
             [--keep front|back|both] [--texture <name>] [--grid <step|none>] [--all]\n      \
             [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Cut each selected brush by a plane, as x=<n> (or y, z) or three\n\
             points. Front is the side the axis grows toward, or the side the three\n\
             points wind clockwise from; --keep front, back or both (default both)\n\
             says what stays. A brush the plane misses, or one it meets only at a\n\
             face, is untouched and noted; keeping a side that holds nothing of a\n\
             brush refuses: use remove. A brush the plane crosses, with one side\n\
             kept, reports changed; one split in two (--keep both) reports its\n\
             source removed and each piece added, naming its source, where the\n\
             source stood in its entity. The new face takes --texture, else the\n\
             texture covering most of the brush's face area; every other face\n\
             keeps its line.",
            CUT_OPTIONS,
        ),
        "carve" => (
            "postretro map carve <map> <term>… (x,y,z..x,y,z | --cutter <brush>)\n      \
             [--texture <name>] [--grid <step|none>] [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Take a cutter's volume out of each selected brush: carve cuts the\n\
             selection, not with it. TrenchBroom's subtract cuts other brushes\n\
             with the selection; here the selection is what gets cut, and the\n\
             cutter is a box, or --cutter naming one closed brush, which the run\n\
             removes. Each brush splits by the cutter's planes in a fixed order:\n\
             axial planes first, x then y then z, low before high, so a doorway\n\
             leaves two full-height jambs and a lintel; then oblique planes, in\n\
             the cutter's line order. A brush the cutter does not overlap with\n\
             volume is untouched and noted; one wholly inside it refuses: use\n\
             remove. One piece left reports the brush changed; several report it\n\
             removed and each piece added, naming its source. A face the cut\n\
             exposes takes --texture, else the brush cutter's face on that plane,\n\
             else the texture covering most of the brush's face area. A cutter\n\
             that is also selected, or is a brush entity's last brush, refuses.\n\
             A group, brush entity or region stands for its brushes.",
            CUT_OPTIONS,
        ),
        "intersect" => (
            "postretro map intersect <map> <term>… (x,y,z..x,y,z | --cutter <brush>)\n      \
             [--texture <name>] [--grid <step|none>] [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Cut each selected brush down to its overlap with a cutter: a box, or\n\
             --cutter naming one closed brush, which the run removes. intersect\n\
             refuses a brush its cutter misses, or only touches, rather than\n\
             deleting it as TrenchBroom's intersection does: use remove for that.\n\
             A brush wholly inside the cutter is untouched and noted. A face the\n\
             cut exposes takes --texture, else the brush cutter's face on that\n\
             plane, else the texture covering most of the brush's face area. A\n\
             group, brush entity or region stands for its brushes.",
            CUT_OPTIONS,
        ),
        _ => return None,
    };
    let about = match name {
        "rotate" | "mirror" => format!("{about}\n\n{TURNED}"),
        _ if name.starts_with("face ") => format!("{about}\n\n{FACE_SELECTION}"),
        _ => about.to_string(),
    };
    let mut text = format!("{about}\n\n{EDIT_AFTER}\n\nUSAGE:\n  {usage}\n\n{SELECTION}\n\n");
    if matches!(
        name,
        "rotate"
            | "mirror"
            | "clone"
            | "retexture"
            | "face set"
            | "face align"
            | "face copy"
            | "push"
            | "clip"
            | "carve"
            | "intersect"
    ) {
        // These verbs take no --with-refs: they rename nothing, and what they
        // remove is brushes, which no key references.
        let (head, tail) = EDIT_OPTIONS
            .split_once("  --with-refs\n")
            .expect("EDIT_OPTIONS lists --with-refs");
        let (_, tail) = tail
            .split_once("  --json ")
            .expect("EDIT_OPTIONS lists --json after --with-refs");
        text.push_str(head);
        text.push_str("  --json ");
        text.push_str(tail);
    } else {
        text.push_str(EDIT_OPTIONS);
    }
    if !extra.is_empty() {
        text.push('\n');
        text.push_str(extra);
    }
    text.push_str("\n\n");
    text.push_str(EDIT_EXIT);
    Some(text)
}

const BRUSH: &str = "\
Make brushes from typed corners and points, exactly: each new brush reads
back as the solid its numbers name. A coordinate is a plain decimal, with
no exponent form and no more digits than a map can state; any other is a
bad argument (exit 2).

  box       the box between two corners, given in either order
  convex    the convex hull of four or more points; a point inside the hull
            or within one of its faces is dropped and noted
  ramp      a wedge in the box: its floor the box's floor, its slope
            climbing toward --rise to the box's top
  stairs    --steps boxes filling the box toward --rise, each from the
            box's floor to its tread; every rise and every run equal
  cylinder  a prism of --sides faces along --axis, its rim the polygon
            TrenchBroom draws in that box, each rim vertex on the grid
  room      six slabs --wall thick outside the box, sealing it: floor and
            ceiling over the full outer extent, walls between them; the
            room inside is the box typed

Every vertex the run makes lies on --grid, and every new face is written
through three vertices a map number states exactly; a shape that breaks
either refuses and names the vertex. New faces take --texture, or the name
a word +x=, -x=, +y=, -y=, +z= or -z= gives the faces whose normal is that
axis direction. A texture not under the map's textures folder warns and is
written as typed. New faces take the map's format, Valve 220 or Standard,
by most faces (Standard on a tie or in a map with no face). A new face
takes the scale most of the map's faces of its texture hold (names case
aside, counted in the map as read); a texture the map lacks, or a tie,
takes the [trenchbroom.face_defaults] scale of the postretro.toml found by
walking up from the map. Offset and rotation come from that table. A field
neither rule sets takes TrenchBroom's built-in: offset 0 0, rotation 0,
scale 1 1. The report names each field's source under new faces. A
postretro.toml that does not read refuses the run.

New brushes go after the last brush of worldspawn, or of the group, layer
or brush entity --into names. Into a group of a linked group, they land in
every instance, turned and mirrored ones included, each carried into its
instance's frame; an instance at any other angle, or one no exact motion
carries onto, refuses and names the link. A new brush that overlaps a
locked region refuses; one that touches it only at a face does not. --into
a locked region's own entity always refuses.

USAGE:
  postretro map brush box <map> x,y,z..x,y,z --texture <name> [options]
  postretro map brush convex <map> x,y,z x,y,z x,y,z x,y,z… --texture <name>
  postretro map brush ramp <map> x,y,z..x,y,z --rise <+x|-x|+y|-y> --texture <name>
  postretro map brush stairs <map> x,y,z..x,y,z --rise <+x|-x|+y|-y> --steps <n>
      --texture <name>
  postretro map brush cylinder <map> x,y,z..x,y,z --sides <n> [--axis <x|y|z>]
      --texture <name>
  postretro map brush room <map> x,y,z..x,y,z --wall <thickness> --texture <name>
  each also: [+x=<name>…] [--grid <step|none>] [--into <group, layer or brush entity>]
      [--dry-run] [--resolve <note>] [--force-lock] [--json]

OPTIONS:
  --texture <name>
             the texture on every new face; required
  +x=<name>  the texture on new faces whose normal is +x; likewise -x, +y,
             -y, +z and -z
  --grid <step|none>
             the grid every new vertex lies on (default 1); none checks
             only that each face can be written exactly
  --into <group, layer or brush entity>
             the container the new brushes join (default worldspawn); a
             region that is one brush entity names that entity
  --rise <+x|-x|+y|-y>
             ramp and stairs: the direction they climb
  --steps <n>
             stairs: the number of steps, 1 or more
  --sides <n>
             cylinder: the number of sides, 3 or more
  --axis <x|y|z>
             cylinder: the axis it runs along (default z)
  --wall <thickness>
             room: the slabs' thickness, above 0
  --dry-run  print the report and write nothing
  --resolve <note>
             remove that map_note in the same write
  --force-lock
             write a brush that overlaps a locked region, flagging it; a
             locked region's own entities stay out of reach. Pass it only
             when the author asks for it
  --json     print one JSON object on stdout: the report, or the failure;
             ignored beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done
  1  refused, and nothing written: a flat or degenerate shape; a vertex
     off the grid or one no number states; a cylinder whose rim loses a
     side on the grid; a locked
     region; a linked group the brush cannot reach alike; an --into that
     names no container; the file changed on disk or is read-only; a
     postretro.toml above the map that does not read
  2  bad arguments: an unknown shape, a missing --texture, a texture name a
     face line cannot hold, a coordinate in exponent form or with more
     digits than a map can state, or a map that cannot be read";

const RENAME_TEXTURE: &str = "\
Rename a texture across maps: every face named <old> takes <new>, in every
map the paths name and every .map under each directory, recursively,
skipping TrenchBroom's autosave/ folders. <old> matches without regard to
case, as TrenchBroom and the compiler read names, so STONE/Wall and
stone/wall both rename; <new> is written as typed. Only the name changes:
the rest of each face line, its alignment included, keeps its text. A face
already holding <new> is left as it is. A map two paths reach, through a
folder and a link to a map in it, or a second spelling of a folder, is
read and written once; two hard links to one map are two maps. A face in
a TrenchBroom linked group renames in place in every instance, turned and
mirrored ones too, with no copy proof: nothing is carried.

Every map is planned before any is written. A refusal in any map writes
nothing in any: a renamed face whose brush lies in a locked region, a map
the run changes that is read-only or changed on disk since it was read, or
a postretro.toml above a map that the manifest reader refuses. A map with
no face to rename is read and never written, read-only or not. Then each
changed map is replaced atomically on its own, in order; a write that fails
partway, such as a folder that refuses the temporary file, stops the run,
and the report names the maps written. A run in which no face is named
<old> refuses, with close matches among the names the maps hold. A <new>
not under a map's textures folder warns once per textures folder, with
close matches, and is written as typed. The report lists each map: the
faces renamed, counted by the name each held, or unchanged, and whether it
was written. TrenchBroom does not reload a map changed on disk: reopen each
one written before saving there. The next run warns if a later save
dropped the edit.

USAGE:
  postretro map rename-texture <old> <new> <map or directory>… [--dry-run]
      [--force-lock] [--json]

OPTIONS:
  --dry-run  print the report and write nothing
  --force-lock
             rename faces inside a locked region, flagging each per map; a
             locked region's own brushes stay out of reach. Pass it only when
             the author asks for it
  --json     print one JSON object on stdout: the report, with one entry
             per map, and any refusal or failed write under error, with the
             maps it names; a bad argument prints the failure alone. Ignored
             beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done, or nothing to change
  1  refused, and nothing written in any map: no face is named <old>; a
     locked region; a map the run changes is read-only or changed on disk;
     a postretro.toml the reader refuses. Also a write that failed
     partway, after the maps the report names as written
  2  bad arguments (<old> equal to <new> byte for byte, --resolve, or a
     <new> a face line cannot hold: empty, a double quote, line break or
     trailing backslash, or whitespace other than spaces and tabs), or a
     map that cannot be read";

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

/// The help text for one verb.
pub(crate) fn verb(name: &str) -> String {
    if let Some(text) = edit_verb(name) {
        return text;
    }
    if name == "leaks" {
        return LEAKS.to_string();
    }
    if name == "rename-texture" {
        return RENAME_TEXTURE.to_string();
    }
    if name == "brush" {
        return format!("{BRUSH}\n\n{EDIT_AFTER}");
    }
    if name == "face" {
        return FACE.to_string();
    }
    let (usage, about, takes_selection) = match name {
        "ls" => (
            "postretro map ls <map or directory> [--json]",
            "Summarize each map: entity counts by class, brushes, faces, layers,\n\
             groups, regions (flagging unnamed ones), notes, and any group or layer\n\
             TrenchBroom or the compiler reads differently from how it is written.",
            false,
        ),
        "find" => (
            "postretro map find <map or directory> [<term>…] [--json]",
            "List the descriptor of every object the selection matches. No match\n\
             prints an empty result and exits 0; a term naming a class, key,\n\
             texture, region, label or name the map lacks suggests close matches.",
            true,
        ),
        "show" => (
            "postretro map show <map or directory> <term>… [--all] [--json]",
            "Print everything the map says about one object: keys, bounds, volume,\n\
             container, layer, link, regions. A face also shows its alignment as\n\
             numbers, per texture axis: the scale as TrenchBroom draws it (0 reads\n\
             as 1), texels per map unit, and repeats across the face, sized as diff\n\
             sizes a texture; a texture not found, or whose PNG cannot be read,\n\
             says so and gives no texel numbers. --all shows every match instead\n\
             of refusing more than one.",
            true,
        ),
        "get" => (
            "postretro map get <map or directory> <term>… <key> [--all] [--json]",
            "Print one key's value on one object; exit 1 when it lacks the key.\n\
             --all prints the value on every match and exits 1 naming those that\n\
             lack the key.",
            true,
        ),
        "textures" => (
            "postretro map textures <map or directory> [<term>…] [--json]",
            "List each texture once with the number of faces that carry it, over\n\
             the whole map or the faces of the selected objects. A term naming a\n\
             class, key, texture, region, label or name the map lacks suggests\n\
             close matches.",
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
             renamed, and readdressed (an object that did not change but prints a\n\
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
