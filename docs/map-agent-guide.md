# Reading and editing a map with `postretro map`

This guide is for agents and scripts that read and edit TrenchBroom `.map` files. `postretro map --agent-guide` prints it.

The commands write `postretro`. In an SDK bundle the tool is `bin/postretro` (`bin\postretro.exe` on Windows). None of these commands needs a project. The read verbs write no map: `render` writes only the image you name with `-o`, and `leaks --pointfile` only the map's `.pts` file. The edit verbs (`set`, `unset`, `add`, `remove`, `move`, and the brush verbs `brush`, `push`, `clip`, `carve`, `intersect`) change one map in place; see [Editing](#editing) and [Building and reshaping brushes](#building-and-reshaping-brushes).

## Quick start

Each command below is marked with the exit status it gives on a map holding the objects it names.

```sh
postretro map ls maps/e1m1.map                                           # exit 0
postretro map find maps/e1m1.map class:light in:arrival_hall             # exit 0
postretro map get maps/e1m1.map light@1024,512,304 _color                # exit 0
postretro map show maps/e1m1.map label:east_door_lamp                    # exit 0
postretro map show maps/e1m1.map 'brush[0,0,0..256,256,16]:+z'           # exit 0
postretro map find maps/e1m1.map 'group#212/label:lamp'                  # exit 0
postretro map find maps/e1m1.map 'texture:concrete_*' kind:face          # exit 0
postretro map measure maps/e1m1.map region:arrival_hall -- label:east_door_lamp   # exit 0
postretro map diff maps/e1m1.map scratch/e1m1-sketch.map                 # exit 0
postretro map render maps/e1m1.map class:light in:arrival_hall --plan 64 --marks -o hall.png   # exit 0
postretro map refs maps/e1m1.map door_east                               # exit 0
postretro map notes maps/e1m1.map --json                                 # exit 0
postretro map leaks maps/e1m1.map                                        # exit 0
postretro map leaks maps/e1m1.map --from 256,192,96 --json               # exit 0
postretro map leaks maps/e1m1.map --pointfile                            # exit 0
postretro map show maps/e1m1.map label:no_such_lamp                      # exit 1
postretro map find maps/e1m1.map 'bounds:1,2'                            # exit 2
```

`postretro map changes <map> --since <rev>` works on a map inside a git work tree; see [What changed](#what-changed).

Every verb takes `--help`, which prints text help and exits 0, even beside `--json`. Every verb takes `--json` and then prints exactly one JSON object on stdout, the result or the failure, whatever the exit status.

| Exit status | Meaning |
|---|---|
| 0 | Done. `find` with no match is still 0, with an empty result. |
| 1 | `leaks` found a leak; see [Leaks](#leaks). Refused: `show`, `get`, a `measure` operand or a `render` selection matched nothing, or matched several objects where one is needed; `get` found the key missing (with `--all`, on any match); in any selection, a path step or group scope named several groups, or an `in:` named several regions; `render --marks` would draw more than 64 marks. A refusal over several objects lists them, except the mark ceiling, which counts them by class. |
| 2 | Bad arguments, a malformed term, or a file that cannot be read as a map. |

Messages go to stderr, each prefixed `postretro map:`. A name that matches nothing (a key, class, texture, region, label or name) comes with close matches; a value holding `/` is also compared by its part after the last `/`, so `texture:wall` suggests `concrete/wall`. `find` and `textures` print close matches on stderr, or under `--json` in `suggestions`; a refusal adds them to its message.

## Verbs

| Verb | What it does |
|---|---|
| `ls <map or dir>` | Each map summarized: counts, layers, groups, regions, notes. |
| `find <map or dir> <terms…>` | The objects every term matches. |
| `show <map or dir> <terms…>` | One object in full: keys, bounds, volume, container, layer, link, regions. `--all` shows every match. |
| `get <map or dir> <terms…> <key>` | One key's value on one object; `--all` on every match. |
| `textures <map or dir> [<term>…]` | Each texture once, with its face count, over the whole map or the faces of the selected objects. |
| `stats <map or dir>` | Brush, face, per-class entity and reflection-volume counts; fog volumes against the engine's cap. |
| `measure <map> <terms…> [-- <terms…>]` | Bounds and summed brush volume; with a second selection, the distance between centres and the gap on each axis (negative is overlap). |
| `notes <map or dir>` | Each note's text, its regions, and the three nearest entities or world brushes. |
| `refs <map or dir> <name>` | Where a name is used: key values, the worldspawn `data_script` file, and the mod's scripts when a `postretro.toml` is above the map. |
| `diff <old.map> <new.map>` | What changed between two versions of a map. |
| `changes <map> [--since <rev>]` | The map against its version at a git revision, grouped by region. |
| `render <map> [terms…] <view> -o <file>` | An orthographic image of part of a map. |
| `leaks <map> [--from x,y,z]… [--pointfile]` | Each point entity, or `--from` point, the void outside the map reaches, with its path out. |

A verb that takes a directory reads every `*.map` under it, skipping TrenchBroom's `autosave/` folders, in path order. Each result carries its `file`. `diff`, `changes`, `measure`, `render` and `leaks` read one map; a directory exits 2.

`refs` names a key on a group or layer TrenchBroom will drop (`ls` warns of these) as `dropped group "x" (_tb_id "3")`; under `--json` that row's `descriptor` is `null` and `container` names it.

## Descriptors

TrenchBroom renumbers entities and brushes on every save, so no verb takes a position. Every result prints a descriptor, and that descriptor selects exactly that object again. Text output prints it as one shell word, quoted where the shell needs it; `--json` prints it bare. Quote one you type: `[`, `(`, `#` and `~` mean something to the shell.

A selection word, or an `in:` value, exactly equal to a descriptor the map prints selects that object before the grammar reads it. The text after a group scope's `/` is read the same way, as `'group#212/w:eird@16,8,8'`. So an entity whose classname the grammar cannot read (empty, or holding `:`, `@`, `[`, `]`, `(`, `)`, `/`, `#` or `~`) still selects itself by its printed text, inside a scope too. Over a directory, such a word exits 2 only when no map prints it. No two objects in a map print the same descriptor.

An object prints the first form it has:

1. `label:<l>`: the `label` key, a name for map tooling. Every class but `worldspawn` has one. A label repeated across linked copies prints scoped to its instance, as `'group#212/label:lamp'`.
2. `region:<n>` for a `map_region` with a unique name, or `name:<n>` for any other entity with a unique scripting `name`. A `name` scopes to its instance as a label does, as `'group#10/name:x'`.
3. A group or layer address: `group#<id>`, `layer#<id>`, `layer#default`, or a name path from the outermost linked instance, `'group#212/fixture'`.
4. A geometric form: `<class>@x,y,z` for a point entity, `<class>[x,y,z..x,y,z]` for a brush entity, `brush[x,y,z..x,y,z]` for a brush, `group[x,y,z..x,y,z]` (its members' bounds) for a group, `group[]` for an empty one, and a face as its brush plus `:+z`, `:-x` or `:(nx,ny,nz)`.

A label or name falls through to the next form when it holds `/`, ends in `~` and digits, repeats and no instance scope makes it unique, or spells another object's descriptor (`label:a@0,0,0` when an entity of class `label:a` stands at 0,0,0). Several `map_region` entities sharing a name form one region, which prints `region:<n>`; each of those entities prints its geometric form. When an entity's geometric form spells that `region:<n>`, the two tie as below. A group prints `group[…]` only inside a linked instance, when a name on its path holds `:`, `#`, `@`, `[`, `~` or `/`, has a leading or trailing space, is empty or `worldspawn`, or repeats among its siblings.

`worldspawn` is `worldspawn`. A brush descriptor names no owner: moving a brush into a group changes its owner, not its bounds.

**Numbers.** Coordinates print rounded to 1/1000 unit, trailing zeros trimmed, `-0` as `0`. Face normals print to 4 decimals, or as `±x`, `±y`, `±z` when axial. A typed descriptor is read the same way, so `light@1024.0004,512,304` selects `light@1024,512,304`.

**Ties.** Objects sharing a geometric descriptor print `~1`, `~2` … in file order, and the bare form then matches all of them, so `show` refuses it. `group[…]~N` counts every object of that shape, a brush entity of class `group` included. Faces of one brush sharing a normal tie the same way, as `:+z~1`. `~N` follows file order, and file order does not survive a TrenchBroom save: after the author saves, `~1` may be the other object. Give an object a unique `label`, with no `/` and no trailing `~` and digits, to address it for good.

**Groups.** A group's or layer's `_tb_id` survives saves. A group nested inside a linked copy gets a new id whenever an edit in another copy reaches it, but keeps its name, so it is addressed by a name path from the outermost linked instance.

## Selecting

A selection is one or more terms, each one shell word. An object matches when every term does.

| Term | Matches |
|---|---|
| any descriptor | that object |
| `class:<glob>` | entities of a matching class |
| `kind:<entity\|brush\|face\|group\|layer>` | objects of that kind (`entity` excludes `worldspawn`) |
| `key:<k>` · `key:<k>=<glob>` | entities holding the key, or a matching value |
| `texture:<glob>` | brushes holding a matching face; with `kind:face`, the faces themselves |
| `link:<id>` | every object inside any instance of that link id |
| `in:<region name or descriptor>` | objects whose solid overlaps the region with positive volume; the value is read as a region name first, then as a descriptor |
| `group:<name glob>` · `layer:<name glob>` | members of matching groups or layers; inside a group scope, `group:` matches only groups within the scope, not the scope or its ancestors |
| `bounds:x,y,z..x,y,z` | objects whose solid overlaps the box with positive volume; a point entity inside it or on its face. A flat box matches point entities only. |
| `<group descriptor>/<term>` | the term's objects inside that group |

Globs take `*` (any run) and `?` (one character), case-sensitive, against the whole value. A term's value may not be empty: `label:`, `name:`, `region:`, `in:` and the rest alone are malformed, exit 2. Faces are selected only by a face descriptor or `kind:face`.

**Regions and notes.** A `map_region` names the space its brushes enclose; an object is in it when its solid overlaps a region brush with positive volume, so a point on a region's face counts. Regions may overlap and nest, and an object lists every region it is in. Worldspawn, groups and layers are never in a region; their members are. A region with `locked 1` is the author's alone: `show` and `ls` report it. A `map_note` carries text; `notes` lists it with its surroundings.

## What changed

`diff <old> <new>` pairs objects across the two files by their data: ids, link ids, keys and planes, never by printed descriptors. Each pair prints its old and new descriptor and what changed:

| Report | Meaning |
|---|---|
| `keys` | Keys added, removed or changed. A brush entity's `origin` reports here; a point entity's reports only as `moved`. |
| `moved` | Moved by one translation; a brush entity only when every one of its brushes moved by it. A face moved with texture lock reads as moved only. |
| `reshaped` | A brush changed shape within the same bounds, or a brush entity's bounds changed other than by one translation of all its brushes. |
| `faces_retextured` | Faces whose texture or alignment changed. |
| `owner` | A brush now belongs to another entity. |
| `container` | Now in another group or layer. |
| `renamed` | A group or layer's name changed. |
| `readdressed` | The object did not itself change, but its descriptor did, because something around it changed. The new descriptor is the one to use. |

What pairs with nothing is removed or added. Some edits read as removed plus added instead of changed:

- A brush resized, rotated or flipped; a brush moved and given another texture.
- An entity that both moved and changed keys, or changed class, unless it holds a unique `label` or `name`.
- Separating a group inside a linked instance, for its copies in the other instances.
- Linked twins inside one linked group both moved, in the other copies.

Identical objects moved together read as moved only when their number did not change, none of them also changed, all moved by one vector, and none landed on another's old place.

A layer, or a group outside any linked instance, given a reused id reads as the one that held it; regrouping makes a new group. An object replaced by another of its kind and class in the same place reads as changed. Layer settings are not reported.

**Texture sizes.** Texture lock shifts a face's offsets by the move modulo the texture's size, so `diff` needs the size TrenchBroom used. It counts a face's texture as found when `textures/` in the folder above the map's folder holds the face's `<collection>/<name>.png`, case aside, and the game config does not exclude the name. That folder is the mod's root for a map in its `maps/` or in a sibling such as `scratch/`: where TrenchBroom loads textures from when its game path is set up as `docs/level_design.md` describes. `diff` finds it from the map's absolute path, whatever the working directory. Any other face it sizes as one texel, so there a move with texture lock off, or with a whole-texel realignment in the same edit, reads as a locked move. A found face realigned by a whole texture size during a move goes unreported, as it draws the same. When TrenchBroom's game path does not reach the mod's `textures/`, TrenchBroom itself sizes the face as one texel, and a locked move of a found face reads as moved and faces retextured.

`changes <map> [--since <rev>]` diffs the working map against its version at a git revision, `HEAD` when none is given, in the repository holding the map, wherever you run it from. Results group by region: removed objects under the old file's regions, the rest under the new file's, an object whose regions changed under both, and objects in no region last. A map with no version at the revision reports every object added. An unknown revision, or a map outside a git work tree, exits 2.

## Render

```sh
postretro map render <map> [terms…] --plan <z> [--marks] -o <image.svg|image.png>
postretro map render <map> [terms…] --section x=<n> -o <image>          # or y=<n>
postretro map render <map> [terms…] --elevation +x=<n> -o <image>       # or -x, +y, -y
```

Views are orthographic and unlit. The `-o` extension picks SVG or PNG; the two show the same drawing, and rerunning writes the same bytes. `render` writes that file and nothing else.

**Which way each view looks.**

| View | Looks | Image right | Image up | Near side |
|---|---|---|---|---|
| `--plan <z>` | down, along -z | +x | +y | above z |
| `--section x=<n>` | along +x | -y | +z | x below n |
| `--section y=<n>` | along +y | +x | +z | y below n |
| `--elevation +x=<n>` and the others | along the signed axis | your right, facing that way | +z | behind the line |

**What draws.**

- A brush the cut passes through fills, in a stable colour from the texture covering most of its face area, ties broken by name.
- A brush wholly beyond the cut draws as an outline. A brush on the near side, or with no solid, does not draw.
- A brush touching the cut only with a face lies on the side its solid occupies: a brush whose top face is exactly on a `--plan` cut is below it, so it outlines; one whose bottom face is on the cut is above it, so it does not draw.
- `--elevation` fills nothing: it outlines every brush with solid beyond the line.
- Classes the SDK's TrenchBroom game config draws see-through (fog, trigger and other volumes) outline instead of filling, as they look in the editor. A `map_region` outlines with its name; an unnamed one outlines alone.
- Every point entity in the window draws as a glyph, one colour per class, whatever its depth, so a plan cut at floor height still shows ceiling lights. A `map_note` draws as a note glyph.

**The window.** With an `in:` term, the window holds every region the `in:` terms name, whole, plus a margin, whatever else the selection holds: `class:light in:arrival_hall` shows the whole hall. Without one, it is the selection's bounds plus a margin, and the whole map when there is no selection. Everything the view draws inside the window is drawn. A selection that matches nothing exits 1.

**Marks.** `--marks` draws a short number on each selected object the view draws: a point entity, a brush entity or a world brush. Everything else in the window draws without text, for context, except region names. An object the view draws shows at least one pixel of the image.

- Regions, faces, groups, layers and `worldspawn` take no mark. A region's name is its label.
- A brush entity takes one mark when the selection holds it or any of its brushes.
- Numbers run from 1 in the order `find` prints the same terms, skipping selected objects the view does not draw.
- Marks on the same pixel share one label, their numbers joined by `/`, as `3/17`. In a plan, a light above another reads this way; `show` gives each one's height.
- Labels are not moved apart. In a dense cluster a higher-numbered label can hide a lower one, and two touching labels can read as one number: `16` beside `61` reads `161`. Where labels crowd, read each mark's place from its `box` under `--json`, or narrow the selection.
- `--marks` needs a selection, and draws at most 64 marks. A selection that would draw more exits 1, writes no image, and counts the objects by class, world brushes as `brush`; under `--json` the error's `counts` maps each class to its count. Narrow it with `class:`, `bounds:` or a smaller `in:`.

**The legend.** The output maps each number to its descriptor, lists the selected objects that drew no mark, and gives the colour of each class drawn as a glyph, since a glyph's colour is all the image shows of its class. `--json` also lists every object drawn, marked or not, in `find`'s order: its `descriptor`, how it is `drawn` (`filled`, `outlined`, `glyph` or `note`), its `box` in image pixels from the top-left corner as `[left, top, right, bottom]`, clipped to the image, and its `mark` when it has one. Under `--json` the selected objects that drew no mark are `unmarked`, and the key is `colours`. Text output prints the marks, the unmarked objects and the key, not the full list.

## A worked example

Find the lights in a region, draw the region with each light numbered, and read one light's colour:

```sh
postretro map find maps/e1m1.map class:light in:arrival_hall --json      # exit 0
postretro map render maps/e1m1.map class:light in:arrival_hall --plan 64 --marks -o hall.png --json   # exit 0
postretro map get maps/e1m1.map label:east_door_lamp _color              # exit 0
```

Look at `hall.png`: the whole hall, its lights numbered. The render's `objects` list gives each number's descriptor, which `show` and `get` take back, so "3 is the lamp by the east door" becomes a descriptor to query.

## Editing

An edit verb changes one map in place. Untouched objects stay byte for byte. A changed object prints as TrenchBroom prints it. Face numbers and `_tb_transformation` values the edit changed print in TrenchBroom's form: the shortest digits that read back to the same number, in exponent form below 1e-4 or from 1e16 up (`1e-05`), so a number reprinted this way is not corruption. An entity's `// brush N` comments renumber, and so do `// entity N` comments when the file's were TrenchBroom's exact `0..n` sequence; a remove or an add shifts them. The file is replaced atomically, and a read-only file is refused.

TrenchBroom does not reload a map changed on disk. Ask the author to save and close the map in TrenchBroom before you edit it, and to reopen it after: a save from the copy TrenchBroom still holds undoes your edit. While TrenchBroom runs, a write warns.

```sh
postretro map set maps/e1m1.map label:east_door_lamp light=300 _color='255 200 160' --dry-run   # exit 0
postretro map set maps/e1m1.map label:east_door_lamp light=300 _color='255 200 160'             # exit 0
postretro map set maps/e1m1.map class:light light=250                                          # exit 1
postretro map set maps/e1m1.map class:light in:arrival_hall --all 'light*=1.5' --json          # exit 0
postretro map unset maps/e1m1.map light@1024,512,304 _light_size                               # exit 0
postretro map set maps/e1m1.map name:door_east name=door_north                                 # exit 1
postretro map set maps/e1m1.map name:door_east name=door_north --with-refs                     # exit 0
postretro map add maps/e1m1.map light --origin 616,616,64 light=150 _falloff_range=128 label=booth_fill --into group#212   # exit 0
postretro map add maps/e1m1.map trigger_volume 'brush[300,0,0..364,64,64]' _tags=arena_start   # exit 0
postretro map move maps/e1m1.map label:east_door_lamp 32,0,0                                   # exit 0
postretro map move maps/e1m1.map group#300 0,64,0                                              # exit 0
postretro map remove maps/e1m1.map 'group#212/label:booth_fill' --resolve map_note@128,128,64  # exit 0
```

| Verb | What it does |
|---|---|
| `set <map> <terms…> <key>=<value>…` | Sets keys. `key*=n` and `key+=n` scale or add to a number, or to each number of a value such as `_color`. |
| `unset <map> <terms…> <key>` | Removes one key. |
| `add <map> <class> --origin x,y,z [<key>=<value>…]` | Adds a point entity. |
| `add <map> <class> <terms…> [<key>=<value>…]` | Adds a brush entity around the brushes the selection names; they leave their owner with their lines unchanged. |
| `remove <map> <terms…>` | Removes entities, brushes, notes, and groups with every member. `region:<name>` removes every entity of the region. |
| `move <map> <terms…> <x,y,z>` | Moves entities, brushes and groups by the vector, the last word, with texture lock. `region:<name>` moves every entity of the region. |

Every edit verb takes `--dry-run`, which prints the report and writes nothing, and `--json`. `--resolve <note>` removes that `map_note` in the same write, for a note the edit answers. It removes the note once, even when the run also removes or changes it, and a note inside a linked instance goes from every instance. Anything but a `map_note` refuses. A `--resolve` or `--into` that names nothing, or several objects, refuses along with the run's other refusals. `add` puts the new entity in the default layer, or `--into` a group or layer, after its last child. `classname`, `origin` (use `move`), `locked` and `_tb_*` keys refuse in `set` and `unset`. Worldspawn, layers and faces refuse in `remove` and `move`. A brush entity's last brush refuses in `remove`; `move` moves it. `region:<name>` in `remove` or `move` takes every entity of the region.

**Which objects.** The selection reads the map as it was before the edit. It must name one object, or any number with `--all`, each edited once. An object inside a selected group or brush entity goes with it, once. Address an object by its `name` or `label` where it has one. A `~N` descriptor follows file order: after any TrenchBroom save, and after a report that lists the object as `readdressed`, resolve it again with `find` before you use it.

**Keys.** Keys are checked against the engine's FGD. On a class it declares, an undeclared key refuses with close matches. Integer, float and color255 keys are checked for their plain form: an integer is digits with an optional leading minus, within 32 bits; a float is a finite number, as `1.5`, `-2` or `1e3`; a color255 is three integers 0 to 255. A value that is not of that form refuses. Other types are not checked. A value or class name that holds a double quote or a line break, or ends in a backslash, is a bad argument (exit status 2): the backslash would escape the closing quote. A value outside a choices list, or a key on a class the FGD does not declare, warns and is written. A relative assignment (`*=`, `+=`) on an entity without the key refuses, naming the FGD default; the tool never writes a default for you. In a key the FGD types as integer or colour, results round to whole numbers, and the report notes it. Assignments apply in order, each seeing the last.

**Texture lock.** `move` keeps each face's texture where it was in the world, as TrenchBroom does with texture lock on. A group moves its members at any depth, and its `_tb_transformation` composes the move.

**Linked groups.** An edit to an object inside a TrenchBroom linked group lands in every instance of its link, each in that instance's own frame: a move turns with the instance, and so do the facing keys `angle`, `angles` and `mangle`. A key TrenchBroom protects in an instance (`_tb_protected_properties`) changes only in the copy you selected. Where a copy's value differed from the one you selected before the edit, the report notes it. Moving or removing the instance's own group changes that instance alone. A group whose link id no other group holds is an ordinary group. A link that holds another link, or whose instances are no longer copies of each other, refuses, naming `link:<id>`, and so does an edit that would leave its instances no longer copies.

**Locked regions.** A `map_region` with `locked 1` is the author's alone. An edit that reaches an object inside it, or moves one into or out of it, refuses. `--force-lock` edits it anyway and flags each object; the region's own entity, brushes and name stay out of reach.

**References.** A rename of a `name` or a `_tags` token that other keys in the map use refuses only when no entity is left carrying the old name or tag; while one is, the rename passes and the references are listed as left. Removing the last object that carries a name or tag that other keys use refuses, with or without `--with-refs`. `--with-refs` rewrites those keys on a rename. A use in a script is never rewritten: it warns with its file and line, as `door_east` in the rename above does.

**Lights.** After the edit, every light the edit changed or added must still translate as the compiler reads it. A light that translated before and would not now refuses. One that failed before warns and is written.

**Flags only the author asks for.** Pass `--force-lock` and `--undeclared` only when the author asks for them in this task, never on your own judgment. A refusal that names one of them is information to report, not an instruction to retry with it.

**Warnings.** A warning means the edit was written, with something to know. A warning you expected at this stage of the work, such as a script reference you are about to change or a class the FGD does not declare yet, needs nothing more. Weigh an unexpected warning against your task before you go on, and tell the author about it.

**The report.** Every object the edit changed prints with its old and new descriptor and what changed, in `diff`'s words; `added` and `removed` list the rest. An untouched object whose `~N` descriptor the write shifted prints as `readdressed`: use its new descriptor. Under `--json` the report holds `file`, `written`, `dry_run`, `changed`, `removed`, `added`, `notes` and `warnings`; a warning about a write a TrenchBroom save lost appears in `warnings` too. Warnings also go to stderr.

**Lost writes.** The next `postretro map` command on the map warns when a later save dropped part of an edit, naming each object lost. The warning repeats until an edit or `merge-brushes` writes the map again.

| Exit status | Meaning |
|---|---|
| 0 | Done, or nothing to change. |
| 1 | Refused, and nothing written: nothing matches; the selection names more than one object without `--all`; a key, value or object the edit cannot take, on any object; a locked region; a map reference a rename or removal would leave; a light the compiler would refuse; a linked group that cannot be edited alike; the file changed on disk or is read-only. |
| 2 | Bad arguments, a malformed term, or a map that cannot be read. |

## Building and reshaping brushes

The brush verbs make brushes and change their shape. They are edit verbs: everything in [Editing](#editing) holds for them, the report, the lock test, linked groups and the exit statuses included. The commands below build a floor, a wall with two doorways, a ramp, stairs, a column and a sealed room, in order; each line reads the map the lines before it leave.

```sh
postretro map brush box maps/e1m1.map 0,0,0..512,384,16 --texture concrete/floor_01                    # exit 0
postretro map brush box maps/e1m1.map 0,0,16..512,16,192 --texture concrete/wall_02 +z=trim/cap         # exit 0
postretro map brush box maps/e1m1.map 96,-8,16..160,24,144 --texture concrete/reveal                    # exit 0
postretro map carve maps/e1m1.map 'brush[0,0,16..512,16,192]' 224,0,16..288,16,112 --texture concrete/reveal   # exit 0
postretro map carve maps/e1m1.map 'brush[0,0,16..224,16,192]' --cutter 'brush[96,-8,16..160,24,144]'    # exit 0
postretro map push maps/e1m1.map 'brush[288,0,16..512,16,192]:+z' 32                                    # exit 0
postretro map clip maps/e1m1.map 'brush[288,0,16..512,16,224]' x=400 --keep both                        # exit 0
postretro map brush ramp maps/e1m1.map 0,64,16..128,128,64 --rise +x --texture metal/plate              # exit 0
postretro map push maps/e1m1.map 'brush[0,64,16..128,128,64]:(-0.3511,0,0.9363)' --by 0,0,6             # exit 0
postretro map brush stairs maps/e1m1.map 0,256,16..128,320,80 --rise +x --steps 4 --texture concrete/step   # exit 0
postretro map brush cylinder maps/e1m1.map 384,192,16..448,256,192 --axis z --sides 8 --texture metal/column   # exit 0
postretro map brush convex maps/e1m1.map 256,64,16 320,64,16 320,128,16 256,128,16 256,64,48 256,128,48 --texture metal/plate   # exit 0
postretro map brush box maps/e1m1.map 600,600,48..632,632,56 --texture trim/cap --into group#212        # exit 0
postretro map brush room maps/e1m1.map 0,1536,0..512,1920,192 --wall 16 --texture concrete/wall_02      # exit 0
postretro map intersect maps/e1m1.map 'brush[0,0,0..512,384,16]' 0,0,0..256,384,16                      # exit 0
postretro map leaks maps/e1m1.map --from 256,1728,96                                                    # exit 0
```

| Verb | What it does |
|---|---|
| `brush box <map> x,y,z..x,y,z` | The box between two corners, given in either order. |
| `brush convex <map> x,y,z x,y,z x,y,z x,y,z…` | The convex hull of four or more points. A point inside the hull, or within one of its faces, is dropped and noted. |
| `brush ramp <map> <box> --rise <±x\|±y>` | A wedge: its floor the box's floor, its slope climbing toward `--rise` to the box's top. |
| `brush stairs <map> <box> --rise <±x\|±y> --steps <n>` | `--steps` boxes filling the box toward `--rise`, each from the box's floor to its tread, every rise and run equal. |
| `brush cylinder <map> <box> --sides <n> [--axis x\|y\|z]` | A prism along `--axis` (default z), its rim the polygon TrenchBroom draws in that box. |
| `brush room <map> <box> --wall <n>` | Six slabs `--wall` thick outside the box, sealing it. The room inside is the box typed. |
| `push <map> <face terms…> <distance>` | Moves each selected axial face along its outward normal; a negative distance moves it in. An oblique face needs `--by`. |
| `push <map> <face terms…> --by x,y,z` | Translates each selected face's plane by the vector. |
| `clip <map> <terms…> x=<n>` | Cuts each selected brush by a plane, `x=`, `y=` or `z=`, or three points. `--keep front`, `back` or `both` (the default) says what stays; front is the side the axis grows toward. |
| `carve <map> <terms…> <box>` | Takes a box out of each selected brush, or the brush `--cutter` names, which the run removes. |
| `intersect <map> <terms…> <box>` | Cuts each selected brush down to its overlap with a box, or with the brush `--cutter` names, which the run removes. |

**Exact numbers.** A typed coordinate is a plain decimal, read and computed exactly. Exponent form, or more digits than a map can state, is a bad argument (exit status 2). Every result is a closed convex solid, decided without a tolerance, and every face line written states three points that lie exactly on its plane. A brush you reshape must read, exactly, as a closed convex solid with a face on every plane; one that does not refuses and is named.

**The grid.** Every vertex a run makes or moves lies on `--grid` (default 1), or the run refuses and names the vertex. Vertices the run leaves where they were are not tested. Many oblique cuts put a vertex off grid 1; pass a finer grid, or `--grid none`, which skips the test.

**Textures.** The `brush` verbs need `--texture`. A word `+z=<name>`, or any signed axis, gives the faces with that normal another texture, as `+z=trim/cap` caps the wall. A face `clip`, `carve` or `intersect` exposes takes `--texture`; else the cutter brush's face on that plane; else the texture covering most of the brush's face area. A new face takes TrenchBroom's default alignment. For `brush`, it is in the format most of the map's faces use; for a face `clip`, `carve` or `intersect` exposes, in the format most of its own brush's faces use. A texture the map's textures folder lacks warns and is written.

**Placement.** A new brush goes after the last brush of worldspawn, or of the group, layer or brush entity `--into` names. The pieces a cut leaves stay in their entity, where the brush stood.

**Push.** A pushed face keeps its texture where it was in the world, as `move` keeps it. Every other face keeps its line byte for byte; a face the push leaves with no part of the brush is dropped and noted. On an oblique face, `push --by` translates the face's plane, and the brush's other faces trim it: the slope stays, and the texture does not slide along it. A push that reaches or passes the brush's opposite side refuses: use `remove`. A push that carries the pushed face past the brush's other faces, leaving it no part of the brush, refuses. That differs from another face the push leaves with no part of the brush, which is dropped and noted. Several faces of one brush push in selection order, each push reading what the last left. A face an earlier push in the run erased refuses.

**Where carve and intersect differ from TrenchBroom.** `carve` cuts the selection, not with it: TrenchBroom's subtract cuts other brushes with the selected one, but here the selected brushes are what gets cut. `intersect` refuses a brush its cutter misses, or only touches, rather than deleting it as TrenchBroom's intersection does: use `remove` for that. A cut acts on the selection only, never on whatever else the cutter crosses. A brush cutter is removed in the same run, from every linked instance it sits in: left in place, it would fill the hole a carve opens. One that cut nothing is removed too, and the run notes it. `carve` splits each brush by the cutter's axial planes first, x then y then z, low before high, so a doorway leaves two full-height jambs and a lintel.

**Linked groups.** A brush made `--into` a linked group, or a reshape inside one, lands in every instance that is an exact translation of the selected one, as the cap `--into group#212` lands in both booths. In each other instance, its new faces take the selected instance's alignment moved with texture lock, as `move` writes it, so TrenchBroom's sync finds the copies alike. An instance turned or mirrored against it refuses the run and names the link.

**The report.** A brush that stays one brush reports as changed. A brush split into several reports its source removed and each piece added, naming its `source`. A cutter brush reports as removed.

Run `leaks` after building, with `--from` inside each room you made, as the last command does for the room.

## Leaks

```sh
postretro map leaks <map> [--from x,y,z]… [--pointfile] [--prl-build <path>]
```

A leak is an opening from the void around the map into its rooms. The compiler drops every face the void reaches, so a room that leaks loses its walls. `leaks` asks the compiler whether the void reaches each point entity it keeps, and each `--from` point. `map_note` and `map_region` are not tested: the build drops them.

Run `leaks` after any edit to brushwork. Pass `--from x,y,z`, in map units, inside every room you made that holds no entity: a room no entity stands in can leak unseen.

`leaks` finds openings to the void, not faces the compiler dropped. A face dropped for another reason leaves the map sealed, and `leaks` exits 0.

**The report.** Each leak names its seed: the entity's descriptor, or the `--from` point. It gives the seed's `regions` and its `path`: the centres of the openings a shortest route from the seed to the void crosses, in map units, ending at the map's brush bounds. The hole is where the path crosses the map's outer brushes. A seed outside the map's brushes leaks with `outside` set and no path, and one in the void just inside their bounds, such as the notch of an L-shaped map, can leak with no path either. A seed inside a brush cannot be tested, and is listed under `skipped`.

**Point files.** `--pointfile` writes `<map>.pts` beside the map: the path of the first leak that has one, from its seed out. In TrenchBroom, File > Load Point File draws it as a line through the hole. With no path to write it writes nothing, and leaves a `.pts` file from an earlier run in place, saying so under `notes`. A point file that cannot be written is noted there too; the leaks still report.

**The compiler.** `leaks` runs `prl-build`: the one beside `postretro`, or the one `--prl-build` names. A build warns for each point entity that leaks. `--fail-on-leak` fails a build that leaks instead:

```sh
prl-build maps/e1m1.map --fail-on-leak
```

| Exit status | Meaning |
|---|---|
| 0 | No seed leaks. |
| 1 | A seed leaks. Refused: no seed could be tested (the map holds no point entity, or every seed lies in a brush; pass `--from`), or the compiler's probe of the void lands in a brush. |
| 2 | Bad arguments, a map that cannot be read, no `prl-build`, a map the compiler rejects (its message follows), a map saved while the compiler read it, or a report from a `prl-build` of another SDK. |

## When a command is missing

When you want a command the tool lacks, or work around one, record it in a friction report: copy `docs/map-friction-report.md` and fill it in. Give it to the author with your hand-off.
