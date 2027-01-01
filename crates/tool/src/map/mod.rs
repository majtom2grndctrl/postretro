//! `postretro map`: read a TrenchBroom `.map`, edit one in place, or write an
//! empty one. Each verb that opens a map parses it losslessly; read verbs
//! write nothing, and an edit leaves untouched objects byte for byte, prints
//! changed ones as TrenchBroom does, verifies the result and saves
//! atomically. Needs no project.
//!
//! See: context/lib/build_pipeline.md §Map editing

use std::ffi::OsString;

mod blocked;
mod carried_lights;
mod dialect;
mod document;
#[cfg(test)]
mod document_tests;
mod draw;
mod edit;
mod editor;
mod exact;
mod fgd;
mod game_config;
mod geometry;
#[cfg(test)]
mod geometry_tests;
mod git;
mod index;
mod lost_write;
#[cfg(test)]
mod lost_write_tests;
pub(crate) mod merge_brushes;
mod meta;
mod nesting;
#[cfg(test)]
mod nesting_tests;
mod output;
mod prefab;
mod protected;
mod query;
mod references;
mod save;
mod scope;
#[cfg(test)]
mod scope_tests;
mod scopes;
mod select;
#[cfg(test)]
mod stress_measure;
mod style;
#[cfg(test)]
mod test_maps;
mod three_way;
mod verbs;
mod view;
mod vm;

use output::{Failure, Output};

/// `docs/map-agent-guide.md`, embedded so a bundle's binary and its
/// `docs/` carry one text.
pub(crate) const AGENT_GUIDE: &str = include_str!("../../../../docs/map-agent-guide.md");

pub(crate) const HELP: &str = r"Read a TrenchBroom .map file, edit one in place, or write a new one

USAGE:
  postretro map <command> <file.map or directory> [<term>…] [--json]
  postretro map new <file.map> [--format <valve|standard>] [--dry-run] [--json]
  postretro map apply <file.map> <recipe> [--dry-run] [--json]
  postretro map set <file.map> <term>… <key>=<value>… [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--with-refs] [--json]
  postretro map unset <file.map> <term>… <key> [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--with-refs] [--json]
  postretro map add <file.map> <class> (--origin x,y,z | <term>…) [<key>=<value>…]
      [--into <group or layer>] [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--with-refs] [--json]
  postretro map remove <file.map> <term>… [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--with-refs] [--json]
  postretro map move <file.map> <term>… <x,y,z> [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--with-refs] [--json]
  postretro map rotate <file.map> <term>… <90|180|270> [--about x,y,z]
      [--grid <step|none>] [--all] [--dry-run] [--resolve <note>]
      [--force-lock] [--json]
  postretro map mirror <file.map> <term>… <x|y|z> [--about <coordinate>]
      [--grid <step|none>] [--all] [--dry-run] [--resolve <note>]
      [--force-lock] [--json]
  postretro map clone <file.map> <term>… --by <x,y,z> [--count <n>]
      [--grid <step|none>] [--linked] [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map unlink <file.map> <term>… [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map place <file.map> <prefab> --at <x,y,z> [--rotate 90|180|270]
      [<label>.<key>=<value>]… [--grid <n>|none] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map extract <file.map> <group> (--name <name> --pivot <x,y,z> |
      --overwrite) [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map protect <file.map> <term>… <key> [--all] [--undeclared]
      [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map unprotect <file.map> <term>… <key> [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map group <file.map> [<term>…] --name <name>
      [--into <group or layer>] [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map layer <file.map> --name <name> [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map put <file.map> <term>… --into <group or layer> [--all]
      [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map ungroup <file.map> <term>… [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map update-prefabs <prefab> <file.map or directory>… [--overwrite]
      [--dry-run] [--force-lock] [--json]
      (--all in place of <prefab> updates every prefab)
  postretro map merge <file.map> [--prefer ours|theirs] [--force-lock] [--json]
  postretro map merge <base> <ours> <theirs> -o <out> [--prefer ours|theirs]
      [--force-lock] [--json]
  postretro map retexture <file.map> <term>… <texture> [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map rename-texture <old> <new> <file.map or directory>…
      [--dry-run] [--force-lock] [--json]
  postretro map face set <file.map> <term>… <field>=<value>… [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
      (field: offset u,v, scale u,v or rotation degrees; ops =, += and *=)
  postretro map face align <file.map> <term>… (reset | fit [u,v]) [--all]
      [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map face copy <file.map> <source face> <term>… [--wrap projection|rotation]
      [--all] [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map brush <shape> <file.map> <box or points> --texture <name>
      [+x=<name>…] [--grid <step|none>] [--into <group, layer or brush entity>]
      [--dry-run] [--resolve <note>] [--force-lock] [--json]
      (shape: box, convex, ramp, stairs, cylinder or room; ramp and stairs
      take --rise <+x|-x|+y|-y>, stairs also --steps <n>, cylinder --sides <n>
      [--axis <x|y|z>], room --wall <thickness>)
  postretro map push <file.map> <face term>… (<distance> | --by x,y,z) [--all]
      [--grid <step|none>] [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map clip <file.map> <term>… (x=<n> | y=<n> | z=<n> | <3 points>)
      [--keep front|back|both] [--texture <name>] [--grid <step|none>] [--all]
      [--dry-run] [--resolve <note>] [--force-lock] [--json]
  postretro map carve <file.map> <term>… (x,y,z..x,y,z | --cutter <brush>)
      [--texture <name>] [--grid <step|none>] [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map intersect <file.map> <term>… (x,y,z..x,y,z | --cutter <brush>)
      [--texture <name>] [--grid <step|none>] [--all] [--dry-run]
      [--resolve <note>] [--force-lock] [--json]
  postretro map merge-brushes <file.map> [--check] [--linked-groups] [--json]
  postretro map leaks <file.map> [--from x,y,z]… [--pointfile]
      [--prl-build <path>] [--json]
  postretro map check <file.map or directory> [--prl-build <path>] [--json]
  postretro map accept <file.map or directory>… [--json]
  postretro map --agent-guide     print the guide for agents and scripts
  An option takes its value apart or joined: --origin -320,320,24 and
  --origin=-320,320,24 are one.

READ COMMANDS (write no map: render writes only its -o image, and leaks
only <map>.pts under --pointfile; a directory walks every .map under it,
skipping TrenchBroom's autosave/ folders):
  ls        summarize each map: counts, layers, groups, regions, notes
  find      list the descriptor of every object a selection matches
  show      everything the map says about one object
  get       one key's value on one object
  textures  each texture once, with its face count
  stats     counts, and fog volumes against the engine's cap
  measure   bounds and volume of one object, distance and gap to another
  notes     each map_note's text, regions and nearest objects
  refs      where a name is used: key values, the data script, mod scripts
  diff      what changed between two versions of a map
  changes   what changed in a map since a git revision, by region
  render    draw a plan, section or elevation of a map as SVG or PNG
  leaks     where the outside reaches into a map: each entity or --from
            point it reaches, with its path out (runs prl-build; exit 1 on
            a leak; --pointfile writes <map>.pts)
  check     what is wrong with a map before it is handed back: faults the
            compiler lets pass, and the compiler's own refusal, leaks and
            warnings (runs prl-build; exit 1 on an error)
  accept    end the warning that a save or a revert lost the last edit of a
            map, where that was meant: print what is lost, drop its record
  Every object prints a descriptor that selects it again. Run
  `postretro map <command> --help` for a command's selection terms.

EDIT COMMANDS (each writes one map, but rename-texture and update-prefabs,
which take many, and extract, which writes its prefab's file too; a selection
names one object, or any number with --all or by one descriptor each;
--dry-run prints the report and writes nothing):
  new       write an empty map, Valve 220 or Standard, for the project's
            TrenchBroom game; a path that exists refuses
  apply     run a recipe, a text file of the edits below without the map, one
            a line, as one write; new, rename-texture, merge-brushes, extract,
            update-prefabs and merge run alone. A refusal on any line writes nothing,
            and `<name> = <verb> …` names what a line adds for later lines
  set       set keys: key=value, key*=n, key+=n
  unset     remove one key
  add       add a point entity at an origin, or a brush entity around brushes
  remove    remove entities, brushes, notes, or groups with their members;
            region:<name> removes every entity of the region
  move      move entities, brushes or groups by x,y,z, with texture lock;
            region:<name> moves every entity of the region
  rotate    turn entities, brushes or groups by a quarter, half or
            three-quarter turn about the vertical, facing included
  mirror    flip entities, brushes or groups across the plane normal to an
            axis, facing included
  clone     copy entities, brushes or groups, each copy one --by step from
            the last; --count gives how many, --linked makes copies of a
            group that follow it and each other
  unlink    give a copy of a linked group a link of its own, so an edit in
            it lands there alone
  place     write an instance of a prefab at a point
  extract   make a prefab of a group, whose copies become its instances;
            --overwrite saves an edited instance over its prefab
  update-prefabs  bring every instance of a prefab, in every map under the
                  paths, to what the prefab holds now; an edited one stays
                  unless --overwrite, and each left alone names its way out
  merge     finish the merge git stopped over a map, or join three files, by
            what the maps hold; a conflict writes nothing and lists both
            sides, and --prefer ours or theirs settles each
  protect   mark a key as each copy's own: in a prefab, a parameter place
            takes and update-prefabs keeps
  unprotect take that mark off
  group     put entities, brushes and groups in a new group, or make an
            empty one for brush and add --into to fill
  layer     make an empty layer, for put to fill
  put       move entities, brushes or groups into another group or layer
  ungroup   dissolve groups, leaving what they hold in the group or layer
            around them
  retexture set the texture name on every selected face, keeping its
            alignment; a brush, entity, group or layer stands for its faces;
            in:<name> takes the region's members, region:<name> refuses
  rename-texture  rename a texture in every map under the paths, names
                  compared case aside; every map is planned first, and a
                  refusal in any writes none
  face      face set: set the offset, scale or rotation of every selected
            face, a Valve 220 rotation turning its axes; face align reset:
            a new face's alignment; face align fit: scale the texture to
            repeat u,v times across each face; face copy: one face's texture
            and alignment, wrapped across the edge each face shares with it
  brush     make a box, convex hull, ramp, stairs, cylinder or room of
            brushes from typed corners, exactly
  push      move brush faces along their normals, by a distance or --by x,y,z
  clip      cut brushes by a plane, keeping one side or both
  carve     take a cutter's volume out of the selected brushes (it cuts the
            selection, not with it); a brush cutter goes in the same run
  intersect cut the selected brushes down to their overlap with a cutter;
            a brush the cutter misses refuses
  merge-brushes  Merge adjacent brushes whose union is one convex brush and
                 whose faces draw the same afterwards. Fewer brushes compile
                 to fewer cells, portals and faces. Only worldspawn and
                 func_group brushes merge, never across entities; every
                 other brush entity is left alone.
                   -h, --help       print this help
                   --check          write nothing; exit 1 if anything would
                                    change
                   --linked-groups  also merge inside TrenchBroom linked
                                    groups, every instance of a link alike
                   --json           print one JSON object on stdout: the
                                    report, or the failure
                 A run first warns when a save lost part of the last
                 postretro map write, naming each object; a write warns
                 while TrenchBroom is running (a note when that cannot be
                 told). Under --json both are in the report's `warnings`.

An edit leaves untouched objects byte for byte; a changed object prints as
TrenchBroom prints it. An entity's `// brush N` comments renumber, and so do
`// entity N` comments when the file's were TrenchBroom's exact 0..n sequence
(a remove, add or clone shifts them). The file is replaced atomically; a
read-only file is refused. Save and close the map in TrenchBroom
first, and reopen it after: TrenchBroom does not reload a file changed on disk.
An edit reads the postretro.toml above the map, when there is one, for the
alignment a new face takes (`postretro map brush --help`), and new for the
game its header names. Of the read commands, check reads it for the
project's own FGDs, and refs for where the scripts lie.

EXIT STATUS:
  0  done, or --check found nothing to change
  1  refused (nothing matches, a selection names more than one object
     where one is needed, a path step or in: names several groups or
     regions, a not: names what the map lacks, or get's key is missing),
     leaks found a leak, check found an error, or --check found changes. An
     edit also refuses for a locked region, a map reference a rename or removal
     would leave, a light the compiler would refuse, a linked group that
     cannot be edited alike, a vertex taken off the grid, a copy that
     exactly duplicates another object, a file that changed on disk or is
     read-only, or a postretro.toml above the map that does not read; new
     refuses a path that exists
  2  bad arguments, a file that cannot be read as an editable map (the
     format is Standard or Valve 220), or a folder new cannot find
";

pub(crate) fn run(args: Vec<OsString>) -> Result<i32, String> {
    let output = execute(args);
    print!("{}", output.stdout);
    eprint!("{}", output.stderr);
    Ok(output.code)
}

fn execute(args: Vec<OsString>) -> Output {
    let mut args = args.into_iter();
    let verb = args.next();
    let usage = |message: String| Output::failure(None, &Failure::Usage(message), false);
    match verb.as_ref().and_then(|verb| verb.to_str()) {
        Some("merge-brushes") => merge_brushes::execute(args.collect()),
        Some(verb) if verbs::VERBS.contains(&verb) || verbs::edit::EDIT_VERBS.contains(&verb) => {
            let verb = verb.to_string();
            verbs::execute(&verb, args.collect())
        }
        Some("help" | "--help" | "-h") => Output::help(),
        Some("--agent-guide") => Output {
            code: 0,
            stdout: AGENT_GUIDE.to_string(),
            stderr: String::new(),
        },
        Some(other) => usage(format!("unknown map command `{other}`")),
        None => usage("map needs a command".to_string()),
    }
}
