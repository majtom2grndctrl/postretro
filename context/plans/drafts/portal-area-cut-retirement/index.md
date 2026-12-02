# portal-area-cut-retirement

Brief · compact · reads: `context/lib/build_pipeline.md` §Compiler pipeline (steps 2, 5), §Build Cache · `context/lib/rendering_pipeline.md` §2 · read at 3ccd7dc43 · evidence: `research.md`, `niche-repro.map`

## Problem

A modder building a door study map in a game project (2026-11-29) found small wall niches drawing as the clear colour, the `light_area` glow inside them unlit. The basis is an observed defect, reproduced from compiled data. Cause: runtime portal generation drops every opening under `MIN_PORTAL_AREA_M2` (0.1 m²), so a cell whose openings all fall under it gets no portal; the walk never reaches it, its faces never draw, and the hole they fill in the wall face shows the clear colour. The reporter's niches open 64 × 4 units (0.165 m²). A cell-size cap line through two of them halves each opening to 0.083 m², and a 32-unit niche anywhere fails the same way. The cut already hid a real sightline at `reflection-lake-test`'s slot (`done/portal-walk-bounded-regions/plan.md`), and `done/occluder-first-partition/` deferred its retirement under this name. When this is done, every opening the portal clipper keeps between two interior cells has a portal, unless its winding is too small for the f32 format to carry, so a niche or slot of any size draws when its opening is in view, and the bakes that follow the same portals to find a light's reach cross those openings too.

## Decisions

- **Retire the cut on the runtime portal set.** The tests that drop area in runtime portal generation take a degenerate-winding floor in place of the 0.1 m² cut: the tier node winding, its tier pieces and the pair's shared small hull. 0.1 m² survives only to decide which openings keep their own hull (next bullet). Clipping keeps `PORTAL_EPSILON`. This takes the direction `portal-walk-bounded-regions` set and closes the follow-up `occluder-first-partition` named. It restores `rendering_pipeline.md` §2's superset contract through small openings.
- **A pair's small openings still share one hull.** Openings under the old cut keep sharing one hull per cell pair, now kept at any area above the floor. Each cell pair gains at most one portal, so portal degree, which bounds walk cost (`rendering_pipeline.md` §2), stays near today's. The hull only widens what its fragments let through, as now.
- **The floor guards the winding, not visibility.** An emitted portal must pass the loader's usability test on its f32 vertices. The loader rejects the whole Portals section when one polygon's f32 area vector is near zero, and the level falls to the no-portals fallback (research §Constraints). The compiler and the loader share one predicate, so they cannot drift. A hull that fails it is dropped and counted in the build log. A dropped hull is never a build error.
- **Non-goal: the full tree keeps its cut.** `generate_portals` and the exterior flood keep `PortalTolerance::SHIPPED`, so leak status and which leaves emit geometry do not move. Leak flips near the cut stay under the owner ruling in `done/occluder-first-partition/research.md` §`MIN_PORTAL_AREA_M2` (pin R14). Retiring the cut there changes geometry emission, a different blast radius.
- **Compiler only.** The walk, the Portals section layout and `PORTAL_WALK_EPOCH` do not change; only the portal set grows. The id-51 and CellVisibility keys fold the portal set itself (research §Constraints), so they re-bake with no epoch bump. A stage that reads portals without keying them is a defect this brief fixes.
- **Non-goal: openings narrower than `PORTAL_EPSILON`.** Clipping at 1 cm may still close a hairline crack. Changing the clip tolerance moves every portal's geometry and door sealing's tolerance with it.

## Acceptance

### Automated

Niche fixture, `niche-repro.map` as a compiler test:
- [ ] Niche A (64 wide) and niche D (48 wide) each keep one portal to their hall cell, as today.
- [ ] Niche C (32 wide, 0.083 m²) has a portal to its hall cell.
- [ ] Niche B, across the cap line, joins each hall cell it opens onto, whether its cavity forms one cell or two.
- [ ] A camera-entry walk from inside the hall, facing the wall, includes every niche cell.
- [ ] A light inside niche C reaches the hall cell in its chunk light lists and its direct SH reach, where today it reaches only its own cell.

Generator invariants:
- [ ] Every interior cell pair that shares a fragment above the floor at a tier node has a portal, on the niche fixture and the existing runtime-portal fixtures.
- [ ] A pair with several openings under the old cut gets exactly one portal for them. Its openings above the cut keep their own portals, so a facade's windows still each have one.
- [ ] Two openings, one just above the floor and one just below, give one portal and one dropped count.
- [ ] A portal at the floor, translated to at least 4 km from the origin, passes the loader's usability test or is dropped and counted. Either way the level loads with its Portals section usable.

Unchanged behaviour:
- [ ] The full tree's portals and the exterior flood are identical before and after on every existing leak and pocket fixture. Leak verdicts do not move.
- [ ] Existing door-sealing tests pass: a closed door still blocks every portal it covers, in both directions.
- [ ] Tests that pinned the old cut on the runtime set are updated, each named in the plan of record with the old and new expectation.
- [ ] Two builds of the niche fixture are byte-identical.

### Manual

- [ ] Rebake `reflection-lake-test`. At the lake-spawn pose in `done/portal-walk-bounded-regions/plan.md` (yaw 90, eye inside the slot's z band), the slot's cell is in the visible set and no clear-colour pixels show. Cell ids there predate the current partition; find the slot by position.
- [ ] A warm build of the niche fixture over a cache the base binary filled misses the id-51 and CellVisibility entries, and its PRL equals a cold build's.
- [ ] The reporter's door study map, rebuilt with the new `prl-build`: all four niche glows draw from the spawn and from (1024, 330, 24) facing south. The owner runs it or supplies the map.
- [ ] World-pose ray sweep (`world_poses_record` before, `world_poses_ray_sweep` after) on `reflection-lake-test`, `occlusion-test` and `stress-warren-hallway-inspection`: `culled_misses` drops to zero, or each one left is named with its cause. `misses` stays zero.
- [ ] Bake-gap gate (`rendering_pipeline.md` §2) at the same world poses on those maps: deferred lightmap texel area is no larger than before.
- [ ] Measure and report per swept map, before and after: runtime portal count, hulls dropped by the floor, interior drawable cells with no portal, and from the real-map sweep the worst walk's portal tests, mean walk time and extra cells. If the worst walk passes half the 14,000-test step cap, stop for the owner.
- [ ] Measure and report per swept map, before and after, the light-reach consumers (research §Portal consumers): id-41 and id-45 payload bytes, chunks at the chunk-light-list cap, id-46 component count, and the shadow-slot and mesh-instance caps' occupancy at the world poses.

## Path

- **Seam.** `portals/occluder_tier.rs::generate_runtime_portals`: its `make_node_portal` and tier `distribute_winding` calls under `PortalTolerance::SHIPPED`, and both `MIN_PORTAL_AREA_M2` hull tests. Precedents for the floor: `FRAGMENT_DUST_AREA_M2` (the fragment and pocket floor) and `lightmap_reach/flood.rs::FLOOD_PORTALS` (a full-tree set with no area floor). `PortalTolerance::SHIPPED` and `MIN_PORTAL_AREA_M2` stay for the full tree.
- **Shared predicate.** The loader's zero-area check lives in `level-loader/src/prl_loader/spatial.rs`. Move it beside `PortalsSection` in `level-format` and call it from both sides. The compiler tests the hull after rounding it to f32, as it will be written. Today's form sums cross products of absolute positions, so far from the origin rounding noise dominates it. Newell's form, built from edge differences as the portal orientation pass builds normals, judges a polygon by its size, not its distance from the origin.
- **Orientation.** A niche cell with one portal has its portal-centroid mean on the portal plane, so the neighbour's mean or the cell box decides its facing. An unoriented portal only over-includes (`rendering_pipeline.md` §2, Portal orientation).
- **Rivals.** A smaller constant cut still drops real sightlines below it. Keeping cap lines off small openings fixes only the cap-line case, not niche C. Merging a pocket whose openings all fall under the cut into its neighbour's cell fixes dead-end niches only: the lake slot kept other portals and lost only its small ones, as a vent between two rooms would. It also moves the partition, and with it lightmap blocks and id 51.
- **First slice.** Compile `niche-repro.map` as a compiler test and assert today's portal-less niche cells B and C. Then lower the floor and flip the assertions.
- **File size.** `portals/tests.rs`, `runtime_cells/tests.rs` and the door, prism, leak and cluster test files are past 800 lines, so new tests go in a sibling module.
- **Docs at landing.** `build_pipeline.md` step 5 loses "takes the cull" and step 2's crack exception. `rendering_pipeline.md` §2's superset contract holds through small openings. The world-pose sweep's `culled_misses` comment changes from "reported, never failed".

## Open questions

- Floor value and where the drop count is logged — **delegated**: the executor sets it from the shared predicate's margin and reports it in the plan of record.
- Whether `culled_misses` becomes a failing guard in the world-pose sweep — **delegated**: decide from the swept maps' residue and report it.
