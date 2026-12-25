# portal-area-cut-retirement — plan of record

mode: compact
status: active
read at: 717ed6ba

## Corrections
- None to a Decision. Between f27501c62 and 717ed6ba no portal, door-sealing, partition, loader or ray-sweep source changed; the brief's reads hold.
- Path, *Loader agreement* → `level-loader/src/portal_planes.rs::newell_normal` also sums absolute f32 positions. Its axis-aligned normals stay exact far from the origin; an oblique portal of about a square inch, kilometres out, can tilt by a degree or so. That is the walk's facing input, a non-goal here, so it stays as it is.
- *Every mover stands at its first waypoint, the only place the engine lets a door hide a room* → a mover with one waypoint never docks closed there (`mover_is_docked_closed` needs two), so it never hides a room and closing its gap would gain nothing. The warning skips it, such as a spinning fan.
- Path, *Door warning* → "take the other axis when what bounds the door covers its whole face" needed three refinements, none of them a change to a Decision or a row. Only static solid counts as covering, or two doors in one doorway silence each other. A door that slides along that second axis has been drawn aside, so while static solid runs on past the door, as a pocket's sides do, the pocket's end counts up to the door's own length further off; without that, a pocket more than about 10 units deeper than the door warned falsely. The door's frame is the smallest *upright* box, or an eight-sided hatch and a leaf with slanted sides are never judged.
- Known limit of the warning, left as it is: a block door deeper than it is wide that stands proud of a thin wall is judged across the wall and stays silent.
- *Whichever lands second also exempts a mover wearing a see-through texture* → `see-through-surfaces` merged its first stride before this. A mover with any see-through brush is not judged, though until the second stride it still draws opaque and hides its room; that build already warns to give it an opaque texture. A see-through brush, static or on another mover, bounds no gap: the room shows through it. Test: `a_see_through_door_or_frame_is_silent`.
- Movers now carry their own path nodes instead of naming waypoints (map groups), so the warning reads a door's first leg from those.

## Delegated answers
- *The minimum area's value* — 1e-6 m², the existing `FRAGMENT_DUST_AREA_M2`. Pockets already join down to it, so an opening that can join two pockets can also carry a portal; it is twice the loader's refusal floor (5e-7 m²) and 600 times under the smallest opening on any dev map.
- *Whether `culled_misses` becomes a failing guard* — yes. At 160 × 90 rays the sweep leaves none on the niche fixture, `mover-pins`, `stress-street` or `stress-pool-compaction`, so a new one now means a lost portal, or an opening under the 1 cm clip tolerance to be named. A miss the before build also had is still only reported.

## Pinned tests updated

| Test | Old expectation | New expectation |
|---|---|---|
| `occluder_tier/tests.rs::window_split_below_the_tier_into_pieces_under_the_cull_keeps_its_portal` | the shared outline's area passes the cut, so the window keeps one portal | same assertion; the outline is a portal at any area. Renamed `…_into_small_openings_keeps_one_portal` |
| `pocket_tests.rs::a_crack_under_the_portal_area_cull_keeps_its_pockets_one_cell` | a tunnel the cut would drop still joins its pockets | same assertion; a tunnel of any size joins them. Renamed `a_narrow_tunnel_keeps_its_pockets_one_cell` |
| `world_poses/tests.rs::culled_and_faceless_misses_are_reported_never_failed` | a miss across an opening with no portal is reported | it fails when new. Split into `a_miss_across_an_opening_with_no_portal_fails_unless_carried` and `a_miss_in_a_faceless_cell_is_reported_never_failed` |

## AC-to-proof

Rows are numbered in the brief's order.

| AC | Proof | Result |
|---|---|---|
| 1 wide niches keep one portal | `runtime_cells/small_opening_tests.rs` on the niche fixture | pass |
| 2 32-wide and grid-line niches have portals | same | pass; failed on the old compiler |
| 3 walk sees all four niches, none facing north | same | pass; failed on the old compiler |
| 4 light reach in and out of the 32-wide niche | same, through the affinity flood | pass |
| 5 vent between two rooms; hidden far cell stays hidden | `small_opening_tests.rs` | pass |
| 6 several small openings share one portal, over and under 0.1 m² | same | pass |
| 7 `stream_split_volume` across a small opening resolves | same | pass |
| 8 1-unit vents at the origin and 4 km out load | same, with the old loader formula shown refusing first | pass |
| 9 an unusable polygon is dropped, never an error | `portals/occluder_tier/small_opening_tests.rs`, through the encoded section | pass |
| 10 1-unit gap under a closed door draws | `runtime_cells/small_opening_tests.rs` | pass |
| 11 flush door hides | same | pass |
| 12 hatch in a small vent, open and closed | same | pass |
| 13–24 doors, what warns | `door_gaps/tests.rs`, one test per row or shape | pass |
| 25 full tree, flood and leak verdicts unchanged | existing leak and pocket suites; full-tree and leak lines against the base commit | pass: suites unedited but for the pinned names above; full-tree leaf and portal counts, exterior counts and leak lines the same on all 89 dev maps |
| 26 `occlusion-test`, `movement-feel` sections byte-identical | partition digest, base commit against branch | pass: digests equal, as on 85 of 89 dev maps. The four that differ are the four in research §Measured |
| 27 pinned tests listed | §Pinned tests updated | pass |
| M1 niches draw, lit | capture on a software GPU, base bake against branch bake | niche fixture: pass. The 32-wide and grid-line niches show the background colour before, and lit after. Door study map: not run on the final build. The owner closed the row on 2026-12-25 from memory of earlier screenshots: "I think I've seen screen shots of the door study map. We're good to merge" |
| M2 door gap shows the floor beyond | capture of `mover-pins`' `mp_c6_door`, held closed, from both sides | pass: background colour before, floor beyond after |
| M3 warm build over an old cache equals cold | base compiler fills the cache, branch compiler builds over it | pass: byte-identical PRL |
| M4 ray sweep on `mover-pins` | `world_poses_ray_sweep`, 2,396 poses at 160 × 90 rays | pass: `misses`, `culled_misses` and `faceless_misses` all zero. They were zero there before too; the niche fixture shows the sweep sees the defect, 582 poses before and none after |
| M5 list every dev-map mover that warns | partition-only run over all 89 dev maps | pass: one mover, `mp_c6_door` on `mover-pins`, with 1 unit below and 1 above. Its brush runs z 1..95 between a floor at 0 and a lintel at 96. Maps left as they are |
| M6 before and after costs on four maps | sweep, bake gap and section sizes | measured below. No worst walk passes its "after" figure, so nothing stops for the owner |

Software GPU: lavapipe refuses the engine's 2 GiB storage-buffer floor, so the captures ran a scratch copy of the engine with that floor lowered. Nothing in the tree changed for it.

### Costs, before → after

Walks: the sweep's pose grid, uncapped, 100° at 16:9. The "after" ceiling is research §Measured's figure, from a denser pose set. The two stress maps were baked coarsely (0.4 m lightmap texels, 4 m probes), alike on both sides, so read their sizes as ratios only.

| Map | Portals | Worst walk (ceiling) | Mean walk | Lightmap deferred | Lightmap left behind, pose tour | Streamed SH payload (id 50, deltas inside) | Chunks at the light cap |
|---|---|---|---|---|---|---|---|
| `stress-pool-compaction` | 4,183 → 4,808 | 3,832 → 5,045 (5,062) | 769 → 877 | 0 → 0 | 1.92 → 2.03 M texels | 2.15 → 1.98 MB | 0 → 0 of 300 |
| `stress-street` | 2,994 → 2,998 | 6,708 → 6,710 (7,540) | 1,429 → 1,430 | 0 → 0 | 0.27 → 0.27 M texels | 13.56 → 13.56 MB | 0 → 0 of 1,140 |
| `mover-pins` | 125 → 138 | 434 → 469 (509) | 143 → 155 | 0 → 0 | 0 → 0 | 17.28 → 17.23 MB | 0 → 0 of 330 |
| `test_animated_weight_maps_occluded` | 8 → 12 | 22 → 28 (32) | 11.5 → 15.7 | does not stream | does not stream | 27 → 27 KB | 0 → 0 of 8 |

On `stress-pool-compaction` the old build also missed three rays by the guard and 24 across lost openings at its worst pose; the new one misses none.

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: compile the niche fixture, assert today's unreachable niche cells, lower the minimum, flip the assertions | integrating executor | — | `small_opening_tests`: failed on the old compiler, pass now |
| 2 | Shared hull at any area; one usable-portal predicate in `level-format` read by the compiler, the loader and the dry run; far-from-origin rows | integrating executor | 1 | shared outline and predicate in; far rows pass |
| 3 | Remaining opening rows, door rows on what draws, pinned tests, stale comments | integrating executor | 2 | rows 5–12 pass; stale comments fixed; whole compiler suite passes |
| 4 | Door-gap warning: geometry module, author-facing text, its rows | integrating executor | — | `door_gaps`: 23 tests pass, most both square and turned 45° |
| 5 | Unchanged rows: digests against the base commit | integrating executor | 3 | done, 89 maps |
| 6 | Manual rows run here: ray sweep, warm over cold, dev-map warnings, costs, captures | integrating executor | 3, 4 | done |
| 7 | Preflight, review loop, results | integrating executor | 1–6 | done, landed |

## Review loop

Three rounds, one read-only reviewer each (the diff was under the 2,500-line Rust limit at round 1; the fixes took it to 2,622, and rounds 2 and 3 covered only those), all on opus. The portal half drew no defect. Every fault was in the door warning, and each fix has its test.

| Round | Found | Outcome |
|---|---|---|
| 1 | A door drawn into a deep pocket warned falsely; two doors in one doorway silenced each other; doors of an octagonal or slanted outline were never judged; slanted gaps were measured along the axes; noise-wide gaps printed as 0; two weak tests; no changelog line; two comments | all fixed; the proud block door is recorded as a limit |
| 2 | A bevel's wide opening read as narrow; doors with tapered faces were skipped; square movers were judged by brush order; a block pushed along its depth counted a room's far wall | all fixed |
| 3 | A square block drawn into a deep pocket warned falsely | fixed |

## Preflight

Format, clippy with warnings denied, the workspace tests, both release-profile checks, the crate graph and both reducer suites pass. The renderer's tests ran one at a time and with no GPU, so its GPU-gated tests skipped.

That ran on the finished build. At landing, 2026-12-25, `main` was merged in at `70b90b1ee` (Rust 1.101, see-through surfaces, map groups) and the whole gate ran again: 23,565 tests pass, none fail, 212 are ignored. All 89 dev maps partition as they did before the merge, and none of the 18 maps `main` added draws a door warning. `main` then moved to `144f68efc`, UI and renderer code only. Every check ran once more on that merge but the compiler's own tests, whose crates it does not touch.
