# portal-area-cut-retirement — plan of record

mode: compact
status: active
read at: 717ed6ba

## Corrections
- None to a Decision. Between f27501c62 and 717ed6ba no portal, door-sealing, partition, loader or ray-sweep source changed; the brief's reads hold.
- Path, *Loader agreement* → `level-loader/src/portal_planes.rs::newell_normal` also sums absolute f32 positions. Its axis-aligned normals stay exact far from the origin; an oblique portal of about a square inch, kilometres out, can tilt by a degree or so. That is the walk's facing input, a non-goal here, so it stays as it is.
- *Every mover stands at its first waypoint, the only place the engine lets a door hide a room* → a mover with one waypoint never docks closed there (`mover_is_docked_closed` needs two), so it never hides a room and closing its gap would gain nothing. The warning skips it, such as a spinning fan.

## Delegated answers
- *The minimum area's value* — 1e-6 m², the existing `FRAGMENT_DUST_AREA_M2`. Pockets already join down to it, so an opening that can join two pockets can also carry a portal; it is twice the loader's refusal floor (5e-7 m²) and 600 times under the smallest opening on any dev map.
- *Whether `culled_misses` becomes a failing guard* — decided at task 6 from what the sweep leaves.

## Pinned tests updated

| Test | Old expectation | New expectation |
|---|---|---|
| `occluder_tier/tests.rs::window_split_below_the_tier_into_pieces_under_the_cull_keeps_its_portal` | the shared outline's area passes the cut, so the window keeps one portal | same assertion; the outline is a portal at any area. Renamed `…_into_small_openings_keeps_one_portal` |
| `pocket_tests.rs::a_crack_under_the_portal_area_cull_keeps_its_pockets_one_cell` | a tunnel the cut would drop still joins its pockets | same assertion; a tunnel of any size joins them. Renamed `a_narrow_tunnel_keeps_its_pockets_one_cell` |

## AC-to-proof

Rows are numbered in the brief's order.

| AC | Proof | Status |
|---|---|---|
| 1 wide niches keep one portal | `runtime_cells/small_opening_tests.rs` on the niche fixture | achievable as stated |
| 2 32-wide and grid-line niches have portals | same | achievable as stated |
| 3 walk sees all four niches, none facing north | same | achievable as stated |
| 4 light reach in and out of the 32-wide niche | same, through the affinity flood | achievable as stated |
| 5 vent between two rooms; hidden far cell stays hidden | `small_opening_tests.rs` | achievable as stated |
| 6 several small openings share one portal, over and under 0.1 m² | same | achievable as stated |
| 7 `stream_split_volume` across a small opening resolves | same | achievable as stated |
| 8 1-unit vents at the origin and 4 km out load | same, with the old loader formula shown refusing first | achievable as stated |
| 9 an unusable polygon is dropped, never an error | `portals/occluder_tier/small_opening_tests.rs` | achievable as stated |
| 10 1-unit gap under a closed door draws | `runtime_cells/small_opening_tests.rs` | achievable as stated |
| 11 flush door hides | same | achievable as stated |
| 12 hatch in a small vent, open and closed | same | achievable as stated |
| 13–24 doors, what warns | `door_gaps/tests.rs`, one test per row or shape | achievable as stated |
| 25 full tree, flood and leak verdicts unchanged | existing leak and pocket suites pass unedited; full-tree digest against the base commit | achievable as stated |
| 26 `occlusion-test`, `movement-feel` sections byte-identical | partition digest, base commit against branch | achievable as stated |
| 27 pinned tests listed | §Pinned tests updated | achievable as stated |
| M1 niches draw, lit | capture of `niche-repro.map`; the door study map stays with the owner | manual |
| M2 door gap shows the floor beyond | capture | manual |
| M3 warm build over an old cache equals cold | base compiler fills the cache, branch compiler builds over it | manual, run here |
| M4 ray sweep on `mover-pins` | `world_poses_ray_sweep` | manual, run here |
| M5 list every dev-map mover that warns | partition-only run over the dev maps | manual, run here |
| M6 before and after costs on four maps | partition and walk figures; bakes as this machine allows | measure and report |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: compile the niche fixture, assert today's unreachable niche cells, lower the minimum, flip the assertions | integrating executor | — | `small_opening_tests`: failed on the old compiler, pass now |
| 2 | Shared hull at any area; one usable-portal predicate in `level-format` read by the compiler, the loader and the dry run; far-from-origin rows | integrating executor | 1 | shared outline and predicate in; far rows pass |
| 3 | Remaining opening rows, door rows on what draws, pinned tests, stale comments | integrating executor | 2 | rows 5–12 pass; stale comments fixed; suite run pending |
| 4 | Door-gap warning: geometry module, author-facing text, its rows | integrating executor | — | `door_gaps`: 17 tests pass, most both square and turned 45° |
| 5 | Unchanged rows: digests against the base commit | integrating executor | 3 | |
| 6 | Manual rows run here: ray sweep, warm over cold, dev-map warnings, costs, captures | integrating executor | 3, 4 | |
| 7 | Preflight, review loop, results | integrating executor | 1–6 | |
