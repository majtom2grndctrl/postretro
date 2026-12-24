//! `--help` for the verbs that make brushes and reshape them.
//!
//! See: context/lib/build_pipeline.md §Edit verbs

use super::edit::Entry;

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

pub(super) const BRUSH: &str = "\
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
written as typed. New faces take the format most of the map's faces hold,
Valve 220 or Standard (Standard on a tie). In a map with no face they take
the one its `// Format:` line states, else the one worldspawn's mapversion
does, else Valve 220; a stated format that is neither refuses. A new face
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
carries onto, refuses and names the copy to unlink. A new brush that overlaps a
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
     names no container; a map with no face that states a format this tool
     does not write; the file changed on disk or is read-only; a
     postretro.toml above the map that does not read
  2  bad arguments: an unknown shape, a missing --texture, a texture name a
     face line cannot hold, a coordinate in exponent form or with more
     digits than a map can state, or a map that cannot be read";

pub(super) fn entry(name: &str) -> Option<Entry> {
    Some(match name {
        "push" => (
            "postretro map push <map> <face term>… (<distance> | --by x,y,z) [--all]\n      \
             [--grid <step|none>] [--dry-run] [--resolve <note>] [--force-lock] [--json]",
            "Move brush faces along their normals: a face descriptor such as\n\
             brush[0,0,0..64,64,64]:+z, or normal: or kind:face with other terms, as\n\
             in:hall normal:+z takes the top of each brush in the hall and no side.\n\
             An axial face takes a distance along its outward normal, negative\n\
             inward. Any face takes --by x,y,z, which translates its plane; an\n\
             oblique face needs it. Under --by the brush's other faces trim the moved plane, so an\n\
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
             refuses and names the copy to unlink. Every vertex the push makes lies on --grid\n\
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
    })
}
