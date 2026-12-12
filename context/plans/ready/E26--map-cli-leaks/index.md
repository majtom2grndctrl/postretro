# E26--map-cli-leaks

Brief · compact · Epic 26 · reads: `context/lib/build_pipeline.md` §Source-format neutrality, §Map editing, §Read surface · `context/research/map-editor-cli.md` §4.7, §6.1 · `context/research/level-compiler-leak-notes.md` · read at 1f9cf67f0

**Sequence:** fourth stride of Epic 26, after Entity edits and ahead of `E26--map-cli-brush-geometry`, whose manual rows run `leaks`. It takes from design doc §7's step 4 only `compile`'s leak finding (owner, 2026-12-11).

## Problem
Observed defect, with the capability that cures it (owner, 2026-12-11). The compiler floods the outside of a map through its portal graph and drops every face in a leaf the flood reaches. It warns only when no empty leaf is left inside, or when its outside probe lands in solid, and it names no place (`visibility::find_exterior_leaves`). So a leaking room added to a sealed map loses its geometry with no message: an author finds the hole by playing, and an agent that builds rooms cannot find it at all. When done, `postretro map leaks` reports every entity or named point the outside reaches, with its path out; an ordinary build names each leaking entity; and an author loads the path into TrenchBroom.

## Decisions
- **`leaks` is a read verb.** `postretro map leaks <file.map> [--from x,y,z]… [--pointfile] [--json] [--prl-build <path>]`. It writes nothing unless `--pointfile` is given.
- **Seeds.** Every point entity the build keeps whose origin lies in empty space, and every `--from` point. Map-tooling markers such as `map_note` are not seeds: the build drops them, and a build cannot warn about one. A seed in solid is skipped and noted. `--from` checks a room no entity reaches: the interior portal graph can split, so a room floods while every entity's leaf stays dry (leak notes, trap 2), and a room an agent just built holds no entity at all.
- **The test reads the void flood.** A seed leaks when the flood from the outside probe, over the full tree's portals, reaches its leaf. The test computes that reach itself and never reads the build's exterior set: if the build adopts the id-Tech fill (void-reachable less entity-reachable), a test bound to that set would stop finding leaks.
- **Records.** Each leak names its seed (the entity's descriptor, or the `--from` point), the regions it lies in, and its path: the shortest chain of empty leaves from the seed to the outside, as the centres of the portals it crosses. The path stops at the map's brush bounds: the first centre outside them ends it and is not printed. Portals are not clipped to the world box, so centres past the bounds can lie thousands of units out. A seed outside the brush bounds leaks with no path, and its record says it lies outside the map.
- **Units.** The `format/` adapter converts seeds and path points back to map units before they leave `prl-build` (`build_pipeline.md` §Source-format neutrality), so the tool never converts. The tool prints them rounded as the read surface rounds.
- **Exit status.** 0 when no seed leaks; 1 when one does, as `--check` exits 1 on changes. Two cases refuse, exit 1, naming why: a map whose outside probe lands in solid, and a run that tests no seed, which names `--from`. `--json` tells a refusal from a leak by `error.kind`. A bad argument, a map the tool cannot read, a missing `prl-build`, or a map `prl-build` rejects exits 2, `error.kind` `input`, carrying the compiler's message.
- **Point file** (settles `drafts/geometry-integrity-validation` item 5). `--pointfile` writes `<map>.pts` beside the map: the path of the first record that has one, in the format TrenchBroom's Load Point File reads. With no path to write it writes none; an existing `<map>.pts` is left in place and noted.
- **`prl-build` leak-only mode.** It parses, partitions and floods, returns the leak records without baking, and stops. Its seeds are the map's point entities and any the tool adds. It writes no PRL, no baked material and no cache entry. Tool-internal: `prl-build --help` documents it; `docs/` does not.
- **Builds warn per leak.** An ordinary build warns once per leaking point entity, with its classname and origin in map units, beside the whole-map warning it keeps. `--fail-on-leak` fails a build with a leak, item 5's hard-error opt-in, and fails one whose outside probe lands in solid, naming why: an opted-in gate that cannot tell does not pass. Without it a leak stays a warning.
- **A separate process.** The tool runs `prl-build`, found beside the tool or named by `--prl-build` as its other helper-running commands take it, and translates what comes back; it never runs a compiler stage itself (design doc §4.7, §6.1). Its in-process uses of the compiler crate (`verbs/edit/light.rs`, `model_textures.rs`) call helpers outside the pipeline.
- **What a leak is not.** `--help` and the guide say `leaks` finds openings to the void, not holes where the compiler dropped a face: a dropped face leaves the portal graph sealed. `drafts/geometry-integrity-validation` owns those.
- **Docs.** `docs/map-agent-guide.md` gains `leaks` and tells an agent to run it after any edit to brushwork, with `--from` inside any room it made that holds no entity. `docs/level_design.md` names the build warning, `--fail-on-leak` and loading `<map>.pts` in TrenchBroom.
- **Non-goals.**
  - Clipping portals to the world box (leak notes, latent bug). It changes every build's portal graph; the path stops at the map's bounds instead.
  - The id-Tech fill for the build's exterior set. Naming the leak cures the observed defect; which faces a build keeps is a separate change to every build's output.
  - The rest of `compile`, and `shot` (design doc §4.7): cells and portals per region, SH demand, the occluder report.
  - One point file holding several leaks: TrenchBroom draws one path per point file, and an author fixes one leak and reruns.

### Agent surface
Normative for verb, argument and flag names. `// Proposed design`.

```sh
postretro map leaks maps/e1m1.map
postretro map leaks maps/e1m1.map --from 256,192,96 --json
postretro map leaks maps/e1m1.map --pointfile
prl-build maps/e1m1.map --fail-on-leak
```

## Acceptance

### Automated
- [ ] A sealed room holding a light reports no leak, exit 0. The same room with a wall opened to the void reports the light, its region and a path with a point inside the opening, exit 1.
- [ ] A leaking room added to an otherwise sealed map, holding no entity: entity seeds report nothing, and `--from` a point inside it reports the leak. The same point in a sealed room reports nothing. A `--from` point in solid is skipped and noted.
- [ ] A map whose outside probe lands in solid refuses, exit 1, `error.kind` `refused`; a leak's `--json` holds the records instead.
- [ ] Every path point lies within the map's brush bounds; on a fixture with a known opening, the point in the opening matches its map-unit coordinates.
- [ ] On a fixture whose opening is cut through the map's outermost wall, the path keeps the opening's point on the brush bounds' face; only centres past a stated tolerance are outside (research R5).
- [ ] A leaking room whose only entity is a `player_spawn` resting on its floor, beside a crate on that floor, reports the `player_spawn` by the descriptor `show` prints for it, exit 1; a light flush on a wall of a leaking room is reported, not skipped as in solid; the ordinary build's warning for that `player_spawn` prints its origin as authored (research R1).
- [ ] Two leaking lights at one origin are reported once each, each by its own descriptor; records list entity seeds in file order, then `--from` points in argument order, and `--pointfile` writes the first record's path; two runs print identical output (research R2).
- [ ] A leak-only run writes nothing: the map's folder, the baked root and the cache are byte-unchanged. `--pointfile` writes `<map>.pts` with the path; with no leak it writes none and leaves an existing one.
- [ ] A leak-only run leaves an absent cache folder absent, and leaves a cache over its budget, holding another map's entries, byte-unchanged; it creates no output folder and reads no stdin.
- [ ] An ordinary build of the leaking fixture warns once per leaking entity, with classname and origin in map units; the sealed fixture warns of none. `--fail-on-leak` fails the leaking build and passes the sealed one.
- [ ] `postretro map leaks --help` and the guide state that `leaks` finds openings to the void, not faces the compiler dropped; the guide tells an agent to run it after any edit to brushwork, with `--from` in any room it made that holds no entity; `docs/level_design.md` names the build warning, `--fail-on-leak` and loading `<map>.pts`.
- [ ] `--from 1,2` and `--from a,b,c` exit 2, `error.kind` `input`. With no `prl-build` beside the tool and no `--prl-build`, and on a map `prl-build` rejects (`always_active` 2), `leaks` exits 2, `error.kind` `input`, carrying the compiler's message.
- [ ] A map with no point entity, run without `--from`, refuses, exit 1, `error.kind` `refused`, naming `--from`; so does a run whose every seed lies in solid.
- [ ] A `map_note` inside a leaking room is not reported; a light placed outside the map's brushes is reported as outside, with no path; `--pointfile` writes the first path among the records, or none when no record has one.
- [ ] `--fail-on-leak` fails a build whose outside probe lands in solid, naming why; without it that build passes with the warning it prints today.
- [ ] The agent-surface block's `postretro map leaks` lines run in the guide test, each with the exit status the guide states; `prl-build … --fail-on-leak` runs in a compiler CLI test on the leaking and sealed fixtures.

### Manual
- [ ] Owner, TrenchBroom 2026.2: Load Point File on a leaking map's `<map>.pts` draws the path out through the opening.
- [ ] A fresh agent holding only `--help` and `--agent-guide` finds a planted leak in a room with no entity and names the opening.

## Path
- Seams: the flood and its probe (`visibility::find_exterior_leaves`); where it runs, inside partitioning and ahead of face extraction (`pipeline/runtime_cells.rs` `full_exterior_flood`, from `pipeline.rs` `run_after_parsing`); the portals (`portals::generate_portals`, `make_node_portal`); the map-to-engine position transform (`parse.rs` `quake_to_engine`, `map_format.rs` `units_to_meters`) and the canonical entity point (`format/quake_map/entity_origin.rs`); `prl-build` arguments (`args.rs` `parse_args_from`).
- Before the partition, `main.rs` prechecks the output folder (it may prompt and create it) and opens the stage cache, which prunes and starts a use journal. `pipeline.rs` prepares `--chart-dump` and resolves the `data_script` path. The leak-only mode skips all four.
- The mode's flag names and its channel to the tool are the executor's. `prl-build` already prints its warning summary on stdout (`logger.rs`), so the records need a clean stdout or a channel of their own.
- A breadth-first walk from the probe that keeps each leaf's parent gives the shortest chain to every seed at once. No new geometry.
- The tool resolves seeds to descriptors and regions with its own read surface; `prl-build` reports coordinates only. A `player_spawn` is held at its feet, 24 units below its authored origin; the tool matches records to entities by authored origin. Precedent for a seed on a face: `buried_lights.rs` counts an origin within 1 mm of a face as empty.

## Open questions
- TrenchBroom 2026.2's point-file format — **delegated**: the executor reads the v2026.2 source and pins it in the plan of record; the manual row confirms it.
- The leak records' shape and channel between `prl-build` and the tool — **delegated**.
