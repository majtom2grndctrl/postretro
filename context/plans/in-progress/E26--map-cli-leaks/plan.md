# E26--map-cli-leaks — plan of record

mode: compact
status: active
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

| AC | Proof | Status |
|---|---|---|
| A1 sealed light → no leak, exit 0; opened wall → light, region, path point in the opening, exit 1 | tool process test `map_leaks` (sealed / opened fixtures) | achievable as stated |
| A2 entity-less leaking room: entity seeds report nothing; `--from` inside reports; same point sealed reports nothing; `--from` in solid skipped and noted | tool process test | achievable as stated |
| A3 probe in solid refuses, exit 1, `refused`; a leak's `--json` holds records | compiler unit test on a synthetic tree (probe outcome); tool unit test translating a `probe: solid` report; process test for the leak JSON | achievable as stated (refusal proved by parts, research.md) |
| A4 path points within brush bounds; opening point matches map units | compiler leak test + tool process test | achievable as stated |
| A5 opening through outermost wall keeps the opening point on the bounds face; only centres past tolerance outside (R5) | compiler leak test | achievable as stated |
| A6 `player_spawn` on floor beside a crate reported by `show`'s descriptor; light flush on wall reported; build warning prints authored origin (R1) | tool process test + compiler CLI test | achievable as stated |
| A7 two lights at one origin each once by own descriptor; file order then `--from`; `.pts` first path; two runs identical (R2) | tool process test | achievable as stated |
| A8 leak-only run writes nothing (map folder, baked root, cache); `--pointfile` writes / does not write and leaves existing | compiler CLI test + tool process test | achievable as stated |
| A9 absent cache stays absent; over-budget cache with another map's entries byte-unchanged; no output folder; no stdin | compiler CLI test | achievable as stated |
| A10 ordinary build warns once per leaking entity (classname, map-unit origin); sealed warns none; `--fail-on-leak` fails leaking, passes sealed | compiler CLI test | achievable as stated |
| A11 `leaks --help` and guide say openings to the void, not dropped faces; guide's run-after-brushwork and `--from` advice; `level_design.md` names warning, flag, `.pts` | tool unit test on help and docs text | achievable as stated |
| A12 `--from 1,2`, `--from a,b,c` exit 2 `input`; missing `prl-build` and a rejected map (`always_active` 2) exit 2 `input` with the compiler's message | tool unit + process tests | achievable as stated |
| A13 no point entity and no `--from` refuses naming `--from`; every seed in solid refuses | tool process test | achievable as stated |
| A14 `map_note` not reported; light outside brushes reported as outside, no path; `--pointfile` first path or none | tool process test | achievable as stated |
| A15 `--fail-on-leak` fails a probe-in-solid build naming why; without it the build passes with today's warning | compiler unit test of the gate on a synthetic tree (see Corrections) | achievable as stated (proof by parts) |
| A16 agent-surface `postretro map leaks` lines run in the guide test with stated exits; `prl-build … --fail-on-leak` runs in a compiler CLI test on leaking and sealed fixtures | guide test + compiler CLI test | achievable as stated |
| M1 TrenchBroom 2026.2 Load Point File draws the path out through the opening | owner, in TrenchBroom | manual |
| M2 fresh agent with only `--help` and `--agent-guide` finds a planted leak in an entity-less room and names the opening | owner, agent trial | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Compiler leak core: void reach with parents, seed records from the Quake adapter, map-unit inverse, seed lookup with 1 mm tolerance, path to bounds; unit tests on synthetic trees and small maps (opening point, R1, R5) | integrating executor | — |done: `leaks::tests` (11 pass) |
| 2 | `prl-build --leaks` / `--leak-from`: JSON on stdout, skipping precheck, cache, chart dump, data script, telemetry; CLI tests (A8, A9) | integrating executor | 1 |done: `leaks_cli` (4 pass), `leak_report::tests` |
| 3 | Ordinary build: per-entity warning, `--fail-on-leak`, help text; CLI test (A10, A16) and gate unit test (A15) | integrating executor | 1 |done: `leaks_cli`, `leaks::tests` |
| 4 | Tool `map leaks`: args, `prl-build` run, translation, descriptors and regions, exit statuses, `--pointfile`, help; process tests | integrating executor | 2 |done: `map_leaks` (8 pass) |
| 5 | Docs: `map-agent-guide.md`, `level_design.md`; guide test runs the leaks lines; context `not built yet` markers | integrating executor | 4 | done: `guide_tests` (7 pass; the guide's map gains a sealed hull and the mover's waypoints so `prl-build` accepts it). The `build_pipeline.md` markers move at land-the-plane with the other `context/lib/` edits |
| 6 | Preflight, review panel, fix loop | integrating executor | 5 | |
