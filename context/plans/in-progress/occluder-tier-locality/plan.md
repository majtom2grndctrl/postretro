# occluder-tier-locality — plan of record

mode: resumable
status: proposed
read at: 4cc6d6ac8
branch: `occluder-tier-locality`

## Corrections

- Brief read at 5a16b088 → only context docs, plan files and one unrelated engine test (`player_death_surface_tests.rs`) changed since. No compiler, visibility, loader or format source moved. Every cited symbol re-read at 4cc6d6ac8 matches the brief: `CELL_SIZE_CAP_M` has exactly the four readers the Path names (width test, least piece, `grid_lines`, runtime-cells log line); `select_occluder_splitter` ranks occluder, prism, door, cap; `CellSizeCap::splitter` carries the sliver, slab and ancestor guards; `RuntimeCells::of_partition` runs `full_exterior_flood` and then `build`; `MapFormat::units_to_meters` (defined in `map_format.rs`, applied in `parse.rs`) owns the Quake unit scale.
- Study branch `claude/trusting-goodall-z0m31v` is merged with main at 4cc6d6ac8 (a5fcde297), so its prototype diffs cleanly against this branch.
- The study's grid-first width test reads `region_polytope.vertex_aabb()`: the region with its walls and slack. The brief's Decision and P13, P16, P17 read the extent of all the region's open space. That is `OpenSpace::open_bounds_within` on the region's bounds, the box the cap's open-share guard already reads. Building to the Decision. The brief already names this as unmeasured (Path, First slice), so the grid-first phase compares the halls' tests per pose with the study's figures.
- The study's collapse folds a side with no open space in before the door guard and the cap bound, so it undoes door edge planes that have a solid jamb on one side (P4). It draws samples from one RNG stream in tree order (P7, P15) and reads door planes through a process global (P8). Rebuilding all three; see *Delegated answers*.
- First-game maps: the project's current copy on the build machine is at c53b94f; the study swept 8a0ee10. `mechanisms`, `signal_trial` and `kit_gallery_doors` differ; the other eight are unchanged. `tint_study` is now committed there. Per the owner's 2026-12-02 ruling, the three changed maps take their ceilings from a re-run of the study's harness on the current copy (`base`; grid first alone; grid first + section; chosen). The first-game project is never named in this repo.

## Delegated answers

- *Fold rule for a side with no open space (P14)* — fold it into its sibling, but only after the door guard and the cap bound pass. The merged leaf's open space is the other side's. Folding is what lets a pillar's or a wall's solid column merge upward (P5 needs it), and its cost, more solid cells, carries no portal and no walk. The plan's evidence table lists the solid and interior cells of a wall beside open floor before and after.
- *Samples, repeatable (P7, P15)* — each tier leaf and each merged leaf draws its points from its own convex region and open space. The seed is a hash of the leaf's canonical defining planes, quantised as `canonical_plane` and `plane_order` already order them. A pair test seeds from the split plane and the two sides' seeds. A merged leaf draws afresh from its own region; it never keeps survivors from its children. No stream runs in tree order, so a brush elsewhere, brush order, side order or a second compile changes no sample.
- *Door planes reach the pass with the compile (P8)* — `OccluderPartition` carries the door planes beside the tier; the pass takes them as an argument. Nothing is global or thread-local.
- *Share comparisons* — the collapse share is a rational constant (9/10), compared in integers (`seen × 10 ≥ 9 × pairs`), so "exactly the share" is exact (P6). The grid-first open share reuses the cap's slice reading with `SLICE_AREA_TOLERANCE`, as the 0.5 guard does: exactly 0.9 open does not pass (P2). Width is strict past `REGION_CLASSIFICATION_EPSILON` (1 mm), as the study's 1e-3 (P1, P13). The collapse's cap bound refuses a merged open extent past pitch + `REGION_CLASSIFICATION_EPSILON` (P3).
- *Where the numbers live* — `CELL_CEILING_M = 32.0` in the shared stage (`cell_cap.rs`). `MapData` gains `cell_grid_pitch_m: Option<f64>`. The Quake adapter sets it to the largest power-of-two count of units at or under the ceiling (1024 u = 26.0096 m). The shared stage validates it at partition entry: absent → the ceiling; over the ceiling, zero, negative or not finite → a build error naming the pitch. `CellSizeCap` holds the resolved pitch; grid lines, least piece, width test, grid-first width limit, collapse bound and the runtime-cells log line read it. Named constants: `GRID_FIRST_MIN_WIDTH_PITCHES = 3`, `GRID_FIRST_MIN_OPEN_SLICE_FRACTION = 0.9`, `COLLAPSE_MIN_SEEN_SHARE = 9/10`, `COLLAPSE_SAMPLES_PER_LEAF = 12`, `COLLAPSE_PAIRS = 64` (the study's values).
- *Module layout* — grid first stays in `occluder_tier.rs` (one rank) and `cell_cap.rs` (its guard takes a share argument; no thread-local). Section counting lands as the study's `partition/brush_bsp/section_units.rs`, reshaped without env reads. The collapse is a new module, `pipeline/runtime_cells/collapse.rs`, beside its two call sites. New rows go in new test files beside the existing suites: `cell_grid_tests.rs`, `grid_first_tests.rs`, `collapse_tests.rs` under `pipeline/runtime_cells/`, and `section_scoring_tests.rs` under `portals/occluder_tier/`.
- *Uncapped walk for measurement* — `crates/visibility` exposes `portal_traverse_capped` under `test-seams`, as `determine_mirror_visible_cells_capped` does for mirrors. The walk's code is untouched.

## AC-to-proof

Bakes: identical flags before and after per `done/occluder-first-partition/measurement/world-poses/README.md`; first-game levels and the lake at `--sh-probe-spacing 4.0 --lightmap-density 0.25` with `--baked-root` and outputs outside both repositories. Poses and surface samples come from each map's pre-change build and are replayed in every phase.

| AC | Proof | Status |
|---|---|---|
| G1 guard: Quake 1024 u; this phase moves no map | `cell_grid_tests::quake_maps_resolve_a_1024_unit_pitch`; runtime-cells line and the cells, portals and locator section bytes, before and after, on every measured map | achievable as stated |
| G2 rounding at, just over and well under the ceiling | `cell_grid_tests` on the adapter's step function | achievable as stated |
| G3 no pitch → ceiling; pitch = ceiling compiles; bad pitch fails by name | `cell_grid_tests` on a canonical `MapData` through the partition | achievable as stated |
| G4 half-pitch hall, lengthened end piece (P11) | `cell_grid_tests` on the hall fixture | achievable as stated |
| F1 untouched grid square shares a cell (P10) | `grid_first_tests`; the pre-change failure recorded in *Evidence* | achievable as stated |
| F2 occluding walls part points; no interior cell wider than the cap | `grid_first_tests` | achievable as stated |
| F3 exactly 3 pitches inside = pre-change; +1 mm and more takes a line (P1, P13) | `grid_first_tests`, counts recorded from the pre-change build | achievable as stated |
| F4 open share exact vs a hair over (P2) | `grid_first_tests` on the cap's guard seam with a built slice | achievable as stated |
| F5 half-pitch hall takes lines past 3 of that pitch, none at exactly 3 (P1, P11) | `grid_first_tests` | achievable as stated |
| F6 two rooms, each under, together over (P17) | `grid_first_tests` | achievable as stated |
| F7 under inside, over with walls and slack = pre-change (P16) | `grid_first_tests` | achievable as stated |
| F8 guard: no runtime portal touches an exterior cell; exterior cells listed (P9) | `grid_first_tests`; both counts in *Evidence* | achievable as stated |
| F9 guard: grid first alone leaves room-scale and closed-slice fixtures as pre-change | `grid_first_tests`, counts recorded from the pre-change build | achievable as stated |
| S1 attempt 1's A1–A7 | `section_scoring_tests`, ported from the study branch | achievable as stated |
| S2 tiled hall over the limit: no more interior cells with sections counted | `section_scoring_tests`; attempt 1's failure recorded in *Evidence* | achievable as stated |
| C1 split through open floor undone; parted before the pass | `collapse_tests`; pre-pass counts in *Evidence* | achievable as stated |
| C2 wall, doorway wall, too-tall wall keep cells apart | `collapse_tests` | achievable as stated |
| C3 closed door seals; removing a door leaves a third room unchanged | `collapse_tests` and the predecessor door rows with the pass wired into `of_partition` | achievable as stated |
| C4 no cell wider than the cap unless it was | `collapse_tests` over every collapse fixture | achievable as stated |
| C5 one grid square, line to line; kept just over a pitch (P3) | `collapse_tests` | achievable as stated |
| C6 every door plane survives, solid jamb included (P4) | `collapse_tests`; the study's collapse undoing it recorded in *Evidence* | achievable as stated |
| C7 stacked splits both undone (P5) | `collapse_tests` | achievable as stated |
| C8 exact share undone, one pair fewer kept (P6) | `collapse_tests` on the pass's verdict seam, at a pair count the share divides | achievable as stated |
| C9 zero-pair side follows the fold rule (P14) | `collapse_tests`; solid and interior cells listed in *Evidence* | achievable as stated |
| C10 half-pitch hall: no cell wider than that pitch after the pass (P11) | `collapse_tests` | achievable as stated |
| C11 added brush elsewhere, reorder, compile twice (P7, P15) | `collapse_tests` | achievable as stated |
| C12 two compiles on two threads (P8) | `collapse_tests` with a handshake per `testing_guide.md` §Concurrent order | achievable as stated |
| W1 guard: predecessor Automated rows | `cargo test -p postretro-level-compiler --bin prl-build` on the occluder, runtime_cells, brush_bsp, cell_cap, door and portals filters; every re-record listed with both values | achievable as stated |
| W2 guard: `local-edit-warm-builds` rows, RW-22 | that brief's tests, unedited | achievable as stated |
| W3 guard: source gate | `git diff 5a16b088 --` the gated paths, read at preflight; grep that no map key and no env read reaches the tier or the pass | achievable as stated |
| M1 guard: ray grid; no step-cap trip after the last phase | `world_poses_ray_sweep` per map per phase | achievable as stated |
| M2 guard: bake gap | `world_poses_bake_gap` replay per map per phase | achievable as stated |
| M3 guard: id-51 line-of-sight share; no tripped id-51 walk | new world-pose reader (Task 2) plus the id-51 bake's trip count | achievable as stated |
| M4 guard: kit galleries low and mid under 0.1% | M3's reader | achievable as stated |
| M5 guard: ported samples match the study's harness; drawn within 0.1% | Task 2 port checked on each pre-change build against the study's `exp_sweep` | achievable as stated |
| M6 guard: classification and prism log lines match | prl-build logs per map per phase | achievable as stated |
| M7 reported per phase, against ceilings | sweep records → per-map and per-class report | measure, stop on ceiling |
| M8 reported after the last phase | runtime-cells line, sweep records, M3 reader, id-51 bake log | measured |
| Man1 owner camera routes with CPU and GPU timing | owner, in-engine | manual |
| Man2 owner walks for late surfaces | owner, in-engine | manual |

## Tasks

Heavy runs hold the machine-sharing lock (`~/.cache/postretro-heavy/run-heavy.sh`) with a timeout. While the owner works, cargo and prl-build run at most 6 jobs under `nice`. Each measurement batch pilots one map per configuration and aborts on the first invalid run.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Riskiest premise first.** Grid first through a full bake: copy aside a release `prl-build` built from main and one from the study branch. Bake the showcase level both ways, the second under `PR_EXP_CAP_FIRST=1 PR_EXP_CAP_FIRST_OPEN=0.9 PR_EXP_CAP_FIRST_SPAN=3`. Record poses on the before bake, then run the ray sweep and the bake-gap replay. No bake ran in the study, and whole-cell residency demand rose 13% there. Report the bake gap, deferred texels, SH clusters and drawn lightmap texels before any engine code | integrating executor | — | |
| 2 | **Measurement tooling.** The world-pose sweep gains: per-pose portal tests on the uncapped walk (`test-seams`, *Delegated answers*); the study's surface samples, written once per map from its pre-change build, and drawn surface from them; an id-51 line-of-sight reader at fixed positions; the id-46 graded-pair share; a per-map and per-class report with each map's ceilings. Prove M5 on three pre-change builds against the study's harness | worker, `crates/postretro/.../world_poses/` and the one `crates/visibility` seam | 1 | |
| 3 | **Baselines.** Pre-change bakes of every measured map (the twenty, the lake, `tint_study`) with the main binary. Record poses and samples, then run every sweep into before records. Re-run the study's harness on the three changed first-game maps for their ceilings. Machine time; runs beside Task 4 | integrating executor | 2 | |
| 4 | **Phase 1, cell grid.** Ceiling, pitch through `MapData` and the Quake adapter, validation, `CellSizeCap` reading the pitch. G1–G4. Runtime-cells counts and the cells, portals and locator bytes unchanged on every map. Report the phase | integrating executor | — (codes while Task 1 bakes) | |
| 5 | **Phase 2, grid first.** First rank in `select_occluder_splitter`, width on open-space extent, the open-share guard as an argument. The hall fixture and F1–F9. Predecessor suite, listing re-records. Runtime-cells counts on every map. Diagnose `stress-warren-showcase`'s rise. Full bakes and sweeps on every map; M1–M7 against ceilings. Report the phase | integrating executor | 3, 4 | |
| 6 | **Phase 3, section counting.** Classifier accessor and `section_units.rs`, rebuilt without env reads. S1, S2 (attempt 1's failure recorded). Bakes and sweeps; M1–M7. Report the phase | integrating executor | 5 | |
| 7 | **Phase 4, collapse.** `pipeline/runtime_cells/collapse.rs`, wired in `pipeline.rs` and `of_partition`; geometric seeds, door planes by argument, the fold rule. C1–C12; W1 re-records listed. Bakes and sweeps; M1–M8. Classify the ray-guard pose; report `kit_gallery_low`'s cells wider than the cap with the size spread | integrating executor | 6 | |
| 8 | **Whole-change guards.** W1–W3, M6, the hinted fixture's PRL regenerated per its README if its bytes move | integrating executor | 7 | |

Phases stop for the owner on any ceiling breach (tests per pose over 1.25 × the study's figure for the phase as built; drawn surface past the larger of 1.25 × the study's rise and 5%) or on a failed pass/fail row. The owner sees each phase's rows and sweep before the next begins (Decision, *Phases*).

## Evidence

Filled as tasks run: pre-change failures (F1, S2, C1, C6), pre-change counts (F3, F7, F9), exterior cells with and without the cap (F8), solid and interior cells around the fold (C9), test re-records with both values (W1), per-phase sweep tables and ceilings.
