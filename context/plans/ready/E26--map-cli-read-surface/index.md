# E26--map-cli-read-surface

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Source-format neutrality, §Custom FGD · `context/research/map-editor-cli.md` §3, §4.1, §4.9, §4.10, §6 · `context/lib/scripting.md` §12 · read at a478322a

**Sequence:** first stride after map markers (#713). Stride order is recorded in design doc §7 (owner, 2026-12-02).

## Problem
Owner-requested capability, Epic 26. Agents are a primary user of `postretro-tool map`, and today they cannot read a map through it. The only verb is `merge-brushes`. No grammar names an object, so no later verb has a way to say what it acts on. TrenchBroom renumbers entities and brushes on every save, so position is no address. When done, an agent lists, finds, shows and reads any object in a map or a directory of maps. It names each object by a descriptor that survives the author's next save, a tie between identical objects aside. It sees regions, notes and their contents, draws an orthographic image of any part of a map, and reads what the author changed since a git revision. Every verb has stable `--json`. Nothing in this stride writes a map.

## Decisions
- **Verbs.** `ls`, `show`, `get`, `find`, `textures`, `stats`, `measure`, `diff`, `changes`, `render`, `refs` and `notes`, plus `postretro-tool map --agent-guide`. All are read-only. `render` writes only the image file it is told to write.
- **`label` names an entity for tooling.** A `label` key, declared through one FGD base class on every class but `worldspawn`. It is not the scripting `name`. The compiler strips it wherever it filters editor keys, so it reaches neither the PRL nor any build-cache identity. It is editor vocabulary, like `_tb_*` (`build_pipeline.md` §Source-format neutrality). `docs/level_design.md`, where TrenchBroom setup lives, tells mod authors to inherit the base on their own classes. Owner decision 3 in the design doc.
- **Descriptors.** Every result prints a descriptor that selects exactly that object again.
  - The printed form is the first unique one of: label, scoped to its linked instance when repeated across a link (below); `region:` for a `map_region`'s `name`, `name:` for any other class's, each unique within its own form; group or layer address (below), the default layer printing `layer#default`; then the geometric form. `worldspawn` is its own descriptor. Labels print for entities only, never groups or layers. An empty `label` or `name` counts as absent.
  - Geometric forms are an entity's classname plus its origin (point) or bounds (brush); a group's members' bounds, `group[…]`; a brush's bounds; a face's brush plus outward normal, spelled `brush[…]~N:+z` on a tied brush. A brush whose planes bound no solid takes the bounds of its face points.
  - A label or `name` falls through to the next form when it is not unique, contains `/`, or ends in `~` and digits.
  - Text output quotes any descriptor holding a shell-special character, brush and face forms included, so a pasted descriptor is one shell word. `--json` prints it unquoted.
  - Diverges from the design doc: a brush descriptor omits its owning entity, because regrouping in TrenchBroom changes the owner but not the bounds (`research.md`).
- **Ties and numbers.** Objects that share a geometric descriptor all print `~1`…`~k`, in file order. The bare form then matches several and is refused. `~N` is file order, so it does not survive a TrenchBroom save; the agent guide says so. Coordinates print rounded to 1/1000 unit, trailing zeros trimmed, `-0` as `0`. Face normals print to 4 decimals, or as `±x`/`±y`/`±z` when axial. A descriptor matches by its canonical text, so the input is canonicalized the same way.
- **Group addresses follow what TrenchBroom keeps.** TrenchBroom keeps a group's or layer's `_tb_id` through saves and edits to other objects, but gives a group nested inside a linked instance a new id whenever an edit in another instance reaches a group that holds it; it keeps their names (`research.md` §Group and layer ids in TrenchBroom). TrenchBroom writes a `_tb_linked_group_id` on every group, so a linked instance is a group whose link id another group shares.
  - A group with no linked ancestor prints `group#<_tb_id>`. A group inside a linked instance prints a path of group names from its outermost linked instance: `group#<outer _tb_id>/<name>/…`. Typed, `group#<_tb_id>` selects the group holding that id wherever it sits.
  - Directly after a group descriptor (`group#…`, `group[…]` or another step) and `/`, a segment that holds no `:` and none of `@ [ # ~`, and is not `worldspawn`, is a path step: the one group directly inside the previous step whose name is exactly that text. Several such groups refuse with exit 1, listing them. Any other segment is a term, and the first term takes the rest of the word, `/` included, so `group#212/texture:neon/*` is one term. `group#212/fixture` selects the group named `fixture` in 212, while `group#212/group:fixture` selects the members of matching groups inside 212 (*Selections*).
  - A name prints as a step only when it is unique within its step, has no leading or trailing spaces, is not `worldspawn`, and holds none of `/ : # @ [ ~`; otherwise the group prints `group[…]`. No step holds `:`, so no prefix added later can change how a printed path parses.
  - A label or `name` repeated across the instances of one link resolves within one instance, scoped by that path: `group#<outer _tb_id>/label:<l>`, or `group#<outer _tb_id>/<name>/label:<l>` when links nest. Where the path does not make it unique, it prints its geometric form. The bare form is refused and the refusal lists the scoped descriptors (owner). The `/` scope takes any term and works on any group.
  - Groups and layers read as TrenchBroom loads them. It parses a `_tb_id` by skipping leading spaces and `+` and ignoring trailing text, and an id prints and matches as that number: `_tb_id "05"` prints `group#5`. It first drops a group or layer whose name is blank or whose id is not a positive number, then the later of two groups, or of two layers, sharing an id. A dropped one is neither an object nor a container: objects naming its id join the kept one, or the default layer when none is kept, and its own brushes fall to the default layer. `ls`, `show` and `changes` warn that TrenchBroom drops it on its next save.
  - The compiler instead counts groups and layers as one id space, by trimmed text, and attaches no member to any of several that share an id, the first included. `ls`, `show` and `changes` warn of that too.
- **Selections.**
  - A selection is one or more terms, each one shell word, all of which must match. Grammar is under *Agent surface*. `measure` takes a second selection after `--`.
  - `show`, `get` and each `measure` operand need exactly one object. Given more, they refuse with exit 1 and list the candidates' descriptors, unless given `--all`. `get --all` prints the values it finds and exits 1 naming the objects that lack the key.
  - `find` with no match prints an empty result and exits 0. `show`, `get`, a `measure` operand or a `render` selection with no match exits 1. A malformed term exits 2. A missing key, class, texture, region, label or name suggests close matches.
  - `in:` takes a region's name or its descriptor, so an unnamed region is reachable. `group:<glob>` and `layer:<glob>` match the members, at any depth, of groups or layers whose name matches; the default layer's name is TrenchBroom's `Default Layer`. `bounds:` matches by the same positive-volume overlap as regions.
- **Regions.**
  - An object is in a region when its own solid overlaps a brush of the region with positive volume. A brush entity is in when any of its brushes is. A point entity is in when its origin lies inside or on the region brush. A face is in when its brush is. A solid touching a region only at a face, edge or vertex is not in it.
  - Worldspawn, groups and layers are never in a region; their members are. A brush with no solid is in no region. A region is never in itself; otherwise regions nest and overlap, and an object in several is in each (FGD comment on `map_region`, #713).
  - `map_region` entities sharing one name form one region, selected as one object by `region:<n>`. A `map_region` with no `name`, or an empty one, is a region of its own for membership and locks; it prints its geometric form, and `ls` flags the missing name.
  - Locks are reported, not enforced.
- **The index lives in memory.** Each run parses the file and builds descriptors and region membership. Nothing is cached on disk. Diverges from design doc §4.10: that index is speed-only. Persisting it waits for a measured cost or a `serve` mode (`research.md`).
- **Object diff.** Pairing reads the map's data, never printed descriptors, which only report. Containers pair first, then entities, then brushes. Each step pairs only what earlier steps left, and only like kinds: point entities, brush entities, brushes, groups and layers (`research.md` §Diff pairing).
  - `worldspawn` and `layer#default` pair with themselves. A layer pairs on `_tb_id`. A group with no linked ancestor pairs on `_tb_id` with another such group.
  - Then, top-down inside paired groups that are or sit inside a linked instance in either file, child groups pair on equal `_tb_id` and `_tb_linked_group_id`, then on link id with equal members' bounds, then on link id alone, then on `_tb_id` alone. Each pairs two groups only when each is the other's only match among the unpaired children of the parent pair; groups equal in link id and members' bounds pair in file order. A missing link id equals nothing. Last, groups still unpaired pair on equal `_tb_id` and link id wherever they sit. A group or layer pairs so or not at all; a layer, or a group with no linked ancestor, given a freed id pairs as the one that held it.
  - An entity's content is its classname, its keys without `_tb_*`, and its brushes' content. A brush's content is its planes with their texture and alignment. Neither includes owner, group or layer.
  - Every entity and brush step runs first among objects whose parents pair with each other, then among all unpaired. Two objects pair when each is the other's only match among the unpaired. A parent is a brush's owning brush entity, else the innermost group, else the layer.
  - Entities, in order: equal content; equal content apart from `label` and `name`; equal `label`, then equal `name`, each only when no other entity under that parent (first run) or in that file (second run) holds it, and the only steps that pair different classnames; equal classname and origin or bounds; translated copy, whose content equals its partner's once one translation is removed, alignment aside; and, for brush entities, equal classname and keys with bounds that overlap with positive volume.
  - Brushes, in order: equal content; equal bounds; translated copy.
  - Objects of equal content, or equal apart from `label` and `name`, pair in any number, in file order. Translated copies in equal numbers on both sides pair when one translation carries every one in a onto one in b. No other tie pairs.
  - Reports come from the pair, not the step. Keys changed, `classname` included; `origin` reports as moved, never as a key. Moved: a changed origin, or planes translated, with old and new geometric form. Reshaped, with old and new bounds: a brush whose planes changed other than by a translation, or a brush entity whose bounds changed other than by a move. Faces retextured: a texture changed, or an alignment that differs from the expected one, which is its partner's, or after a move that alignment shifted as texture lock shifts it. TrenchBroom wraps a lock-shifted offset by the size of the texture it found, and by 1 texel when it found none, so `diff` sizes a face's texture as TrenchBroom finds it: the PNG at `textures/<texture name>.png` under the map's content root, its grandparent folder, matched without regard to case and with no other alias. A name the SDK game config's material excludes match, a sibling map such as `_n` or `_e`, is not found, as TrenchBroom hides it. A texture not found has size 1. An offset that differs from the lock shift by a whole number of texture sizes on each axis counts as the lock shift, within the error TrenchBroom's float32 texture coordinates carry, which grows with the face's distance from the origin. When the two files' content trees give a face different sizes, the greatest common divisor of the two sizes on each axis counts. Owner changed: a brush's owners do not pair, worldspawn, groups and layers counting as one owner. Group or layer changed: the containers do not pair; a brush entity reports it and its brushes do not. Renamed: a group or layer. Of its own, a group reports only renamed, group or layer changed and readdressed, a layer only renamed, and `worldspawn` only keys changed.
  - Every listed pair carries its old and new printed descriptor. A pair with no other report whose descriptors differ, `~N` aside, is listed as readdressed. Entity or brush order alone is no change. Everything unpaired is removed or added.
- **`changes`.** Diffs the working file against its version at `<rev>` in the repository that holds the map, wherever the tool runs from. Texture sizes for both sides come from the working file's content tree. The default `<rev>` is `HEAD`. Results are grouped by region: new and changed objects by the new file's regions, removed ones by the old file's, a paired object with a report whose regions changed under its old and new regions, and objects in no region under one unnamed group. A map with no version at `<rev>` reports every object added. An unresolvable revision, or a file outside a git work tree, exits 2.
- **`render`.**
  - Views are orthographic and unlit. `--plan <z>` cuts horizontally; `--section x=<n>` or `--section y=<n>` cuts vertically. `--elevation +x=<n>` (or `-x`, `+y`, `-y`) looks from the line at `<n>` along that axis and draws what lies beyond it as outlines, with no fill.
  - Cut brushes fill with a stable colour from the texture covering most of the brush's face area, ties broken by name. A brush of a class the SDK's TrenchBroom game config tags `transparent` draws as an outline; regions add their name. The tool embeds that config at build time, so a bundle and a checkout build draw alike. Brushes beyond the cut draw as outlines; brushes with no solid do not draw.
  - Entities draw as class glyphs and notes as a note glyph.
  - The window is the selection's bounds plus a margin, however many objects it holds, clipped to the region's bounds when the selection has an `in:` term, or the whole map when no selection is given. `--descriptors` prints each object's descriptor on the image.
  - SVG or PNG, chosen by the extension given to `-o`; the two show the same drawing. Output bytes are deterministic.
- **`refs <name>`.** Lists every key value in the map that equals the name or holds it as a space-delimited token. It then text-scans the worldspawn `data_script` file and, when a `postretro.toml` is found above the map, every `.ts` and `.luau` file under the mod root, plus each `.js` with no `.ts` of the same stem beside it. Each file is scanned once. Matches are whole words and print with file and line.
- **`measure`, `stats` and `notes`.**
  - `measure` reports a selection's bounds and summed brush volume. Given a second selection, it also reports the distance between their centres and the gap between their bounds on each axis; a negative gap means overlap.
  - `stats` counts brushes, faces, entities per class and reflection volumes. It reports fog volumes against the engine's fog cap and flags a count over it.
  - `notes` lists each note's text, its regions, and the three nearest entities or world brushes, by distance from the note's origin to their bounds, ties in file order. Regions, notes, worldspawn, groups and layers never count, a brush entity counts once and never through its brushes, and faces never count.
- **Output contract.** Every verb follows `merge-brushes`' contract (`build_pipeline.md` §Map editing).
  - `diff`, `changes`, `measure` and `render` take one map; a directory exits 2.
  - Other verbs accept a directory and walk `*.map` files recursively, skipping TrenchBroom's `autosave/` folders. Results order by path, then file order, and each carries its `file`. A directory with no map gives an empty result.
  - A map in the walk that cannot be read as an editable map exits 2, names it, and prints no partial result.
- **The agent guide is a `docs/` file.** `--agent-guide` prints it, embedded at build time, so the bundle and the binary carry one text. Every command in it runs from an SDK bundle alone (`CLAUDE.md`, Content tooling). It says that `readdressed` gives the new descriptor of an object that did not itself change, and names what `diff` cannot see:
  - Removed plus added: a resized, rotated or flipped brush; a brush moved and given another texture; an entity that both moved and changed keys, or changed class, unless it holds a unique `label` or `name`; separating a group inside a linked instance, for its copies in the other instances; linked twins inside one linked group both moved, in the other copies.
  - Identical objects moved together read as moved only when their number did not change, none of them also changed, all moved by one vector, and none landed on another's old place.
  - A layer, or a group outside any linked instance, given a reused id reads as the one that held it; regrouping makes a new group. An object replaced by another of its kind and class in the same place reads as changed.
  - `diff` counts a face's texture as found when the map sits directly in a mod's `maps/` folder and that mod's `textures/` holds the face's `<collection>/<name>.png`, case aside: where TrenchBroom loads it from when its game path is set up as `docs/level_design.md` describes. Any other face `diff` sizes as one texel, so there a move with texture lock off, or with a whole-texel realignment in the same edit, reads as a locked move. A found face's realignment by a whole texture size during a move goes unreported, as it draws the same. When TrenchBroom's game path does not reach the mod's `textures/`, TrenchBroom sizes the face as one texel, and a locked move of a found face reads as moved and faces retextured. Layer settings are not reported.
- **Non-goals.**
  - Every mutating verb, the lock test, the lost-write record and the design doc's friction-report template ship with the entity-edit stride.
  - `check`, spatial and play-space queries (shape clearance among them), and the compile bridge are design-doc step 4.
  - Prefab names and the prefab registry are step 7; `group:` matches group names until then.
  - The design doc's "inside this selection" selector: `/` scoping and `in:` cover it.
  - A game config of the project's own: no project names one yet.

### Agent surface
Normative for verb names, term forms, flag names and the descriptor text. `// Proposed design`.

```sh
postretro-tool map ls maps/e1m1.map
postretro-tool map find maps/ class:light in:arrival_hall --json
postretro-tool map show maps/e1m1.map label:east_door_lamp
postretro-tool map get maps/e1m1.map light@1024,512,304 _color        # 255 200 160
postretro-tool map show maps/e1m1.map 'brush[0,0,0..256,256,16]:+z'
postretro-tool map find maps/e1m1.map group#212/label:lamp
postretro-tool map find maps/e1m1.map 'texture:concrete_*' kind:face
postretro-tool map measure maps/e1m1.map region:arrival_hall -- label:east_door_lamp
postretro-tool map diff maps/e1m1.map scratch/e1m1-sketch.map
postretro-tool map changes maps/e1m1.map --since HEAD~3
postretro-tool map render maps/e1m1.map in:arrival_hall --plan 64 --descriptors -o hall.png
postretro-tool map refs maps/e1m1.map door_east
postretro-tool map notes maps/e1m1.map --json
postretro-tool map --agent-guide
```

| Descriptor (printed and selectable) | Filter term (selectable only) |
|---|---|
| `label:<l>` · `name:<n>` · `region:<n>` · `worldspawn` | `class:<glob>` · `kind:<entity\|brush\|face\|group\|layer>` |
| `group#<id>` · `group#<id>/<name>` · `group[…]` · `layer#<id>` · `layer#default` | `key:<k>` · `key:<k>=<glob>` · `texture:<glob>` · `link:<id>` |
| `<class>@x,y,z` · `<class>[x,y,z..x,y,z]` | `in:<region name or descriptor>` · `group:<name glob>` · `layer:<name glob>` |
| `brush[x,y,z..x,y,z]` · `<brush>:+z` · `<brush>:(nx,ny,nz)` · `<any>~N` | `bounds:x,y,z..x,y,z` · `<group descriptor>/<term>` (scope) |

Faces are selected only by a face descriptor or `kind:face`. Under `kind:face`, `texture:` matches faces; otherwise it matches brushes holding a matching face. `link:<id>` matches every object inside any instance of that link.

## Acceptance
Each row citing pins passes when every cited pin in `research.md` holds as written.

### Automated
**Descriptors**
- [ ] Every object in every `content/dev/maps` map prints a descriptor that selects exactly that object, faces included.
- [ ] Two brushes with equal bounds print `~1` and `~2`. Each suffixed form selects one; the bare form is refused with exit 1, listing both. A face on one prints `brush[…]~1:+z`.
- [ ] Reordering entities and brushes and renumbering `// brush N` comments, as a TrenchBroom save does, changes no descriptor except `~N` among ties.
- [ ] A label repeated across a link's instances prints instance-scoped descriptors. Bare `label:` is refused, listing them; each scoped form selects one entity. A `name` repeated outside any link prints the geometric form.
- [ ] A label or name unique in the file prints as `label:` or `name:`, and label wins over name. A `map_region` with a unique name prints `region:<n>`. A `label` key on a group or layer is not printed. A default-layer object's layer prints `layer#default`.
- [ ] A brush whose planes bound no solid prints the bounds of its face points and selects itself.
- [ ] Every group with no linked ancestor prints `group#<id>`; a group inside a linked instance prints its name path from the outermost instance, and each selects that group alone. A group whose name holds `:` prints `group[…]`.
- [ ] `group#<id>/class:light` on an unlinked group lists only that group's lights. `link:<id>` lists the members of every instance of the link.
- [ ] A 45° slope on a wedge prints its outward normal as `(0.7071,0,0.7071)`, and typed `:(0.70711,0,0.70711)` selects it.
- [ ] Pins R-7, R-11, R-13, R-15, R-16, R-24, R-35, R-39, R-40, R-41, R-43, R-44, R-45, R-46, R-49, R-54, R-56 and R-59 hold.

**Selectors**
- [ ] Ambiguous `show` and `get` exit 1 with the candidates; the same selection with `--all` succeeds.
- [ ] No match: `find` exits 0 with an empty result; `show`, a `measure` operand and `render` exit 1. A malformed term exits 2.
- [ ] `get` of a key the entity lacks exits 1 and names a close match. `get --all` over three lights, one lacking the key, prints two values and exits 1 naming the third.
- [ ] `measure a -- b` reports both operands; an operand matching two objects is refused.
- [ ] Faces appear only under a face descriptor or `kind:face`.
- [ ] `find class:ligth` exits 0 with an empty result and suggests `light`. Unknown texture, region, label and name terms suggest close matches.
- [ ] `key:_color` lists the entities holding `_color`; `key:'_color=255 *'` lists those whose value matches the glob.
- [ ] `group:<glob>` lists the members of matching groups, nested ones included, and not the groups. Inside a scope it lists only the members of matching groups within the scope, while a bare step selects the group. `layer:'Default Layer'` lists objects in no custom layer.
- [ ] Pins R-27, R-34, R-50 and R-55 hold.

**Regions**
- [ ] A point entity on a region brush's face is in the region. A diagonal brush whose bounds overlap a region but whose solid does not is not in it.
- [ ] An object in two overlapping regions, or in a nested pair, lists both. A region is not listed as in itself.
- [ ] `in:<r> kind:face` lists the faces of the brushes in the region. A brush with no solid is in no region.
- [ ] An unnamed `map_region` counts for membership, prints its geometric form, and `ls` flags it.
- [ ] A region with `locked "1"` reports locked in `show` and `ls`; one without reports unlocked.
- [ ] Pins R-8, R-21 and R-36 hold.

**Label key**
- [ ] A map compiles to identical PRL bytes with and without `label` keys on point and brush entities, one of them a point entity whose keys reach the map-entity section, mirroring the marker compile test.
- [ ] Adding a `label` to a brush entity changes no brush owner digest the Build Summary reads.
- [ ] `docs/level_design.md` tells mod authors to inherit the `label` base on their own classes, and names the base.
- [ ] A gate parses the FGD and fails when a class other than `worldspawn` does not declare `label`. It passes a class that inherits `label` only through a base, and a fixture class without it fails.

**Diff and changes**
- [ ] Pure reordering diffs empty. A labelled entity moved and rekeyed reports one moved object with its key changes.
- [ ] An unlabelled light whose colour changed reports keys changed. A brush unique in both files whose face was retextured or realigned reports faces retextured.
- [ ] A brush moved with texture lock, its offsets shifted, reports moved only.
- [ ] A unique translated copy reports as moved. Two identical copies moved by different translations report as removed plus added; moved by one translation, both report moved.
- [ ] Pins R-1, R-2, R-3, R-14, R-17, R-18, R-19, R-20, R-25, R-31, R-32, R-33, R-38, R-40, R-42, R-44, R-47, R-48, R-51, R-52, R-53, R-57, R-58, R-60 to R-77, R-79 to R-89, R-91 to R-98 and R-100 to R-107 hold.
- [ ] `changes` with no `--since` compares against `HEAD`. A map untracked at the revision reports everything added.
- [ ] An unknown revision exits 2; a file outside a git work tree exits 2.
- [ ] Removed objects group by the old file's regions and others by the new file's. An object in two regions lists under both; one moved between regions lists under its old and new region.
- [ ] Pins R-4, R-37, R-78, R-90, R-99 and R-102 hold.

**Render**
- [ ] A plan cut through a brush fills it; a brush wholly below the cut draws as an outline; a brush wholly above it, or with no solid, does not draw.
- [ ] `--section x=<n>` through a brush fills it, and a brush wholly on the near side does not draw. `--elevation +x=<n>` fills nothing, draws every brush with a solid beyond the line as an outline, and does not draw a brush wholly behind it.
- [ ] A cut `fog_volume` or `trigger_teleport` draws as an outline; a cut `func_door` fills.
- [ ] Each brush the SVG fills, in a request without `--descriptors` whose fills do not overlap, has its fill colour at that fill's centre pixel in the PNG of the same request. With `--descriptors`, every drawn object's descriptor appears in the SVG text.
- [ ] Rerunning a render writes identical bytes.
- [ ] Two textures of one collection fill in different colours. A render whose selection holds many objects draws their bounds' window and is not refused.
- [ ] A cut brush whose two large faces are concrete and whose four small faces are metal fills in the colour of a brush that is concrete alone.
- [ ] A cut named `map_region` draws as an outline with its name; an unnamed one draws as an outline alone.
- [ ] Pins R-26, R-29 and R-30 hold.

**Other verbs**
- [ ] `refs` finds a name in a trigger's target key, as a token of `_tags`, and in the data script. `door` does not match `door_east`.
- [ ] Without a project, `refs` scans the map and its data script only.
- [ ] `refs` skips a `.js` with a `.ts` of the same stem beside it, and scans a lone `.js`.
- [ ] `notes` lists a note's text, its regions, and its three nearest objects in distance order (R-28).
- [ ] `textures` lists each texture once with its face count; a quoted name with a space counts as one texture.
- [ ] Pins R-9, R-10, R-12, R-22 and R-23 hold.

**Contract**
- [ ] Every verb, under `--json`, prints exactly one JSON object for success, refusal and bad input. Golden files cover each verb.
- [ ] A directory walk orders results by path, then file order. One unreadable map in the walk exits 2 and names it, printing no partial result.
- [ ] `diff`, `changes`, `measure` and `render` given a directory exit 2.
- [ ] A walk skips an `autosave/` folder holding an unreadable map. `find` over a directory with no map gives an empty result and exits 0; `show` over it exits 1.
- [ ] Run in a project, no verb changes a map's bytes or modification time, or creates or changes any other file under the project root, the map's directory or the working directory, except `render`'s `-o` path.
- [ ] `--agent-guide` prints the `docs/` file byte for byte. Each command in it, run against a fixture map holding the objects it names, exits with the status the guide states.
- [ ] The agent guide states that `~N` follows file order and does not survive a save, each limitation the *agent guide* Decision lists, what `readdressed` means, which way a section looks, and what a cut on a face plane draws. No command in it invokes `cargo` or names a `content/dev` path.
- [ ] Pins R-5 and R-6 hold.

**Measure and report**
- [ ] Cold `find` and `show` wall time on a stress fixture of ten times the largest reference level (about 67,000 brushes), built by tiling a named dev map and not committed, split into parse, index and query: median of five fresh processes, release build, one thread, machine class recorded. Reported, not gated; it decides whether a persisted index is next.

### Manual
- [x] In TrenchBroom 2026.2, `label` shows in the inspector on a point and a brush entity and survives a save. On a protected `label` in one linked instance, record whether the other instances take a change to it. Owner, 2026-12-02: keys survive saves; protection is one-way, root to other instances only (`research.md` §Label key).
- [x] In TrenchBroom 2026.2, a group's and a layer's `_tb_id` survive a save, and survive regrouping other objects. Answered from TrenchBroom's source, 2026-12-02: yes, with exceptions for copies, groups nested in linked copies, duplicate ids and id reuse (`research.md` §Group and layer ids in TrenchBroom).
- [ ] A fresh agent session, given only `--help` and `--agent-guide`, finds the lights in a named region, reads their colours, renders the region's plan, and names three objects from the image by descriptor.

## Path
- **Reuse.**
  - `document::Document`, `Entity`, `Brush` and `Face` are the lossless parse; read verbs add no parser.
  - `geometry::Solid::from_planes` builds brush solids in `f64`; it refuses a brush with a faceless plane, which dev content holds (R-7).
  - `selection::Selection` and `Scope::Tangled` hold link-set and group resolution, today shaped for merging. Merging leaves a group with a duplicate id alone; read verbs model TrenchBroom's load instead, and the two should share one resolution of which group survives.
  - `merge::linked` holds the instance-copy proof.
  - `output::Output` and `Failure` are the JSON envelope.
  - `project::Project::discover` finds the project.
  - `sdk_dist/copy.rs` already shells out to `git`.
  - `postretro_level_format::fog_volumes::MAX_FOG_VOLUMES` is the fog cap.
  - Texture sizes: the tool looks the face's name up itself, exactly as the Decision states, and reads the size from the PNG header (`png::Decoder::read_info`, as `texture_validation.rs` does). It does not use the compiler's lookup in `texture_mips/resolution.rs`, whose bare-stem alias and `textures/` strip TrenchBroom does not share. The content-root rule, the map's grandparent, moves into `postretro-level-format` as one function, which the tool already depends on; the copies in `crates/level-compiler/src/main.rs` (`resolve_content_root`) and `crates/postretro/src/startup/session.rs` (`content_root_from_map`, which keeps its default-map fallback) call it, and their duplicate bodies go in the same change. The shared function keeps the runtime's `.` for a map whose directory has no parent, where the compiler's copy returned an empty path and passed it as `--mod-root`. The tool adds the workspace `png` dependency and reads the material excludes from the game config it already embeds.
- **Precedents.**
  - The `label` drop goes in `parse.rs` `is_runtime_map_entity_key`, which today drops only `RESERVED_MAP_ENTITY_KEYS` and `_tb_*`.
  - The Build Summary's brush owner digest reads entity keys separately (`brush_sources.rs`); `label` leaves it too.
  - `git show <rev>:<path>` reads the path from the repository root (R-4).
  - Compile parity: `crates/level-compiler/tests/map_markers_compile.rs`.
  - FGD gate, and the reader of the game config's transparent tags: `crates/xtask/src/editor_tag_gates.rs`.
- **Module shape.** Follows design doc §6.1 for View, Map metadata, Index, Selection, Queries, Drawing and Front ends, except that Index holds no disk cache or staleness rule. Today's `selection.rs` is merge scoping; split it rather than overload it.
- **First slice.** View, descriptors, `ls`, `show` and `find`, with the round-trip test over every `content/dev` map. It falsifies the riskiest assumption: that descriptors are unique and stable on real content.
- **Render.** The workspace already carries `png`. The executor chooses between a small embedded rasterizer with a bitmap font and an SVG rasterizer crate. A new crate dependency is reported in the plan of record.

## Open questions
- Which way a `--section` looks, and what a cut exactly on a face plane draws — **delegated**: the executor picks, states it in the agent guide, and reports it in the plan of record.
- Exact `ls` and `show` field sets beyond the design doc's §4.1 rows — **delegated**: the executor pins them in the golden files and reports them in the plan of record.
