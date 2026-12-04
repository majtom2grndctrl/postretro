# occluder-tier-locality: research

Derivation behind `index.md`. Compiler, visibility and loader source read at 3ccd7dc4. The study ran 2026-11-29 on branch `claude/trusting-goodall-z0m31v`: an env-gated harness in `prl-build`, every switch off by default. Tooling, switch table and raw tables: `experiments/README.md`, `experiments/summary.tsv`, `experiments/substrate.tsv`. Build attempt 1's evidence is `build-attempt.md`; its derivation is §Attempt 1 below.

## Instrument

`prl-build` with `PR_EXP_SWEEP` set compiles as far as geometry extraction, then runs the runtime walk over fixed world-space poses and exits. No bake runs, so a variant over the map set takes about two minutes.

- **Validation.** On the maps attempt 1 swept with the world-pose harness, pose counts match exactly and summed portal tests agree within 0.01%, baseline and section-counted alike (`kit_gallery_mid` 7,460,015 against 7,460,497; section counted 2,291 cells, 6,181 portals, +27.5% on both).
- **Drawn surface.** Up to 120,000 fixed points per map on drawn faces. Samples in reached cells inside the frustum stand for drawn area. Frustum-kept triangles are reported too, but fall when a partition cuts faces less, so they flatter coarser partitions.
- **Ray guard.** 48 × 27 rays per pose through the cell locator. It does not separate misses through openings under the portal-area cull, so read each variant against the baseline's count.
- **Substrate.** The real id-51 and id-46 bakes run on the partition, then are read at fixed positions, one per pose column and floor, at most 700 a map.

### Maps

Nine from `content/dev/maps`: occlusion-test, campaign-test, stress-warren-showcase, stress-warren-crates, stress-env-volumes, mover-setpiece, e24-environment-test, stress-street, stress-warren-hallway-inspection. Eleven first-game levels at that project's commit 8a0ee10: showcase, kit_brutalist, mechanisms, signal_trial, shine_study, kit_gallery_low, _mid, _tall, _doors, _mech, _sky. The kit galleries are generated prefab halls, one sealed room each; `kit_gallery_low` is 770 × 114 × 40 m. Attempt 1's `tint_study` was uncommitted there and is not in the set. The substrate runs cover thirteen of the twenty (`substrate.tsv`). `reflection-lake-test` was swept afterwards and belongs in the set a build measures (§The lake fixture).

## Walk work

- **About six portal tests per visible cell, on every map** (3.5 to 8.5). Re-expansion is not a multiplier worth chasing: coarsening the walk's snap grid eightfold cut tests 2.1%. Walk cost is cells in view.
- **Halls are the heavy maps.** Baseline tests per pose, mean / p95 / max: `kit_gallery_low` 6,584 / 19,842 / 23,189; `kit_gallery_mid` 3,238 / 8,766 / 10,446; `stress-street` 1,293 / 3,610 / 6,467; showcase 1,076 / 3,902 / 7,140.
- **The step cap is reached.** 405 of `kit_gallery_low`'s 2,316 poses pass 14,000 tests; `rendering_pipeline.md` §2 sizes the cap at 2× a worst walk of 6,608 and says ordinary poses never reach it. Over the set, 1,763 poses pass 5,000.
- **Walk time**, this container, `profiling` profile, one thread: mean 1.77 ms on `kit_gallery_low`, 0.22 ms on showcase. A dev build on the owner's Mac measured 0.53 ms for 1,880 tests (`done/occluder-first-partition/measurement/frame-cost/results/cpu_timing.txt`).

## Mechanism

Tier nodes by the rank that chose them, baseline:

| Map | Occluder | Prism | Door | Cap |
|---|---|---|---|---|
| kit_gallery_low | 972 | 193 | 0 | 3,432 |
| kit_gallery_mid | 867 | 177 | 0 | 868 |
| showcase | 10,040 | 562 | 0 | 1,728 |
| kit_brutalist | 3,311 | 102 | 98 | 468 |
| stress-street | 1,575 | 67 | 0 | 299 |

- `select_occluder_splitter` scores occluder-rank planes over the whole region. In a hall, each occluder's planes cut everything they reach, and a later sub-region that still touches the occluder repeats them.
- The slice credit (`CROSS_SECTION_WEIGHT`, scaled to the region's largest slice) prefers the plane with the largest slice: in a hall, the planes that cut the most open space. It was calibrated on occlusion-test, a room-scale map.
- The cap ranks last, so it cuts every slab the occluder planes left. `kit_gallery_low` classifies 46 brushes that occlude alone and 8 occluding sections, and compiles to 4,203 interior cells.
- q3map's blocksize, the cap's precedent, splits on the grid before structural splitting. The predecessor ranked it last on purpose (`done/occluder-first-partition/index.md` Decisions, `research.md` §Cell size).

## Variants

Twenty maps. Tests are summed portal tests against baseline; geomean is the per-map ratio's geometric mean; rescell is surface samples in reached cells, the whole-cell residency demand.

| Variant | Tests | Geomean | Drawn | Rescell | Poses over cap | Maps up / down >2% | Note |
|---|---|---|---|---|---|---|---|
| Section counting (attempt 1) | −1.3% | −10% | 0.0% | +0.6% | 422 | 4 / 6 | kit_gallery_mid +28% |
| Section + collapse, cap last | −3.6% | −14% | +0.2% | +1.3% | 405 | 2 / 13 | kit_gallery_mid +19% |
| Collapse alone, cap kept | −2.5% | −4% | +0.2% | +0.6% | 405 | 0 / 12 | |
| Collapse alone, no cap bound | −34% | −49% | +2.8% | +86% | 0 | 0 / 19 | |
| No cap | −47% | −33% | +2.7% | +93% | 0 | 0 / 19 | cells to 767 m |
| Cap 52 m | −32% | −25% | +1.4% | +20% | 0 | 0 / 19 | |
| Hull-peel + section | −8.6% | −24% | +0.7% | +1.6% | 333 | | kit_gallery_tall +27% |
| Balance term off | +18% | +17% | −0.7% | −1.4% | 491 | 10 / 4 | |
| Snap grid ×8 (runtime) | −2.1% | −2% | +1.5% | +1.2% | 415 | 1 / 8 | |
| Grid first, guard 0.5 | −61% | −34% | +3.3% | +12.5% | 0 | 8 / 11 | hallway +39%, kit_brutalist +31% |
| Grid first, guard 0.9 | −64% | −38% | +2.0% | +11.8% | 0 | 7 / 12 | warren +37% |
| Grid first 0.9, 3 caps | −55% | −24% | +2.0% | +10.8% | 0 | 6 / 8 | |
| … + section | −60% | −32% | +2.9% | +12.0% | 0 | 5 / 10 | |
| … + section + collapse (**chosen**) | −62% | −36% | +3.2% | +12.9% | 0 | 3 / 15 | |
| Grid first 0.9, no width limit, + section + collapse | −71% | −55% | +3.5% | +15.9% | 0 | 1 / 18 | fails behind-the-wall rows |
| Cell-graph merge, cap bound (model) | −74% | −74% | +6.3% | +22% | 0 | 0 / 20 | not shippable as modelled |

## Grid first

A region wider than the cap takes its cap grid line (`CellSizeCap::splitter`, with its own guards) before any occluder plane.

- **Why it works.** Each occluder's planes then split only the blocks the occluder touches, and the score runs on room-scale regions, where it was tuned. `kit_gallery_low`: 6,584 → 589 tests per pose with nothing else changed; its bake of id 51 fell from 363 s to under 3 s.
- **Open-share guard.** The cap's guard wants over half the line's slice open. Raising it to 0.9 for the first rank keeps lines out of walls and rooms: hallway +39% → +14%, `kit_brutalist` +31% → +12%, e24 +52% → +7%. 0.97 gains nothing more.
- **Width limit.** With no limit, grid first cuts room-scale fixtures and the predecessor's guards fail: all three `leak_tests` behind-the-wall rows (hidden space 18% walk-visible on the lintelled-doorway fixture, 45% at its worst pose), the retaining-wall row, `light_on_an_occluder_plane` and three cap pins. At 3 or 4 caps with the 0.9 guard and section counting, the suite's only moves are `cell_size_cap_adds_no_exterior_cell_in_the_void_around_the_world` (52 exterior cells against 26) and the byte-pinned `hinted_doorway` fixture. The limit costs nine points of summed gain.
- **The limit is a scale boundary.** The behind-the-wall fixtures are 2.5 caps wide inside, 2.61 with the slack around the world. With the 0.9 guard and section counting the three `leak_tests` rows fail at limits of 1.5 and 2 caps and pass at 2.5, 3 and 4. At 2.5 the root region is over the limit and the rows still pass, so the limit is not a clean test of fixture width; it is chosen by scale. A wider hall holding the same wall would leak the same way; on real maps that shows as the drawn-surface figures here, not as a failing row.
- **The limit alone does not protect room maps.** At the 0.5 guard it is erratic: hallway is +39% with no limit, +14% at 2 caps, +67% at 3 and +62% at 4; `kit_brutalist` +31%, +35%, +33% and −4%. With the 0.9 guard and 3 caps hallway is flat. The two conditions work together.

## Cell grid

`CELL_SIZE_CAP_M` is 26.0096: 1024 Quake units at 0.0254 m, chosen so grid lines land where walls and floors already meet (`cell_cap.rs`). The value is the Quake authoring grid's, held in a shared stage. `build_pipeline.md` §Source-format neutrality's line test splits it:

- **How wide a cell may be**: no front end would answer differently. Residency granularity, the id-51 leads (16 and 32 m), id-46 distances and the step cap's sizing are in metres. Engine side.
- **Where the lines fall**: a mesh or procedural front end has another grid or none. Front-end side.

Rounding, on a doubling grid such as Quake's (512 u = 13.0 m, 1024 u = 26.0 m, 2048 u = 52.0 m):

| Rule | Result for Quake | Range on any doubling grid | Risk |
|---|---|---|---|
| Largest step at or under a 26 m target | 512 u | (13, 26] m | A target a hair under a step halves the cap. The predecessor's sweep of 512, 768 and 1024 u walked least at 1024 on every map |
| Nearest step to a 26 m target | 1024 u | [18.4, 36.8] m | Cells can pass the engine's intent by 41% |
| Smallest step at or over a target | 1024 u for targets in (13, 26] | [T, 2T) | Cells up to twice the intent; residency cannot divide them |
| Largest step at or under a 32 m ceiling (**chosen**) | 1024 u | (16, 32] m | More cells when a grid's step sits just over the ceiling |

A ceiling is the quantity the cap exists for: the predecessor capped cells so a cell does not draw whole and its residency can divide. So the engine states an upper bound and the front end rounds down to its own grid. 32 m leaves 19% below it before Quake's step would fall to 512 u, and 2048 u is 63% over it. Only 26.0096 m is measured; a second front end resolving anywhere else in (16, 32] is unmeasured, and the study's 52 m run (tests −32%, whole-cell residency +20%) is the only evidence of the slope.

The width limit is counted in caps and the collapse is bounded by the cap, so both follow the pitch.

## Section counting under grid first

Attempt 1 failed where occluding sections are a level's tiled shell (`build-attempt.md` §Stop, second finding). Under grid first the shell stops reordering the hall: `kit_gallery_mid` is −63% with all three parts against +28% with section counting alone. Section counting still earns its place: added to grid first at 3 caps, showcase goes −42% → −63%, `kit_brutalist` +15% → −13%, `kit_gallery_doors` −2% → −54%, mechanisms +9% → −11%. `stress-street` is the exception: section counting alone cuts it 22%, and under grid first with a width limit it rises instead (+8% without section counting, +14% with).

## Collapse

Bottom-up over the tier tree. A tier node whose children are both whole tier leaves is undone when at least τ of sampled point pairs across its plane see each other; the merged leaf is the node's region, so it stays convex. Study values: τ 0.9, 12 points a leaf, 64 pairs a test, door planes never undone, merged open space at most the cap wide. A side with no open space folds in unconditionally.

- **Blocked by cap-last.** Alone it gains 2.5%: occluder splits sit above cap splits in the tree, so their children are never whole leaves. On `kit_gallery_low` 1,720 collapses were refused by the cap bound and 6 by visibility. Under grid first, occluder splits are at the bottom.
- **On the chosen combination**: showcase 4,999 tier leaves → 1,875 (refused: 218 visibility, 250 cap); `kit_brutalist` 2,577 → 1,126 (178, 89, 44 door).
- **Tests.** With the collapse wired into `RuntimeCells::of_partition`, the behind-the-wall and retaining-wall rows pass. `removing_a_door_between_rooms_a_and_b_leaves_room_c_unchanged` fails: room C's cells differ with the door present. Five rows fail because they index the uncollapsed tier against cells built from the collapsed one (`cell_tree_groups_each_interior_pocket…`, `no_runtime_portal_leads_into_solid…`, `pockets_a_solid_parts…`, `cell_and_portal_stage_keys_miss…`, `a_crack_under_the_portal_area_cull…`); they are unjudged, not known breaks.
- **Folding in a solid side changes solid cells.** A solid tier leaf is one cell; folded into a neighbour, its sub-leaves each become one. Interior cells do not change.
- **Sampling.** Points are drawn in tree order from a fixed seed, so output repeats for one tree. Brush-order independence was not tested.

## Chosen combination, per map

Grid first (0.9 open, 3 caps) + section counting + collapse (0.9). Interior cells, tests per pose, drawn surface:

| Map | Cells | Tests per pose | Tests | Drawn |
|---|---|---|---|---|
| showcase | 5,226 → 1,489 | 1,076 → 361 | −66.5% | +6.5% |
| kit_brutalist | 1,844 → 998 | 830 → 663 | −20.1% | +5.7% |
| mechanisms | 1,032 → 819 | 496 → 430 | −13.4% | +10.0% |
| signal_trial | 64 → 55 | 74 → 76 | +3.3% | 0.0% |
| shine_study | 53 → 53 | 84 → 84 | 0.0% | 0.0% |
| kit_gallery_low | 4,203 → 363 | 6,584 → 533 | −91.9% | +5.0% |
| kit_gallery_mid | 1,740 → 541 | 3,238 → 1,197 | −63.0% | +0.3% |
| kit_gallery_tall | 573 → 107 | 790 → 177 | −77.6% | +1.2% |
| kit_gallery_doors | 672 → 244 | 540 → 246 | −54.4% | +8.1% |
| kit_gallery_mech | 96 → 54 | 209 → 97 | −53.6% | 0.0% |
| kit_gallery_sky | 45 → 48 | 55 → 52 | −5.3% | 0.0% |
| occlusion-test | 119 → 110 | 198 → 188 | −4.9% | +0.1% |
| campaign-test | 136 → 65 | 80 → 34 | −57.1% | +5.3% |
| mover-setpiece | 32 → 30 | 41 → 40 | −3.1% | −0.6% |
| e24-environment-test | 63 → 47 | 33 → 27 | −15.5% | +10.0% |
| stress-warren-showcase | 522 → 515 | 39 → 50 | +30.4% | +0.7% |
| stress-warren-crates | 741 → 660 | 33 → 33 | −1.8% | +1.5% |
| stress-street | 1,648 → 1,160 | 1,293 → 1,437 | +11.2% | +14.6% |
| stress-warren-hallway-inspection | 1,857 → 1,666 | 56 → 54 | −4.0% | +1.6% |
| stress-env-volumes | 3,245 → 2,827 | 71 → 56 | −20.8% | +1.9% |

Poses over 5,000 tests: 1,763 → 46. Over the cap: 405 → 0. Worst walk after: 6,708 (`stress-street`). One pose gains a ray-guard miss, unclassified. The two rises are undiagnosed. `stress-street` rises 11–13% in the combinations with a limit of 2, 3 or 4 caps and falls 4% with none; `stress-warren-showcase` rises under every grid-first variant, least with no limit (+14%). `kit_gallery_mid` (283 × 133 m) pays most for the limit: −63% at 3 caps, −81% at 2, −83% with none.

### Re-measured after the order-free splitter

Main gained order-free splitter ties (canonical planes, ties broken by geometry, a re-save byte-identical) and content-order faces; this branch merged it at 5a16b088. The baseline and the chosen combination were swept again on the twenty maps and the lake (`experiments/summary-5a16b088.tsv`). Baseline tests per map moved by at most 0.6% (`kit_brutalist`), cells by at most 8 (`kit_gallery_mid`). Under the chosen combination summed tests are −62.3% against −62.2%; per map the change moved by at most 4 points (`e24-environment-test`, −15.5% → −11.5%), and drawn surface by at most 0.2 points. The figures above stand as the build's ceilings.

## By map class

The summed figures lean on four maps: the kit galleries hold 73% of baseline tests (`kit_gallery_low` 43%, `kit_gallery_mid` 21%). Split out, from `summary.tsv`:

| Variant | All maps | Non-gallery tests / drawn | First-game non-gallery | In-repo |
|---|---|---|---|---|
| Section counting alone | −1.3% | −22.2% / +2.4% | −28.4% | −17.0% |
| Grid first alone (0.9, 3 caps) | −54.7% | −1.3% / +2.0% | −11.5% | +7.2% |
| Grid first + section | −59.5% | −9.6% / +5.7% | −33.1% | +10.2% |
| Chosen (+ collapse) | −62.4% | −13.9% / +7.0% | −37.8% | +6.3% |
| No width limit, + section + collapse | −71.4% | −25.6% / +8.0% | −46.0% | −8.5% |

- **Grid first is the hall fix; section counting is the lever on play levels.** Outside the galleries the chosen combination cuts fewer tests than section counting alone and draws more. It is ahead on the first-game levels and behind on the in-repo maps.
- **`stress-street` is the in-repo loss** (141 × 85 m, the largest in-repo walk). Section counting alone: 1,005 tests a pose, no pose over 5,000. Any grid first on top of it is worse:

| Street, with section counting | Grid-first lines | Tests per pose | Poses over 5,000 | Drawn vs baseline |
|---|---|---|---|---|
| Baseline (no section counting) | 0 | 1,293 | 29 | — |
| No grid first | 0 | 1,005 | 0 | +4.5% |
| Guard 0.9, no width limit | 134 | 1,307 | 24 | +14.7% |
| Guard 0.9, 3 caps | 33 | 1,473 | 63 | +14.3% |
| Guard 0.99, 3 caps | 65 | 1,435 | 61 | +11.5% |
| Guard 0.9, 6 caps | 0 | 1,005 | 0 | +4.5% |

  A stricter open share does not help, and a limit wider than the map switches grid first off. So "wide and open at the line" does not tell a hall of small occluders from a street of large ones; the street's buildings are occluders whose planes earn their reach. The discriminator is open.

### Grid lines that cross no occluder

Tried as the discriminator (`PR_EXP_CAP_FIRST_CLEAR=1`): a grid line splits first only when it crosses no brush that occludes alone and no occluding section among the region's candidates. Cap's own 0.5 guard, no width limit, with section counting.

| Variant | All maps | Galleries | Non-gallery tests / drawn | First-game non-gallery | In-repo | Maps up >2% |
|---|---|---|---|---|---|---|
| Section counting alone | −1.3% | +6.5% | −22.2% / +2.4% | −28.4% | −17.0% | 4 |
| Chosen in the brief (0.9, 3 caps, + collapse) | −62.4% | −80.4% | −13.9% / +7.0% | −37.8% | +6.3% | 3 |
| Crosses none | −36.0% | −43.6% | −15.6% / +2.6% | −32.1% | −1.8% | 4 |
| Crosses none + collapse | −41.9% | −49.2% | −22.0% / +4.5% | −39.8% | −7.0% | 1 |

- **It returns the street's drawn surface** (+4.8% against +14%) and its tests to −6% with the collapse, still short of section counting alone (−22%). On the street every grid-first variant loses to none.
- **It loses the long hall**: `kit_gallery_low` −38% against −92%. The hall's own tiled floor and cut outer walls are occluding sections that cross every grid line, so the lines are refused. The tiled shell again.
- **The collapse earns more here**: six to eight points on non-gallery maps, and the maps that rise fall from four to one (`stress-warren-showcase`).
- No discriminator tried so far serves both a hall of small occluders and a street of large ones.

### The lake fixture

`reflection-lake-test`: a sealed hall 97.5 m square and 54 m tall around one lake, with posts, a dock, a boathouse, shore rails and crates. Swept after the twenty; its rows are in `summary.tsv` but in none of the sums above. 2,340 poses, no ray-guard miss under any variant.

| Variant | Interior cells | Tests per pose | Tests | Drawn |
|---|---|---|---|---|
| Baseline | 183 | 448 | — | — |
| Section counting alone | 137 | 374 | −17% | +0.2% |
| Collapse alone | 183 | 448 | 0% | 0% |
| No cap | 80 | 202 | −55% | +1.5% |
| Grid first, guard 0.9, no width limit | 147 | 220 | −51% | +2.7% |
| … + section + collapse | 91 | 144 | −68% | +4.2% |
| Chosen in the brief (3 caps) | 86 | 202 | −55% | +2.9% |
| Crosses none + section + collapse | 125 | 301 | −33% | +1.3% |

The lake sides with the galleries: grid first helps, the width limit costs (the hall is under four caps wide, so three lines qualify; at 2 caps it is 171 tests a pose, −62%), and crosses-none is weakest. Of the vista-scale maps, only `stress-street` loses to grid first. The street's open space is lanes between rows of buildings; the lake's and the galleries' is one room with objects standing in it.

### `tint_study`

The owner's latest copy, swept 2026-12-02 on the merged build (`experiments/summary-tint_study.tsv`; not committed in the first-game project). A room-scale level, 55 × 42 m (2.1 × 1.6 caps), 222 brushes, its ceiling and walls tiled. Under the width limit grid first never acts, so the chosen combination equals section counting alone:

| Variant | Interior cells | Tests per pose | Whole-cell residency | Drawn surface |
|---|---|---|---|---|
| Baseline | 40 | 95.6 | — | — |
| Section counting, with or without grid first and the collapse | 64 | 104.1 (+8.9%) | −6.4% | 0.0% |
| Grid first alone, the collapse alone | 40 | 95.6 | 0.0% | 0.0% |

Attempt 1's rise stands and the collapse undoes none of it: the extra splits bound rooms wider than the cap's bound on a merge. The cost is eight portal tests a pose; the finer cells cut whole-cell residency demand. With the ray guard on (2.57 M rays, `experiments/summary-tint_study-rays.tsv`), no miss either way. Attempt 1's "leave shell sections uncounted" cleared the rise only by giving up most of the gain elsewhere (`build-attempt.md` §Stop, second finding).

## Substrate

Thirteen maps, real bakes, baseline → chosen combination.

| Measure | Baseline | Chosen | No width limit |
|---|---|---|---|
| Interior cell extent, p95 (mean of maps) | 25.5 m | 25.8 m | 24.9 m |
| Interior cells wider than the cap | 329 | 183 | 111 |
| Positions in line of sight outside the lead-0 set | 2.88% | 0.00% | 0.00% |
| Lead-0 set: positions / surface | — | +5% / +4% | +5% / +4% |
| Lead-16 set: positions / surface | — | +3% / +3% | +3% / +3% |
| Lead-32 set: surface | — | +2% | +2% |
| id-51 entries | 29.4 M | 3.7 M | 3.3 M |
| id-51 bake, summed | 728 s | 78 s | 59 s |
| Pairs within 30 m with a graded id-46 record | 65.2% | 71.6% | 82.8% |
| … of those out of line of sight | 30.4% | 40.7% | 49.5% |
| Graded horizon, mean | 43.8 m | 63.6 m | 70.0 m |
| Same-cell pairs in line of sight | 92.6% | 92.0% | 96.2% |

- **Baseline id 51 is unreliable in halls.** The bake samples the walk under the runtime cap and keeps a tripped walk's partial reach (`pvs_sampling.rs`), so on `kit_gallery_low` 6.92% of line-of-sight pairs fall outside the lead-0 set. Showcase: 0.05% → 0.07%; `kit_brutalist` 0.02% → 0.01%.
- **id 46 gains reach.** It keeps 32 graded neighbours a cell (`CELL_VISIBILITY_FANOUT_K`); among many small cells that horizon is short. Showcase: 34% → 65% of pairs within 30 m graded.
- **id-51 size.** Showcase 6.8 M entries → 0.5 M, bake 134 s → 5 s; `kit_gallery_low` 13.7 M → 0.13 M.
- **Not all one way.** `kit_gallery_low` has more cells wider than the cap (15 → 25, p95 26.0 → 30.9 m), cause not found. Showcase's same-cell line-of-sight share falls 94.5% → 89.0%: the collapse merges at 0.9. `stress-street`'s lead-0 set grows 15%.
- **No cap** leaves cells up to 767 m and 2,533 over the cap, so a cell stops saying where something is.

## Rejected

- **Removing or raising the cap.** Gains with no test regression, but residency cannot divide: whole-cell demand +93% and +20%.
- **Cell-graph merge.** Merging any two cells across a portal on the same visibility test, with coplanar portals between merged cells joined into one hull. Largest and most even gain, but cells stop being contained in one convex region, which `portal_planes` reads to orient portals, so it needs stored orientation and a walk epoch. It drew 21% more surface on showcase and 27% on `stress-street`, and the model gained ray misses (4 poses at 0.9, 23 at 0.97).
- **Score reweighting.** Balance off: +18%. Hull-peel (planes that leave no interior opening split first): −25% on occlusion-test, +27% on `kit_gallery_tall`, +16% on `kit_brutalist`. Each moves maps both ways.
- **Runtime walk changes.** Snap coarsening: −2.1%.

## Not verified

- Frame time on any variant. Counts only.
- The bake-gap gate, drawn lightmap texel area, SH clusters, pool bounds: no bake ran. Rescell +12.9% is the nearest proxy.
- Doors closed. Every sweep ran with doors open, as the world-pose harness does.
- The collapse's brush-order independence, and the five test rows its hook left unjudged.
- Why `stress-warren-showcase` rises, what separates the street from a hall (§By map class), and the one new ray-miss pose.
- `tint_study` swept on the partition-only harness only (§`tint_study`); no full bake.
- τ other than 0.9 on the chosen combination; limits between 1 and 3 caps with the 0.9 guard measured only at 2, 3 and 4.
- The harness's line-of-sight tests trace the cell locator, not the collision mesh.
- **Room-level edit locality of the partition (open, 2026-12-02).** A brush that grows the world's bounds can re-order or re-cut another room's occluder-tier splits before the collapse runs. The splitter's counts, slice credit and cap rank all read regions that reach through the void, and any plane that spans a region qualifies for it. So a distant edit can change a room's cells, though the collapse gives any split with the same sides the same verdict (plan C11). Revisit if a warm-build rebake measurement shows cross-room churn on real maps. A fix would separate rooms before planes span regions; local scoring alone does not change which planes qualify. No follow-up brief yet.

## Attempt 1

Derivation behind build attempt 1 (section counting alone). Source read at 98bf63de6; the partition code is unchanged since.

### Cause

`select_occluder_splitter` builds two sets from a region's candidate brushes:

- the occluder-rank planes: every plane of a brush that occludes alone, and each flagged plane of a section member (`TierRole::occluder_rank`);
- the brushes `best_plane` counts for spanning and balance: those whose role is `TierRole::Occluder`, and no others.

The second set predates clusters. The predecessor's Decisions do not mention it; its prism and door ranks count every candidate. A plane's score is `spanning × SPLIT_PENALTY + |front − back| × IMBALANCE_PENALTY`, less a slice-area credit of at most `CROSS_SECTION_WEIGHT`, eight spanning brushes' worth. A plane through a wall of members spans none of the counted brushes, so nothing weighs against it.

### Experiment

Local branch `exp/occluder-granularity`, commit dc434d3c2, never merged. Showcase (the first game's level), interior cells / runtime portals: as authored 5,244 / 13,693; after `map merge-brushes` 2,933 / 7,890; solids merged ignoring textures 2,516 / 6,260. Counting section members (`PR_EXP_COUNT=all` there): 2,584 / 6,677, 2,293 / 6,212 and 2,277 / 5,971. No cluster section occluding: 3,208 / 8,455. Sections flagging their bounding face only: 3,954 / 10,349. No shadow prisms: 4,798 / 12,178. Nothing occluding: 1 cell, no portals.

Classification of the showcase as authored: 6,606 brushes; 366 occlude alone; 123 occluding sections hold 1,890 members. Counting changes no verdict, cluster, section or prism.

### Reading

- **Spread.** As authored over geometry-merged is 2.08× in cells before and 1.13× with members counted: the partition's dependence on brush cutting is mostly the score's blind spot.
- **One cell is the warning.** Nothing occluding is the cheapest walk and draws the whole level. Cell and portal counts are a proxy; claims need walk work and drawn geometry per pose.
- **Frame cost.** The merge-brushes measurement on that level, by camera-route playback: CPU frame work 7.32 → 6.15 ms for portals 13,693 → 7,890. Not in this repo.

### Unit

Count the section once, not each member. Per-member counting leaves a plane along a seam between two bays free, since candidate routing puts a box touching the plane on one side, and charges the section's own bounding face one unit of balance a member, so a many-strip facade loses its face to planes that cross it. Counted once, a section spans a plane when a member spans it or its members lie on both sides, and adds one unit to balance, as a wall built from one brush does. Sections are the predecessor's (`occluder_cluster/section.rs`): a 90° corner is two sections; trim and blocks proud of the slab fall outside it; curved solids form none.

### Proof instruments

- **World-pose sweeps** (`crates/postretro/src/session/lightmap_residency/walk_measurement/world_poses/`; commands in `done/occluder-first-partition/measurement/world-poses/README.md`). Ignored tests in the `postretro` bin, no window or GPU, on full bakes. They pair two builds by world pose. Pass/fail: the ray-grid guard and the bake-gap replay. They load a PRL compiled from a project outside the repo.
- **Camera-route playback** (`docs/camera-routes.md`). Windowed; `POSTRETRO_CPU_TIMING=1` and `POSTRETRO_GPU_TIMING=1`. The only frame-time instrument.

### Predecessor rows that bind

Standing compiler tests this work can disturb: R4 (a pillar on tiles and a lamp on a facade add no portal), R6 (brush order changes no classification), R13, R23 and R26 (strip facades bound cells), R8 and R17 (a door in an exempt wall), R27 and R29 (hinted fixtures), and the rule that an exempt brush leaves a room's cells and portals as without it.

## Pins

Orderings the Acceptance rows cite. P1, P2, P9 and P13 follow owner rulings.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A region whose open space is exactly the width limit wide on a horizontal axis | Grid first's width test, before the occluder rank, on the extent of the region's open space | Strict (owner): no grid-first line; a hair wider takes one |
| P2 | A grid line whose slice is exactly the open share open | Grid first's open-share guard, before the occluder rank | Strict (owner): not first; a hair over splits first |
| P3 | A split inside one grid square whose merged open space runs grid line to grid line | The collapse's bound is read on the merged open space's extent, a difference of two grid-line coordinates | Undone at exactly one pitch; kept just over it |
| P4 | A door edge plane with a solid jamb on one side | The door guard and the cap bound are read before any side with no open space is folded in | The door plane is kept |
| P5 | Two stacked splits through open floor within one pitch | The lower split is judged first; its merge makes its parent's sides whole leaves | Both undone; one cell |
| P6 | Sampled pairs that see each other in exactly the named share | The share is compared as at least | Undone; one pair fewer, kept |
| P7 | Brush order or a door elsewhere changes the tree beneath a tier leaf, or the number of tier leaves before it | Each tier leaf's samples are drawn from its own region and open space, not from one stream in tree order | Same samples, same verdicts |
| P8 | Two compiles in one process at once | Door planes reach the pass with the compile, not through shared state | Each compile's cells are as alone |
| P9 | A root region over the width limit that holds the slack void | A grid line splits the root before the walls separate the void from the interior | The void may be cut (owner, review 3); no runtime portal touches an exterior cell. The study cut it (52 against 26) |
| P10 | An empty grid square in a block that holds an occluder or lies in a shadow | Occluder, prism and door ranks split inside a block before the last-rank cap | With grid first alone it is cut; only squares of a block nothing reaches stay whole |
| P11 | The hall at half the pitch | The least-piece guard and the collapse's bound read the pitch, not a metre constant | A third-pitch end piece is its own cell; no merge passes half the pitch |
| P12 | Withdrawn (review 3): the void-ordering rule it pinned was dropped | — | — |
| P13 | A sealed hall exactly the width limit wide inside its walls | The width test reads the extent of the region's open space, not the region's bounds with walls and slack | No grid-first line; one more than a millimetre wider takes one |
| P16 | A sealed hall under the width limit inside its walls, over it with its walls and the slack around the world | Grid first's width test reads the extent of the region's open space, not the region's | No grid-first line; cells and portals as before the change |
| P17 | A region whose open space lies in pieces: a sealed hall split by one wall into two rooms, each under the width limit inside and together over it | The width test reads the extent of all the region's open space together, sealed pockets included, as the open-share guard reads its bounds; not each piece | Grid first acts: a line through one room whose slice passes the open share splits first, as the study measured |
| P14 | A tier split with no open space on one side | The share is not read over zero pairs; the fold rule is read after the door guard and the cap bound (P4) | As the plan of record names; solid cells listed before and after |
| P15 | A brush added ahead in the tree, in another room; on the order-free splitter, reordering brushes or sides keeps every split | Each tier leaf's samples come from its own region and open space, so a change elsewhere shifts none of them | That split's verdict and cells unchanged |

## Review record

- **Direction review, fresh reader, 2026-11-29: *Reshape (narrow)*.** It split the results by map class (§By map class), found the street loss, and proposed dropping the collapse to a follow-up, leaving the width limit open, three answers before promotion (the street, `tint_study`, one bake-gap pair) and a drawn-surface ceiling.
- **Owner, 2026-11-29.** The prefab halls are the first maps that stand for a large exterior vista, so capacity there counts. `stress-street` is an experimental stress case, like occlusion-test's pillars, not a gate. Build more right faster: the full shape in strides.
- **Owner, 2026-11-29, on the cap's units.** The cap should not be a Quake number in metres inside a shared stage. Agreed shape: engine ceiling in metres, front end supplies the aligned pitch, mindful of the rounding direction (§Cell grid).
- **Applied to the brief.** The collapse stays as a phase. The width limit stays at 3 caps, restated as the scale boundary it is. The street is reported, not gated. Reporting is by map class with a drawn-surface ceiling. The bake-gap pair moves to the first slice of the build, and a row holds the id-51 bake to no tripped walk.
- **Detail review 1, 2026-11-29.** Three lenses (premise, rows, subtract). Rows applied: pins P3–P8, P10, P11; Acceptance rows and completions citing them. Owner items held: the void row under grid first (P9), the width-limit and open-share boundaries (P1, P2), the width-limit fixtures measured 2.5 caps wide (2.61 with slack), not 2.7, `tint_study`, the classifier accessor section counting adds, the drawn-surface ceiling's reading and its missing lake figures, pin R6's scope, and Path wording in two Decisions.
- **Owner, 2026-11-29, after review 1.** Grid first leaves the void whole. The width limit stays 3 pitches, restated by authoring scale. Width and open-share comparisons are strict, as measured. `tint_study` is measured, with a room-scale tiled-shell row. The classifier gains one accessor. Drawn surface is read per map against its before build, with a 5% floor, on world-pose metrics.
- **Owner, 2026-12-01, measured set and density.** Full bakes are costly, so the Measured rows read a strategic selection, not every map in §Maps with the lake and `tint_study`; each row keeps its meaning on the maps that read it.
  - **Full set:** the showcase, `kit_brutalist`, the lake and `stress-street`, at production lightmap density. Every Measured row reads them.
  - **Walk set:** `kit_gallery_low` and `kit_gallery_mid`, where the step cap trips and id 51 misses 7% of line-of-sight pairs. Coarse bakes; they read only the rows lightmap density does not move, not the bake-gap or texel rows.
  - **Counts set:** every other map, `tint_study` included. Partition-only runs read the runtime-cells line and the classification log lines per phase, with no ceiling and no sweep. The three first-game maps changed since the study's sweep fall here, so they need no harness re-run.
  - **Density.** Full-set bakes pass no `--lightmap-density`, so each map bakes at its authored `_lightmap_density`. `stress-street` authors none and takes the engine default, 0.025 m, which stays the production default.
- **Merge of `local-edit-warm-builds`, 2026-12-02.** Re-measured on the order-free splitter (§Re-measured after the order-free splitter): no figure the brief cites moves enough to change a ceiling. The repeatability Decision now rests on the owner's 2026-11-30 ruling that splitter ties and faces are order-free.
- **Detail review 2, 2026-12-02.** Three lenses on the brief after the owner's rulings and the merge. Rows applied: pins P14, P15; the width-limit clause moved from the cell-grid phase to a grid-first row; the exact-share row at a dividing pair count; the zero-pair fold row; the repeatability row perturbed by an added brush, since the order-free splitter makes reordering keep every split. Owner items: `tint_study` against the room-scale row; the drawn-surface metric; the void ordering; the id-51 guard on showcase (6 → 9 of 13,098 pairs); collapse wording; the street non-goal; restatement.
- **Owner, 2026-12-02, after review 2.** `tint_study`'s rise is accepted and reported under its ceiling; the room-scale row and the open question it raised are closed. Drawn surface reads the study's surface samples, ported into the world-pose sweep. Void: the faces walling it off split first where a grid-first line would act, and the void row reads "no more than". The id-51 line-of-sight guard passes at no higher than before or under 0.1%. The collapse Decision binds sampled pairs; "bottom-up" and the exact-test rival are dropped. The street discriminator is a non-goal. Restatement cut.
- **Detail review 3, 2026-12-02.** The void-ordering rule produced the round's Blockers: which faces wall the void off is ambiguous, wall thickness defeats the strict width row, an L-shaped hall leaves void after every wall splits, and on first-game levels the void reaches between rooms, so room walls would rank ahead of grid lines. Exterior cells carry no portal and are never camera cells (`build_pipeline.md` §Compiler pipeline, portal generation; camera cells exclude them), so the rule bought nothing. Under the owner's standing instruction to apply clear answers: the rule is dropped, grid first may cut the void, a row holds that no portal touches an exterior cell, and the width test reads open space so the strict three-pitch ruling means a hall's inside. Rows applied: the drawn ceiling reads cumulatively against the pre-change build; the ported samples are proved against the study's harness; the halls' id-51 share must fall under 0.1%; the half-pitch fixture gains its end piece; P16. `tint_study` re-swept with the ray guard on: no miss.
- **Detail review 4, 2026-12-02: no Blocker; the loop stops.** Applied under the owner's standing instruction: width is the extent of all a region's open space together, as the study measured, not room by room (P17; P1 restated); measurement may add one uncapped camera walk behind `test-seams`, since drawn surface and the sample-port guard read tripped poses uncapped and the runtime walk's code stays untouched; poses and samples come from each map's pre-change build in every phase; the empty-hall width row gains an occluder so its outcome shows in cells; the street warrant names what a wider limit does; `tint_study`'s ray rows are committed.
- **Owner, 2026-12-02.** The build machine has the first-game project's current copy locally, `tint_study` included; no commit is owed. A map that differs from the swept commit takes its ceilings from a re-run of the study's harness on that copy.
