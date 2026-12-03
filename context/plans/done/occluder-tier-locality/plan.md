# occluder-tier-locality — plan of record

mode: resumable
status: approved
read at: 4cc6d6ac8
branch: `occluder-tier-locality`

## Corrections

- **Unchanged since the brief was read.** Brief read at 5a16b088. Since then only context docs, plan files and one unrelated engine test (`player_death_surface_tests.rs`) changed. No compiler, visibility, loader or format source moved. Every cited symbol re-read at 4cc6d6ac8 matches the brief:
  - Outside tests, `CELL_SIZE_CAP_M` has exactly the four readers the Path names: the width test, the least piece, `grid_lines` and the runtime-cells log line.
  - `select_occluder_splitter` ranks occluder, prism, door, cap.
  - `CellSizeCap::splitter` carries the sliver, slab and ancestor guards.
  - `RuntimeCells::of_partition` runs `full_exterior_flood`, then `build`.
  - `MapFormat::units_to_meters` owns the Quake unit scale: defined in `map_format.rs`, applied in `parse.rs`.
- **Test reads of the cap constant.** `cap_tests.rs` reads `CELL_SIZE_CAP_M` at 13 sites, some inside assertions. These become reads of the resolved Quake pitch. That is a mechanical rename that keeps each assertion's meaning, as attempt 1's A8 Correction handled its helper change.
- **Study branch is current.** `claude/trusting-goodall-z0m31v` merged main at 4cc6d6ac8 (a5fcde297), so its prototype diffs cleanly against this branch.
- **Width reading.** The study's grid-first width test reads `region_polytope.vertex_aabb()`: the region with its walls and slack. The Decision and P13, P16 and P17 read the extent of all the region's open space. That extent is `OpenSpace::open_bounds_within` on the region's bounds, the box the cap's open-share guard already reads. Building to the Decision. The brief already names this as unmeasured (Path, First slice), so phase 2 compares the halls' tests per pose with the study's figures.
- **Study collapse defects, rebuilt.** See *Delegated answers*.
  - It folds a side with no open space in before the door guard and the cap bound, so it undoes a door edge plane with a solid jamb on one side (P4).
  - It draws samples from one RNG stream in tree order (P7, P15).
  - It reads door planes through a process global (P8).
- **Changed first-game maps.** The project's current copy on the build machine is at c53b94f; the study swept 8a0ee10. `mechanisms`, `signal_trial` and `kit_gallery_doors` differ; the other eight are unchanged. `tint_study` is now committed there. Under the owner's 2026-12-01 measured-set ruling, all three are counts-set maps, so no ceiling and no harness re-run is needed. The first-game project is never named in this repo.
- **Measured set narrowed (owner, 2026-12-01).** Full bakes are costly, so the brief's Measured rows read a strategic selection, not every map in `research.md` §Maps with the lake and `tint_study`. This restates the Measured preamble; the rows themselves keep their meaning on the maps that read them.
  - **Full set.** The showcase, `kit_brutalist`, `reflection-lake-test` and `stress-street` get full bakes at production lightmap density, and every Measured row reads them.
  - **Walk set.** `kit_gallery_low` and `kit_gallery_mid` are where the step cap trips and id 51 misses 7% of line-of-sight pairs. They get coarse bakes and read only the rows that do not depend on lightmap density: M1, M3, M4, M5, M6, and M7's portal tests and drawn surface. Their bake-gap and texel rows are not read.
  - **Counts set.** Every other map in the study's set, `tint_study` included, reads per phase only its runtime-cells line (interior cells, runtime portals) and M6. These are partition-only runs, stopped once the line prints. They have no ceiling and no sweep.
  - The three first-game maps changed since the study (`mechanisms`, `signal_trial`, `kit_gallery_doors`) are counts-set maps, so they need no harness re-run.
- **Lake ceilings.** The study's lake rows lack the grid-first-alone (`cf90s3`) and grid-first-plus-section (`cf90s3_sec`) variants, so phases 2 and 3 have no lake ceiling. The harness re-run adds both.
- **Cell-dependent goldens outside W1's filters.** These are `#[ignore]`-gated, so plain `cargo test` does not catch them moving:
  - `layer_budget_sections_match_pre_change_cold_and_warm` (`budget_regression.rs`; pins id-22 and id-42 digests per gate fixture)
  - `coverage_proof/gate_map_tests`
  - `ray_traversal/census_tests`
  - the `tests/reflection_probe_exclusion_compile.rs` fixture (`--test reflection_probe_exclusion_compile`)

  The predecessor re-pinned them when cells regrouped. Each phase that moves cells runs them, and re-pins with a provenance comment where cells moved them. These are goldens, not Acceptance rows; *Evidence* lists every re-pin.
- **Hinted fixture.** `hinted_doorway_compiler_format_loader_round_trip_is_deterministic` pins the bytes of `content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl`. Grid first and section counting move those bytes (`research.md` §Grid first, `build-attempt.md` Corrections). The PRL is regenerated per its README in each phase that moves it.
- **Open question 1 reading.** The brief says "diagnose in the first phase". Phase 1 (cell grid) moves no map, so `stress-warren-showcase`'s rise is diagnosed in phase 2, the first phase that moves it.

## Block, resolved (2026-12-02)

S2 needed the owner; resolved by the rulings below. The S2 row reads: "A hall over the width limit whose floor is tiles and whose outer walls are cut into pieces compiles to no more interior cells with sections counted than without. The plan of record shows it failing on attempt 1's build."

**Evidence.** Synthetic tiled halls: a floor of 6.5 m tiles, outer walls cut into 6.5 m pieces, one ceiling slab, and free-standing 20.5 m walls at seeded random places. Interior cells with sections counted against without, at the Quake pitch:

| Hall (tiles, height) | Specimens | Cap last (attempt 1's order) | Grid first (this build) |
|---|---|---|---|
| 18 × 8, 12 m, 4 seeds | 10 | 466/569, 292/463, 390/502, 357/475 | 270/264, 208/197, 287/286, 262/301 |
| 18 × 8, 30 m, 4 seeds | 10 | 355/539, 307/448, 263/579, 265/385 | 238/245, 220/221, 197/275, 240/261 |
| 40 × 20, 40 m, 4 seeds | 56 | 3,999/4,445, 2,259/5,797, 2,022/2,707, 2,014/2,981 | 1,752/1,956, 1,572/1,844, 1,719/1,574, 1,532/1,917 |
| 40 × 20, 15 m, 4 seeds | 56 | 2,661/3,234, 2,784/3,358, 2,743/3,178, 2,154/2,659 | 2,148/1,891, 1,876/2,073, 1,955/1,960, 1,747/1,884 |

- **Cap last.** Section counting cuts cells in all 16 halls. None reproduces attempt 1's `kit_gallery_mid` rise, so no synthetic fixture yet "fails on attempt 1's build".
- **Grid first.** Section counting adds cells in 5 of 16 halls, by up to 14% (2,148 against 1,891).
- **What does not move.** The fixed-layout tiled hall committed as `section_scoring_tests::a_tiled_hall_over_the_width_limit_has_no_more_cells_with_sections_counted` gives 26 = 26 with grid first and 36 = 36 without.
- **Reading.** The row's premise rests on `kit_gallery_mid`, which reverses: +28% under section counting alone, −63% with grid first and the collapse (`research.md` §Section counting under grid first). At fixture level that reversal does not generalise. Cell count is a proxy; walk work on the real maps is what the brief gates.

**Options:**
1. **(Recommended)** Restate S2 onto the real maps, read in phase 3's sweeps: "kit_gallery_low and kit_gallery_mid have no more interior cells, and test no more portals per pose, with sections counted than with grid first alone." Keep the synthetic finding as a reported figure. The committed fixture row stays a regression pin.
2. Keep a fixture row, pinned to a layout where it holds. That is cherry-picking: the table shows the opposite on 5 of 16 random halls.
3. Take section counting out of scope. Research credits it as the lever on play levels (showcase −42% → −63%, kit_brutalist +15% → −13%).

A clarification also awaits the owner's confirmation, F2 ("no interior cell is wider than the cap"). A free-standing wall's end plane a little short of a grid line leaves a cell up to 1.25 pitches wide, before grid first as after, because the cap's own sliver guard (a quarter pitch) refuses the line. The hall fixture shows it: a 28.85 m cell. `grid_first_tests` reads the row as "no interior cell is wider than the pitch unless the cap's guards refuse every grid line through it". The predecessor's own cap rows assert at most 1.25 caps.

**Owner rulings (2026-12-02).**
- **S2, restated (option 1).** "On `kit_gallery_low` and `kit_gallery_mid`, the hall maps built from tiled floors and cut walls, the section-counting build has no more interior cells and tests no more portals per pose than grid first alone. Attempt 1's build raised `kit_gallery_mid`'s cells 28% (`research.md`). The plan of record reports the synthetic tiled-hall figures beside it and keeps the fixed tiled hall as a regression pin." Why: the row protects kit authors, whose cost is walk work on tile-built maps; random synthetic halls are no author's content and move both ways.
- **S2 on `kit_gallery_low`, accepted as recorded (after phase 3).** 378 → 382 cells (+1.1%) and 570.4 → 573.6 tests per pose (+0.6%). The row stays failed with this ruling beside it. Phase 4 reports the map again. Why: the row guards against attempt 1's +28% tiled-shell rise, which does not recur; `kit_gallery_mid` falls 18%.
- **F2, clarification accepted.** "No interior cell wider than the cap" means no cell wider than the pitch unless the cap's own guards refuse every grid line through it. The sliver guard's overshoot (up to 1.25 pitches) predates this brief, and the collapse and measured rows already presume it.
- **Texels in wide cells, added to M8 (reported).** Lightmaps stream whole cells, so a cell's width bounds its texel bill. Report each map's lightmap texel area in cells wider than the cap and its share of the map's total. At landing, `build_pipeline.md` states the 1.25-pitch bound, so the 32 m ceiling is not read as a cap on cell width; at the ceiling, 1.25 pitches is 40 m, a question for the residency follow-up.

## Block, phase 4, resolved (2026-12-02)

One predecessor assertion fails under the fold rule. In `no_runtime_portal_leads_into_solid_or_joins_interior_to_exterior` (R3/R22), the line `tier_leaf_cells[slot_tier_leaf].is_empty()`, "the filled region gets no interior cell", fails.
- The filled slot's tier leaf is wholly solid, so the pass folds it into its open neighbour. That merged tier leaf holds interior cell 24, and the fixture's tier leaves go 42 → 7.
- On the uncollapsed tier the line indexes past the collapsed cells, so it cannot pass unedited under either tier.
- The row's other checks pass on the shipped cells (a probe was run and then reverted): the slot point is a solid cell, no portal touches solid or exterior, the view classifies like the full tree, and every portal joins interior cells.
- The failing line is a fixture premise ("an occluder-tier region wholly filled"), not the guard the predecessor's Acceptance row states. The fold dissolves that region by design.

**Resolved (2026-12-02): option 1, by the executor under the owner's delegation ("if a clear path emerges, proceed").** The row protects what ships: the walk never enters solid, and no portal joins interior to exterior. R3's case, an occluder-tier region wholly filled, arises in the partition. So the premise is read on the pre-pass tier and its pre-pass cells, and the guards on the shipped cells. The assertion text is unchanged.

Options were:
1. **(Recommended)** Check the premise on the partition before the pass, where the slot is still its own tier leaf with its pre-pass cells. The guards keep running on the shipped, collapsed cells. The assertion text is unchanged, and W1's list records the switch.
2. Restate the line in the solid-volume form: no interior cell holds a point of the filled region.
3. Exempt wholly solid tier leaves from folding. This undoes the fold rule's purpose: a pillar's or wall's solid leaf blocks every merge above it.

Phase 4 corrections found while building (recorded here for landing; none changes a Decision):
- **Door guard scope.** A split counts as a door plane only when its plane equals one of a door's planes and its region overlaps the door's closed bounds (the 1 mm AABB pre-test door recognition uses). With plane equality alone, a jamb end plane in a third room coincides with the door's edge plane, so that room's cells depend on the door (C3). `OccluderPartition` carries `doors: Vec<DoorPlanes { planes, bounds }>`. Extended to hinted splits (*Block, review*).
- **Folds add no solid cells.** Measured 11 → 11. Each solid sub-leaf is already its own cell, so `research.md` §Collapse's "one solid cell per sub-leaf" cost does not arise, and *Delegated answers*' "Cost: more solid cells" is void. In the fixtures, the study's C3 failure came from the global door guard, not from tree-order sampling.
- **Seeds.** Region keys are stored as blake3 digests of the quantised vertex sets. Seeds use `new_derive_key` with the "leaf", "merge" and "pair" contexts, each driving its own SplitMix64 stream.

## Block, review, resolved (2026-12-02)

The review raised three owner decisions (*Review*). The owner ruled on all three.

- **Hinted splits kept: Owner ruling, 2026-12-02.** This extends the door-plane Decision (*Block, phase 4*, door guard scope). The collapse never undoes a split that a `stream_split_volume` sits on, as it never undoes a door plane. A hint on such a split is not a build error.
  - **Judge order:** door, hint, cap bound, fold, seen pairs.
  - **When a split is hinted.** The pass builds the pre-pass cells and runtime portals once, tagging each portal with the tier node that made it (`generate_runtime_portals_at_nodes`). A split is hinted when one of its own portals matches a `streaming_hints::CheckedSplitRegion`.
    - `CheckedSplitRegion::check` validates a hint's bounds and planes once; `matches` holds the test `resolve_streaming_hints` applies to a seam: the portal's bounds are valid and intersect the hint's, and `seam_matches_portal` holds. The resolver uses the same type, so the guard and validation cannot drift apart.
    - **Scope.** A node is kept when its own portal matches. A hint touching no split pins nothing, and a portal from another split never pins this one. A hint that crosses several splits keeps each (*Block, panel review*).
  - **Fold rule.** A matched portal joins two interior cells, so both sides of a hinted split have open space and the fold rule can never reach it. The hint check still runs before the fold.
  - **Unchanged.** A hint that matches no portal still fails the build by name (`hint_tests::seam_across_an_exempt_wall_fails_the_build_by_name`). A map with no split hints skips the guard, so its output is unchanged.
  - **At landing.** `docs/level_design.md` gets a sentence saying hinted splits are kept, and that a hint keeps and seams every split its volume crosses, so an author draws it thin across the one opening they mean.
- **F9 restated: Owner ruling, 2026-12-02.** Closed slices are compared against the same build with grid first off (`70adc8fe6b0aa4b0`). Room scale stays against pre-change.
- **C11 fixed, not narrowed: Owner ruling, 2026-12-02.** The ruling: "Key regions without the world-box faces; do not narrow the row." Keep the blake3 contexts "leaf", "merge" and "pair", and the SplitMix64 streams. Proof: C11 cases for a brush that grows the world bounds, one west (room 1 moved 700 u west) and one south (the move that flipped `Seen(58)` to `Hidden(57)`). Room 2's shipped cells and verdicts stay unchanged, and every C row is re-run.
  - **As built.**
    - **Keys.** A tier leaf is keyed by the sorted region keys of its open full-tree sub-leaves (not solid, not exterior). Those lie inside their own room and touch no world-box face. `TierRecorder` records a key and a centroid per full-tree leaf, and no longer keys the tier regions themselves.
    - **Seeds.** A side seeds "leaf" from its key set, and a merge unions its children's sets. The merged trim keeps the 48 samples ranked lowest by a "merge" hash of each point, so the kept set no longer depends on draw history.
  - **Finding, sent to the owner.** The fix keeps room 2's open sub-leaves and its tier groups equal under the west move. The judged pairs still differ, so the shipped cells still differ. Two causes:
    - **The split order changes.** The order of the tier's splits inside room 2 changes, because the occluder splitter scores planes over regions that reach into other rooms. Its counts, slice credit and cap rank all read those regions (`occluder_tier.rs`, `cell_cap.rs`).
    - **The pre-pass changes first.** Under the south, taller and lower-floor moves, room 1's planes cut room 2's sub-leaves, so cells move before the pass runs. Any plane that spans a region qualifies for it, wherever the plane's brush is.

    Options sent:
    - **(a), recommended.** C11 holds wherever the split order inside the room is unchanged. Prove "same sides, same verdict", and restate the row.
    - **(b)** An adjacency-based collapse that ignores split order. This is a Decision change.
    - **(c)** Local split scoring. This is a partition change, and it makes p2–p4 stale.

    The Mac session and an independent Fable reviewer each chose (a).
- **C11 restated, option (a): Owner ruling, 2026-12-02.** This supersedes the proof clause above ("Room 2's shipped cells and verdicts stay unchanged"). The restated row: "A split judged with the same two sides, the same open sub-leaves, gets the same verdict, samples and merged side when a brush is added in another room, including one that grows the world's bounds, when brushes or a brush's sides are reordered, and when compiled twice."
  - **What this narrows.** P15's own outcome is "that split's verdict and cells unchanged". The verdict half holds for any split whose sides survive. The cells half holds only while the partition keeps the room's split order. Under world growth the partition can re-order or re-cut a room's splits before the pass runs, and then its cells differ.
  - **Option (b) rejected.** A merged leaf must stay its split's own convex region, with contiguous leaf ranges, and the runtime relies on convex cells. This is `research.md` §Rejected's cell-graph merge. Under three of the four world-growth moves, the pass's input already differs.
  - **Option (c) open.** Recorded in `research.md` §Not verified, as room-level edit locality. Local scoring alone would not fix it either, because the south, taller and lower-floor moves change which planes qualify, not their order.
  - **Two more leaks fixed under the ruling.** Both were found by the Fable review, and both change compiler output.
    - **Door guard.** It read the sides' void-spanning tier-leaf bounds, so world growth could reach a door in another room. It then read each side's geometry: the union of its non-exterior full-tree leaves' boxes, open and solid. Door brushes are not in the tree, so a door's slab is open doorway air that the union holds. Empty bounds reach no door. Superseded by the per-open-leaf reach (*Block, panel review*).
    - **Samples.** These were drawn over raw sub-leaf bounds, which can differ in their last bits when clip order differs, even under equal keys. `TierRecorder` now records each full-tree leaf's vertex box on the key grid. The sampler, the Wide bound and the door guard read that box. A vertexless leaf first took its own bounds snapped to the grid; it now takes an empty box (*Block, panel review*).

## Block, panel review, resolved (2026-12-02)

The review panel on `2c32e37eb..5036180d3` found no 🔴 (*Panel review*). Two findings were the owner's; the owner delegated both: "choose the answer that sets up PostRetro to thrive long term". **Owner ruling, 2026-12-02, by delegation:**

- **Samples, per open leaf.** The panel found a side's samples still depended on how the tier grouped its open leaves. A tier leaf drew over the union box of its open leaves, so the same open leaves split differently between tier leaves drew different points, and the restated C11 row held only where the grouping matched.
  - **As built.** Each open full-tree leaf draws up to 12 points from at most 400 tries over its own grid box, inset 2% a side, seeded "leaf" from its own key. A point is kept when it locates to that leaf. A leaf whose draws keep none takes its vertex centroid.
  - **Weight.** A leaf's draws share its estimated volume as their weight: the box's volume times the share of tries kept; a centroid takes one kept try in 400. Each sample ranks by the Efraimidis–Spirakis key `-ln(u)/w`, `u` in (0, 1] from the "merge" hash of the point.
  - **Side and merge.** A side keeps the 48 lowest-ranked of its open leaves' draws; a merge keeps the 48 lowest-ranked of its two sides'. A side's samples are a function of its open leaves alone, spread over its open space by volume, and the restated C11 row holds exactly.
  - **Changes output.** Every judged split's samples change.
- **Door guard, per open leaf.** The panel (2×) found the geometry union leaked: solid leaves in the void and an L-shaped side's own void could stretch the box over a door the side does not hold. A side now carries the doors its open leaves reach, one leaf's grid box at a time, by the same 1 mm overlap; a merge unions them. A split is a door's when its plane is a door plane of a door either side reaches. Solid leaves are never read. Changes output where the union reached a door no open leaf does.
- **Hint scope kept.** The panel found a hint keeps every split whose pre-pass portal it matches, not only the one meant. That is the resolver's own seam rule: a hint seams every portal it matches. One predicate for both is kept. The new row proves it; the landing note tells authors to draw a hint thin.
- **Mechanical fixes.** The test map of judged splits asserts that two splits sharing sides share an outcome, instead of dropping one. A vertexless leaf takes an empty grid box: every such leaf shares one key, so a box from its own bounds broke "one key, one box".

## Delegated answers

- *Fold rule (P14).* A side with no open space folds into its sibling, judged only after the door guard and the cap bound pass. The merged leaf's open space is the other side's.
  - **Why fold.** Folding lets a split beside a solid column merge upward. Without it, a pillar's or a wall's solid slab leaf blocks every merge above it.
  - **Cost.** More solid cells, which carry no portal and no walk.
  - **Sampling never decides it.** "No open space" means the leaf has no open full-tree sub-leaf. A side that has open space always gets at least one sample. If rejection sampling keeps none, the side takes the vertex centroid of each open sub-leaf, which lies inside that convex leaf. The sub-leaf vertices come from the same build-time record as the seeds (*Samples*). Under the panel ruling each open sub-leaf draws, and falls back to its centroid, on its own (*Block, panel review*).
  - **Deliberate change from the study.** The study folded any side that drew no samples, unconditionally. Here a side with open space but no rejection sample is judged by visibility through its centroid samples. That is more conservative, and rare.
  - **Proof.** C9 adds a thin open sliver beside a solid side. *Evidence* lists solid and interior cells before and after for a wall beside open floor.
- *Samples, repeatable (P7, P15).* Built as measured, made repeatable:
  - **Tier leaf.** 12 kept points from at most 400 tries, uniform over the open space's bounds inset 2% a side. A point is kept when it locates to an open sub-leaf of this leaf. Superseded under the panel ruling: each open sub-leaf draws 12 over its own box, and a tier leaf keeps the 48 lowest by volume-weighted rank (*Block, panel review*).
  - **Merged leaf.** Keeps the union of its children's samples, trimmed to 48 by seeded draws. Superseded under the C11 ruling: the trim keeps the 48 samples ranked lowest by a hash of each point (*Block, review*); under the panel ruling the rank is volume-weighted (*Block, panel review*).
  - **Pair test.** 64 pairs drawn with replacement.
  - **Seeds.** Each comes from a fixed hash (blake3, already a compiler dependency), with domain tags "leaf", "merge" and "pair". Under the C11 ruling, the region keys below became the keys of each side's open full-tree sub-leaves (*Block, review*). The sub-bullets record the first build.
    - A tier leaf seeds from its region polytope's vertex set, signed zeros folded, quantised to 1e-6 m, sorted and deduplicated after quantising. The region, not its root-to-leaf plane path: an added brush can re-choose an ancestor without moving the leaf's region.
    - **Where the vertices come from.** Neither `TierLeaf` nor `BspNode` stores a polytope. `TierRecorder` records the quantised vertex set of each tier leaf's and each tier node's region when it is built, from the `region_polytope` already in hand in `build_tier_region` and `split_region`. It records each full-tree sub-leaf's vertex centroid the same way, for the fold rule's fallback. Nothing rebuilds a region by clipping afterwards.
    - A merge seeds from its region's vertex set. A pair test seeds from its split plane (canonical, quantised) and both sides' seeds.
  - **Result.** No stream runs in tree order, so a brush elsewhere, brush order, side order or a second compile changes no sample.
- *Door planes reach the pass with the compile (P8).* `OccluderPartition` carries the door planes and the resolved pitch beside the tier, and the pass takes both as arguments. No `static` and no `thread_local!` in the pass, `cell_cap.rs` or `occluder_tier.rs`.
- *Share comparisons.*
  - **Collapse share.** A rational constant, 9/10, compared in integers (`seen × 10 ≥ 9 × pairs`), so "exactly the share" is exact (P6).
  - **Grid-first open share.** Reuses the cap's slice reading with `SLICE_AREA_TOLERANCE`, as the 0.5 guard does, so a slice exactly 0.9 open does not pass (P2).
  - **Width.** Strict past `REGION_CLASSIFICATION_EPSILON` (1 mm), as the study's 1e-3 (P1, P13).
  - **Collapse bound.** Reads the merged open space's horizontal extent (x and z, as the study did) and refuses past pitch + `REGION_CLASSIFICATION_EPSILON` (P3). That is 1 mm where the study used 1 cm: a deliberate tightening, so "just over a pitch" is kept. This and the fold rule's centroid fallback are the pass's two deliberate changes from the study's measured behaviour.
- *Where the numbers live.*
  - **Ceiling.** `CELL_CEILING_M = 32.0` in the shared stage (`cell_cap.rs`).
  - **Pitch.** `MapData` gains `cell_grid_pitch_m: Option<f64>`. The Quake adapter sets it to the largest power-of-two count of units whose length is at or under the ceiling: 1024 u = 1024 × 0.0254 m. Multiplying by 2^10 is exact, so its bits equal the old 26.0096 constant's.
  - **Validation.** The shared stage validates the pitch at partition entry. Absent → the ceiling. Over the ceiling, zero, negative or not finite → a build error naming the pitch value and the ceiling.
  - **Readers.** `OccluderPartition` and `CellSizeCap` hold the resolved pitch. The grid lines, least piece, width test, grid-first width limit, collapse bound and runtime-cells log line read it.
  - **Named constants.** `GRID_FIRST_MIN_WIDTH_PITCHES = 3`, `GRID_FIRST_MIN_OPEN_SLICE_FRACTION = 0.9`, `COLLAPSE_MIN_SEEN_SHARE = 9/10`, `COLLAPSE_SAMPLES_PER_LEAF = 12`, `COLLAPSE_SAMPLE_TRIES = 400`, `COLLAPSE_SAMPLE_INSET = 0.02`, `COLLAPSE_MERGED_SAMPLES = 48`, `COLLAPSE_PAIRS = 64`.
- *Module layout.*
  - **Grid first.** Stays in `occluder_tier.rs` (one rank) and `cell_cap.rs`, whose guard takes the share as an argument.
  - **Section counting.** Lands as the study's `partition/brush_bsp/section_units.rs`, reshaped without env reads.
  - **Collapse.** A new module, `pipeline/runtime_cells/collapse.rs`, beside its two call sites.
  - **Collapsed tier.** `of_partition` returns the collapsed tier, and the test-side `ShippedCells` holds it. The five rows `research.md` §Collapse names, which index the tier beside cells, then read the collapsed tier under W1's allowance. They are not re-records.
  - **New tests.** New rows go in new files beside the existing suites: `cell_grid_tests.rs`, `grid_first_tests.rs` and `collapse_tests.rs` under `pipeline/runtime_cells/`, and `section_scoring_tests.rs` under `portals/occluder_tier/`.
- *Uncapped walk for measurement.* `crates/visibility` gains `portal_traverse_uncapped(eye, view_proj, camera_cell, world, scratch)` under `#[cfg(any(test, feature = "test-seams"))]`. It has no cap parameter and returns `considered`, `accepted` and the reach from `RegionWalkStats` and the scratch. It calls `walk_from_camera` with `u32::MAX`. The walk's code is untouched, and the study's `exp_expansions` counter is not ported.
  - **Uncapped walk reads:** portal tests per pose, drawn surface (surface samples in the reach inside the frustum) and the sample-port guard, as the study's harness did.
  - **Runtime path reads, frustum fallback included:** drawn cells, frustum-kept triangles, drawn lightmap texel area, SH clusters, the ray guard and the bake gap.

## Runs and ceilings

So a new session can resume without this conversation.

- **Records root.** `R=~/Developer/otl-runs`, outside both repositories. Layout:
  - `bin/`: `prl-build-main`, `prl-build-study`, `prl-build-digest`, `prl-build-p2`, `prl-build-p3`, `prl-build-p4`, each a release build copied aside.
  - `rec/`: `<map>.poses` and `<map>.samples`, written once from the pre-change build and never rewritten.
  - `rec/<phase>/<map>.{sweep,bakegap,los,structure}`
  - `prl/<phase>/<map>.prl`
  - `logs/<phase>/<map>.log`
  - `harness/`: the study harness's `res`, `poses`, `samples` and `logs`.

  Phases: `base`, `p1`, `p2`, `p3`, `p4`, `spike`.
- **Binaries.**
  - `prl-build-main`: release, built on this branch before any source edit. Source equals main.
  - `prl-build-study`: built in a throwaway worktree of `origin/claude/trusting-goodall-z0m31v` with its own `target/`, `CARGO_INCREMENTAL=0`, release `prl-build` only. Copied out, then the worktree and its target are deleted (`development_guide.md` §Worktree builds).
  - Each phase's binary is copied aside when the phase's code is final.
  - Sweeps run `cargo test -p postretro-engine --bin postretro-engine world_poses_* -- --ignored` from this branch. `crates/postretro` changes only in Task 2, so every phase is swept with the same tooling.
- **Bake flags.** Flags are fixed per map before any phase bakes, and every phase uses the same flags for that map.
  - **Full set, at production density.** The production density is what the residency pool really loads, so the bake-gap guard (Task 1, M2) and the drawn-texel rows mean something there. No `--lightmap-density` flag is passed: the CLI value overrides a map's `_lightmap_density` (`resolve_lightmap_density`). The showcase and `kit_brutalist` author 0.1 and the lake authors 0.125. `stress-street` authors none, so it takes the engine default, 0.025 m, which the owner keeps as the production default (owner, 2026-12-01). Flags: `--sh-probe-spacing 4.0`.
  - **Walk set, coarse.** `--lightmap-density 0.25 --sh-probe-spacing 10.0`. Cells, portals, the walk and id 51 do not depend on either flag.
  - **Always.** `--no-cache --no-tui`. First-game maps add `--baked-root $R/baked`.
  - **Pilot.** The pilot records each map's bake time and PRL size in the map table below. A full-set map over 45 min first takes a coarser SH spacing, since SH spacing moves no cell, portal or lightmap block. If `stress-street` is still over, it falls back to its README's `--lightmap-density 0.25`, recorded and reported as a weaker guard there. Any other map still over stops for the owner.
- **Maps.** Task 3a fills in the pilot columns.

| Map | Set | Source | Class | Flags beyond the always-on | Bake time | PRL size |
|---|---|---|---|---|---|---|
| showcase | full | first-game `content/base/maps/` | play level | `--sh-probe-spacing 4.0` (authored 0.1) | 429 s | 83.4 MB |
| kit_brutalist | full | first-game | play level | `--sh-probe-spacing 4.0` (authored 0.1) | 164 s | 31.3 MB |
| reflection-lake-test | full | `content/dev/maps/` | vista | `--sh-probe-spacing 4.0` (authored 0.125) | 17 s | 3.3 MB |
| stress-street | full | `content/dev/maps/` | stress | `--sh-probe-spacing 4.0` (default 0.025; fallback 0.25 per `stress-street.README.md`) | 174 s | 74.1 MB |
| kit_gallery_low | walk | first-game | vista | `--lightmap-density 0.25 --sh-probe-spacing 10.0` | 372 s | 18.9 MB |
| kit_gallery_mid | walk | first-game | vista | `--lightmap-density 0.25 --sh-probe-spacing 10.0` | 113 s | 13.5 MB |
| every other map in `research.md` §Maps, and `tint_study` | counts | both | — | partition only, stopped at the runtime-cells line | — | — |

- **Disk.** Keep poses, samples, records and logs. Delete a phase's PRLs once its sweeps and report are written; keep `base` PRLs to the end. Counts-set runs write no PRL worth keeping. Check free space after every task, and clear caches under 15 GB (build-brief §Disk space).
- **Ceilings per phase.** Study variant per phase:

  | Phase | Variant |
  |---|---|
  | p2 | `cf90s3` |
  | p3 | `cf90s3_sec` |
  | p4 | `cf90s3_sec_c90` |

  - **Applies to** the full and walk sets: six maps.
  - **Sources.** `experiments/summary-5a16b088.tsv` for `base` and `cf90s3_sec_c90`, else `experiments/summary.tsv`. The lake's `cf90s3` and `cf90s3_sec` read `$R/harness` re-runs.
  - **Tests ceiling.** 1.25 × the variant's mean tests per pose (`testing_guide.md` §Resource bounds).
  - **Drawn ceiling.** Drawn surface may rise against the pre-change build by at most the larger of 1.25 × the variant's drawn rise over `base` and 5%. In `summary.tsv`, drawn is the column "samples in reached cells inside the frustum".
  - **No figure.** Where no figure exists, the build records one and reports it.
  - A breach stops the build for the owner.
- **Gates per phase.**

  | Rows | Set | Gate in every phase | Report only before p4; gates at p4 |
  |---|---|---|---|
  | M1 | full + walk | a new ray miss (paired against base) | step-cap trips |
  | M2 | full | yes | |
  | M3 | full + walk | the line-of-sight share | trips in the id-51 bake's walks |
  | M4 | walk (the two galleries) | | the 0.1% share |
  | M5 | full + walk | base only (Task 3b) | |
  | M6 | every map | yes | |
  | M7 ceilings | full + walk | yes | |

  Base builds trip the step cap on `kit_gallery_low` (405 poses), so a trip there before p4 is a figure, not a failure. Cap-tripped poses cast no rays in the ray sweep; they read through the uncapped walk for drawn surface.
- **W3 gated paths.**
  - Runtime walk: all of `crates/visibility/src` outside tests, except the one `test-seams` entry and its `lib.rs` re-export. This covers `PORTAL_WALK_EPOCH` and `MAX_PORTAL_WALK_STEPS`.
  - Formats and loading: `crates/level-format/`, `crates/level-loader/`.
  - Classifier and partition stages: `crates/level-compiler/src/partition/occluder_classify.rs` (except the one accessor), `occluder_cluster/`, `door_recognition.rs`, `brush_bsp/shadow_prism.rs`.
  - Substrate bakes: the id-51 bake (`pvs_sampling.rs` and its lattice, dilation and leads) and the id-46 fanout (`CELL_VISIBILITY_FANOUT_K` and its bake).
  - No `.map` key reaches the tier or the pass. No `std::env` read in `partition/` or `pipeline/runtime_cells/`.

## AC-to-proof

Measured rows read the maps the owner's 2026-12-01 ruling assigns (*Corrections*, *Runs and ceilings*). Poses and surface samples come from each map's pre-change build and are replayed by world position in every phase. "Pre-change counts and keys" below means interior cells, runtime portals and the `stage_keys` digest of cell bounds and portal polygons, recorded as literals from the pre-change build.

| AC | Proof | Status | Result |
|---|---|---|---|
| G1 guard: Quake 1024 u; this phase moves no map | `cell_grid_tests::quake_maps_resolve_a_1024_unit_pitch` asserts `to_bits` equal to 26.0096's. On every map, the digest line's value from the pitch build matches `prl-build-digest`'s. That line is a blake3 digest of the encoded cells, portals and locator, logged at debug in `pipeline.rs` after `encode_vis`, behind `log_enabled!(Debug)`, read with a target-scoped `RUST_LOG`. The build is stopped once the line prints, so no bake round runs | achievable as stated | pass: 22 of 22 maps print the same partition digest (*Task 4*) |
| G2 rounding at, just over and well under the ceiling | `cell_grid_tests` on the adapter's step function | achievable as stated | pass (`cell_grid_tests`) |
| G3 no pitch → ceiling; pitch = ceiling compiles; bad pitch fails by name | `cell_grid_tests` on a canonical `MapData` through the partition | achievable as stated | pass; review added the pitch-equals-ceiling compile through `Cells::of_map_data` (*Review*) |
| G4 half-pitch hall, lengthened end piece (P11) | `cell_grid_tests` on the hall fixture | achievable as stated | pass; review moved it onto the hall fixture, lengthened by a third of a half pitch (*Review*) |
| F1 untouched grid square shares a cell (P10) | `grid_first_tests`; the pre-change failure in *Evidence* | achievable as stated | pass; pre-change failure in *Task 5* |
| F2 occluding walls part points; no interior cell wider than the cap (clarified, owner 2026-12-02: unless the cap's guards refuse every grid line through it) | `grid_first_tests` | clarified | pass (clarified) |
| F3 exactly 3 pitches inside = pre-change; +1 mm and more takes a line, cells differ (P1, P13) | `grid_first_tests` against pre-change counts and keys | achievable as stated | pass; counts and keys in *Task 5* |
| F4 open share exact vs a hair over (P2) | `grid_first_tests` on the cap's guard seam with a built slice | achievable as stated | pass |
| F5 half-pitch hall takes lines past 3 of that pitch, none at exactly 3 (P1, P11) | `grid_first_tests` | achievable as stated | pass; review added the assertion that a half-pitch grid line is taken (*Review*) |
| F6 two rooms, each under, together over (P17) | `grid_first_tests` | achievable as stated | pass |
| F7 under inside, over with walls and slack = pre-change (P16) | `grid_first_tests` against pre-change counts and keys | achievable as stated | pass, equal to pre-change |
| F8 guard: no runtime portal touches an exterior cell; exterior cells listed (P9) | `grid_first_tests`; both counts in *Evidence* | achievable as stated | pass; hall fixture 26 exterior cells before grid first, 39 with (*Task 5*). Its uncapped count was not recorded |
| F9 guard (restated, Owner ruling, 2026-12-02): grid first alone leaves the room-scale fixture as pre-change, and the closed-slice fixture as the same build with grid first off | `grid_first_tests`: room scale against pre-change counts and keys; closed slices against `70adc8fe6b0aa4b0`, recorded on the section-counting build with grid first off | restated | pass. Room scale equals pre-change; closed slices equal `70adc8fe6b0aa4b0`. The first pre-change record, before section counting, was `e70cf1b6565a4f24` |
| S1 attempt 1's A1–A7 | `section_scoring_tests`, ported from the study branch | achievable as stated | pass |
| S2 (restated, owner 2026-12-02) tiled-shell kit halls: no more interior cells or tests per pose with sections counted than grid first alone | p3 against p2 on `kit_gallery_low` and `kit_gallery_mid`, runtime-cells line and `phase_report.py`; attempt 1's +28% from `research.md`; synthetic figures and the fixed tiled-hall pin in *Block* | restated | restated; fails on `kit_gallery_low` at p3 (378 to 382 cells), accepted by the owner; after p4, 362 cells and 542.2 tests per pose, under both p2 figures; at p4b, 363 cells and 545.6, still under both |
| C1 split through open floor undone; parted before the pass | `collapse_tests`; pre-pass counts in *Evidence* | achievable as stated | pass; pre-pass counts in *Task 7* |
| C2 wall, doorway wall, too-tall wall keep cells apart | `collapse_tests` | achievable as stated | pass |
| C3 closed door seals; removing a door leaves a third room unchanged | `collapse_tests` and the predecessor door rows, with the pass wired into `of_partition` | achievable as stated | pass |
| C4 no cell wider than the cap unless it was | `collapse_tests` over every collapse fixture | achievable as stated | pass |
| C5 one grid square, line to line; kept just over a pitch (P3) | `collapse_tests` | achievable as stated | pass; review tightened the hair to 0.04 u, about 1.02 mm against the 1 mm bound |
| C6 every door plane survives, solid jamb included (P4) | `collapse_tests`; the study's collapse undoing it in *Evidence* | achievable as stated | pass; study order undoes it (*Task 7*) |
| C7 stacked splits both undone (P5) | `collapse_tests` | achievable as stated | pass |
| C8 exact share undone, one pair fewer kept (P6) | `collapse_tests` on the pass's verdict seam, at a pair count the share divides | achievable as stated | pass |
| C9 zero-pair side follows the fold rule (P14) | `collapse_tests`, with a thin-open-sliver sub-case; solid and interior cells in *Evidence* | achievable as stated | pass; figures in *Task 7*. The sliver sub-case is restated under the panel ruling: the slivers draw their own samples rather than centroids, and stay `Hidden(0)` (*Panel review*) |
| C10 half-pitch hall: no cell wider than that pitch after the pass (P11) | `collapse_tests` | achievable as stated | pass (clarified by F2) |
| C11 (restated, Owner ruling, 2026-12-02) a split with the same two sides gets the same verdict, samples and merged side under a brush added elsewhere, world growth included, reorder, and a second compile; its cells too while the partition keeps the room's split order (P7, P15) | `collapse_tests`: the pillar, reorder and compile-twice row against counts and keys; `collapse_gives_a_split_with_the_same_sides_the_same_verdict_and_samples_as_the_world_grows` (west, south, taller, lower floor); `collapse_merges_three_sides_to_the_same_samples_in_either_order`; `collapse_reads_no_door_in_another_room_on_a_room_two_split_as_the_world_grows` | restated | pass for brushes inside the world bounds, reordered brushes, reordered sides and a second compile. Restated (Owner ruling, 2026-12-02): world growth holds a split with the same sides to the same verdict, samples and merged side (*Block, review*). Pass. West keeps 81 of 102 judged splits' sides, 14 of them judged on sampled pairs; south keeps 37, 4 sampled. Every shared split's verdict and merged side are equal, and every tier leaf with the same open sub-leaves draws bit-equal samples. Room 2's shipped cells differ under all four moves, recorded as the partition's split order. Merge order is associative. A door in room 1 on room 2's wall planes is no door to room 2's splits, as placed, west and taller; that fixture's splits did not read as doors through the void either, so the row guards the fix without reproducing the leak. After the panel fixes, samples and door reach are per open leaf, so a side's samples depend on its open leaves alone; a solid-in-the-void variant joins the door row (*Panel review*) |
| C12 two compiles on two threads (P8) | `collapse_tests`: two scoped threads compile a door fixture and a doorless one, each asserting counts and keys equal to its single-thread compile. Order is not the contract, so the test asserts final state (`testing_guide.md` §Concurrent order). A source scan asserts no `static` or `thread_local!` in the pass, `cell_cap.rs` or `occluder_tier.rs` | achievable as stated | pass |
| H1 (Owner ruling, 2026-12-02) a `stream_split_volume` on a split the collapse would undo keeps it, and the map builds; a hint matching no portal still fails by name | `collapse_tests::a_split_hint_keeps_a_split_the_pass_would_undo_and_the_hinted_map_builds`, with the bare map joining the two cells as its precondition; `hint_tests::seam_across_an_exempt_wall_fails_the_build_by_name` unedited | added | pass: one `Hint` verdict, cells kept apart, `try_compile` succeeds; the error row passes. Hint scope: a hint crossing four splits keeps all four and the map builds (*Panel review*) |
| W1 guard: predecessor Automated rows | `cargo test -p postretro-level-compiler --bin prl-build` on the occluder, runtime_cells, brush_bsp, cell_cap, door and portals filters, in every phase; every re-record listed with both values | achievable as stated | pass, 380 of 380 after review (379 plus the new G3 row); 385 of 385 after the panel review (*Panel review*). Re-records: F9 closed slices and the void row (*Task 5*). Predecessor fixture edits are listed in *Review* |
| W2 guard: `local-edit-warm-builds` rows, RW-22 | that brief's tests unedited, including `tests/warm_equals_cold_heavy.rs::l18_reversed_resave_of_the_{water,glossy}_map_equals_cold` with `--ignored` | achievable as stated | pass; the `l3b` timing row fails only when contended (*Task 8*) |
| W3 guard: source gate | `git diff 5a16b088 --` the paths in *Runs and ceilings*, read at preflight; grep for map keys and `std::env` | achievable as stated | pass (*Task 8*) |
| M1 guard: ray grid; no step-cap trip after the last phase | `world_poses_ray_sweep` per full- and walk-set map per phase, gated per *Runs and ceilings* | achievable as restated (owner ruling) | pass at every phase; no step-cap trip at p4 |
| M2 guard: bake gap | `world_poses_bake_gap` replay per full-set map per phase | achievable as restated (owner ruling) | pass; 0 deferred texels everywhere |
| M3 guard: id-51 line-of-sight share; no tripped id-51 walk | Task 2's line-of-sight reader plus the id-51 bake's trip count, on full- and walk-set maps | achievable as restated (owner ruling) | pass; no id-51 bake walk trips at p4 |
| M4 guard: kit galleries low and mid under 0.1% | M3's reader, at p4 | achievable as stated | pass; 0 on both, from 6.91% and 7.38% |
| M5 guard: ported samples match the study's harness; drawn within 0.1% | each full- and walk-set map's pre-change build in Task 3b, against a harness `base` run on the same source | achievable as restated (owner ruling) | pass on all six (*Tasks 2–3*) |
| M6 guard: classification and prism log lines match | prl-build logs per map per phase, all three sets | achievable as stated | pass on all 22 maps in every phase |
| M7 reported per phase, against ceilings | full and walk sets: sweep records → per-map and per-class report, with the walk set's texel and SH rows omitted; counts set: interior cells and runtime portals | measure, stop on ceiling | every swept map under both ceilings in every phase, p4b included (`kit_gallery_mid` 4.5% under its ceiling) |
| M8 reported after the last phase | full and walk sets: runtime-cells line, sweep records, M3 reader, id-51 bake log, and lightmap texel area in cells wider than the cap with its share of the map (owner 2026-12-02; id-22 cell blocks against cell bounds); counts set: runtime-cells line | measured | reported (*Phase 4 measurement*), superseded by *Phase 4 re-measure, p4b*; the id-46 column counts a same-cell pair as held |
| Man1 owner camera routes with CPU and GPU timing | owner, in-engine. The showcase and lake routes fly the full-set bakes. The `kit_gallery_low` route flies the walk-set bakes, so its GPU figures are at coarse density, labelled as such, unless the owner bakes that map at production density for the route | manual | open: owner, in-engine. The Mac pass is still to come |
| Man2 owner walks for late surfaces | owner, in-engine | manual | open: owner, in-engine |

## Tasks

- **Machine sharing.** Heavy runs hold the lock (`~/.cache/postretro-heavy/run-heavy.sh`) with a timeout through `~/.cache/postretro-heavy/with-timeout.sh <secs>`, since this Mac has no `timeout`: 2,400 s for a suite, and per-bake timeouts from the pilot.
- **Throttle.** While the owner works, cargo and prl-build run at most 6 jobs under `nice`.
- **Pilots.** Each measurement batch pilots one map per configuration and aborts on the first invalid run.
- **First-game bakes** run the DataScript stage, which the study harness skipped. Task 1 surfaces any scripts-build setup they need.
- **Each phase task ends with** the predecessor suite, the cell-dependent goldens (*Corrections*) and the hinted-fixture check.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **Riskiest premise first.** Grid first through a full bake. Build `prl-build-main` and `prl-build-study`. Bake the showcase level with each, the study binary under `PR_EXP_CAP_FIRST=1 PR_EXP_CAP_FIRST_OPEN=0.9 PR_EXP_CAP_FIRST_SPAN=3`. Record poses on the main bake, then run the ray sweep and the bake-gap replay. No bake ran in the study, and whole-cell residency demand rose 13% there. Report the bake gap, deferred texels, SH clusters and drawn lightmap texels. A failed guard stops for the owner before any phase code lands | integrating executor | — | done: premise holds, no stop. See *Evidence*, Task 1 |
| 2 | **Measurement tooling.** The world-pose sweep gains: per-pose portal tests and drawn surface on `portal_traverse_uncapped`; the study's surface samples; a line-of-sight reader against the lead-0 id-51 set at fixed positions; the id-46 graded-pair share; a per-map and per-class report against the ceilings. The samples are written once per map from its pre-change build. First check the sample generator's triangle order against the harness (`exp_sweep.rs` draws over the compiler's `GeometryResult` order). If a PRL-side port cannot match it, the sweep imports the harness's sample file instead | worker, `crates/postretro/.../world_poses/` and the one `crates/visibility` seam | 1 | done: 7cd267195; samples imported from the harness (no PRL holds its triangles); see *Evidence*, Tasks 2–3 |
| 3a | **Baseline bakes.** The full and walk sets with `prl-build-main` at the pinned flags; the pilot fills in the map table. Counts-set runtime-cells lines from `prl-build-main`. Study-harness re-runs into `$R/harness`: `base` on the six swept maps (for M5), and `cf90s3` and `cf90s3_sec` on the lake | integrating executor | 1 | done: see *Evidence*, Tasks 2–3 |
| 3b | **Baseline sweeps.** Record poses and samples, run every sweep into `rec/base`, and prove M5 on the six swept maps | integrating executor | 2, 3a | done: M5 passes on all six; see *Evidence*, Tasks 2–3 |
| 4 | **Phase 1, cell grid.** First commit: the debug digest line alone, with no pitch change. Copy that binary aside as `prl-build-digest` and take every map's before digest from it. Then: ceiling and pitch through `MapData` and the Quake adapter; validation; `CellSizeCap` and `OccluderPartition` read the pitch. G1–G4. Report the phase. Code may proceed during Task 1; a Task 1 stop pauses it | integrating executor | — | done: G1–G4 pass; see *Evidence*, Task 4 |
| 5 | **Phase 2, grid first.** First rank in `select_occluder_splitter`; width on open-space extent; the open-share guard as an argument. The hall fixture and F1–F9; predecessor suite, listing re-records; goldens; hinted PRL. Runtime-cells counts on every map. Diagnose `stress-warren-showcase`'s rise (open question 1). It gets no bake, so the diagnosis uses the study harness's partition-only sweep (`prl-build-study`, `base` against `cf90s3`, seconds a run, where the rise reproduces) to find the poses, then compares phase 2's cells and tier splits there against base. Bakes and sweeps on the full and walk sets; M1–M7 against ceilings. Report the phase | integrating executor | 3b, 4 | done: d0220ff43; all rows and guards pass; see *Evidence*, Task 5 |
| 6 | **Phase 3, section counting.** Classifier accessor and `section_units.rs`, rebuilt without env reads. S1; S2 with attempt 1's failure recorded; predecessor suite, goldens and hinted PRL. Counts-set runtime-cells lines and M6. Bakes and sweeps on the full and walk sets; M1–M7. Report the phase | integrating executor | 5 | code in (ccf00d2dd); S1 passes; done: 90912f742; every guard and ceiling passes; S2 fails on `kit_gallery_low` by 4 cells, accepted by the owner as recorded (2026-12-02) |
| 7 | **Phase 4, collapse.** `pipeline/runtime_cells/collapse.rs`, wired in `pipeline.rs` and `of_partition` (which returns the collapsed tier); geometric seeds; door planes and pitch by argument; the fold rule. C1–C12; W1 re-records and collapsed-tier reads listed; goldens; hinted PRL. Counts-set runtime-cells lines and M6. Bakes and sweeps on the full and walk sets; M1–M8. Classify the ray-guard pose. Report `kit_gallery_low`'s cells wider than the cap with the size spread | integrating executor | 6 | done: 504c1951f, f42586194; every guard and ceiling passes; see *Evidence*, Task 7 |
| 8 | **Whole change.** W1–W3, M6. Re-measure `docs/level_design.md` §Merging Brushes's cell and portal figures on the generated level, and record them for landing | integrating executor | 7 | done: W1 379/379, W2 pass, W3 clean, M6 22/22; §Merging Brushes re-measured; see *Evidence*, Task 8 |

The owner sees each phase's rows and sweep before the next phase begins (Decision, *Phases*). A ceiling breach or a failed gate stops the build for the owner. At landing, `research.md` §Review record gains the owner's 2026-12-01 measured-set and density rulings, and `docs/level_design.md` gains which grid cells divide on and the re-measured §Merging Brushes figures, beside the context updates the brief's Path lists.

## Evidence

Filled as tasks run:

- pre-change failures: F1, S2, C1, C6
- pre-change counts and keys: F3, F7, F9
- exterior cells with and without the cap: F8
- solid and interior cells around the fold: C9
- test re-records and collapsed-tier reads, each with both values: W1
- golden re-pins, with provenance
- the pilot map table
- per-phase sweep tables against their ceilings

### Task 1: grid first through a full bake (showcase, 2026-12-01)

Binaries: `prl-build-main` from ff31a210e (source equals main) and `prl-build-study` from a5fcde297, with `PR_EXP_CAP_FIRST=1 PR_EXP_CAP_FIRST_OPEN=0.9 PR_EXP_CAP_FIRST_SPAN=3`. Flags: `--no-cache --no-tui -j 6 --sh-probe-spacing 4.0 --baked-root $R/baked`, authored density 0.1. Bakes took 429 s (main) and 314 s (spike). 1,752 poses were recorded on the main bake.

| Measure (per pose: mean / p95 / max) | Main | Grid first (study) | Change |
|---|---|---|---|
| Interior cells / runtime portals | 5,226 / 13,628 | 3,148 / 7,917 | −40% / −42% |
| Portal tests (capped walk) | 1,075.9 / 3,902 / 7,141 | 622.6 / 2,339 / 3,993 | −42% mean |
| Drawn cells | 143.1 / 506 / 856 | 87.7 / 313 / 460 | −39% |
| Drawn faces | 1,218.8 | 1,171.4 | −3.9% |
| Frustum-kept triangles | 1,749.7 | 1,578.9 | −9.8% |
| Drawn lightmap texels | 1,283,644 | 1,407,905 | +9.7% |
| SH clusters | 28.2 | 24.4 | −13.5% |
| Lightmap pool, first generation | 13 layers | 12 layers | −1 |

- **Ray guard:** PASS on both, with 0 step-cap trips. The one culled-opening pose (`g5.22.0@0`) is the base's own, and no new ray misses there.
- **Bake gap:** PASS. Deferred texels were 0 before and after in all three sequences: random walk, far-point tour and pose tour.
  - Left-behind texels are reported, not gated. Random walk: 0 → 5,134,944. Pose tour: 462,883,312 → 378,882,624.
- **Against the study.** Its partition-only `cf90s3` gave 3,143 cells and 619.8 tests per pose, so the full bake reproduces it. Its whole-cell residency proxy rose 13.2%; the bake's drawn lightmap texels rise 9.7%, and the pool still sizes one layer smaller.

### Task 4: phase 1, cell grid (2026-12-01)

- **G2–G4.** `cell_grid_tests`: 8 pass. The predecessor `cap_tests` (19) pass, their `CELL_SIZE_CAP_M` reads renamed to the Quake pitch.
- **G1.** On all 22 maps, `prl-build-p1` (7d189758b) prints the same partition digest as `prl-build-digest` (ab99b2355), and the same runtime-cells counts as `prl-build-main`. `cell_grid_tests::quake_maps_resolve_a_1024_unit_pitch` asserts the Quake pitch's bits equal 26.0096's. Runs: `$R/scripts/g1.sh`, `$R/logs/g1/summary.tsv`.
- **Base counts, all maps:**

  | Map | Tier leaves | Interior cells | Runtime portals |
  |---|---|---|---|
  | occlusion-test | 339 | 119 | 270 |
  | campaign-test | 566 | 136 | 306 |
  | stress-warren-showcase | 1,258 | 522 | 823 |
  | stress-warren-crates | 1,857 | 741 | 1,115 |
  | stress-env-volumes | 9,512 | 3,245 | 5,203 |
  | mover-setpiece | 176 | 32 | 57 |
  | e24-environment-test | 227 | 63 | 99 |
  | stress-street | 1,942 | 1,648 | 3,885 |
  | stress-warren-hallway-inspection | 5,459 | 1,857 | 2,924 |
  | reflection-lake-test | 294 | 183 | 496 |
  | showcase | 12,331 | 5,226 | 13,628 |
  | kit_brutalist | 3,981 | 1,847 | 4,845 |
  | mechanisms | 1,975 | 1,032 | 2,254 |
  | signal_trial | 227 | 64 | 150 |
  | shine_study | 297 | 53 | 118 |
  | tint_study | 134 | 40 | 100 |
  | kit_gallery_low | 4,598 | 4,202 | 11,906 |
  | kit_gallery_mid | 1,913 | 1,748 | 4,784 |
  | kit_gallery_tall | 729 | 573 | 1,600 |
  | kit_gallery_doors | 1,207 | 672 | 1,565 |
  | kit_gallery_mech | 149 | 96 | 255 |
  | kit_gallery_sky | 180 | 45 | 123 |

- **Study harness re-runs** (`$R/harness`, `prl-build-study`). `base` on the six swept maps, tests per pose:

  | Map | Tests per pose |
  |---|---|
  | showcase | 1,075.9 |
  | kit_brutalist | 835.1 |
  | lake | 447.6 |
  | stress-street | 1,289.8 |
  | kit_gallery_low | 6,583.7 |
  | kit_gallery_mid | 3,248.7 |

  The lake under `cf90s3` and `cf90s3_sec` gives 203.7 tests per pose and 88 interior cells for both: none of its occluding sections moves the order there.

### Tasks 2–3: tooling and baselines (2026-12-01)

- **Tooling (7cd267195).** The world-pose sweep reads portal tests and drawn surface on the uncapped `portal_traverse_uncapped` (`test-seams`), and `world_poses_substrate` reads the id-51 lead-0 line-of-sight share, lead set sizes and id-46 graded reach. `experiments/phase_report.py` prints `m5` and per-phase reports. Commands: `context/plans/done/occluder-first-partition/measurement/world-poses/README.md` steps 6–7, wrapped in `$R/scripts/sweep2.sh <phase> <maps>`.
  - **Samples are imported, not regenerated.** The harness draws them over the compiler's pre-cut `GeometryResult` triangles, which no PRL stores, so the sweep reads `$R/harness/samples/<map>.samples`.
- **Bakes (3a).** All six finish far under the 45-minute pilot limit at the pinned flags, with no fallback (map table above). Counts-set base lines: *Evidence*, Task 4.
- **M5 (3b): PASS on all six.** Samples equal the harness's on every map. Drawn surface and portal tests are summed over the uncapped walk:

  | Map | Poses | Drawn, sweep vs harness | Tests, sweep vs harness |
  |---|---|---|---|
  | showcase | 1,752 | −0.0039% | −0.0047% |
  | kit_brutalist | 2,104 | 0.0000% | −0.0002% |
  | lake | 2,340 | −0.0001% | −0.0068% |
  | stress-street | 2,960 | −0.0005% | −0.0033% |
  | kit_gallery_low | 2,316 | +0.0000% | +0.0003% |
  | kit_gallery_mid | 2,304 | −0.0002% | +0.0079% |

  The harness's own pose generator finds one more floor on kit_brutalist (527 against 526; 2,108 poses), so it was re-run on the sweep's 2,104 poses, converted to its format (`$R/harness-m5`). Against the harness's own poses the sum is −0.13% and the per-pose mean +0.06%.
- **Base guards and figures.**
  - kit_gallery_low trips the step cap on 405 poses. 6.91% of its line-of-sight pairs lie outside the lead-0 set, the study's 6.92%.
  - kit_brutalist has one pose with a drawn-cell ray miss before any change (attempt 1 saw it too), so its unpaired ray sweep reads FAIL. Paired sweeps judge only new misses.
  - Bake gap: 0 deferred texels on every full-set map.

### Task 5: phase 2, grid first (2026-12-02)

- **Rows.** `grid_first_tests` (10), F1–F9, all pass. The predecessor suite (occluder, runtime_cells, brush_bsp, cell_cap, door, portals, hint filters: 242) passes. One row was rewritten under W1's allowance: `cell_size_cap_adds_no_exterior_cell_in_the_void_around_the_world` → `cell_size_cap_lines_through_the_void_around_the_world_carry_no_runtime_portal`. The long-hall fixture has 34 exterior cells with grid first against 26 uncapped; before grid first it had 26 capped.
- **Pre-change failures and figures** (grid first switched off at 7d189758b's ordering):

  | Row | Before grid first | With grid first |
  |---|---|---|
  | F1 | the two points in the empty block part | they share a cell |
  | F8, hall fixture exterior cells | 26 | 39 |
  | P17, root node | the dividing wall's plane | a grid line |
  | F3, a hair over three pitches | 28 cells, 63 portals, `ca32cbb9f866ae7a` | 21, 50, `92c00769f821c8b2` |
  | F3 exactly at, F7, F9 room scale | equal to pre-change | |
  | F9 closed slices | 4, 3, `e70cf1b6565a4f24` | equal (re-recorded after section counting as 4, 3, `70adc8fe6b0aa4b0`, again equal with grid first off) |
- **Goldens** (`layer_budget_sections_match_pre_change_cold_and_warm`, `gate_map_tests`, `census_tests`, `--test reflection_probe_exclusion_compile`) pass unchanged. The hinted fixture's bytes do not move.
- **Counts set** (`prl-build-p2`, d0220ff43): M6 matches on all 22 maps.

  | Map | Interior cells | Portals |
  |---|---|---|
  | occlusion-test | 119 → 119 | 270 → 270 |
  | campaign-test | 136 → 132 | 306 → 315 |
  | stress-warren-showcase | 522 → 536 | 823 → 915 |
  | stress-warren-crates | 741 → 788 | 1,115 → 1,249 |
  | stress-env-volumes | 3,245 → 3,188 | 5,203 → 5,054 |
  | stress-warren-hallway-inspection | 1,857 → 1,872 | 2,924 → 2,949 |
  | mechanisms | 1,032 → 998 | 2,254 → 2,198 |
  | tint_study | 40 → 40 | 100 → 100 |
  | kit_gallery_tall | 573 → 199 | 1,600 → 545 |
  | kit_gallery_doors | 672 → 613 | 1,565 → 1,474 |
  | kit_gallery_mech | 96 → 57 | 255 → 134 |
  | kit_gallery_sky | 45 → 47 | 123 → 124 |

  mover-setpiece, e24, signal_trial and shine_study are unchanged.
- **Sweeps** (`phase_report.py report --phase p2`). Every guard passes: ray guard (no new miss), bake gap (0 deferred texels everywhere), id-51 share, and both ceilings on every map.

  | Map | Tests per pose (uncapped) | Ceiling | Drawn surface | Drawn ceiling | Cells / portals | id-51 line-of-sight share |
  |---|---|---|---|---|---|---|
  | showcase | 1,075.9 → 692.0 (−35.7%) | 774.8 | +2.8% | +5% | 5,226 / 13,628 → 3,352 / 8,637 | 0.046% → 0.076% |
  | kit_brutalist | 834.3 → 834.3 (0%) | 1,189.9 | 0% | +5% | unchanged | 0.017% → 0.017% |
  | lake | 447.5 → 203.7 (−54.5%) | 254.6 | +2.9% | +5% | 183 / 496 → 88 / 235 | 0 → 0 |
  | stress-street | 1,289.7 → 1,390.6 (+7.8%) | 1,746.9 | +6.1% | +7.7% | 1,648 / 3,885 → 1,540 / 3,599 | 0 → 0 |
  | kit_gallery_low | 6,583.7 → 570.4 (−91.3%) | 719.1 | +5.0% | +6.2% | 4,202 / 11,906 → 378 / 953 | 6.91% → 0 |
  | kit_gallery_mid | 3,248.9 → 1,732.7 (−46.7%) | 2,081.6 | +0.5% | +5% | 1,748 / 4,784 → 858 / 2,459 | 7.38% → 0 |

  - **Step-cap trips:** 405 → 0 on kit_gallery_low, 0 elsewhere.
  - **Runtime path:** drawn lightmap texels showcase +9.4%, stress-street +4.6%, lake −1.1%, kit_gallery_low −3.4%; SH clusters −12.6% to −63.6%, except stress-street (+11.7%).
- **kit_brutalist.** No grid line passes the open-space width and the 0.9 share, so it compiles as before. The study read width on region bounds, cut it, and rose 15%.
- **Open question 1, `stress-warren-showcase`.** Study harness, `base` against `cf90s3`: 522 → 594 cells and 38.6 → 52.9 tests per pose.
  - **Rank counts:** 78 grid-first nodes, occluder rank 912 → 1,058, last-rank cap 144 → 80.
  - **Cause:** the map is far wider than three pitches, and a grid slice through a warren of thin-walled rooms crosses most walls edge-on, so it reads over 0.9 open. Grid lines then cut rooms the occluder planes alone bounded, and a wall crossing a grid line has its planes split once in each block.
  - **Scope:** this is the "wide and open at the line" limit the street non-goal names. On this build the map is 522 → 536 cells, and it is a counts-set map, so it has no sweep.

### Task 6: phase 3, section counting (2026-12-02)

- **Build.** `prl-build-p3` at ccf00d2dd. Rows: S1 (A1–A7) passes, and the fixed tiled-hall pin gives 26 = 26. The goldens (`layer_budget_sections_match_pre_change_cold_and_warm`, `coverage_proof_on_gate_maps`, `shared_edge_census_on_gate_maps`, `--test reflection_probe_exclusion_compile`) pass unchanged. The hinted PRL was regenerated at ccf00d2dd.
- **S2, restated (owner 2026-12-02).** It **fails on `kit_gallery_low`** and passes on `kit_gallery_mid`.

  | Map | Interior cells, p2 → p3 | Tests per pose, p2 → p3 | Study, cf90s3 → cf90s3_sec |
  |---|---|---|---|
  | kit_gallery_low | 378 → 382 (+1.1%) | 570.4 → 573.6 (+0.6%) | 394 → 386 cells, 575.3 → 566.5 tests |
  | kit_gallery_mid | 858 → 702 (−18%) | 1,732.7 → 1,585.0 (−8.5%) | 857 → 653 cells, 1,665.3 → 1,419.6 tests |

  - Attempt 1's tiled-shell rise was +28% cells on `kit_gallery_mid`; here it is −18%.
  - On `kit_gallery_low` the study fell by 8 cells; this build rises by 4. The builds differ in where width is read: the study read region bounds, this build reads open space.
  - Synthetic halls: see *Block, resolved*.
- **Counts set** (`prl-build-p3`). M6 matches on all 22 maps. Interior cells and portals, p2 → p3:

  | Map | Interior cells | Portals |
  |---|---|---|
  | showcase | 3,352 → 1,952 | 8,637 → 5,154 |
  | kit_brutalist | 1,847 → 1,135 | 4,845 → 2,893 |
  | stress-street | 1,540 → 1,212 | 3,599 → 3,132 |
  | campaign-test | 132 → 86 | 315 → 175 |
  | mechanisms | 998 → 867 | 2,198 → 1,897 |
  | kit_gallery_doors | 613 → 245 | 1,474 → 596 |
  | kit_gallery_tall | 199 → 217 | 545 → 601 |
  | tint_study | 40 → 64 | 100 → 136 |
  | signal_trial | 64 → 55 | 150 → 136 |
  | mover-setpiece | 32 → 35 | 57 → 64 |
  | stress-env-volumes | 3,188 → 3,171 | 5,054 → 5,024 |
  | stress-warren-hallway-inspection | 1,872 → 1,860 | 2,949 → 2,942 |
  | e24-environment-test | 63 → 64 | 99 → 100 |
  | kit_gallery_sky | 47 → 49 | 124 → 130 |

  The remaining maps are unchanged. `tint_study`'s rise is attempt 1's room-scale rise, which the owner accepts (Decisions).
- **Sweeps** (`phase_report.py report --phase p3`, against base). Ray guard: no new miss. Bake gap: 0 deferred texels everywhere. id-51 share: passes. Every map is within both ceilings.

  | Map | Tests per pose | Ceiling | Drawn surface | Drawn ceiling | Drawn lightmap texels | id-51 line-of-sight share |
  |---|---|---|---|---|---|---|
  | showcase | 1,075.9 → 453.6 (−57.8%) | 501.4 | +4.9% | +6.2% | +15.6% | 0.046% → 0.069% |
  | kit_brutalist | 834.3 → 639.4 (−23.4%) | 902.6 | +5.0% | +6.7% | +6.9% | 0.017% → 0.007% |
  | lake | 447.5 → 203.7 (−54.5%) | 254.6 | +2.9% | +5% | −1.1% | 0 → 0 |
  | stress-street | 1,289.7 → 1,460.6 (+13.3%) | 1,841.5 | +14.3% | +17.9% | +8.6% | 0 → 0 |
  | kit_gallery_low | 6,583.7 → 573.6 (−91.3%) | 708.1 | +5.0% | +6.2% | −3.4% | 6.91% → 0 |
  | kit_gallery_mid | 3,248.9 → 1,585.0 (−51.2%) | 1,774.5 | +0.3% | +5% | +2.0% | 7.38% → 0 |

  - **Step-cap trips:** 0 everywhere.
  - **Drawn cells outside id-51:** showcase 0 → 19. These are poses whose drawn set holds a cell outside their lead-0 set. The line-of-sight share stays under 0.1%; phase 4 reports it again.
  - **By class:** play levels −41.2% tests per pose, +5.0% drawn surface, +11.5% lightmap texels.

### Task 7: phase 4, collapse (2026-12-02)

- **Code.** `pipeline/runtime_cells/collapse.rs`, wired after `full_exterior_flood` and in `of_partition`, which returns the collapsed tier. The collapse log line sits beside the runtime-cells line.
- **Rows.** C1–C12 pass (13 tests in `collapse_tests.rs`). The predecessor suite: 379 pass. The R3/R22 premise reads the pre-pass tier (owner-delegated, *Block, phase 4*). No count or byte pin was re-recorded. The goldens pass unchanged, and the hinted PRL's bytes do not move.
- **W1 collapsed-tier reads:** `pocket_tests.rs` (`one_cell_per_tier_leaf`, `pockets_a_solid_parts_in_one_tier_leaf_are_separate_cells_with_no_portal_between`, the crack row), and in `tests.rs` `cell_tree_groups_each_interior_pocket_of_a_tier_leaf_into_one_cell`, the R3/R22 row and `merge_one_tier_subtree`.
- **Pre-pass figures:**
  - **C1**, attached-wall hall: interior/solid/portals 6/11/9 → 3/11/3; tier leaves 43 → 8. The points behind the wall are parted before the pass.
  - **C6**: with the study's judge order (fold before the door guard), a door plane with a solid jamb is undone.
  - **C9**, wall beside open floor: interior/solid (6, 11) → (3, 11); the wall–gap split folds. The sliver sub-case samples at centroids, is judged `Hidden(0)` and kept; the study's rule folds it. Restated under the panel ruling: each sliver draws in its own box, so the side's samples lie in the slivers rather than at centroids (24 samples, none at a centroid); `Hidden(0)` still holds (*Panel review*).
  - **C11**: the near-share split is `Seen(58)` of 64, unchanged with the pillar added.
  - **C4 fixtures, tier leaves before → after:** free wall 46 → 10, doorway 26 → 7, three rooms 51 → 13, sliver 27 → 8, two rooms 189 → 28, grid-first hall 87 → 48, attached wall at 1024.1 u 43 → 18.

#### Phase 4 measurement (2026-12-02)

- **Build.** `prl-build-p4` at f42586194.
- **Counts set.** M6 matches on all 22 maps. Interior cells and portals, p3 → p4, with splits undone by the collapse:

  | Map | Interior cells | Portals | Undone |
  |---|---|---|---|
  | showcase | 1,952 → 1,691 | 5,154 → 4,441 | 2,919 |
  | kit_brutalist | 1,135 → 1,056 | 2,893 → 2,723 | 1,282 |
  | stress-street | 1,212 → 1,156 | 3,132 → 2,991 | 477 |
  | lake | 88 → 86 | 235 → 232 | 88 |
  | kit_gallery_low | 382 → 362 | 963 → 905 | 312 |
  | kit_gallery_mid | 702 → 587 | 2,021 → 1,687 | 215 |
  | mechanisms | 867 → 839 | 1,897 → 1,846 | 441 |
  | stress-warren-showcase | 536 → 460 | 915 → 796 | 638 |
  | stress-warren-crates | 788 → 662 | 1,249 → 1,058 | 1,031 |
  | stress-env-volumes | 3,171 → 2,716 | 5,024 → 4,324 | 5,623 |
  | stress-warren-hallway-inspection | 1,860 → 1,585 | 2,942 → 2,513 | 3,187 |
  | occlusion-test | 119 → 110 | 270 → 255 | 170 |
  | campaign-test | 86 → 72 | 175 → 145 | 274 |
  | tint_study | 64 → 64 | 136 → 136 | 28 |
  | kit_gallery_tall | 217 → 217 | 601 → 601 | 61 |
  | kit_gallery_doors | 245 → 242 | 596 → 589 | 154 |

  The other six maps move by at most one cell. On the showcase, 2,658 of the 2,919 undone splits fold in a solid side; 304 merges are refused as wider than the pitch and 204 as seen in under 9/10 of the pairs. No door plane is undone anywhere.
- **Sweeps** (`phase_report.py report --phase p4`, against base). Ceilings come from `summary-5a16b088.tsv`, the study re-measured after the order-free splitter.
  - **Guards:** M1 ray guard, no new miss on any map. M2 bake gap, 0 deferred texels. M3 id-51 share, no higher than before or under 0.1%.
  - **M4:** the share on `kit_gallery_low` and `kit_gallery_mid` is 0 (from 6.91% and 7.38%).
  - **Step cap:** no swept pose trips it, and no id-51 bake walk does (`kit_gallery_low`: 68,301 step-limited bake walks → 0).

  | Map | Tests per pose | Ceiling | Drawn surface | Drawn ceiling | Drawn cells | Drawn lightmap texels | SH clusters | id-51 line-of-sight share |
  |---|---|---|---|---|---|---|---|---|
  | showcase | 1,075.9 → 413.7 (−61.5%) | 452.9 | +6.5% | +8.2% | −64.2% | +17.9% | −27.4% | 0.046% → 0.031% |
  | kit_brutalist | 834.3 → 610.3 (−26.8%) | 823.5 | +5.1% | +7.0% | −24.2% | +7.4% | −7.0% | 0.017% → 0.007% |
  | lake | 447.5 → 202.0 (−54.9%) | 252.5 | +2.9% | +5% | −47.3% | −1.0% | −17.1% | 0 → 0 |
  | stress-street | 1,289.7 → 1,428.1 (+10.7%) | 1,781.9 | +14.6% | +18.3% | −17.5% | +9.5% | +15.5% | 0 → 0 |
  | kit_gallery_low | 6,583.7 → 542.2 (−91.8%) | 666.6 | +5.0% | +6.3% | −84.8% | −3.3% | −63.9% | 6.91% → 0 |
  | kit_gallery_mid | 3,248.9 → 1,341.1 (−58.7%) | 1,498.9 | +0.3% | +5% | −61.5% | +2.1% | −43.1% | 7.38% → 0 |

  **By class (tests per pose, drawn surface):**
  - Play level: −44.8%, +5.7%.
  - Vista: −79.7%, +2.7%.
  - Stress: +10.7%, +14.6% (reported, not gated).

  **Drawn cells outside id-51** (reported): showcase 0 → 12 (19 at p3); 0 elsewhere after.

- **S2 after the last phase** (reported, owner 2026-12-02): `kit_gallery_low` 362 interior cells and 542.2 tests per pose, below both p2 figures (378, 570.4).
- **M8, per map, base → p4.**

  | Map | Interior cells / portals | id-51 entries, bake time | Lead-0 / lead-16 set, mean cells | Pairs within 30 m in one cell or with a graded id-46 record |
  |---|---|---|---|---|
  | showcase | 5,226 / 13,628 → 1,691 / 4,441 | 6,823,937, 63.5 s → 661,489, 10.7 s | 961.7 / 1,039.7 → 307.1 / 322.7 | 34.0% → 64.6% |
  | kit_brutalist | 1,847 / 4,832 → 1,056 / 2,723 | 1,803,665, 20.9 s → 613,310, 6.9 s | 769.6 / 860.4 → 531.9 / 571.9 | 17.9% → 25.4% |
  | lake | 183 / 496 → 86 / 232 | 33,479, 0.53 s → 7,396, 0.12 s | 180.6 / 182.8 → 85.4 / 85.9 | 75.8% → 91.3% |
  | stress-street | 1,648 / 3,885 → 1,156 / 2,991 | 2,646,756, 13.0 s → 1,299,371, 7.5 s | 1,050.1 / 1,386.9 → 922.7 / 1,075.0 | 27.9% → 31.9% |
  | kit_gallery_low | 4,202 / 11,906 → 362 / 905 | 13,729,103, 225.5 s → 126,172, 1.06 s | 2,946.0 / 3,100.2 → 353.6 / 353.6 | 52.6% → 99.0% |
  | kit_gallery_mid | 1,748 / 4,784 → 587 / 1,687 | 2,562,153, 28.0 s → 248,093, 3.26 s | 1,581.2 / 1,583.5 → 498.0 / 498.0 | 67.8% → 85.3% |

  The last column counts a pair whose two poses share a cell as held (`substrate.rs`), so it rises as cells grow: most of `kit_gallery_low`'s 52.6% → 99.0% is cell growth, not graded reach. Splitting same-cell pairs out needs a substrate-only rerun.

  Cell sizes are spread in each map's `structure` log (`$R/logs/p4/<map>.structure.log`).

  **Cells wider than the pitch** (horizontal AABB; the bound reads open space, so the AABB can only over-count). Lightmap texel share held by those cells, base → p3 → p4 (owner 2026-12-02):

  | Map | Base | p3 | p4 | Widest |
  |---|---|---|---|---|
  | showcase | 84, 8.59% | 47, 13.59% | 47, 13.62% | 3.00 pitches before and after |
  | kit_brutalist | 33, 4.19% | 21, 5.46% | 21, 5.46% | 1.75 → 1.69 |
  | lake | 14, 12.24% | 9, 22.93% | 9, 22.93% | 1.25 → 1.20 |
  | stress-street | 36, 15.32% | 6, 1.68% | 6, 1.68% | 1.23 → 1.15 |
  | kit_gallery_low | 15, 0.46% | 19, 3.78% | 19, 3.78% | 2.00 before and after |
  | kit_gallery_mid | 50, 10.59% | 21, 12.19% | 21, 12.21% | 2.00 → 1.50 |

  - The collapse adds no wide cell on any swept map: p3 and p4 counts are equal (C4).
  - Every widest cell exists before the change.
  - **Open question 3, `kit_gallery_low`.** It goes 15 → 19 wide cells, all under 2 pitches, and the rise arrives with grid first and section counting, not the collapse. Their texel share rises from 0.46% to 3.78% while the map's total texels fall 9%. These are cells where the cap's guards refuse every grid line, as F2's fixture shows. The guards are a quarter-pitch sliver and a slice under half open. Not traced cell by cell on the map.
- **Open question 2, the ray-guard pose.** No pose gains a miss on this build. `kit_brutalist`'s one miss (pose g12.20.0@0) is already present on the pre-change build and classifies as an unreached drawable cell, not an opening under the portal-area cull. The after builds add none.
- **Constants as built.** Ceiling 32 m. Every measured map resolves the Quake pitch, 26.0096 m. Grid first past 3 pitches of open space, open slice over 0.9. Collapse 9/10 of 64 pairs, 12 samples a leaf from 400 tries, inset 0.02, 48 merged samples.

### Task 8: whole change (2026-12-02)

- **W1.** Predecessor suite 379/379 (*Task 7*). No pin was re-recorded across all four phases except F9 closed slices (*Task 5*) and the void row's replacement (*Task 5*). Collapsed-tier reads are listed in *Task 7*.
- **W2.** `warm_equals_cold_heavy` with `--include-ignored`: `l18_reversed_resave_of_the_{water,glossy}_map_equals_cold` (RW-22) pass, as do the two edit rows.
  - `l3b_a_dense_repartition_bakes_whole_no_slower_than_cold` failed when run beside the other heavy rows (warm 41.0 s, cold 29.8 s) and passed alone (warm 25.1 s, cold 28.7 s). It is a timing row, contended.
- **W3.** `git diff 5a16b088` is clean on the gated paths:
  - `crates/visibility/src`: only `entries.rs`'s `test-seams` entry, its re-exports and its test.
  - `crates/level-format`, `crates/level-loader`: unchanged.
  - `occluder_classify.rs`: only `occluding_sections`.
  - `occluder_cluster/`, `door_recognition.rs`, `shadow_prism.rs`, `cell_residency_bake/` and `cell_visibility_bake.rs`: unchanged.
  - No `std::env` read in `partition/` or `pipeline/runtime_cells/`, apart from the pre-existing test-only `leak_tests.rs` sweep switch and `collapse_tests.rs`'s own source scan. No map-key read there.
- **M6.** All 22 maps match in every phase.
- **§Merging Brushes re-measured.** The doc's generated level is the first-game project's showcase: 6,582 brushes today, 3,902 after `map merge-brushes`, against the doc's 6,741 → 3,931. Unmerged against merged (runtime-cells line):
  - **Main:** interior cells 5,226 → 2,695 (−48%), portals 13,628 → 7,006 (−49%), all cells 31,559 → 17,455 (−45%).
  - **This build (p4):** interior 1,691 → 1,617 (−4%), portals 4,441 → 4,268 (−4%), all cells 17,708 → 13,262 (−25%).
  - Merging now barely moves interior cells or portals, since a wall cut into many brushes shapes cells as one brush does. At landing the doc's "roughly 40% fewer portals and cells" sentence is rewritten to this. Faces were not re-measured.

### Preflight (2026-12-02)

- **Results:**
  - **Pass:** `cargo fmt --check`; `cargo clippy --all-targets -D warnings`, after a fix for the phase-1 `neg_cmp_op_on_partial_ord` (f601e8d51); `cargo check --release`; `crate-graph --check`; both reducer unittests.
  - **`cargo test`:** 7,972 passed and 2 failed, both in `mover_bounded_bake_goldens`, a whole-PRL golden the plan's golden list missed.
- **Fix.** The closet's cells regroup: 9 → 6 interior cells, 8 → 5 portals, 62 tier splits undone. A section A/B at low against main's compiler moved only cell-keyed sections (ids 15, 17, 18, 19, 22, 31, 37, 38, 39, 42, 43, 46, 49, 51, 54, 58). The SH and light sections kept their bytes. The five rows were re-pinned with a provenance comment, and both tests pass.
- **Resume point (paused by the owner).** Run the full `cargo test` once more, then `/review-panel` → `/fix-review-findings`, then the results column on AC-to-proof. The owner's manual rows (camera flights, the visual walk) remain open.

### Review (2026-12-02, Windows)

- **Full `cargo test` at c41c33e6f.** 18,695 passed, 4 failed. `mover_bounded_bake_goldens` passes after the re-pin.
  - **One failure from this branch, fixed.** `xtask` `static_line_of_sight_remains_only_in_host_hit_validation` matched the measurement helper `substrate.rs::line_of_sight`, which walks its own `segment_clear`, not the combat query. It is renamed `clear_pairs`.
  - **Three failures from main, all Windows-only.** `no_prl_writer_reads_ray_records` and both `mover_shot_gates` source scans build paths with `Path::display`, so their forward-slash allow-lists miss backslashed paths. `world_specular_test::smooth_specular_matches_the_frozen_pre_change_function` differs in the last float digits. This branch touches none of these files.
- **Gate after the fixes.** `cargo fmt --check` passes. `cargo clippy --workspace --all-targets -D warnings` (rustc 1.100) passes apart from main's `xtask/src/sdk_check/verify.rs` `needless_return`. A `needless_range_loop` in `section_scoring_tests.rs` was fixed. The W1 suite passes, 380 of 380. The output pins pass unchanged: `layer_budget_sections_match_pre_change_cold_and_warm`, `gate_map_tests` and `census_tests` with `--include-ignored`, `reflection_probe_exclusion_compile`, `mover_bounded_bake_goldens`, and the hinted round trip. Measurement: `walk_measurement`, 66 pass.
- **Panel.** Ten reviewers over four slices. No ordering, index or lifecycle bug was found. The collapsed tier is renumbered consistently, both call sites match, the door guard holds, and the uncapped walk is gated and matches the capped one.
- **Fixed in review. None of these changes compiler output.**
  - **Tests:**
    - G3 adds the pitch-equals-ceiling compile.
    - G4 runs on the lengthened hall fixture.
    - F5 asserts that a half-pitch grid line is taken.
    - C11 splits brush and side reversal and compares counts.
    - The hair cases use 0.04 u.
    - The tiled-hall pair is pinned at 26 = 26.
    - Shared helpers moved to `test_fixtures.rs`.
    - `fixture_pipeline::load_map` resolves the map's pitch. For IdTech2 this is the same value as before.
  - **Comments and logs:**
    - The `SplitTier::Occluder` and `partition_with_occluder_tier` docs state the grid-first rank.
    - Plan pointers in code now point at `context/lib`.
    - The runtime-cells line logs the ceiling.
    - The collapse's door-plane count is labelled as counting judged splits only. A door-plane split with a kept split beneath it is never judged.
  - **Measurement code:** a sweep pair with samples on one side only is invalid. The measurement README names the `crates/visibility` entry and six entries.
- **W1 predecessor fixture edits** (no assertion edited):
  - Calls gained the pitch argument (`quake_pitch_m()`) and the `sections` argument. Where they pass `&[]`, the order is unchanged; the classified ones pass `occluding_sections()`.
  - The window-split row in `portals/occluder_tier/tests.rs` passes its four walls as one section.
  - `merge_one_tier_subtree` clones the tier's `regions`.
  - Reads of `cells.partition.tier` became `cells.tier`, the collapsed tier.
- **`mover_bounded_bake_goldens` re-pin** (c41c33e6f, whole-PRL blake3), main → this build:
  - closet low `dc27aa2c…7789f92` → `9dc5b56c…2eee440`
  - closet high `118393fd…52a5596a` → `72df02c9…6109a0ce0b`
  - the three other rows: `185e0efe…8e0e3` → `9b377b4e…5ab6eb8`, `08a75a1a…f948fb39` → `066ee685…34358d77`, `99066ef3…bcc9b80a1` → `992039b3…e7fe6a35`
- **Owner decisions raised.** The owner ruled on the first three on 2026-12-02 (*Block, review*). F9's row is restated, and Review records the ruling there.
  - **C11 and the world bounds.** Region keys hash every vertex of a region, and a region on the edge of the world includes the world box. A brush that grows the world bounds therefore reseeds distant splits. In the probe (two rooms plus a hall, room 1 moved 700 u west), room 2's pre-pass cells are equal and its shipped cells differ. Moving room 1 south flips a near-share verdict from `Seen(58)` to `Hidden(57)`. Keying regions without the world-box faces changes compiler output, so the measurements would go stale. The alternative is narrowing C11 to brushes inside the world bounds.
  - **`stream_split_volume` against the collapse.** The collapse removes free-end, grid and open-floor portals, so a hint placed on one now fails the build by name. Door and doorway portals stay. `docs/level_design.md`'s portal list ("past the free ends of walls, and on its cell-size grid") needs rewriting at landing.
  - **F9's basis:** see its result.
  - **Possible later rules:** a lower bound on the pitch, since a tiny pitch explodes `grid_lines`. A front end whose grid has no step under the ceiling gets 32 m silently.

### Rulings applied (2026-12-02, Windows)

- **Hint guard and H1.** Built as recorded in *Block, review*.
  - **Header comment.** The predecessor `hint_tests.rs` header said hint volumes "never shape" cells. It now says a hint never adds a split and only keeps one the collapse would otherwise undo. No assertion changed. `hinted_fixtures_cells_and_portals_match_the_maps_without_hints` still passes, because the committed fixtures' hints sit on door portals.
- **C11 key fix.** Built as recorded in *Block, review*.
- **C11 restated, and the two further leaks fixed.** Both are recorded in *Block, review*.
  - **New rows.** `collapse_gives_a_split_with_the_same_sides_the_same_verdict_and_samples_as_the_world_grows`, `collapse_merges_three_sides_to_the_same_samples_in_either_order` and `collapse_reads_no_door_in_another_room_on_a_room_two_split_as_the_world_grows`.
  - **Record.** Under `cfg(test)`, `CollapseRecord` carries each judged split's plane, side keys, verdict and merged side, and each tier leaf's samples. `merged_samples` is the merge's own trim, and the associativity row tests it.
  - **Moved.** The C11 split nearest the share moved from `Seen(60)` to `Seen(59)` under the quantised sampling box.
  - **Output pins.** All pass unchanged again, so none was re-pinned.
  - **Split.** The guard and leak work took `collapse.rs` to 779 lines, so it is split. `collapse/seeds.rs` holds the seeds, the SplitMix64 stream, the rank order and the merged trim. `collapse/guards.rs` holds `DoorPlanes` and the hint guard. The pass keeps 624 lines, its test-only record among them. C12's source scan reads both new files.
- **W1 edits** (no predecessor assertion edited):
  - `collapse` and `collapse_recorded` take the split hints. The C12 thread row passes `&[]`.
  - `OccluderPartition` carries `split_hints`. `ShippedCells::of_map` and the gate-map and fixture harnesses pass the map's hints, as `pipeline.rs` does.
  - `TierRecorder::record_tier_node` no longer takes a polytope. `TierRegions` holds a key and a centroid per full-tree leaf.
  - **C11's precondition.** Before the fix, the test required a judged Seen or Hidden split within ±2 pairs of the share. Under the new seeds, none falls within ±2. It now takes the judged split nearest the share: `Seen(60)` of 64, nodes 164 and 169 with the pillar.
- **Suites.**
  - W1 passes, 381 of 381: the 380 rows plus H1. After the C11 rows, it passes 384 of 384.
  - Every output pin passes unchanged, so none was re-pinned: `mover_bounded_bake_goldens`, `reflection_probe_exclusion_compile`, `layer_budget_sections_match_pre_change_cold_and_warm`, `gate_map_tests`, `census_tests` and the hinted round trip.
  - `cargo fmt --check` passes. `cargo clippy --workspace --all-targets -D warnings` passes apart from main's xtask `needless_return`.
  - Full `cargo test --workspace --no-fail-fast`: 18,696 passed, 4 failed. All four are main's Windows-only failures:
    - `no_prl_writer_reads_ray_records`;
    - both `mover_shot_gates` scans. The line-of-sight scan now trips on main's backslashed `crates/netcode/src\lib.rs` path, not on this branch's helper;
    - `smooth_specular_matches_the_frozen_pre_change_function`.
- **After merging main** (897a394de, 2026-12-02; it touched `parse.rs`, `map_data.rs` and `pipeline.rs`, with no conflict):
  - fmt and clippy pass, apart from main's xtask `needless_return`.
  - The output pins pass unchanged.
  - Full `cargo test --workspace --no-fail-fast`: 18,703 passed, 4 failed. The four are main's Windows-only failures listed above.
- **Compiler output.** The new seeds change which samples and pairs the collapse draws, so shipped cells can move on maps whose verdicts sit near the share. The hint guard changes only maps with split hints. The Mac measurements of p4 are stale until it is re-measured.

### Panel review (2026-12-02, Windows)

- **Panel.** On `2c32e37eb..5036180d3`, main's merged files excluded: two correctness tracers (hint flow; seed and sample flow) and an adversarial tester on the guards (Opus), hygiene and drift (Sonnet). No 🔴. Resolved in *Block, panel review*.
- **Code.**
  - `collapse/seeds.rs`: `Sample` (point and weighted rank), `lowest_ranked`, and `merged_samples` over samples; `rank_order` is gone. `plane_bytes` is `pub(super)`.
  - `collapse.rs`: `Side` carries `doors` in place of `geometry`; `leaf_draws` samples one open leaf; `sample` keeps a tier leaf's lowest-ranked; the pass no longer holds `inside`. `sampled_at_centroids` counts open leaves, not tier leaves.
  - `collapse/guards.rs`: `DoorPlanes::on_plane` and `reaches`, `doors_reached`; `splits` is test-only. `hinted_splits` validates hints once into `CheckedSplitRegion`s.
  - `streaming_hints.rs`: `CheckedSplitRegion` replaces `split_region_matches_portal` and `seam_region_matches_portal`; the resolver uses it.
  - `occluder_tier.rs`: a vertexless leaf records an empty grid box.
- **Rows.**
  - New: `a_split_hint_keeps_every_split_it_crosses_and_the_map_builds`. The hint along the attached wall's prism plane crosses four pre-pass splits (nodes 26, 29, 30, 31); all four stay tier splits, and the map builds.
  - The door-elsewhere row gains a variant with a solid brush in the void below room 1, across the door's planes. Its room-2 splits on door planes read no door under the guard, through the void, or over solid leaves: like the earlier variants, the fixture does not reproduce the leak it guards.
  - The associativity row ranks weighted samples, checks a third merge order, and that weight leads the rank.
  - C9's sliver sub-case restated (*Task 7*). The judged-splits map asserts on a collision.
  - World growth, judged splits keeping their sides (of 102), and of those judged on sampled pairs: west 81 (14), south 37 (4), taller 13 (0), lower floor 14 (0). Every shared split keeps its verdict and merged side.
- **Suites.**
  - Collapse and hint rows: 21 of 21. W1: 385 of 385 (384 plus the hint-scope row).
  - Every output pin passes unchanged, so none was re-pinned: `mover_bounded_bake_goldens`, `reflection_probe_exclusion_compile`, `layer_budget_sections_match_pre_change_cold_and_warm`, `gate_map_tests`, `census_tests` and the hinted round trip.
  - `cargo fmt` clean. `cargo clippy --workspace --exclude xtask --all-targets` clean apart from main's unused `postretro-net` dependency in `combat-model`.
  - Full `cargo test --workspace --no-fail-fast`: 18,704 passed, 4 failed. The four are main's Windows-only failures (*Rulings applied*).
- **Compiler output.** Sampling and the door guard change the collapse's output in principle; the pinned maps do not move. The Mac's p4b rebuild takes this commit.


### Phase 4 re-measure, p4b (2026-12-03, Mac)

- **Build.** `prl-build-p4b` at ed44c6eaf (the panel fixes: samples and door reach per open leaf, the hint guard, the world-box-free seeds). The same rig, flags and poses as *Phase 4 measurement*. A `kit_gallery_low` pilot was validated before the full set. These figures supersede phase 4's for landing; the phase 4 tables above stay as the record of f42586194.
- **Guards.** All pass on all six maps: M1 ray guard, no new miss (the sweeps' misses and culled misses equal base's or fall below them); M2 bake gap, 0 deferred texels; M3 id-51 share, no higher than before; M4 0 on both kit halls. No swept pose trips the step cap, and no id-51 bake walk is step-limited on any map.
- **Sweeps** (`phase_report.py report --phase p4`, against base, phase 4's ceilings). Every map within ceilings.

  | Map | Tests per pose (p4 → p4b) | Ceiling | Drawn surface | Drawn cells | Drawn lightmap texels | SH clusters | id-51 line-of-sight share |
  |---|---|---|---|---|---|---|---|
  | showcase | 1,075.9 → 422.0 (−60.8%; p4 −61.5%) | 452.9 | +6.4% | −63.8% | +17.6% | −27.2% | 0.046% → 0.031% |
  | kit_brutalist | 834.3 → 614.7 (−26.3%; p4 −26.8%) | 823.5 | +5.1% | −23.9% | +7.3% | −7.0% | 0.017% → 0.007% |
  | lake | 447.5 → 202.0 (−54.9%; unchanged) | 252.5 | +2.9% | −47.3% | −1.0% | −17.1% | 0 → 0 |
  | stress-street | 1,289.7 → 1,428.6 (+10.8%; p4 +10.7%) | 1,781.9 | +14.6% | −17.4% | +9.5% | +14.6% | 0 → 0 |
  | kit_gallery_low | 6,583.7 → 545.6 (−91.7%; p4 −91.8%) | 666.6 | +5.0% | −84.8% | −3.3% | −63.0% | 6.91% → 0 |
  | kit_gallery_mid | 3,248.9 → 1,431.4 (−55.9%; p4 −58.7%) | 1,498.9 | +0.3% | −60.2% | +2.0% | −42.3% | 7.38% → 0 |

  **By class (tests per pose, drawn surface):** play level −44.2%, +5.7%; vista −78.8%, +2.7%; stress +10.8%, +14.6% (reported, not gated). **Drawn cells outside id-51:** showcase 0 → 9 (p4 12).

- **Cells, p4 → p4b** (tier leaves, interior cells, runtime portals, splits undone). Every map that moved keeps more splits; none keeps fewer.

  | Map | Tier leaves | Interior | Portals | Undone | Kept as seen under 9/10 |
  |---|---|---|---|---|---|
  | showcase | 2,211 → 2,230 | 1,691 → 1,708 | 4,441 → 4,506 | 2,919 → 2,900 | 204 → 218 |
  | kit_brutalist | 1,248 → 1,252 | 1,056 → 1,060 | 2,723 → 2,736 | 1,282 → 1,278 | |
  | lake | 149 | 86 | 232 | 88 | unchanged |
  | stress-street | 720 → 722 | 1,156 → 1,162 | 2,991 → 2,994 | 477 → 475 | |
  | kit_gallery_low | 502 → 504 | 362 → 363 | 905 → 909 | 312 → 310 | 9 → 10 |
  | kit_gallery_mid | 572 → 594 | 587 → 611 | 1,687 → 1,786 | 215 → 193 | 15 → 25 |

  Counts set (partition-only), others that moved: `stress-warren-showcase` 460 → 462 interior, `stress-warren-crates` 662 → 674, `stress-env-volumes` 2,716 → 2,735, `stress-warren-hallway-inspection` 1,585 → 1,600, `mechanisms` 839 → 841. The rest are unchanged. M6 matches on every map.

- **Reading.** Per-open-leaf sampling with a volume-weighted keep judges slightly more splits as seen in under 9/10, so the collapse undoes a few fewer. The direction is the same on every map that moved. `kit_gallery_mid` moves most: 22 more splits kept, +24 interior cells, +99 portals, tests per pose −58.7% → −55.9%. Its headroom under the ceiling falls from 10.5% to 4.5%. The id-51 bake walks stay unlimited everywhere.
  - **Tabled: Owner ruling, 2026-12-03.** The sampler's lean toward keeping splits is left as built. The shift matters mainly on `kit_gallery_mid`; elsewhere it is under a point. A later splitter brief is expected to cut those cells further. The cause is unverified. One reading: the volume weight under-samples small open leaves near occluders. Another: a side now keeps up to 48 samples across all its open leaves, where it kept 12 from one draw, so more land behind occluders. A sampler change needs another p4b run.
- **S2 after the last phase:** `kit_gallery_low` 363 interior cells and 545.6 tests per pose, still below both p2 figures (378, 570.4).
- **Cells wider than the pitch, p4b** (count of interior, texel share, widest): showcase 47 of 1,708, 13.61%, 3.00 pitches; kit_brutalist 21 of 1,060, 5.46%, 1.69; lake 9 of 86, 22.93%, 1.20; stress-street 6 of 1,162, 1.68%, 1.15; kit_gallery_low 19 of 363, 3.78%, 2.00; kit_gallery_mid 21 of 611, 12.20%, 1.50. Unchanged from p4 within 0.01 points.
- **Records.** `$R/rec/p4b`, `$R/logs/p4b` (report in `report.txt`, counts in `counts_parsed.tsv`), script `$R/scripts/phase4b.sh`.
