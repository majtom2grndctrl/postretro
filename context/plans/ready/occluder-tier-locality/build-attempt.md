# occluder-tier-section-scoring — build attempt 1 (plan of record)

mode: compact
status: shelved 2026-11-29; brief returned to drafts
read at: bdb8991cf
branch: `occluder-tier-section-scoring` (change 61b0115f9; tests in `portals/occluder_tier/section_scoring_tests.rs`)

The plan of record as the build left it, kept as evidence for a redraft. Scratchpad paths below (`rec/`, `shell/`) were session-local and are gone.

## Corrections

- Brief read at 98bf63de6 → only renderer fog files changed since (`fog_pass.rs`, `fog_shader_interpreter.rs`, `fog_volume.wgsl`, a fog test); no compiler, portal or visibility source moved. Decision reads reused.
- A8 "its test unedited" → the tier builders gained a `sections` argument, so predecessor test helpers and three call sites pass one: classification-built roles pass `occluding_sections()`, hand-built all-alone roles pass `&[]`, and the hand-built facade in `tests.rs` (`*facade*` with posts, R23) passes its four walls as the section its comment names. No assertion, fixture geometry or expected value changed.
- A9 source gate → `occluder_classify.rs` gains one read-only accessor, `occluding_sections()`, listing occluding sections' members; the rule, constants, clusters, sections and `tier_roles()` are untouched.
- Committed `content/dev/maps/test-fixtures/sh-streaming-hinted-door.prl` → regenerated per its README (two `--no-cache` bakes byte-identical). Its dividers occlude as a cluster section (predecessor R27), so the new score reorders its cluster directory; `hinted_doorway_compiler_format_loader_round_trip_is_deterministic` pins those bytes, and the predecessor regenerated it the same way (Tasks 7, 9b).

## Delegated answers

- *Which members judge a section's side* — all of `Section::members`, not only those among the region's candidates. A one-brush wall cut by an ancestor plane stays a candidate on both sides and is judged by its whole box; judging the section on all its members keeps the cut wall weighing what that brush weighs. The section counts in a region when any member is a candidate.
- *How section identity reaches the tier* — `OccluderClassification::occluding_sections()` lists each occluding section's members; `build_bsp_with_occluder_tier` and `partition_with_occluder_tier` take that list beside `roles`. The classifier's rule, clusters, sections and `tier_roles()` are unchanged. Hand-built roles passed no section list count no members.
- *Fast path* — a section whose member-union box lies strictly beyond the routing epsilon on one side counts there without visiting members; otherwise each member is routed as `count_partition` routes a brush. Exact, not an approximation.

## AC-to-proof

| AC | Proof | Status |
|---|---|---|
| A1 cut-wall variants | `section_scoring_tests::cut_wall_*` (new file beside `cluster_tests.rs`); pre-change failures recorded below | achievable as stated |
| A2 facade with windows | `section_scoring_tests::facade_*` | achievable as stated |
| A3 L of two cut-wall arms | `section_scoring_tests::l_*` | achievable as stated |
| A4 guard: sides of cut wall part | `section_scoring_tests` | achievable as stated |
| A5 guard: brush order | `section_scoring_tests` reorder row | achievable as stated |
| A6 guard: all-alone fixture matches pre-change reference | `section_scoring_tests` with literal counts recorded from the pre-change build | achievable as stated |
| A7 exempt pillars uncounted | `section_scoring_tests`; count-every-candidate failure recorded below | achievable as stated |
| A8 guard: predecessor rows | `cargo test -p postretro-level-compiler --bin prl-build` occluder/runtime_cells/brush_bsp filters, tests unedited | achievable as stated |
| A9 guard: source gate | `git diff bdb8991cf -- <gated paths>` reviewed at preflight | achievable as stated |
| M1 ray-grid guard | `world_poses_ray_sweep` before/after | achievable as stated |
| M2 classification + prism log lines match | prl-build logs before/after per swept map | achievable as stated |
| M3 bake-gap | `world_poses_bake_gap` | achievable as stated |
| M4 portal tests summed (stop on rise) | `world_poses_structure` / sweep report | measure, stop on rise |
| M5 cells/portals, spread, clusters, pool bounds | runtime-cells log line, `world_poses_structure` | measured |
| M6 per-pose figures | sweep report | measured |
| Man1 showcase counts vs prototype | owner's level outside the repo; run if reachable | manual |
| Man2 showcase portal tests | owner's level; sweep or camera route | manual |
| Man3 camera-route timing | owner, in-engine | manual |
| Man4 late-surface walk | owner, in-engine | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Fixture rows A1–A7 against the pre-change build; record which fail | integrating executor | — | done; see *Pre-change evidence* |
| 2 | Section counting in `select_occluder_splitter`; plumb sections from the classification | integrating executor | 1 | done: `partition/brush_bsp/section_units.rs` (`SectionUnits`), `best_plane` takes a count closure |
| 3 | Rows green; predecessor suite green; per-member prototype check on seam/100-bay | integrating executor | 2 | done: `section_scoring_tests` 7/7; `--bin prl-build` 2852 pass + 1 fail (committed hinted PRL bytes), green after regenerating it |
| 4 | Runtime-cells counts on committed maps before/after | integrating executor | 3 | done; see *Runtime-cells counts* |
| 5 | World-pose sweeps before/after (M1–M6) | integrating executor | 4 | swept; **stopped**: portal tests rise on hallway-inspection (see *Stop*); survey adds a guard FAIL on kit_gallery_mid (see *Stop, second finding*) |
| 6 | Preflight, review panel, fixes | integrating executor | 5 | |

## Pre-change evidence

Run by a temporary score switch in `select_occluder_splitter` (removed before commit): *old* counts brushes that occlude alone only (the pre-change score; no section counted), *member* counts each section member holding a flagged plane (the prototype, `PR_EXP_COUNT=all`), *all* counts every candidate. Fixture hall 40 × 25 m; reject depth 48 m, accept depth 60 m. Cell: do the two points behind the wall share a cell, cut vs one-brush.

| Variant | One-brush | old | member | new |
|---|---|---|---|---|
| Reject, 2 bays, through bay | shares | parts ✗ | shares ✓ | shares ✓ |
| Reject, 2 bays, seam | shares | parts ✗ | shares ✓ | shares ✓ |
| Reject, 100 bays, through bay | shares | parts ✗ | parts ✗ | shares ✓ |
| Reject, 100 bays, seam | shares | parts ✗ | parts ✗ | shares ✓ |
| Accept, all four | parts | parts ✓ | parts ✓ | parts ✓ |
| Reject, windowed facade | shares | parts ✗ | parts ✗ | shares ✓ |
| Accept, windowed facade | parts | parts ✓ | parts ✓ | parts ✓ |
| Reject, L of cut-wall arms | shares | parts ✗ | shares ✓ | shares ✓ |
| Accept, L | parts | parts ✓ | parts ✓ | parts ✓ |

- Under *old*, `cut_wall_parts_points_behind_it_as_the_one_brush_wall_does`, `facade_crossing_through_a_window_bounds_cells_as_the_filled_facade` and `l_of_cut_walls_bounds_cells_as_two_single_brushes` fail; the guards, the pillar row and the all-alone reference pass.
- The all-alone reference, recorded under *old*: 10 interior cells, 19 runtime portals (`ALL_ALONE_CELLS_AND_PORTALS`).
- Under *all*, `exempt_pillars_across_the_crossing_plane_leave_cells_and_portals_as_without_them` fails: (8, 19) with the pillars against (10, 19) without.
- *member* separates from per-section on the 100-bay variants and the facade (many members put the wall's own face out of balance), not on the 2-bay seam variant: there the occluder's other plane runs through a bay and pays.

## Runtime-cells counts

From the compiler's runtime-cells log line, stopped once printed; before = release `prl-build` at bdb8991cf, after = this branch; `--no-cache`, default flags (the partition reads no bake flag). Merged = `postretro-tool map merge-brushes` on a copy beside the original (relative script paths). Interior cells / runtime portals:

| Map | Occluding sections (members) | As committed, before → after | Merged, before → after |
|---|---|---|---|
| occlusion-test | 5 (17) | 119 / 270 → 119 / 270 | nothing to merge |
| stress-warren-hallway-inspection | 12 (51); merged 30 (115) | 1,857 / 2,924 → 1,853 / 2,940 | 1,896 / 2,919 → 1,966 / 3,129 |
| campaign-test | 7 (21) | 136 / 306 → 86 / 175 | 121 / 271 → 83 / 168 |
| stress-warren-showcase | 2 (10) | 522 / 823 → 522 / 823 | 546 / 857 → 546 / 857 |
| stress-street | 13 (1,070); merged 13 (949) | 1,648 / 3,885 → 989 / 2,685 | 1,648 / 3,885 → 989 / 2,685 |

- M2 guard: the occluder-classification and shadow-prism lines match before and after on every map and cutting.
- Hallway-inspection is the one map whose runtime portals rise; the sweep's portal-test sums decide whether it stops the build.

## Sweep results

Fresh `--no-cache` bakes, release `prl-build` before (bdb8991cf) and after (this branch), identical flags per `done/occluder-first-partition/measurement/world-poses/README.md`; hallway-inspection at `--sh-probe-spacing 4.0` on both sides. Poses recorded on each before bake (occlusion-test with the nine frame-cost poses) and replayed by world position. Sums are exact, over every pose's sweep record row.

Guards (M1–M3), every map: ray-grid PASS (0 step-cap trips, 0 drawn, culled or faceless misses after); classification and prism lines match; bake-gap PASS (0 deferred texels before and after, all three sequences).

| Map (poses) | Portal tests | Accepted | Drawn cells | Drawn faces | Frustum tris | Drawn lightmap texels | SH clusters | id-51 outside |
|---|---|---|---|---|---|---|---|---|
| occlusion-test (1,217) | 240,715 → 240,715 | = | = | = | = | = | = | 0 → 0 |
| stress-warren-showcase (5,116) | 197,373 → 197,373 | = | = | = | = | = | = | 0 → 0 |
| stress-street (2,960) | 3,825,809 → 2,975,824 (−22.2%) | −31.8% | −41.3% | −1.1% | −3.8% | −2.0% | −24.3% | 0 → 0 |
| campaign-test (1,448) | 115,290 → 67,629 (−41.3%) | −45.1% | −33.7% | −3.4% | −5.4% | +5.0% | −7.9% | 0 → 0 |
| stress-warren-hallway-inspection (4,596) | 259,403 → 269,192 (**+3.8%**) | +2.8% | +0.5% | +1.3% | +1.3% | +0.6% | −1.2% | 15 → 18 |

Records and logs: scratchpad `rec/` (outside the repo).

## Stop

Portal tests summed over hallway-inspection's 4,596 poses rise 3.8% (259,403 → 269,192); per pose, mean 56.4 → 58.6, p95 275 → 317, max 691 → 711, against the 5,000 step cap. 587 poses test more, 360 fewer, 3,649 the same. The rise concentrates in one area, about x −20..60 m, z −80..0 m (engine): rises total +13,368 tests, falls −3,579. The map holds 12 occluding sections of 51 members (30 of 115 after merge-brushes, where runtime portals rise 2,919 → 3,129). Drawn faces and frustum triangles rise 1.3%, drawn lightmap texels 0.6%.

Options seen:

1. **Accept and continue** to preflight and review. The rise is small in absolute walk work (about 2 tests per pose) against −22% on stress-street and −41% on campaign-test, with no map drawing materially more.
2. **Diagnose the hallway area first**: find which sections and plane choices change there, and whether a narrower Decision-level rule would fix it. A fix would change a Decision, so the owner rules on it.
3. **Re-weight `CROSS_SECTION_WEIGHT`**: the Decision allows it only when a standing row fails, and none did. It would be tuning to the target.
4. **Do not land.**

## Hallway diagnosis (owner asked, 2026-11-28)

The rise is the cell-size cap meeting a new splitter order, not section counting going wrong. Probe: the shipped partition (prisms, doors, cap) of `stress-warren-hallway-inspection.map`, after and with sections uncounted.

- The occluding sections in the hot area (x −20..60, z −80..0 m) have 2–5 members each and a horizontal bounding face, not a wall's. The one whose span prices x = 16.26 m sits over a corridor band: two 384 u tall solid blocks over the 384 u band (Quake z 320..704) and two 256 u room-wall cubes touching them, each exempt alone (short span). Its bounding face is the corridor ceiling, facing down, and a wall cube spans the plane. The generator's jump-stair spirals are 112 u platforms that touch nothing, so they form no section and are not what moved.
- At the four top-rising poses the camera cell widens along x, for example −13.00..0.00 → −13.00..13.00 m at (−3.0, 3.1, −33.2), in 1.6 m and 6.5 m tall storeys.
- Before, the region was bounded at x = 16.26 m. At 29.26 m it was wider than `CELL_SIZE_CAP_M` (26.0096 m, 1024 u), and the cap's grid line at x = 0 halved it. After, x = 16.26 m now crosses a counted section and pays a spanning unit, and the tier bounds the region at x = 13.00 m instead. −13.00..13.00 m is 1024 u, not wider than the cap, so the cap leaves it whole. Tier splits on x = 0 fall from 48 to 29.
- The walk from those 26 m cells admits more portals: considered 284 → 418 and 417 → 543 at the two worst poses, drawn cells +3 to +11.
- The map is built on a 512 u grid, so regions of exactly 1024 u are common. Whether a region gets halved depends on which wall plane bounds it first, and section counting changed that choice in this area.

Reading: the score now treats the platforms as it would a one-brush platform. The walk cost comes from the cap leaving regions at exactly its width whole. The cap is source-gated by this brief (A9), so any change to it is a follow-up.

## Showcase (manual rows, the owner's level outside this repo)

Counts from the runtime-cells line, release binaries: before (bdb8991cf), after (this branch), and the prototype (dc434d3c2, `PR_EXP_COUNT=all`). *Experiment-era* is the level at its 2026-11-22 commit, the map the experiment cut, with the experiment's tex and geo copies. *Current* is the level at its 2026-11-28 commit; tex = `map merge-brushes` on it. The before binary reproduces the experiment's base exactly (5,244 / 13,693), and the prototype reproduces its `call` rows. Interior cells / runtime portals:

| Cutting | Before | After (this change) | Prototype |
|---|---|---|---|
| Experiment-era base | 5,244 / 13,693 | 2,613 / 7,111 | 2,584 / 6,677 |
| Experiment-era tex | 2,933 / 7,890 | 2,137 / 5,723 | 2,293 / 6,212 |
| Experiment-era geo | 2,516 / 6,260 | 2,261 / 5,696 | 2,277 / 5,971 |
| Current base | 5,226 / 13,628 | 2,637 / 7,062 | 2,341 / 6,157 |
| Current tex | 2,695 / 7,006 | 2,078 / 5,453 | 2,203 / 5,976 |

Spread across the experiment-era cuttings, most cells over fewest: before 2.08×, prototype 1.13×, this change 1.22× (base over geo 1.16×). This change leaves more cells than the prototype on as-authored cuttings and fewer on merged ones.

Sweep of the current level as authored (Man2): fresh `--no-cache` bakes before and after at `--sh-probe-spacing 4.0 --lightmap-density 0.25`, `--baked-root` in the scratchpad; 1,752 poses recorded on the before bake. The harness loads a PRL compiled from a project outside the repo.

| Showcase (1,752 poses) | Before | After | Change |
|---|---|---|---|
| Portal tests | 1,885,316 | 1,108,412 | −41.2% |
| Accepted | 760,614 | 421,133 | −44.6% |
| Drawn cells | 250,649 | 136,410 | −45.6% |
| Drawn faces | 2,136,384 | 1,948,203 | −8.8% |
| Frustum triangles | 3,071,721 | 2,625,448 | −14.5% |
| Drawn lightmap texels | 532,538,880 | 562,134,192 | +5.6% |
| SH clusters | 48,618 | 39,794 | −18.1% |

Poses testing more portals: 227; fewer: 1,192; same: 333. Ray grid PASS (0 trips, 0 new misses; one culled-opening pose, with no ray that did not miss before). Bake gap PASS (0 deferred texels before and after).

## Cross-section survey (owner asked, 2026-11-29)

**Counts.** Runtime-cells counts, before → after, interior cells / runtime portals, on the owner's other first-game levels (on disk, uncommitted edits included) and a cross-section of this repo's maps:

| Map | Before | After |
|---|---|---|
| *first game:* kit_brutalist | 1,844 / 4,832 | 1,113 / 2,830 |
| kit_gallery_doors | 672 / 1,565 | 245 / 596 |
| kit_gallery_low | 4,203 / 11,906 | 4,207 / 11,916 |
| kit_gallery_mid | 1,740 / 4,784 | **2,291 / 6,181** |
| mechanisms | 1,032 / 2,254 | 867 / 1,897 |
| signal_trial | 64 / 150 | 55 / 136 |
| tint_study | 40 / 100 | **64 / 136** |
| kit_gallery_mech, _sky, _tall, model_test, shine_study, start | unchanged | |
| *this repo:* stress-warren | 1,958 / 2,968 | 1,960 / 2,969 |
| stress-warren-crates | 741 / 1,115 | 756 / 1,144 |
| stress-env-volumes | 3,245 / 5,203 | 3,228 / 5,173 |
| e24-environment-test | 63 / 99 | 64 / 100 |
| mover-setpiece | 32 / 57 | 35 / 64 |
| movement-feel, vault-test, ghost-links, glossy-reflections-showcase, combat-demo | unchanged | |

**Sweeps** of the maps that move: coarse identical bakes (`--sh-probe-spacing 4.0 --lightmap-density 0.25`), poses recorded on the before bake. Sums are exact.

| Map (poses) | Portal tests | Drawn faces | Frustum tris | Lightmap texels | SH clusters | Ray grid after |
|---|---|---|---|---|---|---|
| kit_gallery_mid (2,304) | 7,460,497 → 9,508,851 (**+27.5%**) | +3.2% | +5.4% | −0.9% | +9.7% | **FAIL: 17 step-cap trips** (0 before) |
| tint_study (1,980) | 189,236 → 206,024 (**+8.9%**) | −2.3% | +1.6% | −4.5% | +7.9% | PASS |
| mover-setpiece (1,384) | 57,135 → 59,445 (+4.0%) | +1.4% | +1.4% | −1.6% | −19.9% | PASS |
| stress-warren-crates (5,696) | 190,047 → 190,844 (+0.4%) | +1.1% | +1.2% | −1.7% | −0.3% | PASS |
| kit_brutalist (2,104) | 1,744,574 → 1,321,163 (−24.3%) | +0.2% | −3.6% | +5.3% | −6.7% | PASS |
| kit_gallery_doors (1,288) | 695,654 → 319,288 (−54.1%) | −1.2% | −10.1% | +17.5% | −25.6% | PASS |
| mechanisms (904) | 448,446 → 401,737 (−10.4%) | −9.6% | −9.1% | +7.3% | −23.1% | PASS |
| stress-env-volumes (3,816) | 269,711 → 269,178 (−0.2%) | −0.0% | +0.0% | +0.1% | −0.5% | PASS |

Bake gap PASS on all. Pre-existing on the before build: kit_brutalist has 1 pose with a drawn miss, kept after (paired PASS). kit_gallery_doors has 6 drawn-miss poses and 153 culled-opening poses; after, it has none.

**kit_gallery_mid.** Its occluding sections are the level's shell: a floor of 276 tiles and four outer walls of 12, 24, 42 and 47 pieces, plus four small 2-member sections. Uncounted before, each shell section now pays one unit. Tier nodes on engine z-planes (across the long axis) go 802 → 1,682, and on x-planes 699 → 240. Replacing each occluding section with one box brush gives 2,247 / 6,056 under either score, close to the after build. So the after partition is roughly what a one-brush shell gets, and the old score's coarser partition came from ignoring the tiled shell. The ray-grid guard fails: 17 poses trip the 5,000-test step cap (mean tests per pose 3,238 → 4,127).

**tint_study.** Its shell is also tiled: a 48-tile ceiling and walls of 16–20 pieces. The horizontal plane at Quake z = 640 goes from 1 tier node to 14. It now pays for crossing the shell walls, so vertical planes split first and it repeats in each sub-region. Here the box test does not land on the after counts (40 / 100), since boxing also changes classification.

## Stop, second finding: tiled shells

The brief's first Decision, one unit per occluding section, helps where sections are interior walls and facades. The showcase level is −41%, kit_gallery_doors −54%, kit_brutalist −24%, mechanisms −10%, campaign-test −41%, stress-street −22%. It hurts where sections are the level's own shell, a tiled floor, ceiling or outer walls: kit_gallery_mid +27.5% with a failed ray-grid guard (17 step-cap trips), and tint_study +8.9%. The hallway rise is a third mechanism, the cap at exactly 1024 u (see *Hallway diagnosis*). The failed guard is pass/fail, so the change cannot land as the Decision stands.

Options seen:

1. **Leave shell sections uncounted.** Count a section only when no broad face of its box fronts the exterior flood, so a level's tiled hull keeps today's scoring. This changes Decision 1's unit and breaks one-brush equivalence for hulls on purpose: a one-brush hull already counts today and is out of scope. It needs a cut-shell fixture row, and a re-sweep of every map above. A quick prototype on kit_gallery_mid, tint_study, the showcase level and hallway-inspection would confirm it before any rewrite.
2. **Count wall-like sections only**, those with a vertical bounding face. This misses tiled outer walls, which kit_gallery_mid and tint_study both have. Weaker than 1.
3. **Shelve the brief.** Record the survey for a later partition-score redesign that also covers one-brush hulls, which the box test suggests score poorly too.

## Option 1 prototype: refuted

Owner asked for the option 1 prototype. A section counted only when no lattice probe in front of either broad face of its box, at the face or past the solid backing it, lies in the first pass's exterior flood. Partition-only runs (compiler stopped at the runtime-cells line), interior cells / runtime portals:

| Map | Occluding sections fronting the exterior | Before | After (as committed) | Option 1 |
|---|---|---|---|---|
| occlusion-test | 1 of 5 | 119 / 270 | 119 / 270 | 119 / 270 |
| stress-warren-showcase | 0 of 2 | 522 / 823 | 522 / 823 | 522 / 823 |
| stress-street | 3 of 13 | 1,648 / 3,885 | 989 / 2,685 | 1,078 / 2,856 |
| campaign-test | 7 of 7 | 136 / 306 | 86 / 175 | 136 / 306 |
| stress-warren-hallway-inspection | 7 of 12 | 1,857 / 2,924 | 1,853 / 2,940 | 1,848 / 2,916 |
| kit_gallery_mid | 9 of 9 | 1,740 / 4,784 | 2,291 / 6,181 | 1,740 / 4,784 |
| tint_study | 4 of 4 | 40 / 100 | 64 / 136 | 40 / 100 |
| owner showcase | 103 of 121 | 5,226 / 13,628 | 2,637 / 7,062 | 4,584 / 12,304 |
| kit_brutalist | 34 of 43 | 1,844 / 4,832 | 1,113 / 2,830 | 1,844 / 4,832 |
| kit_gallery_doors | 27 of 27 | 672 / 1,565 | 245 / 596 | 672 / 1,565 |
| mechanisms | 17 of 17 | 1,032 / 2,254 | 867 / 1,897 | 1,032 / 2,254 |
| mover-setpiece | 2 of 2 | 32 / 57 | 35 / 64 | 32 / 57 |
| stress-warren-crates | 1 of 7 | 741 / 1,115 | 756 / 1,144 | 741 / 1,115 |
| stress-env-volumes | 3 of 12 | 3,245 / 5,203 | 3,228 / 5,173 | 3,247 / 5,207 |

- The discriminator does not separate shells from walls. campaign-test's seven sections are 3-member doorway walls (26 m × 13 m × 0.41 m), each with void behind one face: rooms joined by corridors put every doorway wall on the hull. Nearly every first-game section fronts the exterior the same way.
- It clears the regression only by dropping nearly the whole change: campaign-test, kit_gallery_doors, kit_brutalist, mechanisms, kit_gallery_mid and tint_study return exactly to the before partition. The owner showcase keeps about a quarter of its cell drop and stress-street about seven eighths.
- No sweep was run: identical cell and portal counts to before mean the before sweep. Patch kept in the session scratchpad (`shell/option1-prototype.patch`), code reverted.
- The wins and the regression come from the same kind of section, hull walls counted as one unit. What separates kit_gallery_mid is not where its sections sit but that the box test, one brush per section, regresses it too (2,247 / 6,056): the score reacts badly to that level's hull counted as units, however they are cut. Option 3's partition-score redesign is where that belongs.
