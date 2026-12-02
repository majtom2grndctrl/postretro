# E26--map-cli-read-surface

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Source-format neutrality, §Custom FGD · `context/research/map-editor-cli.md` §3, §4.1, §4.9, §4.10, §6 · `context/lib/scripting.md` §12 · read at a478322a

**Sequence:** first stride after map markers (#713). Stride order is recorded in design doc §7 (owner, 2026-12-02).

## Problem
Owner-requested capability, Epic 26. Agents are a primary user of `postretro-tool map`, and today they cannot read a map through it. The only verb is `merge-brushes`. No grammar names an object, so no later verb has a way to say what it acts on. TrenchBroom renumbers entities and brushes on every save, so position is no address. When done, an agent lists, finds, shows and reads any object in a map or a directory of maps. It names each object by a descriptor that survives the author's next save. It sees regions, notes and their contents, draws an orthographic image of any part of a map, and reads what the author changed since a git revision. Every verb has stable `--json`. Nothing in this stride writes a map.

## Decisions
- **Verbs.** `ls`, `show`, `get`, `find`, `textures`, `stats`, `measure`, `diff`, `changes`, `render`, `refs` and `notes`, plus `postretro-tool map --agent-guide`. All are read-only. `render` writes only the image file it is told to write.
- **`label` names an entity for tooling.** A `label` key, declared through one FGD base class on every class but `worldspawn`. It is not the scripting `name`. The compiler strips it wherever it filters editor keys, so it reaches neither the PRL nor any build-cache identity. It is editor vocabulary, like `_tb_*` (`build_pipeline.md` §Source-format neutrality). Owner decision 3 in the design doc.
- **Descriptors.** Every result prints a descriptor that selects exactly that object again. The printed form is the first unique one of: label; `region:` for a `map_region`'s `name`, `name:` for any other class's; group or layer `_tb_id`; then the geometric form. Geometric forms are an entity's classname plus its origin (point) or bounds (brush); a brush's bounds; a face's brush plus outward normal. A brush whose planes bound no solid takes the bounds of its face points. A label or `name` that is not unique falls through to the next form. Diverges from the design doc: a brush descriptor omits its owning entity, because regrouping in TrenchBroom changes the owner but not the bounds (`research.md`).
- **Ties and numbers.** Objects that share a geometric descriptor all print `~1`…`~k`, in file order. The bare form then matches several and is refused. `~N` is file order, so it does not survive a TrenchBroom save; the agent guide says so. Coordinates print rounded to 1/1000 unit, trailing zeros trimmed, `-0` as `0`. Face normals print to 4 decimals, or as `±x`/`±y`/`±z` when axial. A descriptor matches by its canonical text, so the input is canonicalized the same way.
- **Linked groups.** A label or `name` repeated across the instances of one link resolves within one instance, the innermost when links nest: `group#<instance _tb_id>/label:<l>`. The bare form is refused and the refusal lists the scoped descriptors (owner). The `/` scope takes any term and works on any group.
- **Selections.**
  - A selection is one or more terms, each one shell word, all of which must match. Grammar is under *Agent surface*. `measure` takes a second selection after `--`.
  - `show`, `get` and each `measure` operand need exactly one object. Given more, they refuse with exit 1 and list the candidates' descriptors, unless given `--all`. `get --all` prints the values it finds and exits 1 naming the objects that lack the key.
  - `find` with no match prints an empty result and exits 0. `show` or `get` with no match exits 1. A malformed term exits 2. A missing key, class or texture name suggests close matches.
- **Region membership.** An object is in a region when its own solid overlaps a brush of the region with positive volume. A brush entity is in when any of its brushes is. A point entity is in when its origin lies inside or on the region brush. A face is in when its brush is. A brush with no solid is in no region. Touching faces does not count. A region is never in itself; otherwise regions nest and overlap, and an object in several is in each (FGD comment on `map_region`, #713). `map_region` entities sharing one name form one region. This is the query definition only; locks are reported, not enforced.
- **The index lives in memory.** Each run parses the file and builds descriptors and region membership. Nothing is cached on disk. Diverges from design doc §4.10: that index is speed-only. Persisting it waits for a measured cost or a `serve` mode (`research.md`).
- **Object diff.**
  - Pairing order: identity first (label, `name`, region name, `_tb_id`). Then identical content pairs as unchanged. Then an object whose geometric descriptor is unique in both files pairs as changed. Then a geometric object with exactly one translated copy pairs as moved; surfaces compare without texture offsets, so a texture-locked move pairs. Everything else is removed plus added.
  - A paired object reports keys changed, faces retextured, or moved with its old and new descriptor. `_tb_*` keys are not content: grouping, ungrouping or relayering reports a group or layer change only. Entity or brush order alone is no change.
- **`changes`.** Diffs the working file against its version at `<rev>` in the repository that holds the map, wherever the tool runs from. The default `<rev>` is `HEAD`. Results are grouped by region: new and changed objects by the new file's regions, removed ones by the old file's, and objects in no region under one unnamed group. A map with no version at `<rev>` reports every object added. An unresolvable revision, or a file outside a git work tree, exits 2.
- **`render`.**
  - Views are orthographic and unlit. `--plan <z>` cuts horizontally; `--section x=<n>` or `--section y=<n>` cuts vertically. `--elevation <±x|±y>` projects with no cut.
  - Cut brushes fill with a stable colour from their full texture name. Brushes beyond the cut draw as outlines; brushes with no solid do not draw.
  - Entities draw as class glyphs, regions as named outlines, notes as a note glyph.
  - The window is the selection's bounds plus a margin, however many objects it holds, or the whole map. `--descriptors` prints each object's descriptor on the image.
  - SVG or PNG, chosen by the extension given to `-o`; the two show the same drawing. Output bytes are deterministic.
- **`refs <name>`.** Lists every key value in the map that equals the name or holds it as a space-delimited token. It then text-scans the worldspawn `data_script` file and, when a `postretro.toml` is found above the map, every `.ts` and `.luau` file under the mod root, plus each `.js` with no `.ts` of the same stem beside it. Each file is scanned once. Matches are whole words and print with file and line.
- **`measure` and `stats`.**
  - `measure` reports a selection's bounds and summed brush volume. Given a second selection, it also reports the distance between their centres and the gap between their bounds on each axis; a negative gap means overlap. True shape clearance belongs to the spatial-query stride.
  - `stats` counts brushes, faces, entities per class and reflection volumes. It reports fog volumes against the engine's fog cap and flags a count over it.
- **Output contract.** Every verb follows `merge-brushes`' contract (`build_pipeline.md` §Map editing).
  - Order is deterministic: maps by path, then objects in file order. A directory argument walks `*.map` files recursively, skipping TrenchBroom's `autosave/` folders, and each result carries its `file`. A directory with no map gives an empty result.
  - A map in the walk that cannot be read as an editable map exits 2, names it, and prints no partial result.
- **The agent guide is a `docs/` file.** `--agent-guide` prints it, embedded at build time, so the bundle and the binary carry one text. Every command in it runs from an SDK bundle alone (`CLAUDE.md`, Content tooling).
- **Non-goals.**
  - Every mutating verb, the lock test, the lost-write record and the design doc's friction-report template ship with the entity-edit stride.
  - `check`, spatial and play-space queries, and the compile bridge are design-doc step 4.
  - Prefab names and the prefab registry are step 7; `group:` matches group names until then.

### Agent surface
Normative for verb names, term forms, flag names and the descriptor text. `// Proposed design`.

```sh
postretro-tool map ls maps/e1m1.map
postretro-tool map find maps/ class:light in:arrival_hall --json
postretro-tool map show maps/e1m1.map label:east_door_lamp
postretro-tool map get maps/e1m1.map light@1024,512,304 _color        # 255 200 160
postretro-tool map show maps/e1m1.map 'brush[0,0,0..256,256,16]:+z'
postretro-tool map find maps/e1m1.map group#212/label:lamp
postretro-tool map find maps/e1m1.map texture:concrete_* kind:face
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
| `label:<l>` · `name:<n>` · `region:<n>` | `class:<glob>` · `kind:<entity\|brush\|face\|group\|layer>` |
| `group#<id>` · `layer#<id>` | `key:<k>` · `key:<k>=<glob>` · `texture:<glob>` · `link:<id>` |
| `<class>@x,y,z` · `<class>[x,y,z..x,y,z]` | `in:<region>` · `group:<name glob>` · `layer:<name glob>` |
| `brush[x,y,z..x,y,z]` · `<brush>:+z` · `<brush>:(nx,ny,nz)` · `<any>~N` | `bounds:x,y,z..x,y,z` (overlaps) · `<group descriptor>/<term>` (scope) |

Faces are selected only by a face descriptor or `kind:face`. Under `kind:face`, `texture:` matches faces; otherwise it matches brushes holding a matching face. `link:<id>` matches every object inside any instance of that link.

## Acceptance
### Automated
**Descriptors**
- [ ] Every object in every `content/dev/maps` map prints a descriptor that selects exactly that object, faces included.
- [ ] Two brushes with equal bounds print `~1` and `~2`. Each suffixed form selects one; the bare form is refused with exit 1, listing both.
- [ ] Reordering entities and brushes and renumbering `// brush N` comments, as a TrenchBroom save does, changes no descriptor except `~N` among ties.
- [ ] A label repeated across a link's instances prints instance-scoped descriptors. Bare `label:` is refused, listing them; each scoped form selects one entity. A `name` repeated outside any link prints the geometric form.
- [ ] A label or name unique in the file prints as `label:` or `name:`, and label wins over name. A `map_region` with a unique name prints `region:<n>`.
- [ ] A label inside nested linked groups is scoped by its innermost instance, and each scoped form selects one entity. A label repeated inside one instance prints the geometric form (R-13).
- [ ] A brush whose planes bound no solid prints the bounds of its face points and selects itself.
- [ ] Of two lights at one origin, one labelled, the other prints a suffixed form that selects it alone; the bare form is refused (R-15).
- [ ] `group#<id>/class:light` on an unlinked group lists only that group's lights. `link:<id>` lists the members of every instance of the link.
- [ ] Coordinates print to 1/1000 with trailing zeros trimmed and `-0` as `0`. A normal that rounds to an axis prints as the axis. Any spelling that canonicalizes to a printed descriptor selects the same object (R-11).
- [ ] A brush with a plane that carries no face, as in `combat-demo.map` and `kinematic-platform.map`, prints a bounds descriptor that selects it, and each of its face lines prints one that selects that line (R-7).
- [ ] A `label` key on a TrenchBroom group or layer is not printed; the group prints `group#<id>`.

**Selectors**
- [ ] Ambiguous `show` and `get` exit 1 with the candidates; the same selection with `--all` succeeds.
- [ ] No match: `find` exits 0 with an empty result, `show` exits 1. A malformed term exits 2.
- [ ] `get` of a key the entity lacks exits 1 and names a close match. `get --all` over three lights, one lacking the key, prints two values and exits 1 naming the third.
- [ ] `measure a -- b` reports both operands; `measure` with an operand matching two objects is refused, and one matching none exits 1.
- [ ] Faces appear only under a face descriptor or `kind:face`.
- [ ] `find class:ligth` exits 0 with an empty result and suggests `light`. An unknown texture name suggests close matches.

**Regions**
- [ ] A point entity on a region brush's face is in the region.
- [ ] A brush that touches a region only by a face is not in it.
- [ ] A diagonal brush whose bounds overlap a region but whose solid does not is not in it.
- [ ] An object in two overlapping regions, or in a nested pair, lists both. A region is not listed as in itself.
- [ ] `in:<r> kind:face` lists the faces of the brushes in the region. A brush with no solid is in no region.
- [ ] Two `map_region` entities with one name act as one region: an object in either is in it.
- [ ] A region with `locked "1"` reports locked in `show` and `ls`; one without reports unlocked.
- [ ] A brush entity with one brush inside a region is in it; its outside brush is not. A brush meeting a region only along an edge or at a vertex is not in it (R-8).

**Label key**
- [ ] A map compiles to identical PRL bytes with and without `label` keys on point and brush entities, one of them a point entity whose keys reach the map-entity section, mirroring the marker compile test.
- [ ] Adding a `label` to a brush entity changes no brush owner digest the Build Summary reads.
- [ ] A gate parses the FGD and fails when a class other than `worldspawn` does not declare `label`. It passes a class that inherits `label` only through a base, and a fixture class without it fails.

**Diff and changes**
- [ ] Pure reordering diffs empty. A labelled entity moved and rekeyed reports one moved object with its key changes.
- [ ] An unlabelled light whose colour changed reports keys changed. A brush whose geometric descriptor is unique in both files and whose face was retextured reports faces retextured.
- [ ] A brush moved with texture lock, its offsets shifted, reports as moved.
- [ ] Grouping three unlabelled lights reports one group added and no light changed; moving one to a layer reports a layer change only (R-19).
- [ ] Grouping three world brushes reports one group added and no brush changed; their descriptors are unchanged. Ungrouping reports the group removed (R-14).
- [ ] A unique translated copy reports as moved. Two identical copies both moved report as removed plus added. A retextured face reports on its brush.
- [ ] Respelled numbers, reordered keys within an entity, reordered faces within a brush and CRLF line endings change no descriptor and diff empty (R-1).
- [ ] `diff b a` reports the mirror of `diff a b`. One object against two translated copies pairs in neither order (R-2).
- [ ] Three identical lights against two report one removed and nothing added (R-3).
- [ ] `changes` with no `--since` compares against `HEAD`. A map untracked at the revision reports everything added.
- [ ] An unknown revision exits 2; a file outside a git work tree exits 2.
- [ ] Removed objects group by the old file's regions and others by the new file's. An object in two regions lists under both.
- [ ] `changes` on a tracked map gives one result run from the repository root, from a subdirectory, with an absolute path, and from inside another repository (R-4).

**Render**
- [ ] A plan cut through a brush fills it; a brush wholly below the cut draws as an outline; a brush wholly above it, or with no solid, does not draw.
- [ ] `--section x=<n>` through a brush fills it, and a brush wholly on the near side does not draw. `--elevation +x` cuts nothing and draws every brush with a solid as an outline.
- [ ] SVG and PNG of one request show the same objects. With `--descriptors`, every drawn object's descriptor appears in the SVG text.
- [ ] Rerunning a render writes identical bytes.
- [ ] Each brush the SVG fills has its fill colour at that fill's centre pixel in the PNG of the same request.
- [ ] Two textures of one collection fill in different colours. A render whose selection holds many objects draws their bounds' window and is not refused.

**Other verbs**
- [ ] `refs` finds a name in a trigger's target key, as a token of `_tags`, and in the data script. `door` does not match `door_east`.
- [ ] Without a project, `refs` scans the map and its data script only.
- [ ] `stats` counts `fog_volume`, `fog_lamp` and `fog_tube` together; 16 is not flagged and 17 is (R-23).
- [ ] `notes` lists each note's text, regions and nearest objects.
- [ ] When the data script lies under the mod root, `refs` prints each of its matches once (R-9).
- [ ] `refs` skips a `.js` with a `.ts` of the same stem beside it, and scans a lone `.js`.
- [ ] `refs` over a directory of two maps in one project prints each script match once (R-22).
- [ ] `refs` finds the project by walking up from the map: run from project B on a map in project A, it scans A's scripts only (R-10).
- [ ] `measure` of two 64-unit boxes 32 apart on x reports distance 96 and gaps 32, -64, -64. Overlapping brushes of one entity sum both volumes (R-12).
- [ ] `textures` lists each texture once with its face count; a quoted name with a space counts as one texture.

**Contract**
- [ ] Every verb, under `--json`, prints exactly one JSON object for success, refusal and bad input. Golden files cover each verb.
- [ ] A directory walk orders results by path, then file order. One unreadable map in the walk exits 2 and names it, printing no partial result.
- [ ] No verb changes a map's bytes or modification time. `render` writes only its `-o` path.
- [ ] `--agent-guide` prints the `docs/` file byte for byte. Every command in the guide parses as a valid verb and selection.
- [ ] Each command in the guide, run against a fixture map holding the objects it names, exits with the status the guide states.
- [ ] `show` over a directory where two maps each hold the label exits 1 and lists both with their files (R-5).
- [ ] A walk over a directory holding a link to its parent finishes and lists each map once (R-6).
- [ ] A walk skips an `autosave/` folder holding an unreadable map. `find` over a directory with no map gives an empty result and exits 0; `show` over it exits 1.
- [ ] The agent guide states that `~N` follows file order and does not survive a save, which way a section looks, and what a cut on a face plane draws. No command in it invokes `cargo` or names a `content/dev` path.
- [ ] Run in a project, no verb creates or changes a file under the project root, the map's directory or the working directory, except `render`'s `-o` path.

**Measure and report**
- [ ] Cold `find` and `show` wall time on a stress fixture of ten times the largest reference level (about 67,000 brushes), built by tiling a named dev map and not committed, split into parse, index and query: median of five fresh processes, release build, one thread, machine class recorded. Reported, not gated; it decides whether a persisted index is next.

### Manual
- [ ] In TrenchBroom 2026.2, `label` shows in the inspector on a point and a brush entity and survives a save. On a protected `label` in one linked instance, record whether the other instances take a change to it.
- [ ] In TrenchBroom 2026.2, a group's and a layer's `_tb_id` survive a save, and survive regrouping other objects.
- [ ] A fresh agent session, given only `--help` and `--agent-guide`, finds the lights in a named region, reads their colours, renders the region's plan, and names three objects from the image by descriptor.

## Path
- **Reuse.**
  - `document::Document`, `Entity`, `Brush` and `Face` are the lossless parse; read verbs add no parser.
  - `geometry::Solid::from_planes` builds brush solids in `f64`; it refuses a brush with a faceless plane, which dev content holds (R-7).
  - `selection::Selection` and `Scope::Tangled` hold link-set and group resolution, today shaped for merging.
  - `merge::linked` holds the instance-copy proof.
  - `output::Output` and `Failure` are the JSON envelope.
  - `project::Project::discover` finds the project.
  - `sdk_dist/copy.rs` already shells out to `git`.
  - `postretro_level_format::fog_volumes::MAX_FOG_VOLUMES` is the fog cap.
- **Precedents.**
  - The `label` drop goes in `parse.rs` `is_runtime_map_entity_key`, which today drops only `RESERVED_MAP_ENTITY_KEYS` and `_tb_*`.
  - The Build Summary's brush owner digest reads entity keys separately (`brush_sources.rs`); `label` leaves it too.
  - `git show <rev>:<path>` reads the path from the repository root (R-4).
  - Compile parity: `crates/level-compiler/tests/map_markers_compile.rs`.
  - FGD gate: `crates/xtask/src/editor_tag_gates.rs`.
- **Module shape.** Follows design doc §6.1 for View, Map metadata, Index, Selection, Queries, Drawing and Front ends, except that Index holds no disk cache or staleness rule. Today's `selection.rs` is merge scoping; split it rather than overload it.
- **Rival.** A persisted on-disk index first, per the design doc. Rejected: it adds a cache format and staleness rules before any measurement says a parse is slow.
- **First slice.** View, descriptors, `ls`, `show` and `find`, with the round-trip test over every `content/dev` map. It falsifies the riskiest assumption: that descriptors are unique and stable on real content.
- **Render.** The workspace already carries `png`. The executor chooses between a small embedded rasterizer with a bitmap font and an SVG rasterizer crate. A new crate dependency is reported in the plan of record.

## Open questions
- Which way a `--section` looks, and what a cut exactly on a face plane draws — **delegated**: the executor picks, states it in the agent guide, and reports it in the plan of record.
- Exact `ls` and `show` field sets beyond the design doc's §4.1 rows — **delegated**: the executor pins them in the golden files and reports them in the plan of record.
