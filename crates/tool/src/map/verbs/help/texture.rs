//! `--help` for the texture verbs: `retexture`, `rename-texture` and `face`.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::edit::Entry;

/// What `face set`, `face align` and `face copy` select and how each edit
/// lands.
pub(super) const FACE_SELECTION: &str = "\
A face descriptor selects a face, and kind:face or normal:, with other
terms, selects faces; a brush, brush entity, group or layer stands for every
face it holds. Each face changes once however many selected objects reach it. A field whose value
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

pub(super) const FACE: &str = "\
Edit the alignment of faces. face set changes their offset, scale and
rotation fields; face align resets them to a new face's alignment or fits
the texture across them; face copy gives them another face's texture and
alignment, wrapped across the edge they share. Run
`postretro map face <command> --help` for each.

USAGE:
  postretro map face set <map> <term>… <field>=<value>… [options]
  postretro map face align <map> <term>… (reset | fit [u,v]) [options]
  postretro map face copy <map> <source> <term>… [--wrap projection|rotation] [options]";

pub(super) const RENAME_TEXTURE: &str = "\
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

A prefab and its instances rename together: name the prefab's file, or the
prefabs/ folder, beside the maps. An instance that was current or outdated
stays so, and its name takes the version that goes with the new texture. An
edited one stays edited, and extract --overwrite still saves it if it did
before. A note counts the names changed. A run over the prefabs first and
the maps after does the same, but for an edited instance of a prefab that
held <new> already: its name stays, and saving it over the prefab refuses. A
run that renames inside an instance whose prefab file is neither in the run
nor renamed yet refuses, and names the file to add. Where the two textures
differ in size, an instance whose offsets a motion had wrapped may read as
outdated; update-prefabs rebuilds it.

Every map is planned before any is written. A refusal in any map writes
nothing in any: a renamed face whose brush lies in a locked region, a map
the run changes that is read-only or changed on disk since it was read, or
a postretro.toml above a map that the manifest reader refuses. A map with
no face to rename and no instance's name to change is read and never
written, read-only or not. Then each changed map is replaced atomically on
its own, prefab files first; a write that fails partway, such as a folder
that refuses the temporary file, stops the run, and the report names the
maps written. The same run again, or update-prefabs for the instances,
finishes it. A run in which no face is named <old> refuses, with close
matches among the names the maps hold. A <new> not under a map's textures
folder warns once per textures folder, with close matches, and is written
as typed. The report lists each map: the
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
             rename faces, and name instances, inside a locked region,
             flagging each per map; a locked region's own brushes stay out
             of reach. Pass it only when the author asks for it
  --json     print one JSON object on stdout: the report, with one entry
             per map, and any refusal or failed write under error, with the
             maps it names; a bad argument prints the failure alone. Ignored
             beside --help, which prints text
  -h, --help print this help

EXIT STATUS:
  0  done, or nothing to change
  1  refused, and nothing written in any map: no face is named <old>; a
     prefab that keeps <old> and is not in the run; a locked region; a map
     the run changes is read-only or changed on disk; a postretro.toml the
     reader refuses. Also a write that failed partway, after the maps the
     report names as written
  2  bad arguments (<old> equal to <new> byte for byte, --resolve, or a
     <new> a face line cannot hold: empty, a double quote, line break or
     trailing backslash, or whitespace other than spaces and tabs), or a
     map that cannot be read";

pub(super) fn entry(name: &str) -> Option<Entry> {
    Some(match name {
        "retexture" => (
            "postretro map retexture <map> <term>… <texture> [--all] [--dry-run]\n      \
             [--resolve <note>] [--force-lock] [--json]",
            "Set the texture name on every selected face; the last word is the\n\
             name. A face descriptor selects a face, and kind:face or normal:,\n\
             with other terms, selects faces; a brush, brush entity, group or\n\
             layer stands for every face it holds. So kind:face 'texture:a/*'\n\
             changes only the faces named a/*, while 'texture:a/*' alone changes\n\
             every face of each brush holding one. Each face changes once however many selected objects\n\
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
        _ => return None,
    })
}
