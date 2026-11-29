# occluder-tier-section-scoring — plan of record

mode: compact
status: blocked
read at: bdb8991cf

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
| 5 | World-pose sweeps before/after (M1–M6) | integrating executor | 4 | swept; **stopped**: portal tests rise on hallway-inspection (see *Stop*) |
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
