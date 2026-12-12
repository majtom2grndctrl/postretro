# E26--map-cli-leaks — plan of record

mode: compact
status: done
read at: 67d84842

## Corrections
- Brief `read at` 1f9cf67f0 → no file under `crates/` or `docs/` changed between it and 67d84842; the grounded Decision reads stand.
- Path: "the tool matches records to entities by authored origin" → `prl-build` reports each entity seed's file-order entity index beside its classname and authored origin. Both parsers number entities in file order (`parse.rs` keeps markers in the per-entity lists for exactly this; the tool's `EntityView::source` is the document index), so the tool matches by index and checks the classname. Two lights at one origin (R2) need no tie-break.
- Path: the probe is `map_max + 1` over *leaf* bounds, and the world box carries 1 m slack past the brush bounds (`brush_bsp.rs` `WORLD_AABB_SLACK`). A solid leaf's region lies inside one brush, so it holds no point past that brush's bounds; no ordinary map puts the probe in solid. As research.md allows, the probe-in-solid rows are proved on a synthetic tree (compiler) and on the tool's translation of a `probe: solid` report, separately.

## Delegated answers
- TrenchBroom 2026.2 point-file format — `lib/TbMdlLib/src/PointTrace.cpp` `loadPointFile` at tag `v2026.2` (4c756be1) reads every whitespace-separated float in triples and refuses fewer than two distinct points. The tool writes one `x y z` line per point: the seed's point, then the path, so a path of one centre still draws a line.
- Record shape and channel — `prl-build <map> --leaks [--leak-from x,y,z]…` prints exactly one JSON object on stdout and nothing else; its log goes to stderr. Exit 0 when the check ran, whatever it found; a map it rejects exits non-zero with the compiler's message on stderr. The object: `probe` (`empty` | `solid`) and `seeds`, one per seed in order (entity seeds in file order, then `--leak-from` points in argument order), each with `entity` (file-order index) and `classname`, or `from` (argument index); `origin` in map units (an entity's as authored); `outcome` (`sealed` | `leaks` | `outside` | `solid`); `path` in map units.
- Tolerances — a seed within 1 mm of a face counts as in empty space (`buried_lights.rs` precedent); a path centre or seed counts as outside the brush bounds only past 1 mm (R5).

## AC-to-proof

| AC | Proof | Status | Result |
|---|---|---|---|
| A1 sealed light → no leak, exit 0; opened wall → light, region, path point in the opening, exit 1 | tool process test `map_leaks` (sealed / opened fixtures) | achievable as stated | pass — `map_leaks::a_sealed_room_reports_nothing_and_the_same_room_opened_reports_its_light` |
| A2 entity-less leaking room: entity seeds report nothing; `--from` inside reports; same point sealed reports nothing; `--from` in solid skipped and noted | tool process test | achievable as stated | pass — `map_leaks::from_finds_a_room_no_entity_reaches_and_skips_a_point_in_solid` |
| A3 probe in solid refuses, exit 1, `refused`; a leak's `--json` holds records | compiler unit test on a synthetic tree (probe outcome); tool unit test translating a `probe: solid` report; process test for the leak JSON | achievable as stated (refusal proved by parts, research.md) | pass by parts — `leaks::tests` synthetic probe-in-solid; `map_leaks::a_probe_in_solid_refuses` (stand-in compiler); leak JSON in `map_leaks` |
| A4 path points within brush bounds; opening point matches map units | compiler leak test + tool process test | achievable as stated | pass — `leaks::tests` opened path within bounds; `map_leaks` path points in map units |
| A5 opening through outermost wall keeps the opening point on the bounds face; only centres past tolerance outside (R5) | compiler leak test | achievable as stated | pass — `leaks::tests` (opening centre on the bounds face kept) |
| A6 `player_spawn` on floor beside a crate reported by `show`'s descriptor; light flush on wall reported; build warning prints authored origin (R1) | tool process test + compiler CLI test | achievable as stated | pass — `map_leaks::a_spawn_on_the_floor_and_a_light_flush_on_a_wall_leak_by_their_descriptors`; `leaks_cli` warning prints the authored origin |
| A7 two lights at one origin each once by own descriptor; file order then `--from`; `.pts` first path; two runs identical (R2) | tool process test | achievable as stated | pass — `map_leaks::twin_lights_report_once_each_in_file_order_then_from_and_runs_repeat` |
| A8 leak-only run writes nothing (map folder, baked root, cache); `--pointfile` writes / does not write and leaves existing | compiler CLI test + tool process test | achievable as stated | pass — `leaks_cli` leak-only writes nothing; `map_leaks::leaks_writes_only_its_point_file_and_leaves_an_earlier_one_when_none_has_a_path` |
| A9 absent cache stays absent; over-budget cache with another map's entries byte-unchanged; no output folder; no stdin | compiler CLI test | achievable as stated | pass — `leaks_cli` (absent cache stays absent, over-budget cache byte-unchanged, stdin open and unread) |
| A10 ordinary build warns once per leaking entity (classname, map-unit origin); sealed warns none; `--fail-on-leak` fails leaking, passes sealed | compiler CLI test | achievable as stated | pass — `leaks_cli` build warns once, `--fail-on-leak` fails leaking and passes sealed |
| A11 `leaks --help` and guide say openings to the void, not dropped faces; guide's run-after-brushwork and `--from` advice; `level_design.md` names warning, flag, `.pts` | tool unit test on help and docs text | achievable as stated | pass — `guide_tests::leaks_help_and_level_design_say_what_leaks_finds`, `guide_tests::agent_guide_states_required_facts` |
| A12 `--from 1,2`, `--from a,b,c` exit 2 `input`; missing `prl-build` and a rejected map (`always_active` 2) exit 2 `input` with the compiler's message | tool unit + process tests | achievable as stated | pass — `map_leaks::bad_points_a_missing_compiler_and_a_rejected_map_exit_2` |
| A13 no point entity and no `--from` refuses naming `--from`; every seed in solid refuses | tool process test | achievable as stated | pass — `map_leaks::a_run_with_no_seed_to_test_refuses_naming_from` |
| A14 `map_note` not reported; light outside brushes reported as outside, no path; `--pointfile` first path or none | tool process test | achievable as stated | pass — `map_leaks::leaks_writes_only_its_point_file_and_leaves_an_earlier_one_when_none_has_a_path` (note-outside fixture) |
| A15 `--fail-on-leak` fails a probe-in-solid build naming why; without it the build passes with today's warning | compiler unit test of the gate on a synthetic tree (see Corrections) | achievable as stated (proof by parts) | pass by parts — `leaks::tests` gate on a synthetic tree names the probe; the build without the flag reaches no gate (`partition_stage` calls it only under `--fail-on-leak`), and the probe-in-solid warning is the existing `flood_exterior` one, unchanged. No end-to-end build test: an ordinary map cannot put the probe in solid |
| A16 agent-surface `postretro map leaks` lines run in the guide test with stated exits; `prl-build … --fail-on-leak` runs in a compiler CLI test on leaking and sealed fixtures | guide test + compiler CLI test | achievable as stated | pass — `guide_tests::agent_guide_prints_doc_and_its_commands_exit_as_stated` (three `leaks` lines, exit 0 on the guide's sealed map); `leaks_cli` runs `--fail-on-leak` on leaking and sealed fixtures |
| M1 TrenchBroom 2026.2 Load Point File draws the path out through the opening | owner, in TrenchBroom | manual | pass — owner, on Windows: `opened.map`'s point file drew the line through the hole |
| M2 fresh agent with only `--help` and `--agent-guide` finds a planted leak in an entity-less room and names the opening | owner, agent trial | manual | pass — agent trial in the session, below |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Compiler leak core: void reach with parents, seed records from the Quake adapter, map-unit inverse, seed lookup with 1 mm tolerance, path to bounds; unit tests on synthetic trees and small maps (opening point, R1, R5) | integrating executor | — |done: `leaks::tests` (11 pass) |
| 2 | `prl-build --leaks` / `--leak-from`: JSON on stdout, skipping precheck, cache, chart dump, data script, telemetry; CLI tests (A8, A9) | integrating executor | 1 |done: `leaks_cli` (4 pass), `leak_report::tests` |
| 3 | Ordinary build: per-entity warning, `--fail-on-leak`, help text; CLI test (A10, A16) and gate unit test (A15) | integrating executor | 1 |done: `leaks_cli`, `leaks::tests` |
| 4 | Tool `map leaks`: args, `prl-build` run, translation, descriptors and regions, exit statuses, `--pointfile`, help; process tests | integrating executor | 2 |done: `map_leaks` (8 pass) |
| 5 | Docs: `map-agent-guide.md`, `level_design.md`; guide test runs the leaks lines; context `not built yet` markers | integrating executor | 4 | done: `guide_tests` (7 pass; the guide's map gains a sealed hull and the mover's waypoints so `prl-build` accepts it). The `build_pipeline.md` markers move at land-the-plane with the other `context/lib/` edits |
| 6 | Preflight, review panel, fix loop | integrating executor | 5 | done: preflight green; one review round (solo multi-lens reviewer, diff under 2,500 Rust lines), fixes applied, focused retests green |

## Review loop

Round 1: one read-only reviewer ran the tracer, contract, adversarial and hygiene lenses (owner rule: under 2,500 changed Rust lines). No 🔴.

Acted on:
- The stale-map guard matched classname only → the tool now compares the map's bytes after the compiler's read with those it parsed, and exits 2 when a save landed between (`map_leaks::a_map_saved_mid_run_and_an_unknown_outcome_exit_2`).
- A point-file write failure exited 2 and lost the report → it is noted under `notes` and the leaks still report (`map_leaks::a_point_file_that_cannot_be_written_is_noted_and_the_leaks_still_report`).
- An unknown `outcome` passed as sealed → malformed report, exit 2.
- An entity with no classname failed every run → `unknown`, the compiler's name for it, matches an empty classname.
- A leak with no path inside the bounds was undocumented → help and guide name it; `--pointfile` notes why it wrote nothing.
- "the first leak's path" → "the first leak that has one", in help and guide.
- No changelog entry → added under Unreleased.
- `map_leaks` could run a stale `prl-build` → it builds once per run.
- Drift: `quake_map.rs` header, `full_exterior_flood` doc, `SeedOutcome::Leaks` wording; the tolerance reuses the buried-light constant; region-of-a-point rule kept in `Meta::regions_holding` alone.

Round 2, on the fix commit alone (adversarial and contract lenses). No 🔴. Acted on:
- 🟡 Regression: an entity with `"classname" ""` failed, since the compiler names only a missing key `unknown` → the tool compares the key's value, `unknown` when absent (`map_leaks::entities_with_no_or_an_empty_classname_pair_with_the_compiler`).
- The byte guard now runs before a compiler rejection is reported, so a save that breaks the map mid-run reads as a changed map.
- A failed point-file write over an earlier file says the earlier path is still there.
- Each stand-in compiler gets its own file (exec right after a rewrite can meet "text file busy").
- The empty-path note is asserted on the `note-outside` fixture.
- Help names the write-failure note; help and guide list a report from another SDK's `prl-build` under exit 2.

Stopped after round 2: its fixes are small and each is under a test.

Left:
- `map_leaks` builds `prl-build` for debug or release only; under a custom `--profile` it reads that profile's folder unbuilt.
- The compiler and the tool read a malformed origin differently (`"1 x 2 3"`); both parsers predate this brief, and the byte guard keeps it from misreporting a seed's identity.
- `entity_seed` scans entities per record (O(entities × seeds)); small at map scale.
- `build_pipeline.md` *(not built yet)* markers move at land-the-plane.

## M2 trial

A fresh agent got only the built `postretro` and `prl-build` and one map: the `annex` fixture without its `annex` region, as `station.map`. The hall holds the map's only entity, a light, and is sealed. A second room, with no entity and no region, has a 64×64 opening in its +x wall (x 256–272, y 608–672, z 32–96). The hand-off: "check whether it leaks; if it does, tell me exactly where the hole is". The agent could learn the tools only from their help and the guide.

Result: pass, 14 commands. A plain `leaks` exited 0. The agent listed the brushes, found the second room, and reran with `--from 128,640,64 --pointfile`, which exited 1 with the path 256,640,64 → 272,640,64. It then named the opening exactly, with its centre, and wrote the `.pts` file.

Friction it reported:
- `postretro --help` still describes `map` as "Edit a TrenchBroom .map in place" and lists only `merge-brushes`, so `leaks` shows only under `postretro map --help`. This predates this brief. Fixed at the owner's request: the `map` entry names every read and edit command, and `guide_tests::top_level_help_names_every_map_command` holds it to the verb lists.
- `leaks` gives no warning that an enclosed space went untested. The agent worked out the second room from `find kind:brush`.
- The path gives the line through the opening, not its size. The agent used `measure` on the brushes on either side.
- `seed: none` beside a `from` point read at first as "nothing tested".
- `map --help` plus `--agent-guide` is about 35 KB; the agent's tool truncated it.
- An artifact of the trial setup: the guide's friction-report template lives in a bundle's `docs/`, which the trial folder did not hold.
