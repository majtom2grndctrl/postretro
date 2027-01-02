# Reading and editing a map with `postretro map`

This guide is for agents and scripts that read and edit TrenchBroom `.map` files. `postretro map --agent-guide` prints it.

The commands write `postretro`. In an SDK bundle the tool is `bin/postretro` (`bin\postretro.exe` on Windows). The read verbs write no map: `render` writes only the image you name with `-o`, and `leaks --pointfile` only the map's `.pts` file. `accept` writes no map either: it ends the warning over a [lost write](#editing). The edit verbs (`set`, `unset`, `add`, `remove`, `move`, `rotate`, `mirror`, `clone`, the container verbs `group`, `layer`, `put`, `ungroup`, `unlink`, the prefab verbs `extract`, `place`, `protect`, `unprotect`, the brush verbs `brush`, `push`, `clip`, `carve`, `intersect`, and the face verbs `retexture`, `face set`, `face align`, `face copy`) change one map in place; `rename-texture` renames a texture across many maps, `update-prefabs` rebuilds prefab instances across many maps, `merge` joins two branches' versions of a map, and `new` writes an empty map. `apply` runs a file of edits on one map as one write; see [Several edits as one](#several-edits-as-one), and [A layout a script computes](#a-layout-a-script-computes) for a script that writes one. See also [Starting a map](#starting-a-map), [Editing](#editing), [Turning, mirroring and cloning](#turning-mirroring-and-cloning), [Groups and layers](#groups-and-layers), [Prefabs](#prefabs), [Building and reshaping brushes](#building-and-reshaping-brushes), [Retexturing and aligning faces](#retexturing-and-aligning-faces) and [Merging branches](#merging-branches). Run `check` last, before you hand a map back; see [Before you hand a map back](#before-you-hand-a-map-back).

No command needs a project. Every edit verb reads the project's `postretro.toml` when one lies above the map, for the project's own entity classes (**Keys**, under [Editing](#editing)) and the alignment a new face takes ([New-face alignment](#new-face-alignment)), and refuses when that file does not read. The read verbs do not read it, except `refs`, which searches the project's scripts, and `check`, which reads the project's entity classes. Both refuse a `postretro.toml` that does not read.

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
postretro map find maps/e1m1.map 'key:label=east_door_*'                 # exit 0
postretro map find maps/e1m1.map group:booth in:arrival_hall             # exit 0
postretro map find maps/e1m1.map members:booth class:light               # exit 0
postretro map show maps/e1m1.map label:east_door_lamp light@1024,512,304   # exit 0
postretro map measure maps/e1m1.map region:arrival_hall -- label:east_door_lamp   # exit 0
postretro map diff maps/e1m1.map scratch/e1m1-sketch.map                 # exit 0
postretro map render maps/e1m1.map class:light in:arrival_hall --plan 64 --marks -o hall.png   # exit 0
postretro map refs maps/e1m1.map door_east                               # exit 0
postretro map notes maps/e1m1.map --json                                 # exit 0
postretro map leaks maps/e1m1.map                                        # exit 0
postretro map leaks maps/e1m1.map --from 256,192,96 --json               # exit 0
postretro map leaks maps/e1m1.map --pointfile                            # exit 0
postretro map show maps/e1m1.map label:no_such_lamp                      # exit 1
postretro map show maps/e1m1.map group:booth class:light                 # exit 1
postretro map find maps/e1m1.map 'bounds:1,2'                            # exit 2
```

`postretro map changes <map> --since <rev>` works on a map inside a git work tree; see [What changed](#what-changed).

Every verb takes `--help`, which prints text help and exits 0, even beside `--json`. Every verb takes `--json` and then prints exactly one JSON object on stdout, the result or the failure, whatever the exit status.

| Exit status | Meaning |
|---|---|
| 0 | Done. `find` with no match is still 0, with an empty result. |
| 1 | `leaks` found a leak; see [Leaks](#leaks). `check` found an error; see [Before you hand a map back](#before-you-hand-a-map-back). Refused: `show`, `get`, a `measure` operand or a `render` selection matched nothing, held a descriptor that names nothing, or matched several objects where one is needed; `get` found the key missing (with `--all`, on any match); in any selection, a path step or group scope named several groups, or an `in:` named several regions, or a `not:` named something the map lacks; `render --marks` would draw more than 64 marks. A refusal over several objects lists them, except the mark ceiling, which counts them by class. |
| 2 | Bad arguments, a malformed term, or a file that cannot be read as a map. |

Messages go to stderr, each prefixed `postretro map:`. A name that matches nothing (a key, class, texture, region, label, name, group, layer or link) comes with close matches; a value holding `/` is also compared by its part after the last `/`, so `texture:wall` suggests `concrete/wall`. `find` and `textures` print close matches on stderr, or under `--json` in `suggestions`; a refusal adds them to its message. `show`, `get`, `measure` and `render` print there the note on a `not:` that leaves nothing out. `label:` takes no wildcard: a `label:` term holding `*` or `?` that no label equals matches nothing, and the message names the form that does match many, as `'key:label=hall_*'` for `label:hall_*`.

## Verbs

| Verb | What it does |
|---|---|
| `ls <map or dir>` | Each map summarized: counts, layers, groups, regions, notes, the state of each prefab instance, and a prefab's bounds and parameters. |
| `find <map or dir> <terms…>` | The objects the selection matches. |
| `show <map or dir> <terms…>` | One object in full: keys, bounds, volume, container, layer, link, regions. Descriptors that each name one object show them all; `--all` shows every match. |
| `get <map or dir> <terms…> <key>` | One key's value on one object, or on each that a descriptor of its own names; `--all` on every match. |
| `textures <map or dir> [<term>…]` | Each texture once, with its face count, over the whole map or the faces of the selected objects. |
| `stats <map or dir>` | Brush, face, per-class entity and reflection-volume counts; fog volumes against the engine's cap. |
| `measure <map> <terms…> [-- <terms…>]` | Bounds and summed brush volume; with a second selection, the distance between centres and the gap on each axis (negative is overlap). |
| `notes <map or dir>` | Each note's text, its regions, and the three nearest entities or world brushes. |
| `refs <map or dir> <name>` | Where a name is used: key values, the worldspawn `data_script` file, and the mod's scripts when a `postretro.toml` is above the map. |
| `diff <old.map> <new.map>` | What changed between two versions of a map. |
| `changes <map> [--since <rev>]` | The map against its version at a git revision, grouped by region. |
| `render <map> [terms…] <view> -o <file>` | An orthographic image of part of a map. |
| `leaks <map> [--from x,y,z]… [--pointfile]` | Each point entity, or `--from` point, the void outside the map reaches, with its path out. |
| `check <map or dir>` | What is wrong with a map, before you hand it back; see [Before you hand a map back](#before-you-hand-a-map-back). |
| `accept <map or dir>…` | What the last edit lost to a save or a revert; it then ends the warning. See **Lost writes**, under [Editing](#editing). |

A verb that takes a directory reads every `*.map` under it, skipping TrenchBroom's `autosave/` folders, in path order. Each result carries its `file`: the path you typed, then the rest in your system's separators. On Windows a directory typed with `/` therefore gives a path such as `maps/keep\hall.map`; it opens as it stands, but quote it in a shell and compare it as a path, not as text. `diff`, `changes`, `measure`, `render` and `leaks` read one map; a directory exits 2.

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

A selection is one or more terms, each one shell word. A descriptor names objects, and several descriptors select all they name. Every other term is a filter, and filters narrow: an object must match every one. So two `brush[…]` words select two brushes, and a `texture:` word beside them keeps those holding that texture. A descriptor that names nothing leaves nothing selected, whatever the others name, and the message names it. Descriptors that each name one object select several without `--all`; one that names several, such as a label two entities share, needs it.

| Term | Matches |
|---|---|
| any descriptor | the object it names; several descriptors, all they name |
| `class:<glob>` | entities of a matching class |
| `kind:<entity\|brush\|face\|group\|layer>` | objects of that kind (`entity` excludes `worldspawn`) |
| `key:<k>` · `key:<k>=<glob>` | entities holding the key, or a matching value |
| `texture:<glob>` | brushes holding a matching face; with `kind:face` or `normal:`, the faces themselves |
| `normal:<+x\|-x\|+y\|-y\|+z\|-z>` | faces whose outward normal is that axis; it needs no `kind:face`, and a sloped face matches none |
| `group:<name glob>` · `layer:<name glob>` | the matching groups or layers themselves |
| `link:<id>` | the groups on that link id, each instance once |
| `members:<name glob>` | what a matching group or layer holds, at any depth, nested groups included; inside a group scope, of groups only those within the scope count, not the scope or its ancestors |
| `in:<region name or descriptor>` | objects whose solid overlaps the region with positive volume; the value is read as a region name first, then as a descriptor |
| `bounds:x,y,z..x,y,z` | objects whose solid overlaps the box with positive volume; a point entity inside it or on its face. A flat box matches point entities only. |
| `<group descriptor>/<term>` | the term's objects inside that group |
| `not:<filter>` | everything but what the filter matches; write it beside a term that selects |

Globs take `*` (any run) and `?` (one character), case-sensitive, against the whole value. A descriptor takes no glob: `label:hall_1` names one exact label, and `'key:label=hall_*'` selects every label that starts `hall_`. A term's value may not be empty: `label:`, `name:`, `region:`, `in:` and the rest alone are malformed, exit 2. Faces are selected only by a face descriptor, `kind:face` or `normal:`.

**Groups and what they hold.** `group:booth` is the booth group, to clone, move or remove whole. `members:booth` is what stands in it, so `members:booth normal:+z` is every top face there. `/` follows a descriptor only, as in `'group#212/normal:+z'`. So `group:booth class:light` matches nothing, since a group is no light, and the message names `members:booth`; for `'group#212' class:light` it names `'group#212/class:light'`. Alone, `in:` and `bounds:` match no group or layer, so `remove in:hall` takes the members in the hall, never a group that reaches outside it. Beside `group:`, `layer:`, `link:`, `kind:group` or `kind:layer` they match one that holds a matching object: `group:booth in:arrival_hall` is every booth with something in the hall, one that reaches outside it included.

**Leaving out.** `not:` before any filter in the table, a scoped one such as `'not:group#212/class:light'` included, leaves out what it matches. To turn down the loose lights and spare those a prefab holds:

```sh
postretro map set maps/e1m1.map class:light 'not:members:prefab:*' --all 'light*=0.8' --dry-run   # exit 0
postretro map find maps/e1m1.map kind:entity not:in:arrival_hall                                  # exit 0
```

It tests only the objects the other terms select. So `group:room 'not:members:prefab:*'` still moves the instances the room holds, since they go with the room. A plain name the map lacks refuses, with close names: a mistyped `not:in:hal` would otherwise edit the hall you meant to spare. A wildcard that matches no name, or a `key:` value no object holds, leaves nothing out; the edit is written and a note says so. So does a filter that tests another kind of object than the selection takes: `not:group:booth` spares the group and not the lights in it, so write `not:members:booth`, and `class:` and `key:` test entities, not their brushes. `not:` takes no descriptor: for `label:lamp`, write `not:key:label=lamp`. `not:` terms alone select nothing and exit 2. A `not:` narrows what you select, not where an edit lands: an edit to one linked copy still reaches the copies a `not:` left out, as [Editing](#editing) says under **Linked groups**.

**Faces by direction.** A face selection by region or bounds takes every side of each brush in it. `normal:` keeps one: `in:arrival_hall normal:+z` is the top of each brush in the hall, and no side. Use it to `push` or `retexture` floors, or with `-z` ceilings, alone.

**Regions and notes.** A `map_region` names the space its brushes enclose; an object is in it when its solid overlaps a region brush with positive volume, so a point on a region's face counts. Regions may overlap and nest, and an object lists every region it is in. Worldspawn is never in a region. A group or layer is matched through its members, and only [beside one of five terms](#selecting), never beside its own descriptor. A region with `locked 1` is the author's alone: `show` and `ls` report it. A `map_note` carries text; `notes` lists it with its surroundings.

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
| `link` | A group now shares its link id with other groups than before. `from` and `to` are the two ids; `followed` and `follows` count the other groups that shared the old id and share the new one, so `follows: 0` means no other group follows it now. An id TrenchBroom only renewed does not report. |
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

## Starting a map

`new` writes an empty map for your project's TrenchBroom game. The commands below make a sealed room with a spawn, a light and a pillar. The next sections cover the verbs that build on it.

```sh
postretro map new maps/foundry.map                                                              # exit 0
postretro map brush room maps/foundry.map 0,0,0..512,512,192 --wall 16 --texture concrete/wall_03   # exit 0
postretro map brush box maps/foundry.map 128,128,0..160,160,192 --texture concrete/wall_03       # exit 0
postretro map add maps/foundry.map player_spawn --origin 64,64,24                               # exit 0
postretro map add maps/foundry.map light --origin 256,256,144 light=300 _falloff_range=512      # exit 0
postretro map new maps/foundry.map                                                              # exit 1
postretro map leaks maps/foundry.map                                                            # exit 0
postretro map check maps/foundry.map --json                                                     # exit 0
```

**The spawn.** The bottom of a `player_spawn`'s box is where the player's feet stand, 24 units below its origin. So on a floor at 0 its origin is at 24.

**The format.** A new map is in the Valve format, which keeps a texture in place on sloped and turned faces. `--format standard` writes the other one. The first `brush` in a map with no faces follows the map's format; later ones follow most of its faces.

**What refuses.** `new` never replaces a file, so the second `new` above refuses. It makes no folder: a missing one exits 2.

**Options.** Every verb reads an option as `--name value` or `--name=value`.

## Editing

An edit verb changes one map in place. Untouched objects stay byte for byte. A changed object prints as TrenchBroom prints it. Face numbers and `_tb_transformation` values the edit changed print in TrenchBroom's form: the shortest digits that read back to the same number, in exponent form below 1e-4 or from 1e16 up (`1e-05`), so a number reprinted this way is not corruption. An entity's `// brush N` comments renumber, and so do `// entity N` comments when the file's were TrenchBroom's exact `0..n` sequence; a remove, an add or a clone shifts them. The file is replaced atomically, and a read-only file is refused.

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
| `rotate <map> <terms…> <90\|180\|270> [--about x,y,z]` | Turns entities, brushes and groups about the vertical, counter-clockwise seen from above. |
| `mirror <map> <terms…> <x\|y\|z> [--about <n>]` | Flips entities, brushes and groups across the plane normal to that axis. |
| `clone <map> <terms…> --by x,y,z [--count <n>] [--linked]` | Copies entities, brushes and groups, each copy one step from the last. `--linked` makes copies of a group that follow it. |
| `group <map> [<terms…>] --name <name> [--into <group or layer>]` | Puts entities, brushes and groups in a new group. With no terms the group is empty. |
| `layer <map> --name <name>` | Makes an empty layer. |
| `put <map> <terms…> --into <group or layer>` | Moves entities, brushes and groups into another group or layer. |
| `ungroup <map> <terms…>` | Dissolves groups; what they held goes to the group or layer around them. |
| `unlink <map> <terms…>` | Gives each selected copy of a linked group a link of its own. |
| `extract <map> <group> --name n --pivot x,y,z` | Makes a prefab of a group. The group and its linked copies become instances of it where they stand. |
| `extract <map> <instance> --overwrite` | Saves an edited instance over its own prefab. |
| `extract <map> <instance> --adopt` | Makes the missing file of the prefab an instance is named for. |
| `place <map> <prefab> --at x,y,z [--rotate 90] [label.key=value…]` | Writes an instance of a prefab, its pivot at a point, with a value of its own for each parameter given. |
| `update-prefabs <prefab> <map or dir>…` | Rebuilds every outdated instance of a prefab, in place, in every map the paths reach. `--all` in place of the name takes every prefab. |
| `protect <map> <terms…> <key>` | Marks a key on an entity as each linked copy's own. In a prefab file the key becomes a parameter. |
| `unprotect <map> <terms…> <key>` | Takes that mark off. A linked copy takes the value a copy holds unprotected. |
| `merge <map>` | Finishes the merge git stopped over a map. [Merging branches](#merging-branches) covers it. |

[Turning, mirroring and cloning](#turning-mirroring-and-cloning) covers `rotate`, `mirror`, `clone` and `unlink`; [Groups and layers](#groups-and-layers) covers `group`, `layer`, `put` and `ungroup`; [Prefabs](#prefabs) covers `extract`, `place`, `update-prefabs`, `protect` and `unprotect`.

Every edit verb but `merge` takes `--dry-run`, which prints the report and writes nothing. Every one takes `--json`. `--resolve <note>` removes that `map_note` in the same write, for a note the edit answers. It removes the note once, even when the run also removes or changes it, and a note inside a linked instance goes from every instance. Anything but a `map_note` refuses. A `--resolve` or `--into` that names nothing, or several objects, refuses along with the run's other refusals. `add` puts the new entity in the default layer, or `--into` a group or layer, after its last child. `classname`, `origin` (use `move`), `locked` and `_tb_*` keys (use the container verbs) refuse in `set` and `unset`. Worldspawn, layers and faces refuse in `remove`, `move`, `rotate`, `mirror` and `clone`. A brush entity's last brush refuses in `remove`; `move` moves it. `region:<name>` in any of the five takes every entity of the region.

**Which objects.** The selection reads the map as it was before the edit. It must name one object, or any number with `--all` or by descriptors that each name one, each edited once. An object inside a selected group or brush entity goes with it, once. Address an object by its `name` or `label` where it has one. A `~N` descriptor follows file order: after any TrenchBroom save, and after a report that lists the object as `readdressed`, resolve it again with `find` before you use it.

**Keys.** The engine's FGD, `sdk/TrenchBroom/postretro.fgd` in the SDK, lists each class's keys, with what they mean and their defaults. Keys are checked against it and the FGDs the project lists under `definitions` in `postretro.toml`. A class declared in several takes its last declaration, the engine's coming first. A listed file, or a class in one, that the tool cannot read is left out with a warning that names the file and line. On a declared class, an undeclared key refuses with close matches. Integer, float and color255 keys are checked for their plain form: an integer is digits with an optional leading minus, within 32 bits; a float is a finite number, as `1.5`, `-2` or `1e3`; a color255 is three integers 0 to 255. A value that is not of that form refuses. Other types are not checked. A value or class name that holds a double quote or a line break, or ends in a backslash, is a bad argument (exit status 2): the backslash would escape the closing quote. A value outside a choices list, or a key on a class no FGD declares, warns and is written. A relative assignment (`*=`, `+=`) on an entity without the key refuses, naming the FGD default; the tool never writes a default for you. In a key the FGD types as integer or colour, results round to whole numbers, and the report notes it. Assignments apply in order, each seeing the last.

**Texture lock.** `move`, `rotate`, `mirror` and `clone` carry each face's texture with it, as TrenchBroom does with texture lock on. A group takes its members at any depth, and its `_tb_transformation` composes the motion. Texture lock wraps a face's offsets by its texture's size, found as `diff` finds it (see [Texture sizes](#what-changed)). A texture not found, or whose PNG cannot be read, warns, naming it, and its offsets wrap by 1.

**Linked groups.** An edit to an object inside a TrenchBroom linked group lands in every instance of its link, each in that instance's own frame: a move, turn or flip is carried into that frame, and so are the facing keys `angle`, `angles` and `mangle`. A key TrenchBroom protects in an instance (`_tb_protected_properties`) changes only in the copy you selected. Where a copy's value differed from the one you selected before the edit, the report notes it. A move, turn or flip gives each copy's faces the changed face carried into the copy's frame, and notes a copy whose alignment differed. Moving, turning, mirroring or removing the instance's own group changes that instance alone. A group whose link id no other group holds is an ordinary group. A linked group inside a linked group follows it when every copy of the outer one holds it once. Any other link inside a link refuses, and so does one whose instances are no longer copies of each other; the message names what to `unlink` (see [Turning, mirroring and cloning](#turning-mirroring-and-cloning)).

**Locked regions.** A `map_region` with `locked 1` is the author's alone. An edit that reaches an object inside it, or moves one into or out of it, refuses. `--force-lock` edits it anyway and flags each object; the region's own entity, brushes and name stay out of reach.

**References.** A name can repeat in a map, and a key that states one takes the closest match, as a build does: first in its own group, then outward, group by group. So two copies of a door group each keep to their own waypoints. A tag reaches everything that carries it, or under `target_scope` `group` only what is in the group of its switch or trigger. The tool looks up these: the mover a light rides, the waypoints of a path (`path`, then each `next`), the `teleport_destination` a `target` or `landmark` names, what a `target_tag`, `ghost_tags` or `member_tag` reaches, the node a `go_to_path_node` command names, and the `level_seam` that a `player_spawn`'s `checkpoint` or a `level_seam_prefetch`'s `seam` names.

- **A rename or a removal refuses** when a reference that reached the object no longer does: the message lists each such reference, and what it would find instead. A tag refuses only when nothing it reaches is left. In a recipe, an object that is new or takes the name in the same run stands in for the one that lost it: the recipe is written, and a note names each reference that now reaches the new one. Giving a second object a name refuses when a reference would then find two, or the wrong one. A reference that found nothing before, or several, refuses nothing.
- **`--with-refs`** rewrites the references that reached the renamed object, and no other: a rename in one copy leaves the other copies alone. In a recipe it follows what each reference reached in the map as read, whatever the order of the lines. Inside a linked group it writes only where every copy's reference changes alike, and otherwise refuses and names `unlink`. It does not help a removal.
- **A protected value refuses** in `place`, `set` and `unset` when it changes what a reference inside the same prefab instance reaches, beside what it reaches with the prefab's own value. A door given the tag `door_east` alone no longer answers the switch beside it that says `door`. The message names the reference and the ways out: `door door_east`, the old tag kept beside the new one; or the switch's `target_tag` protected in the prefab too, and both keys given. An `ai_attack_pool` shares its tag and its members with no other, so there only the second way is named. Where the switch's key is protected already, a value for the door alone is written, and a warning names the key to give as well. An instance of an older version of its prefab, or of a prefab that cannot be used, is held to what its references reached before the edit; a value that `update-prefabs` will put right is written, and a warning names that update.
- **Any other edit is written**, and a note names each reference it turned to another target, what that was before and is now, and how to turn it back. A name the build would then find twice, a scoped tag that then reaches nothing, or a path that then goes round in a loop is a warning, since the build refuses it. `put`, `group`, `ungroup`, `add` and `clone` can all do this; `move` cannot.

A key of the project's own classes counts where its definition types it `target_destination`, or where no FGD declares the key: it reaches whatever has the `name` or tag, anywhere in the map. A use in a script is never rewritten: it warns with its file and line once nothing in the map carries the name, as `door_east` in the rename above does.

**Lights.** After the edit, every light the edit changed or added must still translate as the compiler reads it. A light that translated before and would not now refuses. One that failed before warns and is written.

A dynamic light rides a moving door or lift: the one named `kinematic_mover` directly in its own group, or the closest one its `carrier` key names, looking outward from the light's group. So an edit can send a hall's lamps along with a door that joins the hall's group. A note then names the lights, what they rode before and ride now, and how to undo it: a group of its own for the mover and what should ride it.

**Flags only the author asks for.** Pass `--force-lock` and `--undeclared` only when the author asks for them in this task, never on your own judgment. A refusal that names one of them is information to report, not an instruction to retry with it.

**Warnings.** A warning means the edit was written, with something to know. A warning you expected at this stage of the work, such as a script reference you are about to change or a class no FGD declares yet, needs nothing more. Weigh an unexpected warning against your task before you go on, and tell the author about it.

**The report.** Every object the edit changed prints with its old and new descriptor and what changed, in `diff`'s words; `added` and `removed` list the rest. An untouched object whose `~N` descriptor the write shifted prints as `readdressed`: use its new descriptor. Under `--json` the report holds `file`, `written`, `dry_run`, `changed`, `removed`, `added`, `new_faces`, `notes` and `warnings`, and the face verbs add their counts (see [Retexturing and aligning faces](#retexturing-and-aligning-faces)); a warning about a write a TrenchBroom save lost appears in `warnings` too. Warnings also go to stderr.

**Lost writes.** The next `postretro map` command on the map warns when a later save dropped part of an edit, naming each object lost. The warning repeats until an edit or `merge-brushes` writes the map again, or until you `accept` the loss:

```sh
postretro map accept maps/e1m1.map   # exit 0
```

`accept` prints what was lost and drops the record of that write, so the next command is silent. Run it after a revert you meant, such as a `git checkout` of the map. Do not run it over a loss you cannot explain: redo the edit if it is still wanted, or ask the author. Where nothing is lost it keeps the record, and a later revert still warns. If the map keeps changing while `accept` runs, it keeps the record too and exits 1: run it again. When the warning names a prefab's file, give `accept` that file.

| Exit status | Meaning |
|---|---|
| 0 | Done, or nothing to change. |
| 1 | Refused, and nothing written: nothing matches; the selection names more than one object without `--all`, other than by descriptors that each name one; a descriptor names nothing, or a `not:` names something the map lacks; a key, value or object the edit cannot take, on any object; a locked region; a map reference that a rename or removal would take from what it reached; a light the compiler would refuse; a linked group that cannot be edited alike; a vertex taken off the grid; a copy that exactly duplicates another object; the file changed on disk or is read-only; a `postretro.toml` above the map that does not read. |
| 2 | Bad arguments, a malformed term, or a map that cannot be read. |

## Turning, mirroring and cloning

`rotate`, `mirror` and `clone` are edit verbs: everything in [Editing](#editing) holds for them, except that they take no `--with-refs`. The commands below hang a row of lamps, dim it, add a copy of the booth, turn and mirror that copy, then turn a trigger, in order; each line reads the map the lines before it leave.

```sh
postretro map clone maps/e1m1.map label:east_door_lamp --by 128,0,0 --count 7                   # exit 0
postretro map clone maps/e1m1.map light@96,64,96 --by 128,0,0 --count 7                         # exit 1
postretro map set maps/e1m1.map 'label:east_door_*' --all 'light*=0.8'                          # exit 1
postretro map set maps/e1m1.map 'key:label=east_door_*' --all 'light*=0.8'                      # exit 0
postretro map clone maps/e1m1.map 'group#212' --by 0,256,0 --json                               # exit 0
postretro map rotate maps/e1m1.map 'group#301' 90                                               # exit 0
postretro map mirror maps/e1m1.map 'group#301' x --about 704                                    # exit 0
postretro map rotate maps/e1m1.map 'trigger_volume[300,0,0..364,64,64]' 90 --about 300.5,64,0   # exit 1
postretro map rotate maps/e1m1.map 'trigger_volume[300,0,0..364,64,64]' 90 --about 300,64,0     # exit 0
```

**Clone a row.** One `clone` with `--count` writes the whole row: copy 1 stands one step of `--by` from the source, copy 2 two steps. Do not run `clone` once per copy. Every copy holds the source's `label`, so `label:east_door_lamp` no longer names the source alone, and the source takes its geometric form, `light@96,64,96` here; the report lists it as `readdressed`. Select the row with `label:east_door_lamp` and `--all`, or several labels at once with `'key:label=east_door_*'`; the third command refuses and names that form. Give a lamp a `label` of its own with `set` when you will address it again.

**Clone, then rotate.** No option turns a copy. Clone the object, take the copy's descriptor from the report, and rotate that. Under `--json` it is the `new` of the entry in `added` whose `source` is the object you cloned:

```json
{"kind": "group", "old": null, "new": "group#301", "source": "group#212"}
```

Text output prints the same entry as `added: 'group#301'`, with its `source` below. A copied group's members and brushes are listed as `added` too, with no `source`; a brush you selected yourself has one, even where its entity was copied with it. `--dry-run` gives a copied group the `_tb_id` the run writes, so its descriptor is the same in both.

**The pivot.** `rotate 90` takes +x to +y, the way an entity's `angle` grows. The whole selection turns about one pivot, or flips across one plane. `--about` sets it: a point for `rotate`, a coordinate on the axis for `mirror`. Without `--about` it is where TrenchBroom puts it, and the report names it in a note:

| Verb | Default |
|---|---|
| `rotate` | The centre of the selection's bounds, snapped to `--grid`. A point entity selected alone turns about its own origin. |
| `mirror` | The plane through the centre of the selection's bounds, snapped to half of `--grid`, or to `--grid` itself at 0.125 or finer. |

With `--grid none`, `rotate` takes the centre unsnapped, and `mirror` snaps to 0.125. A point entity counts by its box in the FGD, or by 8 units each way when it has none. `mirror` and `rotate` carry that box, so an entity whose box is not centred on its origin, such as a `player_spawn` mirrored across z, keeps its box, not its origin, at the mirrored place.

**The grid.** A brush vertex on `--grid` (default 1) that the motion takes off it refuses, naming the vertex and where it would land. A vertex already off the grid may stay off it, so a cylinder still turns. A default pivot never takes a vertex off the grid; an `--about` or a `--by` can, as the pivot at 300.5 does above. `--grid none` skips the test. Inside a linked group only the instance you selected is tested. `move` has no grid test, and an entity's origin is never tested.

**The map's edge.** The tool reads no solid past 524288 on any axis, so `rotate`, `mirror` and `clone` refuse a result there, unless the object stood past it already; `clone` names the first copy that would pass it. One `clone` makes at most 100000 copies of its selection.

**Facing.** An entity's `angle`, `angles` or `mangle` turns and flips with it, and so do those of a group's members at any depth. An `angle` of 87.3 turned by 90 is 177.3, where TrenchBroom rounds what it turns to a whole degree. An entity gains no facing key its class does not declare. A brush entity's turns only when all of its brushes go. A class whose facing rule is unknown, such as one no FGD declares, refuses and is named; so does a value that is not finite.

**What a copy holds.** A copy goes into the group, layer or worldspawn that holds its source, with every key of the source; a point entity's `origin` takes the step. A cloned brush of a brush entity brings a copy of its entity, holding the brushes you selected from it. Each copied group gets the ids TrenchBroom's Duplicate gives it: a new `_tb_id`, and a new link id when no other group shares its link, so the copy does not follow its source, and the report says so. With `--linked` it keeps the source's link id (see **Linked groups**, below). A `label` two entities now hold warns. A `name` two hold warns only where a reference would then find both (see **References**, under [Editing](#editing)): what a copied group names inside itself stays inside each copy. A copied `map_region` with a name joins the region of that name, so `in:<name>` covers both places; `set` its `name` to part them. A `map_note` that `--resolve` removes in the same run is not copied.

**Duplicates.** A copy that exactly duplicates another object refuses and names both: same kind and class, same keys, same place, and for a brush the same textures drawn alike. TrenchBroom's own `_tb_*` keys do not count; a group's name does. So the second command above, the first one run again, writes nothing, and `--by 0,0,0` refuses. A copy that lands on the origin of an entity with other keys is written, and that entity is reported as `readdressed`.

**Linked groups.** `clone group:lamp --by 0,128,0 --linked` makes a copy that follows its source, as TrenchBroom's Create Linked Duplicate does: an edit in one lands in all. A group inside follows its counterpart in every copy, so a linked room with linked furniture stays one thing to edit. `--linked` copies whole groups only. It refuses a group that holds one linked to another, and names the `unlink` that clears the way. Inside a linked instance leave it out: `clone` adds one copy to every instance, and those follow each other.

`unlink` gives each selected copy a link of its own, so the next edit in it lands there alone. What it holds stays as it is, and the copies left out still follow each other. Where an edit refuses over a link, the message names what to `unlink`. A link inside the copy that reaches past it is cut at the copy's edge, and the report names it. Each `unlink` lets go of something the author linked, so say in your report which copies you parted.

Turning or mirroring a whole linked instance changes that instance alone. A copy of a whole linked instance is one more instance of its link, as `group#301` is of `group#212`: an edit in one lands in both. A member of an instance turns, flips or clones in every instance, the pivot, plane or step carried into each one's frame; `clone` reports a copy in each, each with its own `source`. A copy that would put one linked group inside another refuses, naming the group to `unlink`. Cloning a whole linked instance together with a member of another instance, by a step that means the same in both frames, refuses as an exact duplicate: the member's copy and the copied instance's own member would stand in one place. Clone them in two runs, with different steps.

**Locked regions.** Without `--force-lock`, `rotate` and `mirror` refuse an object in a locked region, and one the motion takes into it. `clone` tests only where the copies land, so the source may stand in a locked region. A copy of a locked `map_region`, alone or inside a group, refuses whatever the flags, `--force-lock` included. To repeat a locked room, the author makes it a linked group in TrenchBroom.

## Groups and layers

`group`, `layer`, `put` and `ungroup` change what holds an object, never where it stands. They are edit verbs: everything in [Editing](#editing) holds for them, except that they take no `--with-refs`, and `layer` takes no selection and no `--all`. The commands below group the row of lamps, move the group to a new layer, fill a group made empty, meet a refusal, and dissolve the first group again, in order; each line reads the map the lines before it leave.

```sh
postretro map group maps/e1m1.map 'key:label=east_door_*' --all --name door_lamps              # exit 0
postretro map layer maps/e1m1.map --name lighting                                               # exit 0
postretro map put maps/e1m1.map group:door_lamps --into layer:lighting                          # exit 0
postretro map group maps/e1m1.map --name sconce                                                 # exit 0
postretro map brush box maps/e1m1.map 1500,500,0..1532,532,32 --texture trim/cap --into group:sconce   # exit 0
postretro map put maps/e1m1.map 'group#212/label:lamp' --into layer:lighting                    # exit 1
postretro map ungroup maps/e1m1.map group:door_lamps                                            # exit 0
```

**Where things go.** A new group stands in the group or layer that holds its first object, the first in the file, or in `--into`. An empty one stands in the default layer or in `--into`; fill it with `brush` or `add --into`. A new layer goes last in TrenchBroom's list; fill it with `put`. `put --into layer#default` takes objects out of every group and layer. Each object goes after the last thing its new container holds. One already there stays as it is, and the report notes it. The keys are the ones TrenchBroom writes, and a new group or layer takes the next free `_tb_id`.

**What goes along.** One brush of a brush entity takes the whole entity, and the report says so. A group that `group` or `put` leaves with nothing in it is removed, as TrenchBroom removes it, and the report says that too. `ungroup` leaves the groups inside as groups, unless you select them as well.

**Linked groups.** A whole linked copy goes into a group or layer and stays linked. An object inside a copy refuses, as the `put` above does, and so does an `--into` that is a copy or is inside one: the other copies would no longer match. The message names the copy to `unlink` first, if that one copy should differ. `ungroup` dissolves the copy you name and leaves the others linked. A link inside that copy that reaches past it is cut, so that the copies left still take edits, and the report names each link cut.

**Locked regions.** `group`, `put` and `ungroup` refuse an object in a locked region without `--force-lock`. A locked region's own entities and brushes refuse either way.

## Prefabs

A prefab is a group kept in a file of its own, to place in any map of the mod. Make one of a fixture that several maps share, or whose copies differ in a value or two. For copies in one map that always stay alike, `clone --linked` is enough.

- **The prefab** is a map file, `prefabs/<name>.prefab.map`, in the folder that holds `maps/`. `extract` makes that folder and the file. Its origin is the pivot. Read and edit it as you do any map; only `place` and `extract` refuse to work in it.
- **An instance** is a group named `prefab:<name>@<version>` that holds a copy of all the prefab holds, so a map builds without the file. The tool writes that name: do not change it. The version is computed from the prefab's content, so a saved change makes a new version by itself. A group your project's own tool named `prefab:<name>`, with any version or none, counts as an instance too: see [A project's own instances](#a-projects-own-instances).
- **A parameter** is a key the prefab protects. Each instance keeps its own value for it, whatever changes in the prefab.

The commands below make a prefab of a lamp, hang a second one, change the prefab in its file, then change it again from an instance, in order; each line reads the files the lines before it leave.

```sh
postretro map brush box maps/foundry.map 0,240,96..16,272,128 --texture trim/cap                 # exit 0
postretro map add maps/foundry.map light --origin 24,256,112 label=bulb light=300 _falloff_range=256   # exit 0
postretro map group maps/foundry.map 'brush[0,240,96..16,272,128]' label:bulb --name wall_lamp   # exit 0
postretro map protect maps/foundry.map label:bulb light                                          # exit 0
postretro map extract maps/foundry.map group:wall_lamp --name wall_lamp --pivot 0,256,112        # exit 0
postretro map ls prefabs/                                                                        # exit 0
postretro map place maps/foundry.map wall_lamp --at 512,256,112 --rotate 180 bulb.light=450      # exit 0
postretro map place maps/foundry.map wall_lamp --at 512,256,112 --rotate 180                     # exit 1
postretro map set maps/foundry.map 'group#2/label:bulb' light=500                                # exit 0
postretro map set prefabs/wall_lamp.prefab.map label:bulb _color='255 200 160'                   # exit 0
postretro map check maps/foundry.map                                                             # exit 0
postretro map update-prefabs wall_lamp maps/                                                     # exit 0
postretro map set maps/foundry.map 'group#1/label:bulb' _falloff_range=384                       # exit 0
postretro map extract maps/foundry.map 'group#1' --overwrite                                     # exit 0
postretro map update-prefabs wall_lamp maps/                                                     # exit 0
```

**Make one.** Group the parts, give each entity that needs a parameter a `label`, `protect` the key, then `extract`. Take as `--pivot` the point where the thing meets its wall or floor. The group, and every copy on its link, becomes an instance where it stands. Scripts then find it by the prefab's name, as `getMapGroups("wall_lamp")`; `extract` warns of each script line that asks for the group's old name.

**Place it.** Run `ls prefabs/` first. It gives each prefab's bounds from the pivot, and its parameters with the prefab's values, in the form `place` takes:

```text
  bounds: 0,-16,-16..24,16,16
  parameters: bulb.light=300
```

This lamp reaches 24 units along +x, so `--rotate 180` hangs it on a wall that faces -x. `place` reports the group it added, here `group#2`. To change a parameter later, `set` it there. A key that is no parameter refuses in `place`, and the message names the `protect` that makes it one. So does a second instance at the same pivot and turn. A tag or a name as a parameter needs care, as the door below shows.

**Put textures in place first.** Add each texture's file, at its final size, before you place prefabs. Versions count on the sizes. So a file added, resized or lost later can make instances read as `edited`, at once or at the prefab's next change.

**Change it.** Edit the prefab's file, or edit one instance and save it back with `extract --overwrite`. Then run `update-prefabs` over every map: it rebuilds the other instances where they stand, and each keeps its own values. An edit inside an instance is in no prefab until you save it, and a warning says so. Moving, turning, mirroring or cloning a whole instance is no such edit, and neither is a new value for a parameter.

`update-prefabs` exits 0 even when it leaves an instance alone. Read its report: it lists every instance with its state and, for each left alone, the reason and the command that gets past it.

**Under `--json`.** Each entry of `files` in the report of `update-prefabs` holds `instances`, one for each instance or linked set of them: `copies`, their descriptors; `prefab`; `state`, as it was before the run; `done`, one of `none`, `renamed`, `rebuilt`, `gone` (what holds it was rebuilt without it) and `left`; `reasons` and `notes`. `done: "left"` marks one it left alone, and `reasons` says why. In `ls`, a group that is an instance holds `instance`, with its `prefab`, its `state` and its link's `link_state`; a prefab file holds `prefab`, with `name`, `bounds` and `parameters`. `extract` adds `prefab`, with the `file`, `version` and `written` of the prefab.

**States.** `ls` gives the state of each instance, and `check` warns of each that is not current.

| State | Meaning | What to do |
|---|---|---|
| `current` | It holds what the prefab holds. | Nothing. |
| `outdated` | The prefab changed after the instance was made. | `update-prefabs <name> <maps>`. |
| `edited` | Something inside the instance changed, or it was renamed, scaled or sheared, or its place is lost: its `_tb_transformation` is gone or no longer true. | If the edit is yours, the message names the command that saves it, and the one that drops it. If not, ask the author which they want. |
| `no usable prefab` | The file is missing, does not read, holds what no prefab may, or is in the other map format. The map still builds. | Get a missing file back from git; where git has none, `extract <map> <instance> --adopt` makes it from an instance. For the rest, the message says what is wrong and who can mend it. |

**When to ask the author.** An edit you did not make may be their work. Ask before you run either of these on it: `extract --overwrite`, which gives the edit to every instance in every map at its next update, or `update-prefabs --overwrite`, which drops every edit to that prefab's instances in the maps you name. To keep an edit for one instance alone, `extract` it with a new `--name`. Where a message says that only the author can do something, stop there and tell them.

**Several alike.** Each `place` gives an instance a link of its own, so an edit in one stays in it, and one that cannot be updated holds back no other. Copies made with `clone --linked` follow each other at once, and share one state: an edit in one makes them all `edited`. Either way `update-prefabs` reaches them all.

**In a linked room.** Place an instance first, `put` it in the room's group, then `clone --linked` the room; `put` moves nothing into a room that already has linked copies. An edit or an update inside then lands in every room alike, except that a parameter changes only in the copy you select. An instance in a linked room prints as `group[…]`. `find maps/ 'group:prefab:wall_lamp@*'` lists every instance of the lamp.

**What a prefab cannot hold.** An instance of another prefab, a locked region, or a parameter on an entity with no `label` of its own in the prefab. It brings no script: each level's own script does its work. A prefab and its map are in one format, Valve or Standard. Make a name that a map must hold once a parameter, such as a `level_seam`'s `name` or an `ai_attack_pool`'s `_tags`, and give each instance its own.

**A door and its switch.** This recipe makes a sliding door, its two waypoints and a switch that opens it. Every gate can hold the same names and tags: a name is looked up in its own group first, and `target_scope=group` keeps the switch to the door in its own gate. The door's `_tags` is protected, so each gate can carry a tag for a script to find. `start_on_spawn=0` keeps the door shut until the switch starts it: left out, the door opens when the level loads. The brushes stand where they are drawn while the door is at its first waypoint, and move as far as the waypoints lie apart. So a new part on the door shifts nothing:

```text
# scratch/gate.recipe
group --name gate
leaf = brush box 0,0,0..64,16,96 --texture trim/cap
add kinematic_mover @leaf label=door _tags=door path=shut start_on_spawn=0 --into group:gate
add kinematic_waypoint --origin 32,8,48 name=shut next=open --into group:gate
add kinematic_waypoint --origin 32,8,144 name=open --into group:gate
button = brush box 80,0,32..96,16,64 --texture trim/cap
add switch @button target_tag=door target_scope=group --into group:gate
protect label:door _tags
```

```sh
postretro map new maps/gate.map                                                                  # exit 0
postretro map apply maps/gate.map scratch/gate.recipe                                            # exit 0
postretro map extract maps/gate.map group:gate --name gate --pivot 32,8,0                        # exit 0
postretro map place maps/gate.map gate --at 512,8,0 door._tags=door_east                         # exit 1
postretro map place maps/gate.map gate --at 512,8,0 'door._tags=door door_east'                  # exit 0
```

The first `place` refuses: the switch says `door`, and nothing in the new gate would answer. The second keeps the old tag beside the new one, so the switch still opens its own door and a script finds `door_east`. [References](#editing) gives the other way out.

**In TrenchBroom.** The author opens `prefabs/wall_lamp.prefab.map` as any map, changes it round its origin and saves it. Then you run `update-prefabs`, with the maps closed there, and the author reopens them. They may move an instance or turn it to any angle, and it still updates, though in a Standard map one off the quarter turns can read as `edited`. TrenchBroom rounds the facings in an instance it turns to whole degrees. That is no edit, unless the prefab then changes the same facing; the next update puts the fraction back. `extract` takes only an instance on a quarter turn.

**In a recipe.** `place`, `protect` and `unprotect` work as lines. `extract` and `update-prefabs` write other files too, so run them alone. [Several edits as one](#several-edits-as-one) covers the rest.

```text
# scratch/bay.recipe
lamp = place wall_lamp --at 256,0,112 --rotate 90 bulb.light=200
row = clone @lamp --linked --by 96,0,0
set @lamp/label:bulb light=250
```

```sh
postretro map apply maps/foundry.map scratch/bay.recipe   # exit 0
postretro map check maps/foundry.map                      # exit 0
```

### A project's own instances

A project may have copied groups between maps by a script of its own, and named them `prefab:<name>@<number>` or `prefab:<name>`. Every command takes those for instances, and `check` warns that they have no prefab file. To adopt them:

1. **Give each look a name of its own.** A prefab holds one look. Where `gate` is steel in one map and wood in another, change whatever wrote the names, so that they read `prefab:gate_steel` and `prefab:gate_wood`. Change each script that asks for the old name too: `getMapGroups("gate")` finds neither.
2. **Pick one instance of each name to make the prefab from,** and mark in it what differs between the instances. Give each entity that differs a `label` of its own in the group, then `protect` each key that does, such as a door's `name`. A key you leave out is no parameter, and an instance with another value for it reads as `edited`.
3. **`extract --adopt` that instance.** It writes the prefab's file, with the pivot where the instance has it, so no other instance shifts. The report says how far the pivot lies from what the instance holds. For a group made in TrenchBroom it is the map's origin, which can be far off. It also names each key that the map's other instances differ in and the new prefab does not protect. `protect` those in the prefab's file before the next step.
4. **Run `update-prefabs` over every map.** Each instance stays where it stands and keeps its own value for every parameter, whether or not it protects the key itself.

In the example a script has put two gates in one map, each door with a name of its own. This recipe stands in for it:

```text
# scratch/own_gates.recipe
group --name prefab:gate_steel@1
leaf = brush box 0,0,0..64,16,96 --texture trim/cap
add kinematic_mover @leaf name=west_door path=shut start_on_spawn=0 --into group#1
add kinematic_waypoint --origin 32,8,48 name=shut next=open --into group#1
add kinematic_waypoint --origin 32,8,144 name=open --into group#1
east = clone group#1 --by 0,512,0
set @east/class:kinematic_mover name=east_door
```

```sh
postretro map new maps/keep.map                                                  # exit 0
postretro map apply maps/keep.map scratch/own_gates.recipe                       # exit 0
postretro map check maps/keep.map                                                # exit 0
postretro map set maps/keep.map 'group#1/class:kinematic_mover' label=leaf       # exit 0
postretro map protect maps/keep.map 'group#1/class:kinematic_mover' name         # exit 0
postretro map extract maps/keep.map 'group#1' --adopt                            # exit 0
postretro map update-prefabs gate_steel maps/                                    # exit 0
```

The east door had no label and protected nothing. It now has both, and is still `east_door`.

**What `update-prefabs` leaves alone.** Before the first update, an instance of yours reads as `outdated` where only labels, protection and the values of parameters set it apart from the prefab: it updates. Otherwise it is left, and the report gives the reason and the way on:

- **It reads as `edited`.** It has another texture, a brush more or less, or another value for a key that is no parameter. If it is another look, `extract` it with a `--name` of its own. If the value is its own, `protect` that key in the prefab's file: the report names the keys and the commands. `update-prefabs --overwrite` rebuilds it as the prefab is, still with its own parameters.
- **Its place is not its own.** An instance stands where its `_tb_transformation` says, and one without that key stands at the map's origin. A copy that a script moved and did not give that key reads as `edited` too, and no flag updates it. The report names the `place` that puts a sound one there, with its values, and the `remove` that takes this one away. It names each value that `place` cannot give. Where what the copy holds does not tell its place, you fill in `<x,y,z>`. A copy near the map's origin that also changed in shape is not known for a moved one: the report says that a rebuild puts it at the origin, and `--overwrite` does so.
- **It is in doubt.** An entity with no label is matched to the prefab's by its class and place, or by its keys. Where that does not tell two of them apart and their values differ, the report lists both and names the `set … label=` that settles it. `--overwrite` does not get past this.

The report names every value an update drops. Read those lines before you go on.

**The number after `@`.** An update puts the tool's own version there, such as `@a49c5fef8`, in place of yours. A script of yours that reads the number breaks: let it read the name up to the `@`. Adopting rewrites every instance, so first [merge](#merging-branches) any branch that edits them.

## Building and reshaping brushes

The brush verbs make brushes and change their shape. They are edit verbs: everything in [Editing](#editing) holds for them, the report, the lock test, linked groups and the exit statuses included. The commands below build a floor, a wall with two doorways, a ramp, stairs, a column, a cap and a niche on the booth, and a sealed room, in order; each line reads the map the lines before it leave.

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
postretro map carve maps/e1m1.map 'group#212/brush[600,600,16..632,632,48]' 608,600,16..624,616,40      # exit 0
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

**Textures.** The `brush` verbs need `--texture`. A word `+z=<name>`, or any signed axis, gives the faces with that normal another texture, as `+z=trim/cap` caps the wall. A face `clip`, `carve` or `intersect` exposes takes `--texture`; else the cutter brush's face on that plane; else the texture covering most of the brush's face area. A new face takes the scale the map already uses for its texture, else the project's defaults; see [New-face alignment](#new-face-alignment). For `brush`, it is in the format most of the map's faces use, or, in a map with no face, the format its `// Format:` line states, else the one worldspawn's `mapversion` does, else Valve 220; for a face `clip`, `carve` or `intersect` exposes, in the format most of its own brush's faces use. A texture the map's textures folder lacks warns and is written.

**Placement.** A new brush goes after the last brush of worldspawn, or of the group, layer or brush entity `--into` names. The pieces a cut leaves stay in their entity, where the brush stood.

**Push.** A pushed face keeps its texture where it was in the world, as `move` keeps it. Every other face keeps its line byte for byte; a face the push leaves with no part of the brush is dropped and noted. On an oblique face, `push --by` translates the face's plane, and the brush's other faces trim it: the slope stays, and the texture does not slide along it. To push only the tops of a room's brushes, select them by [direction](#selecting), as `in:arrival_hall normal:+z`. A push that reaches or passes the brush's opposite side refuses: use `remove`. A push that carries the pushed face past the brush's other faces, leaving it no part of the brush, refuses. That differs from another face the push leaves with no part of the brush, which is dropped and noted. Several faces of one brush push in selection order, each push reading what the last left. A face an earlier push in the run erased refuses.

**Where carve and intersect differ from TrenchBroom.** `carve` cuts the selection, not with it: TrenchBroom's subtract cuts other brushes with the selected one, but here the selected brushes are what gets cut. `intersect` refuses a brush its cutter misses, or only touches, rather than deleting it as TrenchBroom's intersection does: use `remove` for that. A cut acts on the selection only, never on whatever else the cutter crosses. A brush cutter is removed in the same run, from every linked instance it sits in: left in place, it would fill the hole a carve opens. One that cut nothing is removed too, and the run notes it. `carve` splits each brush by the cutter's axial planes first, x then y then z, low before high, so a doorway leaves two full-height jambs and a lintel.

**Linked groups.** A brush made `--into` a linked group, or a reshape inside one, lands in every instance, turned and mirrored ones included, carried into each one's frame. So the cap `--into group#212` and the niche carved there land in all three booths, `group#301` turned and mirrored as it is, where the niche faces -x. In each other instance, its new faces take the selected instance's alignment carried with texture lock, as `move` writes it, so TrenchBroom's sync finds the copies alike. A new vertex must lie on `--grid` in every instance. An instance at an angle other than a quarter turn or an axis mirror, or one whose place is off by a fraction no exact motion carries, refuses the run and names the copy to `unlink`: exact geometry does not carry there. `move`, `rotate`, `mirror`, `clone` and the face verbs do land in such an instance.

**The report.** A brush that stays one brush reports as changed. A brush split into several reports its source removed and each piece added, naming its `source`. A cutter brush reports as removed.

Run `leaks` after building, with `--from` inside each room you made, as the last command does for the room.

**Invisible walls.** A `blocking_volume` stops players and enemies, and lets shots and sight through. Build a brush where the wall stands, then tie it with `add`. These commands close the floor's open +y edge to players:

```sh
postretro map brush box maps/e1m1.map 0,384,16..256,400,512 --texture trim/cap                          # exit 0
postretro map add maps/e1m1.map blocking_volume 'brush[0,384,16..256,400,512]' blocks=players           # exit 0
```

`blocks` takes `players` or `npcs`; leave it out to stop both. Any other value warns here and fails the build. The texture means nothing, though the verb needs one. Run the brush to the ceiling, or well above the highest a player can jump, and keep it clear of mover paths, spawns and enemies. It seals nothing: `leaks` finds a gap that only a volume closes. See "Invisible Walls: Blocking Volumes" in `docs/level_design.md`.

## New-face alignment

A face a `brush` verb makes, a face `clip`, `carve` or `intersect` exposes, and a face `face align reset` realigns take this alignment, field by field:

| Field | Taken from |
|---|---|
| `scale` | The scale most of the map's faces with the same texture hold, names compared case aside and scales by value, counted in the map as it was before the edit. A texture the map does not hold yet, or a tie, takes the project's. |
| `offset`, `rotation` | The project's. |
| a field neither row above sets | TrenchBroom's built-in: offset `0 0`, rotation 0, scale `1 1`. |

So a map's art direction holds per texture: where walls are kept at `2 2` and metal trim at `1 1`, a new wall takes `2 2` and new trim `1 1`. TrenchBroom gives a new face its game config's defaults alone; the map rule is this tool's own.

The project's defaults are in the `postretro.toml` found by walking up from the map's folder, under `[trenchbroom.face_defaults]`:

```toml
[trenchbroom.face_defaults]
scale = [2, 2]
offset = [0, 0]
rotation = 0
```

`postretro trenchbroom install` writes the same values into TrenchBroom's game config, so a brush drawn in TrenchBroom and one a command makes start alike. No `postretro map` command reads TrenchBroom's own settings folder, so a command writes the same bytes on every machine. Every edit verb reads the file before it plans. A `postretro.toml` the manifest reader refuses, such as one with an unknown key or a scale of 0, stops the edit, exit 1, with the reader's message. A value a new face would take that TrenchBroom draws or holds otherwise also stops the edit, exit 1, naming the file and the key: a scale within 0.001 of 0, which TrenchBroom draws as 1, a rotation so far below 0 that TrenchBroom never brings it into [0, 360), or a number past the largest TrenchBroom holds. A value no new face takes stops nothing. With no `postretro.toml` above the map, every field the map rule does not set takes the built-in.

The report names where each field came from, one entry per texture, under `new faces:` in text and `new_faces` under `--json`. Each field gives its `value` and `source`: `map`, with `faces`, the faces holding that scale, `of` the faces of that texture; `project`, with the `file` read; or `built-in`.

## Retexturing and aligning faces

The face verbs change a face's texture name and alignment. They are edit verbs: everything in [Editing](#editing) holds for them. `rename-texture` edits many maps; see [Renaming across maps](#renaming-across-maps). The commands below go on from the map the brush commands leave. They swap a wall texture, rename a texture across the maps, then realign, copy and check faces, in order; each line reads the map the lines before it leave.

```sh
postretro map textures maps/e1m1.map                                                                        # exit 0
postretro map retexture maps/e1m1.map kind:face 'texture:concrete/wall_*' --all concrete/wall_03 --dry-run   # exit 0
postretro map retexture maps/e1m1.map kind:face 'texture:concrete/wall_*' --all concrete/wall_03             # exit 0
postretro map rename-texture metal/plate metal/plate_02 maps/ scratch/                                      # exit 0
postretro map face set maps/e1m1.map 'brush[400,0,16..512,16,224]:-y' scale=2,2 offset+=16,0                # exit 0
postretro map face align maps/e1m1.map 'brush[600,600,48..632,632,56]' fit 2,1                              # exit 0
postretro map show maps/e1m1.map 'brush[800,664,48..832,696,56]:+z'                                         # exit 0
postretro map face copy maps/e1m1.map 'brush[0,0,0..256,384,16]:+z' 'brush[-16,64,16..128,128,70]:(-0.3511,0,0.9363)' --wrap rotation   # exit 0
postretro map face align maps/e1m1.map 'brush[400,0,16..512,16,224]:-y' reset                               # exit 0
```

| Verb | What it does |
|---|---|
| `retexture <map> <terms…> <texture>` | Sets the texture name on every selected face. |
| `rename-texture <old> <new> <map or dir>…` | Renames a texture on every face of every map the paths reach, and keeps prefab instances in step. |
| `face set <map> <terms…> <field>=<value>…` | Sets `offset`, `scale` or `rotation`. `+=` and `*=` add to or scale what the face holds. |
| `face align <map> <terms…> reset` | Gives each face the alignment a new face of its texture takes. |
| `face align <map> <terms…> fit [u,v]` | Scales each face so its texture repeats u times across it on one axis and v on the other (default `1,1`). |
| `face copy <map> <source face> <terms…> [--wrap projection\|rotation]` | Gives each face the source face's texture and alignment, wrapped across the edge their planes share; `projection` is the default. |

**Which faces.** A face descriptor selects a face, and `kind:face` or `normal:`, with other terms, selects faces. A brush, brush entity, group or layer stands for every face it holds, and each face changes once however many selected objects reach it. So `kind:face 'texture:concrete/wall_*'` selects only the faces named `concrete/wall_*`, while `'texture:concrete/wall_*'` alone selects every face of each brush holding one, the wall's `trim/cap` top included. Select a texture swap with `kind:face`. `region:<name>` refuses in the face verbs: use `in:<name>`, which takes what lies in the region and never the region's own brushes. A selection that reaches no face, such as a point entity alone, refuses.

**Retexturing.** `retexture` changes only the name: the rest of the face line, its alignment included, keeps its text. Run it with `--dry-run` first. The report counts the faces it would change by their old name, so a selection that caught more than you meant shows before anything is written. A name the map's textures folder lacks warns, with close matches, and is written as typed. A retexture can open a leak. A texture `materials.toml` declares `translucent`, or one whose alpha has holes and which it does not declare `opaque`, makes the whole brush see-through, and a see-through brush seals nothing. Run [`leaks`](#leaks) after one. A name a face line cannot hold, an empty one, one with a double quote, a line break or a trailing backslash, or one holding whitespace other than spaces and tabs, is a bad argument (exit status 2).

**Setting fields.** `face set` takes `offset=u,v`, `scale=u,v` and `rotation=<degrees>`; one number sets both axes of an offset or scale. `+=` and `*=` add to or scale what the face holds, in order, each seeing the last. A typed scale within 0.001 of 0, or a `*=` factor of 0, is a bad argument (exit status 2): TrenchBroom draws such a scale as 1. An edit that leaves a scale there refuses, exit status 1. On a Valve 220 face a rotation turns the texture axes with it, as TrenchBroom's rotate does, and by a multiple of 90 exactly, so that the face still merges with its like; on a Standard face it sets the field. An edit that sets the rotation writes it as at least 0 and under 360; one that does not leaves it as held. `face align reset` is the exception: it writes the new-face rule's rotation as it stands.

**Reset and fit.** `face align reset` gives each face the alignment a new face of its texture takes (see [New-face alignment](#new-face-alignment)), with its axes from the face's normal on a Valve 220 face. `fit u,v` sets the scale so the texture repeats u times along its u axis and v times along its v axis, keeping the scale's sign; no other field changes. `fit` needs the texture's size: a texture not found, or whose PNG cannot be read, refuses, naming it. A count of 0 is a bad argument; a fit that needs a scale within 0.001 of 0 refuses. The last command above puts the wall face `face set` changed back to the scale most of the map's `concrete/wall_03` faces hold.

**Copying a face.** `face copy` gives each selected face the source face's texture name, offset, scale and rotation, as TrenchBroom's Alt-click writes them. The source is one shell word that selects exactly one face; one that selects none, or several, refuses, naming the count. On a Valve 220 face the texture wraps across the edge the two faces' planes share:

- By projection, the default (`--wrap projection`): the source's texture axes are projected onto the face, so the texture looks laid on from the source's side, the world-aligned look a run of walls or floors wants. The texture lines up with the source at one point: the face's centre projected onto the shared edge. A face that leans no more than 45 degrees from the texture's plane, as a ramp from its floor, keeps the axes, and the texture runs on along the whole edge. A face that leans more turns them a quarter, and away from that point the texture can part along the edge.
- `--wrap rotation`, as Alt-Shift-click does: the source's texture turns about the shared edge onto the face, so it runs on along the whole edge at any angle. Use it when the texture must continue across that edge, as trim folding over a corner or a floor running up a steep slope.

A Standard face takes the source's fields as they are. Copying from a neighbouring face is how to align a sloped face: the tool has no command that sets a face's texture axes directly.

**Checking alignment.** You cannot see a texture, so check a realignment with `show` on the face, as the commands above check the cap after `fit 2,1`. Under `alignment`, per texture axis:

| Field | Meaning |
|---|---|
| `texture` | `found`, `missing` or `unreadable`, by the rule `diff` uses (see [Texture sizes](#what-changed)). |
| `png`, `size` | The texture file and its size in texels. |
| `scale` | The scale as TrenchBroom draws it: one held within 0.001 of 0 reads as 1. |
| `texels_per_unit` | Texels per map unit along the texture axis: 1 over the scale, times the axis's length on a Valve 220 face whose axis is not unit length. |
| `repeats` | How many times the texture spans the face. |

A missing or unreadable texture gives no size, texels or repeats, and a brush that is not a closed solid gives no repeats. A number too large to print, such as a scale past the largest a map's float holds, reads `null`.

**Linked groups.** A face edit inside a linked instance lands in every instance, turned and mirrored ones included, carried by texture lock as TrenchBroom's sync leaves it: the `fit` above on the cap in `group#212` also fits its copy in `group#300`, which `show` then reads. A copy that drew its texture differently, or held other surface flags, takes the carried face whole, and the report notes it. A Valve 220 `rotation` that differs by itself draws the same, so it is not noted. A link whose instances are no longer copies of each other refuses, naming what to `unlink`. A selected face in another instance of the `face copy` source's link stands for its copy in the source's instance, as in TrenchBroom.

**Offsets.** A carried or copied face's offsets wrap by its texture's size. A texture not found, or whose PNG cannot be read, warns, naming it, and its offsets wrap by 1.

**The report.** `retexture` counts the faces changed by their old name; `face set` and `face align` count the faces realigned and how many took each field, `axes`, `offset`, `rotation` or `scale`; `face copy` counts them the same way, with `texture`, and names the source and the wrap, `projection` or `rotation`. Under `--json` these are `retextured`, `realigned` and `copied`. `face align reset` also names each field's source under `new_faces`.

### Renaming across maps

`rename-texture <old> <new> <map or dir>…` renames in every map the paths name and every `.map` under each directory, recursively, skipping TrenchBroom's `autosave/` folders. A map two paths reach, through a link or a second spelling of a folder, is read and written once; two hard links to one map are two maps, each written on its own. It matches `<old>` case aside, as TrenchBroom and the compiler read names, and writes `<new>` as typed. Only the name changes, though that can open a leak (see Retexturing). Inside a linked group it renames each instance in place, since it carries nothing.

A prefab and its instances rename together. Name the `prefabs/` folder, or the prefab's file, beside the maps:

```sh
postretro map rename-texture <old> <new> maps/ prefabs/
```

| Instance | After the rename |
|---|---|
| Current or outdated | Stays so, once the new texture has its file. The version in its name changes to go with it, and a note counts the names changed. |
| Edited | Stays edited. `extract --overwrite` still saves it if it did before. |
| Moved or turned, where `<new>` is of another size | May read as outdated, if its offsets had wrapped by the old size. `update-prefabs` rebuilds it. |

A run that would rename inside an instance while the prefab's file keeps `<old>` refuses and prints the run with that file added: the next `update-prefabs` would undo the rename. To change the texture of one instance alone, use `retexture`. You can also rename the prefabs in one run and the maps in the next. Then one thing is lost: if the prefab held `<new>` already, an edited instance can no longer be saved over it. The same holds where two different renames ran over the prefabs before either ran over the maps, since only one is undone at a time. One run over both folders for each rename avoids both. Put the new texture's file in place before the rename, since versions count on its size. A run that finds none takes the old texture's size and warns: until a file of that size is there, an instance may read as `edited`, so put it in place before `check` or `update-prefabs`.

Every map is planned before any is written, and a refusal in any map writes nothing in any: a renamed face in a locked region, a map the run changes that is read-only or changed on disk, or a `postretro.toml` above a map that does not read. A map with no face to rename and no instance's name to change is never written. Then each changed map is replaced on its own, prefab files first. A write that fails partway stops the run, exit 1, and the report names the maps written. The same run again finishes it; `update-prefabs` does so for the instances. A run in which no face holds `<old>` refuses, with close matches. It takes `--dry-run`, `--force-lock` and `--json`; `<old>` equal to `<new>`, `--resolve`, or a `<new>` a face line cannot hold (see Retexturing), is a bad argument. A `<new>` not under a map's textures folder warns once per textures folder, with close matches, and is written as typed.

Under `--json` it prints one object: `old`, `new`, `dry_run`, `warnings`, and a `files` list with each map's `file`, `written`, `renamed` counts, `notes` and `warnings`. A run that refuses or stops adds `error`, with `kind`, `message` and its own `files`, every map the message names, where a one-map verb's error sits beside one `file`. `kind` is `refused` (exit 1) for a refusal, a run that matches no face, and a write that failed partway, as a failed write is in every edit verb; each map's `written` then says which maps were written. A map that cannot be read (`input`, exit 2), or a `postretro.toml` above one that does not read (`refused`), stops the run where the walk reaches it: nothing is written, and the top-level `files` lists the maps read before it. A bad argument, a `<new>` a face line cannot hold, or paths that reach no map stop the run before any map is read; it prints the `file` and `error` object every verb prints.

## Several edits as one

`apply` runs a recipe: a text file of edit commands, one a line, on one map. Use it when edits depend on each other. A line can work on what an earlier line made, and a refusal on any line writes nothing.

```text
# scratch/lamps.recipe
lamp = group --name wall_lamp
plate = brush box 1600,500,0..1608,532,32 --texture trim/cap --into @lamp
add light --origin 1604,516,48 light=300 _falloff_range=256 --into @lamp
push @plate:+x 8
row = clone @lamp --linked --by 64,0,0 --count 3
set @lamp/class:light light=250
```

```sh
postretro map apply maps/e1m1.map scratch/lamps.recipe --dry-run   # exit 0
postretro map apply maps/e1m1.map scratch/lamps.recipe --json      # exit 0
```

**A line** is the command without `postretro map` and without the map path. Words are split and quoted as a shell splits them, and a word that starts with `#` opens a comment. A recipe has no variables, loops or line continuations: write those in whatever makes the recipe, as [A layout a script computes](#a-layout-a-script-computes) shows. An unquoted `;`, `&`, `|`, `<`, `>` or parenthesis is malformed, and so is a `$` or backtick outside single quotes; put such text in single quotes. A malformed line exits 2 before any line runs.

**Each line reads the map the line before it left**, so the file ends as the same commands run one at a time would leave it. A descriptor on a line names an object as the lines above left it: after `push` or `move`, the new one.

**Names.** `<name> = <verb> …` binds what the line adds, and `@<name>` selects all of it on a later line, with no `--all`. A line that adds a group binds the group, not its members: `@lamp/<term>` reaches those. A brush a later line cuts gives way to its pieces, and a removed object leaves the name.

| Word | Selects |
|---|---|
| `@lamp` | Everything the name holds. |
| `@lamp/<term>` | The term's objects inside the one group the name holds. |
| `@plate:+z` | That face of each brush the name holds. |

A name binds once. One bound to a line that adds nothing refuses, and so does one that holds nothing any more. Write `@lamp`, never `$lamp`: a shell that writes the recipe expands `$lamp` to nothing, and `remove $lamp class:light --all` would then remove every light in the map.

**What waits for the last line.** References, protected values and lights are tested once, on the finished map, each reference against what it reached in the map before the recipe, or once a line gave it something to reach. A line may rename a door and a later one repair the trigger that names it, give a placed door a tag of its own and a later one give it to the switch, or add a light and a later one complete it. Locks, linked groups, `--grid` and every other test hold line by line.

**Options.** `--dry-run` and `--json` go on `apply`; a line that carries either is malformed. Every other option belongs to its line, so `--force-lock` or `--with-refs` covers that line alone. `new`, `merge-brushes`, `rename-texture`, `extract`, `update-prefabs`, `merge` and the read verbs refuse in a recipe: run them alone.

**The report** compares the map before the first line with the map after the last, so an object one line adds and another removes is not in it. A line's own note, warning or face count starts with its number. Under `--json`, `names` gives the descriptors each name holds at the end, `face_edits` the face verbs' counts by `line`, and a failure's `error` the `line` it stopped on. A refusal names objects as the lines above it left them, though nothing was written. A refusal by one of those three tests is about the whole recipe, so its `error` has no `line`: each problem starts with the line behind it, and names objects as the map on disk holds them.

## A layout a script computes

Paving, tiles, a fence: where each piece goes follows from the size of the space. A recipe has no loops, so let a script write it. This section paves a region, and paves it again when the region is resized. The script needs Python 3 and nothing else. Run every command here from the folder that holds `maps/` and `textures/`, or from any other with the path to the map in full, and give textures of your own.

Make the space, here a room with a flat region on its floor, and an empty group for the slabs. The group is yours to place: add `--into` to put it in a layer or another group.

```sh
postretro map new maps/yard.map                                                                    # exit 0
postretro map brush room maps/yard.map 0,0,0..768,512,192 --wall 16 --texture concrete/wall_03     # exit 0
postretro map brush box maps/yard.map 256,64,0..512,256,4 --texture concrete/wall_03               # exit 0
postretro map add maps/yard.map map_region 'brush[256,64,0..512,256,4]' name=yard                  # exit 0
postretro map group maps/yard.map --name paving                                                    # exit 0
postretro map find maps/yard.map in:yard 'not:members:paving'                                      # exit 0
```

The last command lists what stands in the way of the slabs: here, nothing. The script lists it too, and does not lay round it.

**The recipe.** For this region the script writes this one. The first run leaves out the first line, which refuses while the group is empty.

```text
remove members:paving --all
row1 = brush box 260,104,0..308,152,4 --texture concrete/floor_01 --into group:paving
clone @row1 --by 52,0,0 --count 3
row2 = brush box 286,156,0..334,204,4 --texture concrete/floor_01 --into group:paving
clone @row2 --by 52,0,0 --count 3
row3 = brush box 260,208,0..308,256,4 --texture concrete/floor_01 --into group:paving
clone @row3 --by 52,0,0 --count 3
face set members:paving scale=1 offset=0 --all
```

- **One named group holds the layout, and nothing else.** Each run empties it and fills it again. Use `remove members:paving`, not `remove group:paving`: the group then keeps its id, its layer and its place in the file, and a run with nothing resized changes no byte.
- **The last line sets the slabs' texture scale and offset.** Without it a new slab takes the scale most of the map's faces give its texture, and a copy carries the texture of the slab it came from. A rescale of that texture elsewhere, or a region widened at its low side, would then shift the texture on every slab.
- **Slabs are counted from the map's origin,** not from the region's corner, so the old ones stay put when the region is resized.
- **Every other row starts half a step along.** For a plain grid, leave `shift` out of `layout`.
- **Only whole slabs are laid,** so a strip narrower than one can stay bare at each edge of the region.
- **`clone --count` keeps it short.** A thousand slabs run much faster as rows than as a `brush box` each.
- **A second texture needs its choice by place.** Take it from `x // STEP` and `y // STEP`, not from a count along the row, or a resize swaps the textures of the slabs that stand.

**The script.** Save it as `scratch/pave.py`, in a folder `scratch` beside `maps`. `REGION`, `GROUP`, `TEXTURE` and the sizes are yours to change, and `layout` is the part to rewrite for another pattern. Give the group a name without spaces.

```python
# scratch/pave.py
import json, math, os, shutil, subprocess, sys
from pathlib import Path

TOOL = os.environ.get("POSTRETRO", "postretro")
REGION, GROUP, TEXTURE = "yard", "paving", "concrete/floor_01"
SLAB, GAP = 48, 4
STEP = SLAB + GAP


def places(low, high, shift=0):
    """Where whole slabs start between two ends, counted from the map's origin."""
    first = math.ceil((low - shift) / STEP) * STEP + shift
    return range(first, math.floor(high) - SLAB + 1, STEP)


def layout(low, high, kept):
    """The recipe lines that fill the group, for a region from low to high.
    The place of a slab in `kept` stays free, and parts its row in two."""
    rows = []
    for y in places(low[1], high[1]):
        end = None
        # Every other row starts half a step along.
        for x in places(low[0], high[0], shift=STEP // 2 * (y // STEP % 2)):
            box = f"{x},{y},{low[2]}..{x + SLAB},{y + SLAB},{high[2]}"
            if f"brush[{box}]" in kept:
                continue
            if x == end:
                rows[-1][1] += 1
            else:
                rows.append([box, 0])
            end = x + STEP
    lines = []
    for number, (box, more) in enumerate(rows, 1):
        lines += [f"row{number} = brush box {box} --texture {TEXTURE} --into group:{GROUP}"]
        if more:
            lines += [f"clone @row{number} --by {STEP},0,0 --count {more}"]
    return lines


def stop(why):
    sys.exit(
        f"stopped: {why}; the map is unchanged\n"
        "What to do: see 'A layout a script computes' in `postretro map --agent-guide`"
    )


def ask(verb, *words):
    """What `postretro map <verb>` answers. A refusal ends the script."""
    command = [TOOL, "map", verb, *words, "--json"]
    try:
        answer = json.loads(subprocess.run(command, capture_output=True).stdout)
    except (OSError, ValueError):
        sys.exit(f"cannot run {TOOL}: set POSTRETRO to the full path of bin/postretro")
    if "error" in answer:
        sys.exit(f"{verb}: {answer['error']['message']}")
    return answer


def stop_over_edits(map_file, last):
    """Run the last recipe on a copy. It changes nothing unless the group was edited."""
    copy = map_file.with_suffix(f".{GROUP}-check.map")  # beside the map, for its textures
    shutil.copyfile(map_file, copy)
    try:
        ask("apply", copy, last)
        found = ask("diff", copy, map_file)
        if found["changed"] or found["removed"] or found["added"]:
            subprocess.run([TOOL, "map", "diff", copy, map_file])
            stop(f"group {GROUP} was edited, as listed")
    finally:
        copy.unlink()


map_file = Path(sys.argv[1])
last = map_file.with_suffix(f".{GROUP}.recipe")
region = ask("measure", map_file, f"region:{REGION}")["a"]["bounds"]
filled = ask("find", map_file, f"members:{GROUP}")["objects"]
if filled and not last.exists():
    stop(f"group {GROUP} is not empty, and {last} is missing")
if last.exists() and not filled:
    stop(f"{last} is there, and group {GROUP} is gone or empty")
if filled:
    stop_over_edits(map_file, last)
others = ask("find", map_file, f"in:{REGION}", f"not:members:{GROUP}")["objects"]
others = {found["descriptor"] for found in others}
lines = layout(region["min"], region["max"], kept=others)
if not lines:
    stop(f"region {REGION} has no room for a whole slab")

empty = f"remove members:{GROUP} --all\n"
fill = "\n".join(lines) + f"\nface set members:{GROUP} scale=1 offset=0 --all\n"
new = last.with_suffix(".new")
new.write_text(empty + fill if filled else fill, encoding="utf-8")
for warning in ask("apply", map_file, new)["warnings"]:
    print(warning)
# Only a recipe that was applied becomes the last one.
new.write_text(empty + fill, encoding="utf-8")
new.replace(last)
print(f"{GROUP}: {len(ask('find', map_file, f'members:{GROUP}')['objects'])} laid")
for other in sorted(others):
    print(f"also in region {REGION}, not laid round unless it is a slab in its place: {other}")
```

It calls `postretro`. Where that is not on your PATH, set the environment variable `POSTRETRO` to the full path of `bin/postretro` in the bundle. On Windows the interpreter may be named `python`.

```sh
python3 scratch/pave.py maps/yard.map
postretro map push maps/yard.map 'brush[256,64,0..512,256,4]:-x' 64                                # exit 0
python3 scratch/pave.py maps/yard.map
```

The first run lays 12 slabs. The `push` widens the region by 64, and the second run adds a slab at the low end of each row and leaves the others where they were. A run that is done prints what the tool warns of, the number of slabs, and what else stands in the region.

**Over an author's edit it stops.** A new run would drop what someone changed inside the group. So the script keeps the recipe it last applied, as `maps/yard.paving.recipe`; commit it with the map. Before it writes, it runs that recipe on a copy of the map, and the copy comes out the same unless the group was edited. An edit to other objects does not stop it. Two changes outside the group do, since the recipe then lays other slabs than the map holds. After a `rename-texture` of the slabs' texture, put the new name in the script and in the recipe file. After a change to `rotation` under `[trenchbroom.face_defaults]` in `postretro.toml`, lay the slabs anew, as in the table's first row. When the script stops, the map is unchanged:

| It says | What to do |
|---|---|
| `group paving was edited` | It lists the edit, from the script's layout to the map. To drop the edit, empty the group with `remove <map> members:paving --all`, delete the recipe file and run the script again. To keep it, first move what you keep out of the group: `put <map> <descriptor> --into layer#default`. Then do those same three things: a slab in its own place stays yours, and the script leaves that place free from then on. Anything else you keep, a slab you moved among them, the script lists and lays over: have `layout` leave those places free. |
| `group paving is not empty, and … is missing` | Get the recipe file back from git, or, if nothing in the group is an edit to keep, empty the group. |
| `… is there, and group paving is gone or empty` | Someone renamed, ungrouped or deleted the group. Find its slabs first: a new run would lay a second set over them. With the slabs gone, make the group again if it is missing, delete the recipe file and run the script. |
| either of the first two, though what the group holds is the script's own layout | The last run was killed after it wrote the map and before it kept its recipe, which is still in `maps/yard.paving.new`. Rename that file to `maps/yard.paving.recipe`. If it does not start with `remove members:paving --all`, put that line first. |
| `region yard has no room for a whole slab` | Widen the region, or make `SLAB` smaller. To have no slabs there, empty the group and delete the recipe file. |
| a refusal, such as `apply: …` | The tool would not run a command, and the message says why. A new recipe it refused stays in `maps/yard.paving.new`, for you to read. |

An edit may be the author's work, so ask before you drop one.

**The space.** `measure` gives a region's outer box, so an L-shaped one is paved as the whole rectangle: use a region for each arm, each with a group of its own. To resize a region, `push` the brush that `show <map> region:yard` names under `brushes`. A region does not follow the walls round it: to make a room longer, `push` its floor, its ceiling and two walls, `move` the end wall, and `push` the region by as much. A locked region refuses the slabs. Where its floor or top is not at a whole unit, add `--grid none` to the `brush box` and `clone` lines.

## Skies

A face shows a sky when its texture's `materials.toml` table names one. There
is no sky entity and no `worldspawn` key. To give a level a sky:

1. Read `materials.toml` for the textures with a `sky` key, and `skies.ts` or
   `skies.luau` at the mod root for the skies it lists. If the mod has neither,
   write them first: see [Skies](skies.md).
2. Retexture the faces that should show sky, with `retexture` and a face
   selector (`kind:face`). A sky face is solid and seals the level, like any
   wall.
3. Do not put a sky texture and a see-through one on the same brush. It seals
   nothing on either side. Split the brush.
4. Keep sky faces off movers: they draw the texture's PNG instead.
5. The sun comes in by sky faces: a `light_sun` with `_shadow_type sdf` does
   not. Other lights treat a sky face as a wall, so a room under open sky still
   needs its own lights.
6. A sky is measured from the centre of the faces that wear it. Keep them round
   the space that sees them.

To move a sky's controls, set `data_script` on `worldspawn` to a level script
that imports them, and add a `switch` or `trigger_volume` whose `on_fire` names
a reaction it defines. `map check` does not read scripts or skies. Run
`prl-build`, which names each sky in its Build Summary and warns of a sky it
drops or a layer it drops.

## Leaks

```sh
postretro map leaks <map> [--from x,y,z]… [--pointfile] [--prl-build <path>]
```

A leak is an opening from the void around the map into its rooms. The compiler drops every face the void reaches, so a room that leaks loses its walls. `leaks` asks the compiler whether the void reaches each point entity it keeps, and each `--from` point. `map_note` and `map_region` are not tested: the build drops them.

A see-through brush, such as glass or a grate, closes nothing: `leaks` reads each texture's alpha and the project's `materials.toml`, as a build does. It does not show the build's warnings about `materials.toml`, such as a misspelled value that reads as absent: run a build to see them.

Run `leaks` after any edit to brushwork. A retexture counts as one, and so does a change to a texture's alpha or its `materials.toml` entry. Pass `--from x,y,z`, in map units, inside every room you made that holds no entity: a room no entity stands in can leak unseen.

`leaks` finds openings to the void, not faces the compiler dropped. A face dropped for another reason leaves the map sealed, and `leaks` exits 0.

**The report.** Each leak names its seed: the entity's descriptor, or the `--from` point. It gives the seed's `regions` and its `path`: the centres of the openings a shortest route from the seed to the void crosses, in map units, ending at the map's brush bounds. The hole is where the path crosses the map's outer brushes. A seed outside the map's brushes leaks with `outside` set and no path, and one in the void just inside their bounds, such as the notch of an L-shaped map, can leak with no path either. In a map whose brushes are all see-through, every seed leaks with no path. A seed inside a brush cannot be tested, and is listed under `skipped`. A leak whose way out crosses see-through brushes lists them under `see_through`, nearest the seed first, each with its descriptor as `brush` and the `texture` that makes it see-through. If one of them is all that closes an opening, put an opaque brush behind it.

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

## Merging branches

When two branches edit one map, merge the map by what it holds. Merged as text, two new groups can come out on one id with their contents mixed, and git says nothing. Commit this line in the `.gitattributes` at the top of the repository. Add it in an editor, since a shell may save the file in an encoding git does not read:

```
*.map -merge
```

With it, git stops over each map both branches changed, in every clone, with no setup. A map one branch alone changed merges by itself. Run `merge` on each map git stopped over, then the `git add` it prints:

```sh
postretro map merge maps/crypt.map                           # exit 1
postretro map set maps/crypt.map name:crypt_door speed=96    # exit 0
postretro map merge maps/crypt.map --prefer ours             # exit 0
```

Here both branches gave the door another speed, so the first run refused. The author wanted the speed of the other branch, so `set` put it in the file, and the second run took the rest.

| Form | What it does |
|---|---|
| `merge <map>` | Finishes the merge git stopped over that map: a merge, a squash, a rebase, a cherry-pick, a revert or a stash. It writes the map and leaves the `git add` to you. |
| `merge <base> <ours> <theirs> -o <out>` | Joins three files, for a merge that is committed already. `<out>` may be one of them. The folder it lies in says which project's textures and classes count. |

`merge` joins prefab files as it does maps. Run `update-prefabs` after one changed.

**`ours` and `theirs`.** `ours` is the file on disk, and `theirs` is what git brings in. A rebase swaps them: there `ours` is the branch you rebase onto, and `theirs` is your own commit. So read the names in the report, which are those of the commits.

**What it takes.** What one side alone changed goes into the result. Two keys of one entity merge, each from its side; a brush merges whole. A group is the same group when it holds the same things in the same place, whatever its id. What one side adds to a group, door or prefab instance that the other side moved goes along to the new place. An instance that one side updated and the other moved comes out updated, in the new place. A group or layer from `theirs` gets a new id where `ours` uses its own; ids in `ours` stay. The versions must all be in one format, Valve or Standard.

**A conflict writes nothing.** It is one thing changed two ways, or changed on one side and removed on the other. It is also one thing that each side replaced with something else, such as one wall with a doorway cut in two places, or one floor paved twice. And it is a group that one side may have moved whole, or only parts of, while the other side worked in it: a map that a script wrote does not say which. The refusal lists what each side did, and what else `theirs` changed that the file still lacks. Do not run `git add` then: it drops all of that. Settle it in one of these ways:

- `--prefer ours` or `--prefer theirs` takes that side of every object in conflict, and still takes everything else from both. The report lists what it dropped.
- To take some of each, put what `theirs` should win into the map with the ordinary verbs. Then run `merge` with `--prefer ours`. The report lists what you changed since git stopped.
- Where a script lays out the objects in conflict, have it lay them anew. For the script in [A layout a script computes](#a-layout-a-script-computes): run `merge` with the `--prefer` of the side that resized the space, or of either where neither did. Empty the group with `remove <map> members:paving --all`, delete the recipe file, and run the script. If both sides resized the space, `push` it to the size you want before you run the script. Then `git add` the map and the recipe file. Without the two steps in the middle the script stops: the group still holds slabs of both sides, and the recipe file git's conflict marks.

Each side may be an author's work, so ask before you drop any of it.

**A locked region.** `merge` refuses when one side changed something in a region the other side newly locked, and `--prefer` does not settle it. `--force-lock` writes it and flags each object. Pass it only when the author asks for it.

**Warnings.** `merge` writes the map and warns, listing both sides, where something may be wrong and only you can tell: two brushes from different sides overlap, two lights stand in one spot, or both sides removed a crate and one put another elsewhere. It also warns of each reference that reaches something else than it did on its own side, such as a button aimed at the old name of a door. Look at each one. `check` finds a reference that reaches nothing and a light inside a brush. It does not find a name that now reaches another thing, nor two things in one place.

**While git is stopped,** every command that reads the map says so, until the `git add`. The file looks whole, but before the merge it holds `ours` alone.

**A branch that goes on after its squash.** Merge the main branch into it right after the squash, before the next edit. Otherwise git knows of no common version with what the squash brought, so a room from the branch counts as new on both sides. If you move that room and merge again, the map holds it twice, and nothing warns.

**What gets past the line.** Some ways to merge can pass without a stop:

| What happened | What the map holds | What to do |
|---|---|---|
| A branch without the line merged another. Or `git rebase --apply`, `git am`, a merge of several branches at once, or a host's merge button that does not read the line. | A merge as text, where git finds no conflict in the lines. Groups may share an id. | Take the line's commit into each open branch before its next merge. Run `check` after such a merge: for a `shared-id`, mend the merge as below. |
| `git merge -X ours` or `-X theirs`. | One side's whole map. `check` finds nothing. | Mend the merge as below. |
| The map was staged or committed before `merge` ran. | `ours` alone. `check` finds nothing. | Before the commit, run `merge`: it names the command that brings the stop back. After it, mend the merge as below. |
| Two branches merged each other, and one then put the map back to an older version, byte for byte. | The other branch's map: git took it without asking, and the older version is gone. `check` finds nothing. | Mend the merge as below, with a `<base>` of its own. To put the map back again would drop what the other branch did since. |

**Mend a committed merge.** Get the three versions as files, from the top of the repository. `git worktree` writes them in any shell as git holds them, where a `>` can change the encoding:

```
git worktree add --detach ../ours "<merge>^1"
git worktree add --detach ../theirs "<merge>^2"
git merge-base --all "<merge>^1" "<merge>^2"
git worktree add --detach ../base <the commit that printed>
postretro map merge ../base/maps/crypt.map ../ours/maps/crypt.map ../theirs/maps/crypt.map -o maps/merged.map
```

Write the result beside the map, where its textures and prefabs are found. These take other commits:

| What was committed | `ours` | `theirs` | `base` |
|---|---|---|---|
| A squash | `<squash>^` | The last commit of the branch that was squashed. If the branch is gone, git's own squash message names that commit first. Else look in `git reflog`, or on the host, in the pull request. | What `git merge-base --all` prints for the two. |
| A rebase | The commit the branch was moved onto. | The last commit of the branch before the rebase, which `git reflog <branch>` lists. | What `git merge-base --all` prints for the two. |
| A merge that undid a map put back | `<merge>^1` | `<merge>^2` | The commit before the one that put the map back. |
| A merge of two branches that each added the map | `<merge>^1` | `<merge>^2` | No commit has it: `postretro map new` writes an empty map. What both branches added and then changed refuses. |

**If `git merge-base` prints several commits,** the branches merged each other before. Unless the table names another base, do not pick one: what a branch removed since can come back. Have git merge again in `../ours`, apart from your work. It stops there, and `merge <map>` goes by all those commits. Something one branch took out again can refuse, for you to settle as any conflict:

```
git -C ../ours merge --no-commit "<merge>^2"
postretro map merge ../ours/maps/crypt.map
```

Write `<merge>` as its hash, since `HEAD` is another commit there. Where the table has another commit for `theirs`, name that one. If the commit in `../ours` has no `*.map -merge` line, add it to `.git/info/attributes` first, or git merges the map as text again. Then copy `../ours/maps/crypt.map` to `maps/merged.map`.

If no repository has the commit for `theirs` any more, what the merge dropped of it is gone.

A merge of several branches at once has a parent for each. After the first two, merge each further one into the result. For the third:

```
git worktree add --detach ../theirs3 "<merge>^3"
git merge-base --all "<merge>^3" "<merge>^1" "<merge>^2"
git worktree add --detach ../base3 <the commit that printed>
postretro map merge ../base3/maps/crypt.map maps/merged.map ../theirs3/maps/crypt.map -o maps/merged.map
```

For the fourth, give `git merge-base` the fourth parent first, then the three before it. If it prints several commits, merge in `../ours` as above, one parent after another. Run `git -C ../ours commit -a --no-edit` before each further one.

**Keep what came after the merge.** If nobody edited the map since, `maps/merged.map` is the map to keep: move it over `maps/crypt.map`. Otherwise get the map as the bad merge left it. After a squash or a rebase, `<merge>` is the commit that came out of it:

```
git worktree add --detach ../bad <merge>
postretro map diff ../bad/maps/crypt.map maps/crypt.map
```

- If `check maps/crypt.map` still finds a `shared-id`, no merge can take that map. Make each change that `diff` lists again, on `maps/merged.map`. It cannot say which of the two groups on one id holds a thing that was added since, so look which one that thing belongs to, and give it `--into`.
- Otherwise merge once more, with `../bad/maps/crypt.map` for `<base>`, `maps/merged.map` for `<ours>`, `maps/crypt.map` for `<theirs>`, and `-o maps/merged.map`.

Then move `maps/merged.map` over `maps/crypt.map`. `git worktree remove --force` takes each folder away, with the merge in `../ours`.

**Under `--json`** the report holds `file`, `written`, `ours` and `theirs` (the names), `changed`, `removed` and `added` from `ours` to the result, `settled` with what `--prefer` decided, `since_stop`, `git_add` and `warnings`. A refusal over conflicts or a lock holds `file`, `error`, `ours` and `theirs` (the names), `conflicts`, each with `why`, `ours` and `theirs`, then `lacking`, `locked` and `warnings`. A refusal before the merge starts holds `file` and `error` alone.

| Exit status | Meaning |
|---|---|
| 0 | Done, or nothing to change. |
| 1 | Refused, and nothing written: a conflict; a newly locked region; git is not stopped over the map, or holds one side of it alone; the file was changed to another version whole since git stopped; two groups or layers of one side share an id; the versions are in two map formats; the file is read-only or changed on disk; a `postretro.toml` above the map that does not read. |
| 2 | Bad arguments, a version that cannot be read as a map, or no folder to write `<out>` in. An empty `ours` or `theirs` is no map. |

## Before you hand a map back

```sh
postretro map check <map or dir> [--prl-build <path>]
```

Run `check` last, on every map you changed. An edit tests only what it touches, so it does not say that a spawner has no `archetype`, that a trigger names nothing, or that the void reaches a light. `check` reads the whole map, asks the compiler for its own refusal, leaks and warnings, and names each fault with the objects it holds for and what mends it.

If you changed a prefab, run `update-prefabs <name> maps/` before `check`, and check `prefabs/` too. The compiler does not read a prefab file, so also check a map that holds an instance.

Mend each error. Weigh each warning against the task: a warning can be meant, and one you leave belongs in your hand-off. Then run `check` again.

| Rule | Severity | Meaning |
|---|---|---|
| `rejected` | error | The compiler rejects the map; its message follows. The build fails. |
| `leak` | error | The void outside the map reaches an entity. |
| `not-solid` | error | A brush is no closed convex solid. |
| `value` | error | A value its key's type does not take, or a `count` below 0 on `entity_spawner`. |
| `needed-key` | error | A key the engine needs is absent or blank: `archetype` and `count` on `entity_spawner`, `model` on `prop_mesh`, `weapon` on `projectile_trap`. Or a `player_spawn` has a blank `entity_class`. |
| `missing-texture` | error | The build finds no PNG for a texture on a brush it draws. It reads `textures/<folder>/<name>.png`, one folder deep. |
| `fog-cap` | error | More fog volumes than the engine takes. |
| `shared-id` | error | Groups or layers hold one `_tb_id`, as after a merge as text; see [Merging branches](#merging-branches). |
| `unknown-class` | warning | No FGD declares the class. |
| `unknown-key` | warning | The class declares no such key. |
| `dangling-reference` | warning | A key names an object, and nothing in the map answers to it: by `name`, or by tag for `target_tag`, `ghost_tags` and `member_tag`. |
| `buried-light` | warning | A light stands inside a brush. |
| `changed-copy` | warning | A copy in a linked group no longer matches the others. |
| `scaled-copy` | warning | A copy in a linked group is scaled or sheared. |
| `instance` | warning | A prefab instance is outdated or edited, or its prefab cannot be used. The message names the command that mends it. |
| `unusable-prefab` | warning | A prefab file holds what `place` refuses, or has a name no prefab may. |
| `dropped-key` | warning | TrenchBroom drops a key from a group or layer. |
| `dropped-container` | warning | TrenchBroom drops a group or layer. |
| `leaks-untested` | warning | Nothing in the map could be tested for leaks. |
| `unread-definitions` | warning | An FGD the project lists does not read. |
| `compiler-warning` | warning | A warning of the compiler's, in its words, once with a count. A notice that a key you left out takes its default is not repeated: a `light` without `_color` is white. |

**What it does not test.** Errors in lighting, the texture bake and scripts show only in a full `prl-build`. `check` does not look up an archetype, weapon or model a script or catalog defines. It tests for leaks from the entities the map holds, so test a room with no entity in it with `leaks --from`. A `light_sun`, an `ai_attack_pool` or a `kinematic_waypoint` past the walls is no error here: the first two work from anywhere, and a door may slide out of sight. `leaks` still lists them.

**The report.** Text prints a line for each finding, with up to four descriptors, then a line for each map with its counts. `--json` names every object: `findings` holds each finding's `file`, `rule`, `severity`, `objects`, `count` and `message`; `maps` holds each map's `file`, `errors`, `warnings`, `linked_groups`, `links`, `leaks_tested` and `prefab`, true for a prefab file, which the compiler does not read. `not_tested` lists what the run did not test, as the text's last lines do. Match on `rule`, not on the message.

| Exit status | Meaning |
|---|---|
| 0 | No finding, or warnings alone. |
| 1 | An error. Refused: a `postretro.toml` above the map does not read. |
| 2 | Bad arguments, a directory that holds no map, or a map that cannot be read, which ends the run. The compiler could not be asked: no `prl-build`, one from another SDK, or a map saved while it read it. The findings that need no compiler still print, but the map is not checked until the compiler has read it. |

## When a command is missing

When you want a command the tool lacks, or work around one, record it in a friction report: copy `docs/map-friction-report.md` and fill it in. Give it to the author with your hand-off.
