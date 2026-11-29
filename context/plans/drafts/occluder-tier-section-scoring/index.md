# occluder-tier-section-scoring

Brief · compact · **shelved after build attempt 1 (2026-11-29); redraft before promoting** · reads: `context/lib/build_pipeline.md` §Compiler pipeline, `context/lib/rendering_pipeline.md` §2 · read at 98bf63de6

## Problem

Raised by the owner from an experiment on the showcase map, a first-game level kept outside this repo (not `stress-warren-showcase.map`). The same level compiles to 5,244 interior cells as authored, 2,933 after `map merge-brushes` and 2,516 with its solids merged regardless of texture: the partition follows how the author cut the walls, and `docs/level_design.md` §Merging Brushes tells authors to expect it. Cause: the occluder tier chooses among every occluder-rank plane, but scores each plane's spanning and balance over the brushes that occlude alone. Members of an occluding cluster section offer planes and are never counted, so a plane that cuts through a wall built from many brushes pays nothing and the tier slices such walls freely. A prototype that counts the members roughly halved that level's cells and portals as authored and narrowed the spread across cuttings from 2.08× to 1.13× (`research.md` §Experiment); walk work, drawn geometry and frame time were not measured. The runtime walks portals every frame, so fewer portals is less CPU frame work where CPU binds, and headroom at scale. When this is done, a wall built from many brushes shapes cells about as the same wall built from one, with nothing merged by the author. The walk tests fewer portals on maps built that way, and no map draws materially more for it.

## Shelved: what build attempt 1 learned

Built in full on branch `occluder-tier-section-scoring` (change 61b0115f9). Every Automated row passed; the Measured ray-grid guard failed, so the change cannot land as the first Decision stands. Evidence and figures: `build-attempt.md`.

- **The aim holds where sections are interior walls, doorway walls and facades.** Portal tests summed over each map's pose set: the showcase level −41%, `kit_gallery_doors` −54%, `campaign-test` −41%, `kit_brutalist` −24%, `stress-street` −22%, `mechanisms` −10%. The showcase level's spread across cuttings fell from 2.08× to 1.22×. Bake gap passed on every map, and `kit_gallery_doors`' six pre-existing drawn-miss poses cleared.
- **It fails on levels whose occluding sections are their own tiled shell.** On `kit_gallery_mid`, whose sections are a 276-tile floor and outer walls of 12–47 pieces, portal tests rose 27.5% and 17 poses tripped the 5,000-test step cap. `tint_study`, with a tiled ceiling and walls, rose 8.9%. Counting the shell makes planes that cross it pay, so the tier splits in a different order and repeats one plane across many sub-regions.
- **One-brush equivalence is the problem, not the cut.** Replacing each of `kit_gallery_mid`'s sections with one box brush gives 2,247 / 6,056 interior cells / runtime portals, against 2,291 / 6,181 with this change and 1,740 / 4,784 before. The score already treats one-brush hull walls badly. The first Decision makes cut walls weigh what one-brush walls weigh, so it carries that fault to cut shells. The old score's better result on that level came from ignoring the tiled shell.
- **Hull versus interior does not separate them.** A prototype that left uncounted every section with a broad face fronting the exterior flood cleared the regression only by removing nearly the whole change. In rooms-and-corridors maps nearly every doorway wall has void behind it: all 7 sections on `campaign-test`, all 27 on `kit_gallery_doors` and 103 of 121 on the showcase level. Those maps returned to their before partitions.
- **The hallway rise is a separate cap effect.** On `stress-warren-hallway-inspection`, portal tests rose 3.8%. The new split order leaves regions exactly 1,024 u wide, the cell-size cap's width, and the cap halves only regions wider than that, so on that map's 512 u grid such regions stay whole. That belongs in a cap brief, whatever happens here.
- **What a redraft starts from:** the tier's plane score, not the counting unit. It has to explain why hull walls counted as units, whether cut or whole, reorder `kit_gallery_mid`'s splits badly, and change that without losing the interior-wall wins. Keep the seven fixture rows and the cross-section survey's map list as its proof. Cut-wall equivalence should probably stay an Acceptance row.

## Decisions

> Build attempt 1 found the first Decision fails the ray-grid guard on a tiled-shell level (see *Shelved* above). The Decisions below are as promoted.

- **The score counts each occluding section once, as it counts a brush that occludes alone.** Inside the occluder tier, spanning and balance are counted over brushes that occlude alone and over occluding sections, one unit each. A section spans a plane when a member spans it or its members lie on both sides of it; otherwise it counts on its members' side. So a cut wall weighs what the same wall built from one brush weighs (`research.md` §Unit). The unit is the predecessor's section, unchanged. Exempt brushes stay uncounted: `done/occluder-first-partition` holds that an exempt brush leaves the room's cells and portals as without it. No predecessor Decision chose the narrow set; it predates clusters (`research.md` §Cause).
- **The change sits in the compiler's partition stage, in the tier's splitter choice.** The classifier's rule, constants, clusters and roles stay as they are, and so do the prism, door and cap ranks, the tree below the tier, the walk, every PRL layout and `PORTAL_WALK_EPOCH`. The prototype changed no brush's class, so the step is plane selection, which the predecessor's plan names so.
- **Proof runs on the instruments that exist:** the world-pose sweeps and camera-route playback (`research.md` §Proof instruments). The roadmap's Portal-walk benchmark is not a prerequisite: its counts are the ones the sweeps already report.
- **Walk work, draw cost, residency and frame time are measured, not gated** (the owner's call, as the predecessor's "Measure, don't gate"). Fewer portal tests is the aim: if they rise on a map, summed over its pose set, the build stops and reports the numbers and the options it sees, and the owner judges. A coarser partition can draw and pin more, and on a GPU-bound map that is where a loss would land, so draw and residency figures are reported beside it. The ray-grid guard and the bake-gap gate stay pass or fail: they guard correctness, not the size of the gain.
- **No new constant and no author key.** `CROSS_SECTION_WEIGHT` moves only if a standing row fails under the new counting, and its value is then reported with the measurements.

### Non-goals

| Not doing | Warrant |
|---|---|
| Classifying merged solids instead of brushes | The transplant that measured it reached 2,104 cells, but its own control moved the result 10%, and the prototype's spread was already 1.13× (`research.md` §Reading). A follow-up if swept maps still show a spread worth it |
| Dropping section edge faces or shadow prisms | Each cut cells in the experiment by removing a boundary the predecessor placed for its facade and behind-the-wall rows. Occlusion kept was not measured |
| The Portal-walk benchmark | Epic 20 owns it |
| Retiring `map merge-brushes` or its guidance | It still cuts faces, and cut cells by a fifth more under the prototype, on the one level measured |

## Acceptance

### Automated

The cut-wall fixture: a hall holds a wall cut into bays, each exempt alone, that occlude as one section, built again with that wall as one brush. On one side stands a second occluder whose plane crosses the wall. Variants: the plane passes through bays or along a seam between two; the wall has 2 bays or 100; the one-brush wall's score accepts the crossing plane or rejects it. The cut-wall, facade and L rows build each fixture as the predecessor's classification rows do: the two tiers on the fixture's own classification, with no shadow-prism, door or cell-size-cap planes, which treat a section and a brush that occludes alone differently.
- [ ] In every variant, two points behind the wall, one on each side of the crossing plane, locate to one cell on the cut wall exactly when they do on the one-brush wall. Each variant asserts its premise and its outcome: every bay is exempt alone, one occluding section holds every bay, the one-brush wall occludes alone, and the one-brush wall keeps the two points in one cell where its score rejects the crossing plane and parts them where it accepts. The plan of record shows each reject variant failing on the pre-change build.
- [ ] On a facade section with windows, a crossing plane through a window bounds a cell behind the facade exactly when the same plane does on that facade built as one brush with its windows filled. The test asserts which the one brush does, and the plan of record shows the variant where the one brush keeps the cell whole failing on the pre-change build.
- [ ] On an L of two cut-wall arms, each arm bounds cells, and a crossing plane bounds a cell behind an arm exactly when it does on the same L built from two single brushes, each occluding alone. The test asserts which the single brushes do, and the plan of record shows the variant where they keep the cell whole failing on the pre-change build (predecessor pin R26).
- [ ] *Guard:* points on either side of the cut wall locate to different cells.
- [ ] *Guard:* reordering the cut-wall fixture's brushes changes no cell and no portal: interior cell and runtime portal counts match, and each pair of the fixture's points shares or parts cells as before (predecessor pin R6).
- [ ] *Guard:* on a fixture whose occluders all occlude alone, cells and portals match a reference recorded from the pre-change build.
- [ ] On that fixture, exempt pillars standing apart across one occluder's plane, enough that counting them would outweigh the slice credit, leave its cells and portals as without them. A build that counts every tier candidate fails this row; the plan of record shows it.
- [ ] *Guard:* every Automated row of `done/occluder-first-partition` that passes today still passes, its test unedited, except a literal cell or portal count pinned on a fixture holding an occluding section: that count may be re-recorded, and the plan of record lists the test with both counts.
- [ ] *Guard, source gate:* the classifier's rule and constants, its clusters, sections and roles, the shadow-prism, door and cell-size-cap ranks, every PRL section layout and version constant, `PORTAL_WALK_EPOCH`, the runtime walk and the FGD are unchanged from the read-at commit, and no map key reaches the tier's score.

### Measured

On fresh bakes before and after, with identical flags, of each map the predecessor swept whose classification log reports an occluding section; a map with none is covered by the all-alone guard. Poses are recorded in the before build and replayed by world position.
- [ ] *Guard, pass/fail:* at every pose, every cell a ray cast from the eye hits is in the walk's visible set, and no pose trips the step cap. A miss that the same ray at the same pose made before, one entered across an opening the portal-area cull removed, or one into a cell with no faces, is reported, not failed.
- [ ] *Guard, pass/fail:* on every swept map, the occluder classification and shadow-prism log lines match before and after.
- [ ] *Guard, pass/fail:* on each swept map that streams lightmaps, deferred lightmap texel area summed over each walk does not exceed before, and a walk that deferred nothing before defers nothing after.
- [ ] Reported: summed over each map's pose set, portal tests before and after. A map where they rise stops the build for the owner.
- [ ] Reported: per map, interior cells and runtime portals as committed and after `map merge-brushes`, before and after the change; and, as committed, the cell size spread, oversize clusters and the baked SH and lightmap pool bounds.
- [ ] Reported: per pose, portals tested, drawn cells, frustum-kept triangles, drawn lightmap texel area, SH clusters of drawn cells and id-51 misses, with each map's totals side by side, and the classifier's constants and the tier's slice-credit weight as built.

### Manual

- [ ] Reported: the showcase map's interior cells and runtime portals under this change, beside the prototype's switch on the experiment commit, as authored and after `map merge-brushes`, and on the geometry-merged cutting where the experiment's copy is at hand; with the spread across cuttings.
- [ ] On the showcase map, portal tests summed over a recorded pose set are reported for the before and after bakes, and a rise stops the build for the owner, as on a swept map. If the sweep cannot load that level, the camera route's walk time stands in and the plan of record says so.
- [ ] The owner flies one camera route through the showcase map on before and after bakes, with CPU and GPU stage timing on: CPU frame work, walk time and GPU frame time are reported per build, with the machine, present mode and route named.
- [ ] The owner walks the showcase map and `stress-street` on the after bake: no surface appears late or without its lightmap that did not before (visual).

## Path

- **Seam.** `select_occluder_splitter` (`partition/brush_bsp/occluder_tier.rs`) filters its counted set to `TierRole::Occluder` and hands it to `best_plane`, whose `count_partition` routes each brush by its box (`classify_aabb_for_candidate_routing`: a box touching the plane within epsilon is on one side). Section identity is in `Section { members, .. }`, read where `OccluderClassification::tier_roles` walks occluding sections; `TierPlanes` would carry it. Within a region, a section counts when any of its members is among the candidates, judged over those members: every in-slab member (`Section::members`), flagged plane or not, since they are the wall's solid. A brush in two sections counts in each.
- **Shape and rivals.** Chosen: one unit per occluding section, judged on its members. Measured rival: one per member, the prototype (`PR_EXP_COUNT=all`, commit dc434d3c2 on local branch `exp/occluder-granularity`); it leaves a plane along a seam between bays free, and charges a section's own face one unit of balance per member, so a facade of many strips loses its face to planes that cross it (`research.md` §Unit). Near rival: judge the section by its box, which differs only where the box has a corner no member fills, and spans a plane through that empty corner. No row tells the two apart: they part only on a slanted plane through such a corner, rare on grid-snapped walls. Rejected: count every candidate, as the prism and door ranks do; exempt brushes would then shape cells. The larger rival, classifying merged solids, is a non-goal above.
- **First slice.** The fixture rows alone, against the pre-change build, where the cut-wall rows must fail in the variants the one-brush wall rejects; a fixture that passes there does not hold the defect. Running them against the prototype's per-member count as well shows whether the seam and 100-bay variants separate the two shapes. Then the change, then cell and portal counts on the swept maps before any sweep, from the compiler's runtime-cells log line: if no committed map moves, report that first.
- **Weight.** `CROSS_SECTION_WEIGHT` is documented as worth eight spanning occluders and was calibrated on occlusion-test under the old counting. That map's first room holds a cluster, so its wall-top and behind-the-wall rows are the check.
- **Caches.** The partition is rebuilt on every compile, and later stages key on the cells and portals they read (predecessor pin R16), so no stage version should need a bump. Re-verify.
- **Sweeps.** `world_poses_record`, `world_poses_ray_sweep`, `world_poses_bake_gap` and `world_poses_structure`; commands and bake flags in `done/occluder-first-partition/measurement/world-poses/README.md`. Take before bakes from the read-at commit. The hallway map's default SH bake runs for hours: pass a coarser `--sh-probe-spacing` on both sides.
- **Tests.** `portals/occluder_tier/` (`tests.rs`, `cluster_tests.rs`, `classification_tests.rs`), `pipeline/runtime_cells/` and `partition/brush_bsp/tests.rs`. `cluster_tests.rs` and `runtime_cells/tests.rs` are already past ~800 lines: new fixture rows go in a new file beside them.
- **At landing.** `build_pipeline.md` §Compiler pipeline (Occluder tier) gains what the score counts. Re-measure the cells and portals claim in `docs/level_design.md` §Merging Brushes. Roadmap: tick this entry.

## Open questions

- Why does a hull wall counted as one unit, one brush or many, make the tier's score split `kit_gallery_mid` worse than leaving it uncounted? Is it the spanning penalty, the balance term, or the slice credit's interplay with both?
- Can the score change so that interior-wall wins survive and shell levels do not regress, with no discriminator by level role? A hull or exterior-facing test has been ruled out.
- Does the cell-size cap's strict "wider than" need its own brief regardless of this one (the hallway mechanism)?
