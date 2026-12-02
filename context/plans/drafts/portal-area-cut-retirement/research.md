# portal-area-cut-retirement — research

Evidence for the brief. Source read at 3ccd7dc43.

## The report

Raised 2026-11-29 by the owner and an agent building a door study map in the owner's game repository (`tools/maps/door_study_map.py`). A hall, x 0..2560, y 0..1024, z 0..768. Its south wall (y −64..0) is worldspawn cut on a 256 grid. Over each of four doors (x 512, 1024, 1536, 2048) sits a niche in the hall face: 64 wide, z 204..208, y −8..0. A `light_area` brush fills the back half (y −8..−4); only its +y face is emissive. The open cavity is 64 × 4 × 4 units.

Two niches draw as the clear colour, with no glow. The reporter read the failure as view-dependent. It is not: the same two niches fail from every pose, the ones at x 1024 and 2048. Looking south, +x is screen left, and the reading had the doors mirrored. Read so, every capture agrees: from (1280, 864) the 1024 and 2048 niches are void; from (1024, 330) the 1024 niche is void; from (1536, 330) the 1536 niche draws.

The reporter's other tests all fit the cause. Reordering the `light_area` entities, dropping `_bake_only`, a deeper cavity, and moving the band of wall into the entity left the opening at 64 × 4 units across the cap line, so nothing changed. A tube face flush with the wall face has no cavity and no cell of its own, so all four drew.

## The compiled repro

The SDK that showed the bug is not stamped with a commit. Its binaries date from 2026-11-25, about 16:30 PST, near `bb6a00d2d`. `portals.rs`, `portals/occluder_tier/` and `runtime_cells.rs` last changed at `5ce3737e9` (2026-11-22), so it shipped the code read here.

Ids 15 (Portals) and 38 (Cells) of the reporter's map, compiled with that SDK's `prl-build`, in map units:

| Cell | Bounds | Portals |
|---|---|---|
| 31, hall | x 0..1024 | 8, 9, 10, 16 |
| 88, hall | x 1024..2048 | 11, 12, 13, 14, 16, 17 |
| 123, hall | x 2048..2560 | 15, 17 |
| 424, niche at 512 | x 480..544, y −4..0, z 204..208 | 8 (to 31) |
| 461, niche at 1024 | x 992..1056 | none |
| 520, niche at 1536 | x 1504..1568 | 12 (to 88) |
| 570, niche at 2048 | x 2016..2080 | none |

The cell-size cap's grid lines (`partition/brush_bsp/cell_cap.rs`, every 1024 units) split the hall at x 1024 and 2048. The doorway cells below the failing niches straddle the same lines and keep a portal on each side (portals 10 and 11), because each half is 64 × 192 units. Each niche half is 32 × 4 units, 0.083 m².

`niche-repro.map` in this folder is a minimal map of the same shape, built with the same SDK. A 64-wide niche and a 48-wide niche (0.124 m²) get portals. A 32-wide niche (0.083 m²), and both halves of a 64-wide niche across the cap line, get none. Its file header lists each.

## Mechanism

- `portals/occluder_tier.rs::generate_runtime_portals` cuts each tier node's winding among tier-leaf pairs, pushes each piece through both sub-trees and groups surviving fragments per cell pair into openings (`openings.rs`). It tests area four times:
  - the node winding, in `make_node_portal` under `PortalTolerance::SHIPPED`;
  - each tier piece, in the tier `distribute_winding` under `SHIPPED`;
  - each opening's hull against `MIN_PORTAL_AREA_M2`;
  - the pair's shared hull of small openings against the same.
- Fragments below the tier survive down to `FRAGMENT_DUST_AREA_M2` (1e-6 m²). Pocket joining uses the same floor (`pockets.rs::interior_pockets`), so a niche cavity is one pocket, and one cell, whatever its size.
- A cell with no portal is reached only when the camera stands in it. Its faces draw only on the AABB fallbacks (`rendering_pipeline.md` §2). The wall face has a hole where the niche opens, so the clear colour shows there.
- The full tree's portals (`portals.rs::generate_portals`) feed the exterior flood under the same `SHIPPED` tolerance. The lightmap reach flood already builds its own full-tree set with no area floor (`lightmap_reach/flood.rs::FLOOD_PORTALS`).

## Constraints a new floor must meet

- **Loader.** `level-loader/src/prl_loader/spatial.rs` (the Portals decode) rejects the whole section when any polygon's f32 area vector has squared length ≤ 1e-12. The area vector sums cross products of absolute f32 positions, so it loses precision far from the origin. One rejected portal drops the level to the no-portals fallback. The compiler emits f64 hulls rounded to f32; nothing today checks them against this test, because the 0.1 m² cut kept every portal far above it.
- **Door sealing.** `kinematic_geometry.rs` carves each portal by door brushes down to `MIN_UNCOVERED_PORTAL_AREA_M2` (1e-12 m²). A new small portal that no closed door covers stays open, which is correct.
- **Cache keys.** The id-51 key folds the encoded Portals bytes (`cell_residency_bake.rs::cell_residency_set_cache_key`). The CellVisibility key folds every portal (`cell_visibility_bake.rs::cell_visibility_cache_key`). A portal change re-keys both with no epoch bump.

## Portal consumers

`pipeline.rs` passes the runtime portal set (`&runtime.portals`) to the walk's sections and to the bakes that find which cells a light reaches. Among them: direct SH and animated direct SH, delta bake planning (`delta_plan`), the mover probe channel's direct half, billboard direct scatter, chunk light lists (`affinity_grid::portal_adjacency`, under a per-chunk cap), per-light affinity cells (`affinity_grid::light_portal_reach`), and CellVisibility (id 46): reachability components and the aperture tree that feed non-camera coupling (audio, AI, network relevance). Each keys on the portals' leaf pairs, so caching stays correct. Behaviour moves: a light in an alcove under the cut reaches only its own cell today, and reaches the room after. Per-light reach widens through every small opening, so id-41/45 payloads, chunk-list cap saturation and id-46 components can change. The direction review raised this list; the `portal-walk-bounded-regions` follow-up note had already named these consumers.

## Prior findings

- `done/portal-walk-bounded-regions/plan.md` (capture A/B, lake spawn): `reflection-lake-test` cell 166 lost its 0.083 m² and 0.021 m² portals to the cut, and a 10 cm slot drew the clear colour. Its follow-up note set the direction: stop the cut between non-solid leaves, keep a degenerate-winding check, rebake.
- `done/occluder-first-partition/index.md` and its `research.md` §`MIN_PORTAL_AREA_M2` kept the cut unchanged so partition measurements stayed separable, and named the follow-up `portal-area-cut-retirement`. Owner ruling there: a leak flip or ray-cast miss through an opening under four times the cut is reported, not failed (pin R14).
- The world-pose ray sweep (`crates/postretro/src/session/lightmap_residency/walk_measurement/world_poses/`) already counts this defect. `culled_misses` are hits in an unreached drawable cell entered across a boundary with no portal; `faceless_misses` are hits in an unreached faceless sliver. Both are reported, never failed, because of the cut.

## Unverified

- No in-engine capture of `niche-repro.map`. The failing cells are confirmed from compiled data and the walk's design, not from a frame.
- Portal-count and walk-cost growth on the dev maps once the cut is gone.
- Whether any shipped dev map has a portal near the f32 usability limit once the floor drops.
