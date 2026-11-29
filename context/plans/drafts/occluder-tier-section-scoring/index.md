# occluder-tier-section-scoring

Brief · compact · reads: `context/lib/build_pipeline.md` §Compiler pipeline, `context/lib/rendering_pipeline.md` §2 · read at 98bf63de6

## Problem

Raised by the owner from an experiment on the showcase map, a first-game level kept outside this repo (not `stress-warren-showcase.map`). The same level compiles to 5,244 interior cells as authored, 2,933 after `map merge-brushes` and 2,516 with its solids merged regardless of texture: the partition follows how the author cut the walls, and `docs/level_design.md` §Merging Brushes tells authors to expect it. Cause: the occluder tier chooses among every occluder-rank plane, but scores each plane's spanning and balance over the brushes that occlude alone. Members of an occluding cluster section offer planes and are never counted, so a plane that cuts through a wall built from many brushes pays nothing and the tier slices such walls freely. On that level the score counted 366 of the 2,215 brushes whose planes it chose among. A prototype that counts them all cut cells 5,244 → 2,584 and portals 13,693 → 6,677 as authored, and narrowed the spread between the cuttings from 2.08× to 1.13× (`research.md` §Experiment). Those are counts only; walk work, drawn geometry and frame time were not measured. The runtime walks portals every frame, so fewer portals is less CPU frame work, but that level is GPU-bound today: the gain shows where CPU binds, and as headroom at scale. When this is done, a wall built from many brushes shapes cells about as the same wall built from one, with nothing merged by the author. The walk tests fewer portals on maps built that way, and no map draws materially more for it.

## Decisions

- **The score counts every brush that holds an occluder-rank plane.** Inside the occluder tier, spanning and balance are counted over brushes that occlude alone and over section members with a plane at occluder rank. Exempt brushes stay uncounted: `done/occluder-first-partition` holds that an exempt brush leaves the room's cells and portals as without it. No predecessor Decision chose the narrow set; it predates clusters (`research.md` §Cause).
- **The change sits in the compiler's partition stage, in the tier's splitter choice.** The classifier's rule, constants, clusters and roles stay as they are, and so do the prism, door and cap ranks, the tree below the tier, the walk, every PRL layout and `PORTAL_WALK_EPOCH`. This diverges from the roadmap's name for the work, "occluder classification fix": the prototype changed no brush's class, so the step is plane selection, which the predecessor's plan names so.
- **Proof runs on the instruments that exist.** The world-pose sweeps give per-pose walk work and drawn geometry, deterministic and without a window, paired across partitions by world pose; camera-route playback gives frame time (`research.md` §Proof instruments). The roadmap's Portal-walk benchmark is not a prerequisite, though its entry says it proves this fix: its counts are the ones the sweeps already report, and what it adds serves Epic 26.
- **The walk saving is gated; draw cost, residency and frame time are reported.** Summed over a map's pose set, portal tests may not rise. That adds a gate beside the bake gap, which the predecessor made its one gate: fewer portal tests is this fix's whole claim, so a rise is a failure, not a finding. Drawn cells, frustum-kept triangles, residency demand and the baked pool bounds are reported and the owner judges them, as the predecessor's "Measure, don't gate" has it: a coarser partition can draw and pin more, and on a GPU-bound map that is where a loss would land. Frame time comes from one sitting on a named machine, before and after bakes on the same route. The ray-grid guard and the bake-gap gate stay pass or fail.
- **No new constant and no author key.** `CROSS_SECTION_WEIGHT` moves only if a standing row fails under the new counting, and its value is then reported with the measurements.

### Non-goals

| Not doing | Warrant |
|---|---|
| Classifying merged solids instead of brushes | The transplant that measured it reached 2,104 cells, but its own control moved the result 10%, and the spread is already 1.13× (`research.md` §Reading). A follow-up if swept maps still show a spread worth it |
| Dropping section edge faces or shadow prisms | Each cut cells in the experiment by removing a boundary the predecessor placed for its facade and behind-the-wall rows. Occlusion kept was not measured |
| Closing a region its brushes' union fills | Changed solid cells only; no interior cell or portal moved |
| The Portal-walk benchmark | Epic 20 owns it |
| Retiring `map merge-brushes` or its guidance | It still cuts faces, and cells by a fifth after this change, on the one level measured |

## Acceptance

### Automated

The cut-wall fixture: a hall holds a wall cut into bays, each exempt alone, that occlude as one section. On one side of it stands a second occluder whose plane crosses every bay and has a larger slice through the hall than the wall's face.
- [ ] On the cut-wall fixture, two points beyond the wall from the second occluder, one above its crossing plane and one below, locate to one cell: that plane bounds no cell behind the wall.
- [ ] *Guard:* points on either side of the cut wall locate to different cells.
- [ ] Reordering the cut-wall fixture's brushes changes no cell and no portal (predecessor pin R6).
- [ ] *Guard:* on a fixture whose occluders all occlude alone, cells and portals match a reference recorded from the pre-change build.
- [ ] On that fixture, exempt pillars standing across one occluder's plane, enough that counting them would outweigh the slice credit, leave its cells and portals as without them.
- [ ] *Guard:* every Automated row of `done/occluder-first-partition` that passes today still passes. A standing test that pins a cell or portal count on a fixture holding an occluding section, and changes, is listed in the plan of record with both counts.

### Measured

On fresh bakes before and after, with identical flags, of each map the predecessor swept whose classification log reports an occluding section; a map with none is covered by the all-alone guard. Poses are recorded in the before build and replayed by world position.
- [ ] *Guard, pass/fail:* at every pose, every cell a ray cast from the eye hits is in the walk's visible set, and no pose trips the step cap. A miss that also missed before is reported, not failed.
- [ ] *Guard, pass/fail:* on each swept map that streams lightmaps, deferred lightmap texel area summed over each walk does not exceed before, and a walk that deferred nothing before defers nothing after.
- [ ] *Guard, pass/fail:* summed over each map's pose set, portal tests after do not exceed before.
- [ ] Reported: per map, interior cells and runtime portals as committed and after `map merge-brushes`, before and after the change; the classification log line; and, as committed, the cell size spread, oversize clusters and the baked SH and lightmap pool bounds.
- [ ] Reported: per pose, portals tested, drawn cells, frustum-kept triangles, drawn lightmap texel area, SH clusters of drawn cells and id-51 misses, with each map's totals side by side, and the classifier's constants and the tier's slice-credit weight as built.

### Manual

- [ ] The showcase map compiles to the same interior cells and runtime portals under this change as under the prototype's switch on the experiment commit. A difference is explained in the plan of record.
- [ ] On the showcase map, portal tests summed over a recorded pose set fall from the before bake to the after bake. If the sweep cannot load that level, the camera route's walk time stands in and the plan of record says so.
- [ ] The owner flies one camera route through the showcase map on before and after bakes, with CPU and GPU stage timing on: CPU frame work, walk time and GPU frame time are reported per build, with the machine, present mode and route named.
- [ ] The owner walks the showcase map and `stress-street` on the after bake: no surface appears late or without its lightmap that did not before (visual).

## Path

- **Seam.** `select_occluder_splitter` (`partition/brush_bsp/occluder_tier.rs`) filters its counted set to `TierRole::Occluder` and hands it to `best_plane`. `OccluderClassification::occluder_flags` already derives the wider set from the same roles. The prototype is `PR_EXP_COUNT=all` in commit dc434d3c2 on the local branch `exp/occluder-granularity`: port the one filter, none of the instrumentation.
- **Shape and rivals.** Chosen: one count per brush, as measured; a member with no plane on its section's box holds no occluder-rank plane and stays out, as in the prototype. It makes a cut wall weigh more than the same wall merged, where today it weighs nothing. Strongest rival: count each occluding section once, by its box, so the two weigh the same by construction; unmeasured, and the tier's inputs would need section identity. Rejected: count every candidate, as the prism and door ranks do; exempt brushes would then shape cells. The larger rival, classifying merged solids, is a non-goal above.
- **First slice.** The cut-wall fixture alone, run against the pre-change build, where its first row must fail; a fixture that passes there does not hold the defect. Then the filter, then cell and portal counts on the swept maps before any sweep, from the compiler's runtime-cells log line: if no committed map moves, report that first.
- **Weight.** `CROSS_SECTION_WEIGHT` is documented as worth eight spanning occluders and was calibrated on occlusion-test under the old counting. That map's first room holds a cluster, so its wall-top and behind-the-wall rows are the check.
- **Caches.** The partition is rebuilt on every compile, and later stages key on the cells and portals they read (predecessor pin R16), so no stage version should need a bump. Re-verify.
- **Sweeps.** `world_poses_record`, `world_poses_ray_sweep`, `world_poses_bake_gap` and `world_poses_structure`; commands and bake flags in `done/occluder-first-partition/measurement/world-poses/README.md`. Take before bakes from the read-at commit. The hallway map's default SH bake runs for hours: pass a coarser `--sh-probe-spacing` on both sides.
- **Tests.** `portals/occluder_tier/` (`tests.rs`, `cluster_tests.rs`, `classification_tests.rs`), `pipeline/runtime_cells/` and `partition/brush_bsp/tests.rs`. No file this extends is past ~800 lines.
- **At landing.** `build_pipeline.md` §Compiler pipeline (Occluder tier) gains what the score counts. Re-measure the cells and portals claim in `docs/level_design.md` §Merging Brushes. Roadmap: this entry's name, and the Portal-walk benchmark's "proves the occluder classification fix".

## Open questions

- Whether `CROSS_SECTION_WEIGHT` must move — **delegated**: only if a standing row fails; the executor reports the value and the row that forced it.
- Which swept maps hold an occluding section — **delegated**: read from each map's classification log line and listed in the plan of record.
- Whether the world-pose harness loads a level from a project outside the repo — **delegated**: if not, the showcase rows stay with compile counts and the camera route, and the plan of record says so.
