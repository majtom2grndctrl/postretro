# E26--map-cli-entity-edits

Brief · resumable · Epic 26 · reads: `context/lib/build_pipeline.md` §Map editing, §Read surface, §Custom FGD · `context/research/map-editor-cli.md` §3, §4.2, §4.10, §6 · `context/lib/scripting.md` §12 · read at 18ad41150

**Sequence:** third stride of Epic 26, after Read surface and Render marks (design doc §7, step 3).

## Problem
Owner-requested capability, Epic 26. Agents read maps through `postretro map` but cannot change one: the only writing verb is `merge-brushes`. To retune a light, place or delete an entity, move an object or act on an author's note, an agent hand-edits the file or regenerates it. Hand edits break TrenchBroom's conventions. Regeneration discards the author's work: in one game project, lights the author removed in TrenchBroom were ported into a generator by hand (design doc §1). When done, an agent sets and clears keys, adds, removes and moves entities, brushes and groups in place, through one edit path that `merge-brushes` shares: untouched bytes stay identical, rewritten text prints as TrenchBroom would, an edit in a linked group lands in every instance, and an edit reaching a locked region refuses unless the author asks to force it.

## Decisions
- **Edit model: mutate nodes, print dirty ones** (design doc §6.2, owner decision 2). The document becomes a tree of entities, keys, brushes, faces and the text between them. Each node keeps its source text. Clean nodes print verbatim; dirty nodes print through one Style module. Every selection in a run resolves once, against the file as read; operations then mutate the tree in order by node. `merge-brushes` moves onto it in this brief with its rule, pool and linked proofs unchanged, and its output stays byte-identical. Byte-range splices retire.
- **Supersedes.** `build_pipeline.md` §Map editing's Bytes row ("no number is reformatted") narrows to untouched nodes; rewritten nodes print through the Style module. §Read surface's open lock test becomes region membership. Design doc §4.10's bounds test, its "no flag overrides it" (owner decision 9, settled here by the owner) and §6.4's record beside the index are replaced below.
- **Style module writes TrenchBroom 2026.2's conventions** (`research.md` §TrenchBroom 2026.2 write conventions). It is the only writer of new or changed text. Numbers print as TrenchBroom prints them. `origin` updates in place. A moved brush prints its faces in TrenchBroom's sorted order. `// entity N` comments renumber when they were TrenchBroom's exact `0..n` sequence, as `// brush N` already do. The `// Generator:` header is never rewritten (owner decision 6). Its tests compare against files TrenchBroom 2026.2 saved after the same edit (owner).
- **One transaction per run** (design doc §6.4). Each operation's preconditions, the lock test among them, read the state the earlier operations leave, and all of them run before anything is written (owner). The transaction then serialises and re-parses. It checks the result against the tree and each operation's postconditions, and saves atomically, refusing if the file changed on disk since it was read. A refusal writes nothing.
- **Verbs: `set`, `unset`, `add`, `remove`, `move`.** Each takes one selection in the read surface's grammar. More than one match refuses and lists the candidates, unless `--all`; no match exits 1. Under `move` and `remove`, an object inside a selected group or brush entity takes the container's operation only and is reported once (owner). `~N` is accepted (owner).
  - `set`/`unset` change entity keys. `*=` and `+=` apply to a number or to each number of a space-separated list; on any other value they refuse. A relative op's result in a key the FGD types `integer` or `color255` rounds to the nearest whole number, halves away from zero, and the report shows the rounding (owner). Any other result is computed in decimal from the digits as written and prints without trailing zeros: `_light_size*=1.1` on `8` writes `8.8` (owner). A relative op on an object that lacks the key refuses the whole run, naming every such object and the FGD default where one is declared; the tool never writes a default for the author (owner). `unset` of a key the object lacks exits 1 with close matches, as `get` does. Keys the tool does not own refuse: `classname`, `origin` (use `move`), `_tb_*`, and `locked` (the author's alone, design doc §4.10).
  - `add` places a point entity at an origin, or a brush entity around existing brushes, which leave their owner with their bytes intact. `--into` names a group or layer; the default layer is the default. A point class given brushes, or a brush class given an origin, refuses, and so does taking an owner's last brush (owner).
  - `remove` takes entities, brushes and groups, a group with its members. Removing worldspawn, a layer, or a brush entity's last brush refuses.
  - `move` translates point entities, brush entities, brushes and groups by a vector, with texture lock always on (owner). Offsets shift as TrenchBroom shifts them, sized by `diff`'s texture rule (`build_pipeline.md` §Read surface). A moved group's `_tb_transformation` composes the translation.
- **FGD check** (owner). The tool embeds `sdk/TrenchBroom/postretro.fgd` at build time, as it embeds the game config, and reads it with `base()` inheritance. On a class the FGD declares, `set` and `add` refuse an undeclared key with close matches; `--undeclared` accepts it. The compiler ignores undeclared keys, so that refusal is the tool's rule. A value outside a `choices` list warns and is written: the engine FGD's own `choices` lists run narrower than what the engine accepts. A value outside the type's plain form refuses, naming each object and the form it takes (owner): in a key the FGD types `integer`, anything but digits with an optional leading minus (`30.0` refuses, suggesting `30`); in a `color255` key, anything but three such numbers in 0–255. The plain form passes every reader PostRetro has, where looser text passes some and fails others. The FGD's types are then the tool's contract and TrenchBroom's, so this brief retypes each typed key whose reader disagrees, `period_ms` (typed `integer`, read as a float) among them (owner). A class the FGD does not declare (a mod class) passes with a warning.
- **Lights check against the compiler** (owner). Each point, spot or sun light the run writes, baked or dynamic, mirrored copies included, runs through the compiler's own per-light translation, the code the build runs, so no rule is copied into the tool. A light the run adds, or one that translated before the run, refuses the run with the compiler's error when it fails after; a light that failed before warns and is written, so an agent can still repair an author's broken light. The translator's warnings stay the build's and are not reported.
- **Renames check references** (design doc §4.2, owner). A `set`, `unset` or `remove` that changes or drops a `name` or `_tags` token that no entity the run leaves still carries refuses when a map reference the run leaves names it, and lists them (owner). A reference to a name or token another entity still carries is left and listed, with or without `--with-refs`. A map reference is a match `refs` finds in any key but the changed key itself, `classname`, `_tb_*` keys, `label`, a note's `text` and another entity's own `name`; the report lists those other matches and leaves them (owner). Script matches warn with file and line, on a rename or a drop, and never refuse (owner). `--with-refs` rewrites a rename's map references; a drop that would refuse refuses even with it.
- **Lock test is region membership** (owner). An operation refuses when any object it adds, changes or removes is in a locked region by the read surface's rule: positive-volume overlap, origin inside or on a region brush. It checks the old place and the new place of a move, and every mirrored copy. The lock fails closed (owner): a brush that is not a closed solid, which belongs to no region when read, counts by the bounds of its face points, whether it is the edited brush or a locked region's own; the report names such a region brush. Editing, moving or removing a locked region's own `map_region` entity or its brushes refuses, and so does giving any `map_region` a locked region's name (owner). A hallway that only touches a locked region at a face is free; authors protect walls by drawing the region over them. `--force-lock` overrides the lock for objects inside locked regions (owner): the run edits them and its report flags every object it changed in one. No flag changes a lock: the region-entity refusals above hold under `--force-lock`, and the tool never writes `locked` (owner).
- **Linked-set policy: mirror like TrenchBroom, or refuse** (design doc §6.5). An operation on an object inside a linked instance runs in every instance, carried by that instance's motion. Objects correspond by child position, as TrenchBroom matches them. Mirrored copies transform origins, brushes and facing keys as TrenchBroom transforms a cloned child. Where TrenchBroom's facing rule for a class cannot be pinned from its source, a mirrored copy that must transform that class's facing key refuses and names the link (design doc §3, refuse, never guess). A selection holding corresponding objects from several instances applies once per correspondence, so a relative op never compounds. An unprotected key ends with the source instance's result in every instance, an instance that lacked the key included, as TrenchBroom's sync leaves it; the report flags each instance whose earlier value differed or was absent (owner). A key that any instance of the correspondence lists in `_tb_protected_properties`, as TrenchBroom's union reads it, changes in each selected instance, from its own value, once; unselected instances keep theirs (owner). A link whose instances are not proved copies, or that nests in another link, refuses the operation and names it. A link whose instances hold only point entities mirrors when its recorded placements carry every origin and facing key, and refuses, naming the link, otherwise (owner). Moving or removing a whole instance is not mirrored.
- **Notes resolve in the same save** (design doc §4.10). `remove` takes notes. `--resolve <note>` on any mutating verb removes that note in the same transaction. A note in a locked region refuses like any other object.
- **Report.** Every mutating verb reports each changed object, mirrored copies included, with its old and new descriptor and what changed. The report is built from the operations, in `diff --json`'s entry shape. It also lists each untouched object whose `~N` descriptor the write shifted, in `diff`'s readdressed entry shape, with old and new descriptor; unlike `diff`, a shift in `~N` alone counts (owner). `--dry-run` prints the report and writes nothing; `merge-brushes` keeps `--check`. The `--json` contract and exit statuses are `build_pipeline.md` §Map editing's.
- **Editor coexistence** (prefab draft, owner 2026-11-23). A write while TrenchBroom runs warns and never refuses. On a platform with no detector, each write says detection is unavailable (owner). Every write names the files it wrote.
  - Lost writes: each write records what the next run needs to report its loss. The record lives in the user cache directory (`directories::BaseDirs`, under the tool's own folder, outside the engine's `ProjectDirs` chokepoint), keyed by the map's canonical path, last write only. No project is needed (`research.md` §Lost-write record).
  - On a later run, any verb that finds the file changed and the recorded edit gone warns, printing the lost objects as `changes` would. The warning repeats on every run until a tool write replaces the record. A file checked out or reverted to before the write counts; the warning says missing or reverted and is information, not an error (owner). The record is advisory: losing it loses only the report.
- **Docs.** `docs/map-agent-guide.md` gains the edit verbs; its commands run from a bundle, and a test runs each one (read-surface precedent). The guide says an agent addresses an object by name or label where it has one, and resolves `~N` again after any editor save or a report that lists it readdressed; passes `--force-lock` or `--undeclared` only when the author asks for it in that task, never on its own judgment (owner); and may pass over a warning it expected at its stage of work, but weighs an unexpected one against its task before going on (owner). The design doc's friction-report template lands in `docs/`. `--help` covers every new verb.
- **Non-goals.**
  - `clone`, `drop`, `attach`, `rotate`, `mirror`, `retexture`, `face`, `to-group`, `to-layer`, `ungroup`, `protect` and `unprotect` are later steps of design doc §4.2.
  - Brush construction and exact rational geometry wait for step 6. A translation keeps TrenchBroom's 0.001 snap.
  - `apply`, recipes and multi-file transactions are step 5.
  - What a reader decides beyond a key's type, outside the light check, is `check`'s, step 4 (owner): a key the compiler requires on another class, including area lights, whose translation needs the brush; and a malformed value a reader takes as unset, as `fog_pixel_scale` does.
  - Reading a project's own FGD: modders extend it by hand (`docs/level_design.md`), and nothing tells the tool where it lives.
  - Creating, renaming or removing layers: layers stay free for what the author hides or locks in TrenchBroom (design doc §4.10), and no step of §4.2 edits them.
  - A persisted index (read-surface decision).

### Agent surface
Normative for verb names, argument order, operators and flag names. `// Proposed design`.

```sh
postretro map set maps/e1m1.map label:east_door_lamp light=300 _color='255 200 160'
postretro map set maps/e1m1.map 'class:light' in:arrival_hall --all 'light*=1.5' --dry-run --json
postretro map unset maps/e1m1.map light@1024,512,304 _light_size
postretro map set maps/e1m1.map name:door_east name=door_north --with-refs
postretro map add maps/e1m1.map light --origin 1024,512,304 light=200 _falloff_range=256 label=hall_fill --into group#212
postretro map add maps/e1m1.map trigger_volume 'brush[0,0,0..64,64,128]' _tags=arena_start
postretro map remove maps/e1m1.map light@0,0,64~2
postretro map move maps/e1m1.map group#212 0,128,0 --resolve map_note@512,512,64
```

## Acceptance

### Automated
**Edit model**
- [ ] Every `content/dev/maps` map and every tool fixture prints byte-identical through parse and serialise with nothing changed.
- [ ] `merge-brushes` output on every fixture its tests use matches, byte for byte, output recorded from the splice path before the move, committed beside the fixtures.
- [ ] After each verb, every entity and brush the operation did not touch is byte-identical, comments, key order, number text and line endings included; only a `// entity N` comment renumbered as the Style rows pin may change. The `// Generator:` header is byte-identical.
- [ ] A transaction built directly with a key set and a move on one object writes both; the second sees the first's result.
- [ ] No byte-range splice path remains in the map tool (grep gate).
- [ ] A transaction whose printed text is made wrong through a test seam fails the re-parse check, refuses, and writes nothing; so does one whose result breaks an operation's postcondition.
- [ ] A file changed on disk during the run refuses and writes nothing; a read-only file refuses.

**Style**
- [ ] Each verb's rewritten text matches, byte for byte, a fixture TrenchBroom 2026.2 saved after the same edit: an added point entity's key layout and `_tb_group`; an `origin` updated in place; a moved brush's snapped points, wrapped offsets and sorted faces.
- [ ] Removing an entity, or adding one `--into` a group, renumbers `// entity N` comments that were an exact `0..n` sequence and leaves any other sequence alone; the added entity lands after the group's last child.
- [ ] `add --into` a custom layer matches, byte for byte, a fixture TrenchBroom 2026.2 saved after the same edit: the entity among that layer's children, carrying `_tb_layer`.
- [ ] Moving a group that holds a nested linked instance matches, byte for byte, a fixture TrenchBroom 2026.2 saved after the same move, every nested group's `_tb_transformation` included (research.md §Ordering O15).
- [ ] `diff` of a brush moved by `move` reports moved, never faces retextured, for a found texture and for a missing one.

**Verbs**
- [ ] `set light*=1.5` over three lights with `--all` scales each once; `*=` on a string value refuses; `+=` on `_color` adds per component.
- [ ] `set light*=1.5` on a light of 303 writes 455 and reports the rounding; `_color*=1.1` on `100 100 100` writes `110 110 110`; `_color+=40 40 40` on `230 200 160` refuses, naming the light.
- [ ] `set '_light_size*=1.1'` on `8` writes `8.8`; `'_light_size+=0.1'` on `0.2` writes `0.3`; `'_light_size*=2'` on `2.50` writes `5`.
- [ ] Two assignments in one run compose in order: `set light=300 'light*=2'` on a light lacking `light` writes 600 (research.md §Ordering O19).
- [ ] `set light=301 'light*=1.5' 'light*=2'` writes 904 and reports each rounding; `set light=451.5 'light*=2'` refuses and writes nothing (research.md §Ordering O20).
- [ ] `set light*=1.5 --all` over lights one of which lacks `light` refuses, writes nothing, and names that light and the FGD default 300.
- [ ] `unset` of a key the light lacks exits 1 and suggests a close match. `unset --all` over lights one of which lacks the key refuses, writes nothing, and names that light with a close match.
- [ ] `set` of `classname`, `origin`, `locked` or a `_tb_*` key refuses.
- [ ] Two lights at one origin: `remove light@…~2` removes the second in file order and leaves the first.
- [ ] More than one match without `--all` refuses and lists them; no match exits 1; a malformed term exits 2.
- [ ] `add` of a point class with brushes, or of a brush class with an origin, refuses. `add` of a brush entity leaves its brushes' face lines byte-identical in the new entity.
- [ ] Removing worldspawn, a layer, or a brush entity's last brush refuses. Removing a group removes its members. `add` of a brush entity around another brush entity's last brush refuses.
- [ ] A selection holding a group and its members, and a brush entity and its brushes, moves each object once under `move --all`, and `remove --all` removes each once; the report lists each object once (research.md §Ordering O1).
- [ ] Three lights at one origin: after `remove light@0,0,64~1`, the untouched light that printed as `~2` is reported readdressed as `~1`, and the one that printed as `~3` as `~2`.
- [ ] An `add` of a light earlier in file order than an untouched light at the same origin reports the untouched one readdressed from `~1` to `~2`; a `move` of one of two lights at one origin reports the other readdressed to its untied descriptor.
- [ ] `--dry-run` writes nothing and prints the same report a real run prints.
- [ ] Each command in the Agent surface block runs against a committed fixture and exits 0, and the map it leaves compiles.

**FGD**
- [ ] On `light`, an undeclared key refuses with a close match; `--undeclared` accepts it; `label` is accepted.
- [ ] A value outside a `choices` list warns and is written. `set light=451.5`, `set light=bright` and `set light=30.0` refuse, the last suggesting `30`; `set light=-30` is written; a `_color` of `256 0 0`, `1.5 0 0` or `255.0 0 0` refuses.
- [ ] The plan of record lists every key the engine FGD types `integer`, `float` or `color255`, with the symbol that reads it; each whose reader disagrees with its type is retyped. `period_ms` is typed `float`, and `set period_ms=33.5` is written.
- [ ] On a class the FGD does not declare, `set` and `add` succeed with a warning.

**Light check**
- [ ] `add light` without `_falloff_range`, and `unset _falloff_range` on a light that has it, refuse with the compiler's message and write nothing; with `_falloff_range=256`, the `add` is written.
- [ ] On a light already missing `_falloff_range`, `set _color=…` warns with the compiler's message and is written; `set _falloff_range=256` on it is written with no warning.
- [ ] Through `link:<id>`, with `_falloff_range` protected and held at 256 and 64, `'_falloff_range+=-100'` refuses with the compiler's message, naming the second instance, and writes nothing.
- [ ] A `set _start_inactive=2` on a light refuses with the compiler's message, as the build does.
- [ ] A light missing `_color` is written with no warning from the translator.

**References**
- [ ] Renaming a `name` a map reference names refuses, listing it. With `--with-refs` it rewrites the map's references. Removing a `_tags` token that a map reference names behaves the same when no other entity carries it; while another entity carries it, the removal succeeds.
- [ ] Removing an entity whose `name` a map reference names refuses; while another entity carries that `name`, the removal and a rename both succeed, the references left and listed, with or without `--with-refs`. Renaming an unreferenced `name` succeeds, its own `name` key never counted as a reference.
- [ ] In a link whose instances each carry a `name` a trigger outside the link targets, removing one whole instance succeeds; removing every instance in one run refuses and writes nothing (research.md §Ordering O16).
- [ ] On entities tagged with their own class name, a `--with-refs` rename of that tag leaves every `classname` unchanged, and dropping the tag succeeds when only `classname` keys and scripts match it.
- [ ] Removing a door and the trigger that references it in one run succeeds.
- [ ] Removing, in one `--all` run, both entities that carry a `_tags` token a map reference names refuses and writes nothing (research.md §Ordering O16).
- [ ] `--with-refs` on an `unset` or `remove` of a `name` a map reference names refuses and writes nothing.
- [ ] A rename whose only matches are in scripts succeeds with or without `--with-refs`, warns with each file and line, and leaves every script untouched; removing an entity whose `name` only a script comment mentions does the same.
- [ ] With `--with-refs`, a rename leaves a group's `_tb_name`, a `label`, a note's text and another entity's equal `name` unchanged, and the report lists each.

**Locks**
- [ ] Editing, adding, removing or moving an object that overlaps a locked region refuses.
- [ ] A hallway brush touching a locked region only at a face moves; so does an object 1 unit outside it.
- [ ] A point entity on a locked region's face refuses.
- [ ] A brush that is not a closed solid refuses when its face points' bounds overlap a locked region, and moves when they touch it only at a face. A `set` or `remove` on a brush entity whose only brush is such a brush refuses the same way.
- [ ] Moving or removing a group one of whose members, at any depth, is in a locked region refuses and writes nothing; so does moving or removing a whole linked instance that holds one (research.md §Ordering O12).
- [ ] Moving or removing one brush of a locked region, addressed as a brush, refuses; so does `add` of a brush entity around it (research.md §Ordering O13).
- [ ] A move from outside into a locked region refuses, and so does a move out of one.
- [ ] Editing a locked region's own keys, or removing it, refuses. The same edits on an unlocked region succeed.
- [ ] With `vault` locked, `set name=vault` on another `map_region`, or `add map_region` with `name=vault`, refuses; with `vault` unlocked, both succeed.
- [ ] A locked region with one solid brush and one brush that is not a closed solid refuses an edit that overlaps only the second brush's face points' bounds, and the report names that brush; so does a locked region whose only brush is not a closed solid.
- [ ] Moving a locked region's entity refuses, and so does editing an entity of a region several entities form when another of them is locked. `add` given a `locked` key refuses.
- [ ] A `set` or `remove` whose mirrored copy sits in a locked region, and a `move` whose mirrored copy lands in one, refuses as a whole and writes nothing.
- [ ] A `--with-refs` rename whose map reference sits in a locked region refuses as a whole (research.md §Ordering O10).
- [ ] With `--force-lock`, each refused edit above to an object inside a locked region is written, and the report flags every object changed in one. Editing, moving or removing a locked region's own entity or brushes, naming a `map_region` into a locked region, and `add` given a `locked` key still refuse and write nothing; no `locked` key changes (research.md §Ordering O13).
- [ ] A map reference held in every instance of a link is rewritten once in each by `--with-refs` (research.md §Ordering O10).

**Linked groups**
- [ ] In a three-instance link, one instance rotated a quarter turn and one mirrored: an `add`, a `set`, a `move` and a `remove` inside one instance land in all three in each instance's frame. The instances still prove copies afterwards.
- [ ] In a link whose instances hold different `light` values, `set light*=2` in one instance writes that instance's result to every instance, and the report flags each instance whose value differed (research.md §Ordering O2).
- [ ] Through `link:<id>`, over instances holding `light` 100, 200 and 300, in file order, `set light*=2` writes 200 to all three and flags the two that differed (research.md §Ordering O2).
- [ ] In a link where one instance lacks `light`, `set light*=2` in an instance that has it writes the result into all, the lacking one included, and flags it; the same op selected in the lacking instance refuses as a missing key (research.md §Ordering O21).
- [ ] A key listed in `_tb_protected_properties`, scaled in one instance, changes there only; scaled through `link:<id>`, each instance's own value doubles once (research.md §Ordering O2).
- [ ] Through `link:<id>`, with `_color` and `light` protected: `_color+=40 40 40` over instances holding `200 200 200` and `230 200 160` refuses, naming the second; `light*=1.5` over 300 and 301 writes 450 and 452 and reports the second's rounding (research.md §Ordering O18).
- [ ] A key protected in the source instance only, and a key protected in a target only, each leave the unselected instance's value unchanged (research.md §Ordering O18).
- [ ] An edit inside a nested link, or inside a link whose instances do not prove copies, refuses and names the link.
- [ ] Moving or removing a whole linked instance changes that instance only. Moving two whole instances of one link in one selection moves each by the vector once and changes no other instance (research.md §Ordering O8).
- [ ] A `move --all` whose selection holds one whole linked instance and a member of another instance of that link leaves the instances proved copies, and reports each object once (research.md §Ordering O14).
- [ ] In the rotated and the mirrored instance, a mirrored entity's `angle` turns as the rule the plan of record pins; a facing key of a class the plan of record leaves unpinned refuses the edit and names the link.
- [ ] A link whose instances hold only point entities mirrors a `set` when the recorded placements carry every origin and facing key, and refuses, naming the link, when one does not (research.md §Ordering O9).

**Notes, report and editor**
- [ ] `--resolve <note>` removes the note in the same write; a note in a locked region refuses the whole operation.
- [ ] A note that is also in the main selection of a `set`, `move` or `remove`, or inside the moved or removed group, is removed once and reported once as removed. `--resolve` naming no object, or an object that is not a note, refuses and writes nothing. With `--force-lock`, a note in a locked region is removed and flagged (research.md §Ordering O3).
- [ ] The `--json` report lists every changed object, mirrored copies included, with old and new descriptor, in `diff --json`'s entry shape, and names the file written.
- [ ] A write while a TrenchBroom process is detected warns and still writes; with none detected, no warning. With detection made unavailable through a test seam, each write says detection is unavailable and still writes.
- [ ] After a recorded write, a file rewritten without the tool's edit makes the next run warn with the lost objects. A cleared cache loses only that warning. The warning repeats on each later run until a tool write replaces the record. A file checked out to its state before the write warns, worded as missing or reverted (research.md §Ordering O11).
- [ ] A file saved again with the tool's edit kept and other objects changed makes no warning. A save that drops part of the edit warns with the dropped objects only. A refused run and a `--dry-run` leave the record as it was; a mutating run on a file whose recorded edit is gone warns, then writes and replaces the record (research.md §Ordering O4–O7).
- [ ] After a `move`, a `merge-brushes` run that merges the moved brush replaces the record, and the next run makes no lost-write warning (research.md §Ordering O17).
- [ ] Tests and the guide's commands write lost-write records under a temporary cache root, never the user's cache; a second write to one map replaces its record, and nothing else accumulates per write. A write through one path to a map and a later run through a symlink or another relative path to it read and replace one record.
- [ ] Every command in `docs/map-agent-guide.md` runs from a bundle and passes its test. The guide names the friction-report template in `docs/`, says that an agent passes `--force-lock` and `--undeclared` only when the author asks in that task, says how to treat expected and unexpected warnings, and says to prefer names and labels to `~N`; `--help` lists every edit verb.

**Scale (measure and report)**
- [ ] On the read surface's stress fixture, on a named machine class, the cold wall time of one `set`, of a `set --all` touching a thousand entities, and of `merge-brushes`, recorded against the read-only baseline; each run edits a copy, and the copy and its lost-write record are removed after.

### Manual
- [ ] Owner, TrenchBroom 2026.2, at build time: save the Style fixtures after each listed edit (about 20 minutes).
- [ ] Owner, TrenchBroom 2026.2: after one run of each verb (a moved Valve 220 brush and a moved group included), open the map, save without changes, and see no git diff.
- [ ] Owner, TrenchBroom 2026.2 open on another map: a write warns and still writes, on macOS and on Windows; a platform with no detector says so in each write.
- [ ] Owner, TrenchBroom 2026.2: after a mirrored `add`, `set` and `move` in a rotated linked group, the map opens with no unlink notice and the instances stay linked.
- [ ] Owner: an agent places and tunes lights in a room. The owner reworks them in TrenchBroom, leaves a note and locks a neighbouring region. The agent's next edit keeps every owner change, resolves the note, and refuses inside the locked region.

## Path
- First slice: the tree with Style printing, proved by byte-identical round-trip and by `merge-brushes` on the tree. It falsifies the riskiest assumption, that the tree keeps every byte while composing. Then `set` with the transaction and the lock test, then `move`, which carries most of the Style risk. Linked mirroring follows, once two verbs run on the tree.
- Rival shape: ship the verbs with edits inside linked instances refusing, and mirror in a later stride. Loses because real content is link-heavy (design doc §1), so most edits would refuse.
- Seams: `research.md` §Where the code stands.
- `crates/xtask/src/label_gates.rs` resolves FGD `base()` inheritance; candidate shape for the tool's own reader, which cannot depend on xtask.
- The compiler's light loop in `parse.rs` calls `quake_map::translate_light`, then `authored_light_start_active` (crate-private). Expose one public per-light check that the loop itself calls, so the tool and the build cannot diverge.
- Files past ~800 lines this extends: `map/verbs/mod.rs` gains verbs. Split it first, behaviour-preserving, in its own commit, along read and edit verbs.

## Open questions
- How TrenchBroom rotates `angle`, `angles` and `mangle` when it transforms a cloned child, and whether a pure translation rewrites the Valve rotation field — **delegated**: the executor reads the v2026.2 source, follows it, and records the rule in the plan of record; an unpinned facing rule refuses as Decisions state (`research.md` §Not verified).
