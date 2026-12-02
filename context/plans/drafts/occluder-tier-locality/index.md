# occluder-tier-locality

Brief · resumable · reads: `context/lib/build_pipeline.md` §Compiler pipeline, §PRL section IDs (CellVisibility, Cell residency set, Id-51 consumers), `context/lib/rendering_pipeline.md` §2 · read at 5a16b088

Redraft of `occluder-tier-section-scoring`, shelved after build attempt 1 (`build-attempt.md`). Derivation and every figure: `research.md`.

## Problem

Raised by the owner: the portal walk costs too much CPU on first-game levels, and cells must stay a reliable measure of what is nearby for streaming, audio occlusion, and AI and network throttling. Measured across the study's maps (`research.md` §Walk work): the walk tests about six portals per visible cell, so its cost is cells in view. Large arenas and exterior vistas are the genre's table stakes, and the nearest maps to one are the prefab halls and the lake fixture. The longest hall, 770 m, averages 6,584 tests a pose, and a sixth of its poses pass the step cap that `rendering_pipeline.md` §2 says ordinary poses never reach. The id-51 bake samples that capped walk, so 6.9% of positions in plain sight there fall outside their nearby set. Cause: the tier picks occluder planes over a whole region, so in open space each occluder's planes cut everything they reach, and the cell-size cap, ranked last, then cuts every piece. Beside it, the score ignores walls built from many brushes (attempt 1), and the cap is the Quake grid's 1024 units written in metres inside a shared stage, an alignment grid first makes load-bearing. When this is done, cells divide on the front end's own grid under an engine ceiling, an occluder in a large open space bounds cells only near itself, a wall cut into many brushes shapes cells as one brush does, and a split whose two sides see each other is undone. Cells keep the cap and the void around the world stays whole, no swept pose reaches the step cap, room-scale maps keep today's occlusion, and each nearby set still holds everything in line of sight.

## Decisions

- **The engine sets a ceiling; the front end supplies the grid.** The shared stage holds the widest a capped cell may be, in metres, starting at 32 m. Each front end supplies its cell-grid pitch in metres: the largest step of its own authoring grid at or under that ceiling. Today's constant breaks `build_pipeline.md` §Source-format neutrality.
- **The pitch rounds down, never up.** The ceiling is what lets residency divide, so a front end may not pass it; rounding down costs cells, which is walk work and is reported. The ceiling sits clear of the Quake steps either side (`research.md` §Cell grid).
- **Everything that reads the cap reads the pitch.** In this brief the cap is the resolved pitch. Grid lines fall on whole multiples of it from the world origin; the width limit and the collapse's bound are counted in it. A map with no pitch takes the ceiling, and a pitch over the ceiling, or not a positive number, fails the build by name. Quake maps resolve 1024 units and compile as today.
- **Grid first in wide open regions.** In an occluder-tier region wider than a named number of pitches on a horizontal axis, starting at 3, the cap's grid line splits before any occluder plane, when it passes the cap's own guards with more than a named share of its slice open, starting at 0.9. Both comparisons are strict, as measured: authors build on a doubling grid, so a region exactly three pitches wide is common and takes no grid-first line. Everywhere else the tier ranks as today, apart from the void's walls (next Decision). This diverges from `done/occluder-first-partition`'s "ranked after occluder and door planes": that order lets every occluder plane cross a hall before the cap cuts each slab (`research.md` §Mechanism).
- **Grid first leaves the void around the world whole.** In a region where a grid-first line passes its guards and the region still holds the void, the faces that wall the void off split first, before the grid line and any occluder plane. The void gets no more exterior cells than a build with no cap, and the predecessor's void row reads "no more than". Cells stand for places; a grid of void cells stands for none and still costs the nearby bakes. The study's grid first cut the void, so keeping it whole is unmeasured (`research.md` §Grid first).
- **The width limit is where room scale ends.** Three pitches, about 78 m on Quake maps, is a vista's scale, past the genre's arenas and rooms, which keep today's occlusion. Under it, a wall's own planes and free ends bound the space it hides, as the predecessor ruled, and its rows pass unedited. Over it, grid lines bound that space too, so some hidden space draws: the price of a bounded walk at vista scale, reported as drawn surface. The limit is chosen by scale, not fitted to fixtures (`research.md` §Grid first).
- **`stress-street` is a stress case, reported and not gated** (owner): windows opening onto a street between rows of buildings, as unusual as occlusion-test's packed pillars. Every grid-first variant costs it tests against section counting alone (`research.md` §By map class).
- **The score counts each occluding section once**, as attempt 1 decided and built it: one unit a section, judged on all its members, exempt brushes uncounted. Over the width limit its tiled-shell failure does not recur (`research.md` §Section counting under grid first). Under it grid first never acts, so a room-scale tiled shell keeps attempt 1's rise, and the owner accepts it: on `tint_study` eight more portal tests a pose buy finer cells that cut whole-cell residency demand (`research.md` §`tint_study`). Attempt 1's "leave shell sections uncounted" cleared that rise only by giving up most of the gain elsewhere.
- **A collapse pass undoes splits that hide nothing.** After the tier is built, a tier split with a whole tier leaf on each side is undone when the open space on its two sides is mutually visible in at least a named share of sampled point pairs, starting at 0.9. It never undoes a door plane, and never leaves a cell's open space wider than the cap. The merged region is the split's own convex region, so cells, portals, the locator and the walk's portal orientation keep their contracts.
- **The collapse is repeatable.** The same map gives the same cells on every run and under any brush or side order, as the splitters' ties and face order already are (owner, 2026-11-30).
- **The nearby relations ride along untouched.** The id-51 lattice, dilation and leads and the id-46 fanout stay; this brief reports what the new partition does to them, so a later brief tunes them on real figures.
- **Compiler only: the partition stage, and the pitch through the canonical map and the Quake adapter.** The classifier's verdicts, clusters and sections, shadow prisms, door recognition, every PRL layout and version, the runtime walk, `PORTAL_WALK_EPOCH` and the step cap are unchanged. The classifier gains only the accessor that hands sections to the score. No author key and no per-map constant.
- **Phases, each reported before the next begins:** the cell grid, which moves no map; grid first; section counting; the collapse. The owner sees each phase's rows and sweep.
- **Measure, don't gate, with ceilings from the study.** Portal tests, drawn surface and residency are reported by map class: vista (the prefab halls, the lake), play level, room scale, stress. A map whose tests per pose exceed 1.25 × the study's figure for the phase as built stops for the owner (`testing_guide.md` §Resource bounds; figures in `research.md` §Chosen combination, per map, §The lake fixture, §`tint_study`, and `experiments/summary.tsv`). Drawn surface is the GPU price of the CPU saving: it is read against the same map's before build as the study read it, fixed surface samples in drawn cells inside the frustum, which the world-pose sweep gains as measurement code; a rise past the larger of 1.25 × the study's rise for that map and 5% stops for the owner. Where the study has no figure for a map and phase, the build records one and reports it. The ray-grid guard, the bake gap and the nearby-set rows pass or fail.
- **Proof runs on full bakes through the world-pose sweeps.** The study's partition-only sweep is for iteration. Its environment switches do not ship: each surviving value becomes a named constant.

### Non-goals

| Not doing | Warrant |
|---|---|
| Removing the cap, or a wider grid for Quake maps | Cuts tests 47% and 32% with no regression, but cells reach 767 m and whole-cell residency demand rises 93% and 20% |
| The whole cap in the front end | Cell size would differ by editor, and with it walk cost and what counts as nearby. Only the alignment is the front end's |
| Merging cells across splits that are not siblings | Largest gain in the study, but cells leave their convex region: stored portal orientation, a PRL change and a walk epoch. It drew 21% more surface on the showcase |
| Retuning id 46 or id 51 | Both improve untouched (`research.md` §Substrate). A follow-up owns the tuning once these figures exist |
| Re-sizing the step cap | `rendering_pipeline.md` §2's rule sizes it from the worst measured walk. Owner call after landing |
| Reweighting the plane score | Balance off and hull-peel each moved maps both ways; the slice credit was not varied |
| Changing the runtime walk | Coarsening its snap grid eightfold cut tests 2% |
| A rule that tells a street of large occluders from a hall of small ones | `stress-street` is a stress case, not a gate. The one rule tried, grid lines that cross no occluder, fixed the street but cut `kit_gallery_low`'s gain from 92% to 38% (`research.md` §Grid lines that cross no occluder) |

## Acceptance

### Automated

Fixtures build as the predecessor's classification rows do. The hall fixture is a sealed hall a whole number of caps long and wide, inner faces on grid lines, wider than the width limit. It holds free-standing occluders clear of the grid lines in some of the blocks grid first leaves, and none, nor any occluder's shadow, in others, among them a block in line with an occluder along each horizontal axis. Pins: `research.md` §Pins.

Cell grid:
- [ ] *Guard:* every Quake map resolves a pitch of 1024 units, and with this phase alone every map in the measured set compiles to the cells and portals it does today.
- [ ] A front end with a grid step exactly at the ceiling takes that step; one whose steps fall just over and well under the ceiling takes the lower.
- [ ] A canonical map with no pitch splits on whole multiples of the ceiling, and one whose pitch equals the ceiling compiles. A pitch over the ceiling, zero, negative or not a number fails the build and names the pitch.
- [ ] The hall fixture built with half the pitch has its grid lines at half the spacing, an end piece a third of that pitch wide cut off as a cell of its own, and no interior cell wider than that pitch (P11).

Grid first:
- [ ] In the hall, two points in one grid square of a block that no occluder or shadow reaches, with clear space between them, share a cell. The plan of record shows this failing on the pre-change build (P10).
- [ ] In the hall, points on opposite sides of each occluding wall locate to different cells, and no interior cell is wider than the cap.
- [ ] A sealed hall exactly three pitches wide inside its walls takes no grid-first line; one more than a millimetre wider does (P1, P13).
- [ ] A grid line whose slice is exactly the open share open does not split first; one a hair over it does (P2).
- [ ] The hall fixture built with half the pitch takes grid-first lines in regions wider than three of that pitch, and none in a region exactly three of it wide (P1, P11).
- [ ] *Guard:* the hall fixture's void around the world has no more exterior cells than the same hall built with no cap, and no occluder plane crosses a block it does not reach (P9, P12).
- [ ] *Guard:* with grid first alone, a fixture under the width limit, and one over it whose grid lines run through rooms and walls so their slices fall under the open share, compile to the cells and portals recorded from the pre-change build.

Section counting:
- [ ] The cut-wall, windowed-facade, L, wall-sides, brush-order, all-alone and exempt-pillar rows of attempt 1 pass (`build-attempt.md` §AC-to-proof, A1–A7).
- [ ] A hall over the width limit whose floor is tiles and whose outer walls are cut into pieces compiles to no more interior cells with sections counted than without. The plan of record shows it failing on attempt 1's build.

Collapse:
- [ ] Two points either side of a tier split through open floor, with nothing between them, share a cell. The plan of record shows them parted before the pass.
- [ ] Points on opposite sides of an occluding wall, of a wall with a doorway in it, and above and below the top of a wall too tall to see over stay in different cells.
- [ ] A closed door seals its doorway, and removing a door between two rooms leaves a third room's cells and portals unchanged.
- [ ] No cell's open space is wider than the cap unless it was before the pass.
- [ ] Two points either side of a tier split inside one grid square, its open space reaching both of the square's grid lines and nothing between them, share a cell; a split whose sides' open space together spans just over a pitch is kept (P3).
- [ ] Every door plane is still a tier split after the pass, including an edge plane with a solid jamb on one side. The plan of record shows the study's collapse undoing it (P4).
- [ ] Two stacked tier splits through open floor, with nothing between any of their sides, are both undone: once the lower is undone, its parent is judged and undone too (P5).
- [ ] A split whose sampled pairs see each other in exactly the named share, at a pair count the share divides, is undone, and with one pair fewer it is kept (P6).
- [ ] A tier split with no open space on one side is judged by the fold rule the plan of record names, not by the share over no pairs. The plan of record lists the solid and interior cells of a wall standing beside open floor, before and after the pass (P14).
- [ ] The hall fixture built with half the pitch has, after the pass, no interior cell wider than that pitch (P11).
- [ ] A brush added in another room of a fixture that holds a split near the named share, ahead of it in the tree, leaves that split's cells and portals unchanged. Reordering the brushes or a brush's sides, or compiling twice, changes no cell and no portal (P7, P15).
- [ ] A fixture with a door and one without, compiled at once on two threads, each give the cells and portals they give alone (P8).

Whole change:
- [ ] *Guard:* every Automated row of `done/occluder-first-partition` that passes today still passes with its assertions unedited. A literal count or byte pin may be re-recorded, a test that reads tier leaves beside cells may read the collapsed tier, and the void row reads "no more than" a build with no cap; the plan of record lists each with both values.
- [ ] *Guard:* the rows of `done/local-edit-warm-builds` still pass: a warm build after an edit equals a cold build, and a re-save with brushes and every brush's sides in reverse builds equal to cold (RW-22).
- [ ] *Guard, source gate:* everything the placement Decision names, apart from the one classifier accessor it allows, and the id-51 lattice, dilation and leads and the id-46 fanout, is unchanged from the read-at commit. No map key reaches the tier, and no environment switch reaches the partition or the collapse.

### Measured

On fresh bakes before and after each phase, identical flags, of the maps in `research.md` §Maps with the lake and `tint_study`. Poses are recorded on the before build and replayed by world position.
- [ ] *Guard, pass/fail:* at every pose, every cell a ray from the eye hits is in the walk's visible set, under the predecessor's exemptions. After the last phase no pose on any map trips the step cap, including maps where poses trip it before.
- [ ] *Guard, pass/fail:* on each map that streams lightmaps, deferred lightmap texel area summed over each walk does not exceed before.
- [ ] *Guard, pass/fail:* on each map, the share of position pairs in line of sight where one lies outside the other's lead-0 id-51 set is no higher than before or stays under 0.1%, and after the last phase no walk the id-51 bake samples trips the step cap.
- [ ] *Guard, pass/fail:* the occluder classification and shadow-prism log lines match before and after.
- [ ] Reported per phase, per map and summed per map class: portal tests summed and per pose, against their ceiling; drawn surface (the study's surface samples) against the before build and its ceiling; drawn cells, frustum-kept triangles, drawn lightmap texel area, SH clusters and id-51 misses.
- [ ] Reported per map after the last phase: interior cells and runtime portals; cell size spread and cells wider than the cap; id-51 entries and bake time; lead-0 and lead-16 set sizes at fixed positions; the share of position pairs within 30 m holding a graded id-46 record; the ceiling, each map's resolved pitch and the constants as built.

### Manual

- [ ] The owner flies one camera route through the showcase, one through `kit_gallery_low` and one across the lake on before and after bakes with CPU and GPU stage timing on: CPU frame work, walk time and GPU frame time per build, with machine, present mode and route named.
- [ ] The owner walks the showcase, `kit_brutalist` and the lake on the after bake: no surface appears late or without its lightmap (visual).

## Path

- **Study code.** Branch `claude/trusting-goodall-z0m31v` holds every part behind `PR_EXP_*` switches (`experiments/README.md`): `partition/brush_bsp/exp.rs`, the first-rank branch in `select_occluder_splitter`, `CellSizeCap::splitter_min_open`, `exp_collapse.rs`, attempt 1's `section_units.rs` and `section_scoring_tests.rs`. It is a prototype: thread-local guard state, env reads, a global for door planes. Rebuild the shape; keep the measured behavior. It is merged with the order-free splitter (`canonical_plane`, `plane_order`), and its figures hold there (`research.md` §Re-measured after the order-free splitter).
- **Cell-grid seam.** `CELL_SIZE_CAP_M` is read by the cap's width test, least-piece guard and grid lines (`cell_cap.rs`) and the runtime-cells log line. `MapData` would carry the pitch; the Quake adapter owns the unit scale (defined in `map_format.rs`, applied in `parse.rs`) and its grid's steps, powers of two of a unit. Rival: the nearest step, which can pass the engine's bound by 41% on a doubling grid.
- **Grid-first seam.** `select_occluder_splitter` ranks occluder, prism, door, cap. The first rank reuses `CellSizeCap::splitter` with a stricter open share; its sliver, slab and ancestor guards apply unchanged.
- **Collapse seam.** Between `full_exterior_flood` and `RuntimeCells::build` in `pipeline.rs`, and inside `RuntimeCells::of_partition` so tests build what ships. It rewrites `OccluderTier` only: nodes are pre-order and a child's defining planes are its parent's plus one. Sampled point pairs traced through the full tree, as measured.
- **Known from the study's collapse.** Folding a side with no open space into its sibling turns one solid cell into one per sub-leaf: decide whether to fold. The door row in Acceptance failed there (`research.md` §Collapse). Its sampling draws in tree order from one seed, so brush-order independence is unproven.
- **First slice.** Grid first alone: the hall fixture, the predecessor suite, runtime-cells counts on every map, then one full bake pair of the showcase through the bake-gap replay. No bake ran in the study, and whole-cell residency demand rose 13% there, so that guard is the first thing to learn. Keeping the void whole is unmeasured too: compare the halls' tests per pose with the study's grid-first figures.
- **Sweeps.** `world_poses_*` commands and bake flags: `done/occluder-first-partition/measurement/world-poses/README.md`. First-game levels sit outside the repo at the commit `research.md` §Maps names; `tint_study` is uncommitted there: the owner commits it and it joins the set as a room-scale map. The line-of-sight and id-46 rows have no world-pose reader yet; `exp_sweep.rs` `substrate` is the study's. Drawn surface needs the study's surface samples in the world-pose sweep: fixed points on drawn faces, nudged into open space, written once per map (`exp_sweep.rs`).
- **Tests.** `pipeline/runtime_cells/` (`cap_tests.rs`, `leak_tests.rs`, `door_tests.rs`, `pocket_tests.rs`), `portals/occluder_tier/`. New rows go in new files beside them.
- **At landing.** `build_pipeline.md` §Source-format neutrality gains the authoring grid as a translated concern; §Compiler pipeline gains the ceiling and pitch, the tier's rank order, what the score counts and the collapse. `docs/level_design.md` tells authors which grid cells divide on. `rendering_pipeline.md` §2 re-states the worst measured walk. Re-measure `docs/level_design.md` §Merging Brushes. Roadmap: tick the entry.

## Open questions

- Why does `stress-warren-showcase` test more portals under every grid-first variant (`research.md` §Chosen combination, per map)? **delegated**: diagnose in the first phase and report the cause with its sweep.
- Is the one pose that gains a ray-guard miss in the study an opening under the portal-area cull? **delegated**: the world-pose sweep classifies it.
- Why does `kit_gallery_low` end with more cells wider than the cap? **delegated**: report with the cell size spread.
