# experiments (2026-11-29)

Tooling and raw results behind a study of what cuts the runtime portal walk's work. Not engine code and not a plan. `summary.tsv` and `substrate.tsv` hold every run; `../research.md` reads them.

## What runs

A branch build of `prl-build` with `PR_EXP_SWEEP=<dir>` set compiles a map as far as geometry extraction, then walks a fixed set of world-space poses with the runtime walk (`postretro_visibility::portal_traverse_counted`) and exits. No lighting is baked, so a map takes seconds. Code: `crates/level-compiler/src/exp_sweep.rs`, `exp_collapse.rs`, `partition/brush_bsp/exp.rs`. With no `PR_EXP_*` variable set the compiler behaves as on main.

- **Poses.** A column grid over the interior's footprint, spacing the larger of 1 m and √(area / 600); every floor in a column with 1.5 m of clear headroom; four yaws; 100° HFOV at 16:9. Written to a file by the first run of a map and read by every later run, so partitions pair by pose. On the maps `../build-attempt.md` swept, pose counts match it and summed portal tests agree to within 0.01%.
- **Surface samples.** Up to 120,000 fixed points per map on drawn faces, nudged into open space, written once like the poses. They measure drawn and resident surface whatever shape a partition gives its faces.
- **Ray guard.** A 48 × 27 ray grid per pose through the cell locator; the cell holding each ray's first hit must be in the walk's reach. It does not separate misses through openings under the portal-area cull, so compare each variant's count with `base`.

## Switches

| Variable | Effect |
|---|---|
| `PR_EXP_COUNT=section` | The tier's score counts each occluding section once (build attempt 1). |
| `PR_EXP_CAP_FIRST=1` | A region wider than the cell-size cap takes its cap grid line before any occluder plane. `PR_EXP_CAP_FIRST_OPEN` is the open share of its slice the line needs (default 0.5, the cap's own guard); `PR_EXP_CAP_FIRST_SPAN` limits it to regions that many caps wide (default 1); `PR_EXP_CAP_FIRST_CLEAR=1` takes only lines that cross no occluder. |
| `PR_EXP_COLLAPSE_TAU=<t>` | Post-pass: a tier node whose children are both tier leaves is undone when at least `t` of sampled point pairs across its plane see each other. Door planes stay. `PR_EXP_COLLAPSE_CAP_M` bounds the merged open space (default the cap; 0 = none). |
| `PR_EXP_MERGE_TAU=<t>` | Sweep-side only: merges runtime cells across portals on the same test, ignoring the tier tree, and joins coplanar portals between two merged cells into one hull. An upper-bound model, not a shippable partition: cells stop being convex-contained. `PR_EXP_MERGE_CAP_M` as above. |
| `PR_EXP_CAP_M=<m>` | Cell-size cap (0 = no cap lines). |
| `PR_EXP_SUBSTRATE=1` | After the sweep, runs the real id-51 and id-46 bakes on the partition and appends a row to `substrate.tsv`. Slow on a partition with many cells in view: the baseline id-51 bake of `kit_gallery_low` took 363 s. |
| `PR_EXP_PEEL=1` | A plane whose slice leaves no interior opening splits first. |
| `PR_EXP_SPLIT`, `PR_EXP_IMBALANCE`, `PR_EXP_CROSS` | The score's spanning, balance and slice-credit weights (8, 1, 64). |
| `PR_EXP_SNAP_K=<k>` | Runtime: coarsens the walk's screen-rect snap grid by `k`. |

## Running

```bash
cargo build --profile profiling -p postretro-level-compiler --bin prl-build
export R=/path/outside/the/repo PRL_BIN=$PWD/target/profiling/prl-build
E=context/plans/drafts/occluder-tier-locality/experiments
$E/sweep.sh base <maps...>
PR_EXP_CAP_FIRST=1 PR_EXP_CAP_FIRST_OPEN=0.9 PR_EXP_COUNT=section PR_EXP_COLLAPSE_TAU=0.9 \
  $E/sweep.sh cf90_sec_c90 <maps...>
python3 $E/summary.py $R/res base            # one row per variant
python3 $E/report.py $R/res base cf90_sec_c90   # per map
```

Run `base` first: it writes the pose and sample files. Copy the binary aside before rebuilding during a batch.

## Maps

Nine from `content/dev/maps` (occlusion-test, campaign-test, stress-warren-showcase, stress-warren-crates, stress-env-volumes, mover-setpiece, e24-environment-test, stress-street, stress-warren-hallway-inspection) and eleven first-game levels at that project's commit 8a0ee10 (showcase, kit_brutalist, mechanisms, signal_trial, shine_study, kit_gallery_low, _mid, _tall, _doors, _mech, _sky).

## `summary.tsv` columns

map, variant, interior cells, runtime portals, poses, poses skipped, portal tests summed, tests per pose (mean, p50, p95, max), poses over 5,000 tests, poses over 14,000 (the step cap), accepted portals, reached cells, frustum-kept triangles in reached cells, surface samples in reached cells (whole-cell residency demand), mean walk µs (this container, `profiling` profile), merge note, samples in reached cells' 26 m blocks that meet the frustum (residency demand if blocks were cut on a grid), cell expansions, rays cast, rays missed into a drawn cell, poses with such a miss, rays missed into a faceless cell, samples in reached cells inside the frustum (drawn surface), sample count.

## `substrate.tsv` columns

map, variant, fixed positions, positions in interior cells, interior cell horizontal extent (p50, p95, max, m), cells wider than the cap, position pairs sharing a cell, of those in line of sight, positions inside each position's id-51 set at lead 0, 16 and 32 m (summed), surface samples in those sets (three leads), position pairs in line of sight, of those where the other position's cell is not in the lead-0 set, id-51 entries, id-51 bake seconds, id-46 graded pairs, id-46 bake seconds, position pairs within 30 m, of those with a graded id-46 record or sharing a cell, pairs within 30 m out of line of sight, of those graded, mean graded horizon (m). `substrate.py <dir> base [variants]` prints the comparison. `summary.tsv` is `res4` of the session (20 maps); `substrate.tsv` is 13 of them. `summary-5a16b088.tsv` re-runs `base` and `cf90s3_sec_c90` on the twenty maps and the lake after the order-free splitter merged.

## Compiler tests under the switches

`prl-build`'s tests matching `occluder runtime_cells brush_bsp cell_cap door portals` (215), run with the switches in the environment. Default: the three `section_scoring_tests` rows fail, as they need section counting. `PR_EXP_COUNT=section`: only the byte-pinned `hinted_doorway` fixture. Cap-first with the 0.9 open guard and no span limit: three cap pins, the retaining-wall row, `light_on_an_occluder_plane` and all three `leak_tests` behind-the-wall rows fail (hidden space 18% walk-visible on the lintelled-doorway fixture). The same with `PR_EXP_CAP_FIRST_SPAN=3` or `4` and section counting: only `cell_size_cap_adds_no_exterior_cell_in_the_void_around_the_world` and the `hinted_doorway` bytes. The collapse post-pass sits in `pipeline.rs`, outside what these tests build.

## Limits

- Counts, not frame time. Walk µs is from a shared 4-core container; use it for ratios only.
- No bake ran, so the bake-gap guard, id-51 misses, lightmap pool bounds and SH cluster counts are unmeasured for every variant.
- Doors are open in every sweep, as in the world-pose harness.
