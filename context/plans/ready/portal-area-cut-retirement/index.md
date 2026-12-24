# portal-area-cut-retirement

Brief · compact · reads: `context/lib/build_pipeline.md` §Compiler pipeline (steps 2, 5), §Build Cache · `context/lib/rendering_pipeline.md` §2 · `context/lib/testing_guide.md` §Resource bounds · read at f27501c62 · evidence: `research.md`, `niche-repro.map`

**Sequence:** needs no other brief. `in-progress/see-through-surfaces` edits other parts of one loader file, and its see-through movers seal no doorway; whichever lands second also exempts a mover wearing a see-through texture from the door warning. `in-progress/E25--seamless-seam` waits for closed doors to hide a seam: a door with a small gap stops doing so here, and the new warning names it.

## Problem

A modder building a door study map in a game project (2026-11-29) found small wall niches drawing as the background colour, their `light_area` glow gone. It is an observed defect, reproduced from compiled data. Cause: runtime portal generation drops every opening under `MIN_PORTAL_AREA_M2` (0.1 m², a 32 cm square), so a cell whose openings are all smaller gets no portal, the visibility walk never reaches it, and its faces never draw. The reporter's niches open 0.165 m², but a cell-grid line cut two of them into halves of 0.083 m². The same cut hides what shows through a 1-unit gap under a closed door. When this is done, every opening the portal clipper keeps between two interior cells has a portal. A niche, vent or door gap then draws whenever it is in view, baked light crosses it too, and the build tells an author which doors have a gap.

## Decisions

- **Retire the cut on the runtime portal set.** The area tests that drop an opening give way to a minimum that only rejects clipping dust and degenerate polygons. 0.1 m² survives only to decide which openings keep a portal of their own (next bullet). This closes the follow-up `done/occluder-first-partition/` named, and restores the superset contract of `rendering_pipeline.md` §2 through small openings.
- **The openings under 0.1 m² between two cells share one portal,** the convex outline around them all. That is today's rule, now kept whatever the outline's area, so a grate of many holes costs one portal. The outline can let the walk see a little more than the holes do, never less.
- **The loader accepts every portal the compiler writes,** at any distance from the origin. It refuses the whole Portals section over one degenerate polygon, and the level then loses portal visibility. The compiler drops a polygon the loader would refuse; that is never a build error.
- **A small gap at a closed door draws what is behind it** (owner, 2026-12-24). Today a 1-unit gap shows the background colour while the door hides its room. A door flush with its frame still hides everything, and one with a larger gap already behaves this way. `done/E17--doors-as-occluders` set the same rule for sealing: a gap the player can see through is never sealed over.
- **The build warns about a closed door with a narrow gap you can see straight through** (owner, 2026-12-24). It judges geometry, not portals, so it also names the doors that already hide nothing today: one clear of its frame all round, or one a quarter unit short of the floor. An author who cannot look at the map would not learn why the room behind keeps drawing.
  - *What counts as a door* (owner, 2026-12-24). An upright mover that fills its doorway to within 10 cm on every side. Static solid and other movers bound the doorway when they stand beside the door or within 25 cm of its front or back, so a slot or a frame it overlaps counts and a room's far wall does not.
  - *Where it is judged.* Every mover stands at its first waypoint, the only place the engine lets a door hide a room.
  - *What never warns.* A mover with a wider gap on any side, which reads as meant to be open. A mover you can see straight through between its own parts, such as a portcullis: closing the gap at its edge would hide nothing.
  - *What warns.* A view straight through between the door's edge and what bounds it, wider than authoring noise. One warning per mover gives its name and where each gap is.
- **Non-goal: making those doors hide their rooms.** The warning tells the author to close the gap. Door recognition and sealing do not change.
- **Non-goal: the full tree keeps its cut.** The exterior flood and the leaf portals it reads stay as they are, so leak verdicts and which leaves emit geometry do not move (owner ruling, `done/occluder-first-partition/research.md` §`MIN_PORTAL_AREA_M2`).
- **Non-goal: openings narrower than the 1 cm clip tolerance.** A niche or vent that thin can still go missing. Changing the tolerance moves every portal's shape, and door sealing's tolerance with it.
- **Non-goal: the walk, its step cap, the section layout and the cache epochs.** Every stage that reads the portals keys on them, on the light reach they give, or on what it derives from them. `stress-street` already walks past half the step cap, short of the headroom `rendering_pipeline.md` §2 asks for; re-sizing the cap is its own work.

## Acceptance

### Automated

Openings, on a copy of `niche-repro.map` kept with the compiler's test maps:
- [ ] The 64-wide and 48-wide niches each keep one portal to their hall cell, as today.
- [ ] The 32-wide niche (0.083 m²) has a portal to its hall cell. The niche across the grid line joins each hall cell it opens onto.
- [ ] A walk from the hall's west end, turned toward the south wall so all four niches are in view, includes every niche cell. From the same eye, facing north, it includes none.
- [ ] A light inside the 32-wide niche reaches the hall cell, and a light in the hall reaches that niche. Today neither does.

Openings, elsewhere:
- [ ] Two rooms joined only by a vent under 0.1 m² see each other through it. A cell of the far room that no line from the eye through the vent reaches stays hidden.
- [ ] Two cells with several openings under 0.1 m² have exactly one portal for them, both when its area is over 0.1 m² and when it is under. Their larger openings each keep their own.
- [ ] A `stream_split_volume` drawn across an opening under 0.1 m² resolves. Today it fails the build.
- [ ] A vent 1 unit square, one in a wall and one in a floor, has a portal at the origin and 4 km from it. Every level loads with usable portals. The far floor vent stands where today's loader refuses its polygon, and the test shows that first.
- [ ] A polygon the loader would refuse is dropped before it is written. The build succeeds and its other portals load.

Doors, what draws:
- [ ] A closed door with a 1-unit gap under it: a walk that sees the gap reaches the room behind, and a walk facing away from the door does not.
- [ ] A closed door flush with its frame hides the room behind.
- [ ] A hatch that fills a vent under 0.1 m²: open, a walk passes through the vent. Closed, it does not.

Doors, what warns:
- [ ] A door with a 1-unit gap warns once, naming the mover and where each gap is: with the gap below, above and below, below and on one side, and all round. A quarter-unit gap below warns too, and so does a 1-unit gap on a door into a closet 1 m deep.
- [ ] A 1-unit gap below also warns on a door turned 45° and made of several brushes that meet edge to edge, on one with two battens across its face, on one whose top rests inside a slot in the lintel, and on one hung 2 units in front of an opening it overlaps at the sides and top.
- [ ] It warns too when a wall behind the door starts at one jamb and runs across the view at 45°: only the part of a brush within 25 cm bounds the doorway.
- [ ] A door deeper than it is tall, filling a doorway in a thick wall with 1 unit clear all round, warns once.
- [ ] A 3-unit gap below a door warns. A 4-unit gap (10.2 cm) does not.
- [ ] A flush door does not warn, axis-aligned or turned 45°, nor does one made of several brushes that meet edge to edge. Nor does a flush door beside a small vent, one with a trim strip on its face, or one whose top rests inside a slot in the lintel.
- [ ] A door in a slot or wall pocket with 8 units of clearance on each face warns about a 1-unit gap below.
- [ ] A door drawn open, with a 1-unit gap once closed, does not warn.
- [ ] A portcullis, a door with a window hole, and a lift car open at both ends, each with 1 unit of clearance, do not warn.
- [ ] A door with an 8-unit gap on one side does not warn, whether or not it also has a 1-unit gap below.
- [ ] Two leaves that close one doorway with a 1-unit slit between them warn once each. Meeting flush, they do not, nor when they slide apart into wall pockets with 2 units of clearance on each face. Those pocket leaves with a 1-unit gap below warn once each.
- [ ] A lift with 1 unit of clearance in its shaft, and an upright panel standing 1 unit above the floor of an open room, do not warn.

Unchanged:
- [ ] The full tree's portals, the exterior flood and every leak verdict are the same as before on the existing leak and pocket fixtures.
- [ ] `occlusion-test` and `movement-feel`, which have no opening under the cut, keep byte-identical Cells, Portals and CellLocator sections.
- [ ] Each test that pinned the cut on the runtime set is updated, and `plan.md` lists it with its old and new expectation.

### Manual

- [ ] In the engine, every niche in `niche-repro.map` draws, lit, from any pose that sees it. The owner's door study map, rebuilt, shows all four glows from its spawn and from (1024, 330, 24) facing south; this half stays open until the owner runs it.
- [ ] In the engine, the gap under a closed door shows the floor beyond it, not the background colour.
- [ ] A warm build of the niche fixture over a cache the old compiler filled equals a cold build.
- [ ] World-pose ray sweep on `mover-pins`: `culled_misses` is zero, or each one left has a named cause. `misses` stays zero.
- [ ] List every dev-map mover that warns, and confirm by its brushes that each has the gap named. Leave the maps as they are.
- [ ] Measure and report, before and after, on the maps in the first table of research §Measured: portal count, worst and mean portal tests, deferred lightmap area at the same poses, SH delta bytes, and chunks at the light-list cap. A worst walk more than 25% above its "after" figure there stops for the owner.

## Path

- **Seam.** `portals/occluder_tier.rs::generate_runtime_portals_at_nodes` tests area at the node winding, the tier pieces, each opening's hull and the shared hull. `FRAGMENT_DUST_AREA_M2` is a ready minimum: the smallest opening on any dev map is 0.0006 m².
- **Collapse.** `collapse/guards.rs::hinted_splits` calls the same generator, so a split hint across a small opening now keeps its split, and that map can gain a cell.
- **Loader agreement.** The refusal test is in `prl_loader/spatial.rs::convert_usable_portals`, and `lightmap_residency_dry_run/inputs.rs::loader_rejects_portal` copies it. One predicate beside `PortalsSection` in `level-format`, run on the f32 vertices as written, keeps all three in step. Today's form sums cross products of absolute positions, which rounding swamps far from the origin; edge differences do not have that problem.
- **Door warning.** Project the closed door and what bounds it along the axis through the doorway, then clip as `kinematic_geometry.rs` clips a portal by a door's brushes. Judge along the thinner horizontal axis of the door's own frame. Take the other only when what bounds the door covers its whole face on the first, as jambs do for a door deeper than it is wide. Judging both reads a pocket's clearance as a gap. `door_broad_normal` answers only for recognised doors. That file's 1e-5 m face tolerance is the noise limit. `DoorSplitter` covers recognised doors only, so start from the movers.
- **Strongest rival.** Merge a niche into its neighbour's cell. It fixes dead ends only, not a vent, and moves the partition (research §Rivals).
- **First slice.** Compile the niche fixture, assert today's unreachable niche cells, then lower the minimum and flip the assertions.
- **File size.** `portals/tests.rs`, `runtime_cells/tests.rs` and the door, prism and leak test files pass 800 lines; put new tests in a sibling module.
- **Docs at landing.** `build_pipeline.md` step 5 loses the cut, and step 2's crack exception narrows to cracks under the clip tolerance. `docs/level_design.md` §Cells and Portals says to hang a door flush, and its warning table gains this one. The sweep's `culled_misses` comments stop blaming the cut.

## Open questions

- The minimum area's value. — **delegated**
- Whether `culled_misses` becomes a failing guard in the world-pose sweep. — **delegated**: decide from what the sweep leaves.
