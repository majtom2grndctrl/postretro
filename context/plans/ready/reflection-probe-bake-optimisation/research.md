# reflection-probe-bake-optimisation — research

Read at 20b82be30 unless a section says otherwise. Derivation behind `index.md`; the brief holds the conclusions.

## Scale

- **Glossy census** (`plans/done/glossy-world-reflections/plan.md`): six of twelve private maps pass 256 probes. The two largest estimate 1745 and 2229 probes, almost all glossy groups.
- **Streaming dependency:** the streaming draft (`drafts/reflection-probe-streaming/index.md`) names this brief as making that count "manageable to compile". That draft lifts the cap; this brief does not.
- **Shipped cap:** `MAX_REFLECTION_PROBES` = 256 reaches placement through the prl-build args and the stage inputs.
  - Tests lower it in process (`probe_cap_warm_tests.rs`).
  - `ReflectionProbesSection::from_bytes` refuses more than 256, and the stage's own cache hit decodes through it. An over-cap section can neither cache nor pack today, so scale runs measure before encode.
- **1024² stays off the menu until streaming.** Probes are whole-resident today. At the 256 cap, 1024² tiles come to about 850 MiB of probe arrays (scaled from the experiment's 313 MiB for 94 probes), against the 2 GB VRAM floor.

## Cost

**Resolution experiment** (2026-12-07):
- Run on a game project's brutalist map with water and glossy floors (`--glossy-reflections`), 94 probes.
- Dev profile, `nice 10`, i9-9980HK.
- Only the probe stage ran fresh; every other stage was cached.

| Tile | Probe stage | Section 54 |
|---|---|---|
| 128² | 4.7 s | 5.0 MiB |
| 256² | 21.1 s | 19.7 MiB |
| 512² | 97.1 s | 78.4 MiB |
| 1024² | 498.0 s | 313.4 MiB |

- **Growth:** time grows about 4.5× per doubling; bytes grow exactly 4×.
- **Distance tile:** the R16F distance tile is about 60% of probe bytes at every size.
- **No split:** the stage has one timer and one progress total, so nothing separates capture from prefilter. Progress counts a unit per tile row, plus one per probe for prefilter and encode.

**Per probe** (`capture_probes`, `capture_row`, `CaptureScene::shade`):
- Rays: 4 per texel of the n² interior (`SUPERSAMPLE_OFFSETS`). Closest-hit cost is O(log map) through the shared BVH. Excluded hulls add masked re-traces.
- Per hit, O(1) in n:
  - the texture mip from the ray footprint;
  - the lightmap at the hit face's block;
  - SH at 8 corner slots plus depth tiles, with deltas composed;
  - animated direct;
  - SDF direct, at most `SDF_SELECT_K` = 4 lights from the hit's chunk cell, one shadow ray each.
- Share sums: per ray, the animated lights present at the hit.
- Distance tile: from the same rays.
- BC6H encode: Mode 11, O(texels), serial per probe inside the stage.

**Prefilter** (`prefilter_mip`):
- Each output texel scans every 6×6 source block (`PREFILTER_BLOCK`), about n²/36 per texel. Summed over mips that is about n⁴/108, so it grows 16× per doubling.
- Taps inside the lobe are near-constant per mip index, about n² log n total, because the lobe angle tracks mip and texel angle.
- The quartic term is the scan alone. The rewrite keeps the taps and drops the scan.
- It runs only when `colour_mip_count` exceeds 1, which any world-face probe triggers section-wide.

**Prior measurement** (`plans/done/local-edit-warm-builds/research.md` §Reflection probes, 128², glossy test maps):
- 19–52 ms per probe.
- Re-shading recorded hits without re-tracing costs 46–67% of capture.
- Glossy probes miss about half their rays (behind their reflector plane); water probes hit 97–100%.

The 4.5× above likely blends capture's 4× with the prefilter's 16×. The first slice's split timers confirm it or not.

## Locality

**Reads versus key.** Everything a capture reads is local to its hits; its key is not.

| Input | Read | Key today |
|---|---|---|
| Lightmap, animated direct (ids 22, 25) | hit face's block | whole-section digest |
| SH base, deltas, depth tiles (ids 34, 27, 59) | 8 corner slots | whole-section digests |
| SDF lights (id 23 chunk list) | hit's chunk cell, top 4 | every light + whole chunk list |
| Emissive, glow (id 62), `.prm` | per hit face or texture | every volume, whole section, used textures |
| Geometry, BVH | ray path | whole-geometry digest, BVH `index_offset` list |
| Placement, exclusion | per probe | per probe, but by global face, brush and entity index |

- **Reach:** primary rays and box-fit rays run to the level diagonal + 1 m (`max_distance`). A miss writes no colour and distance 0, which the runtime reads as "saw nothing" (`resource_management.md` §5).
- **Shadow rays:** they run hit to light and are bounded by the light's range.
- **Section-wide couplings:**
  - `colour_mip_count`: one world-face probe gives every probe the full chain.
  - The placement cap: largest kept map-wide.
  - Transparent faces: span each bound plane map-wide.

  All three are placement or prefilter inputs, not capture's.
- **Visibility bounds, rejected:** none bounds rays exactly. Id 51 is a sampled lower bound (`rendering_pipeline.md` §2). A BSP open-leaf flood is exact for a ball but bounds no unbounded ray. Records give exact per-ray invalidation instead, and reach bounds each segment.

## Records

**SH precedent** (`surface_radiance/ray_record/`):
- 4 B per ray: the stable triangle id folded to 32 bits, 0 for a miss. Distance is re-intersected, in memory only.
- Chunked per bucket under one manifest.
- An edit re-traces only:
  - rays whose segment crosses a changed triangle's padded box;
  - rays from new or changed origins;
  - rays whose record no current triangle resolves.
- Past 0.70 of triangles changed, every ray re-traces.
- Priced against a ceiling before tracing (`ray_record_price`, `RayRecordVerdict`). Never spared from eviction.

**Richer outcomes.** A capture ray's outcome is richer than an SH ray's: miss, hit, leak guard, or fill from a CSG-removed side (`RayOutcome`). A probe record therefore carries an outcome kind beside the id.

A fill takes its distance from the nearest crossing among candidate covering sides, and its shading from the side that pooled the nearest face within 1.5 mm (`capture_fill`). The two can differ, and the recorded triangle is not on the ray. So a fill record names both sides by stable identity when they differ (owner, 2026-12-07), and a fill re-shades without re-tracing.

Shadow segments are not recorded (`ip-check.md`). Their invalidation comes from the hit point plus the selected light positions, both recomputed during re-shade.

**Eviction and pricing.** SH ray records are never spared, and the SH ceiling is the budget less other maps' spared sets and this map's own non-record entries (`build_pipeline.md` §Build Cache, Eviction). Probe tile entries at 2000 probes take 0.4–1.7 GB at 256²–512², which would shrink that ceiling. So the owner (2026-12-07) gave probes their own cache category and budget, outside the SH ceiling (PR21).

**Record size** at 4 rays per texel and 4 B per record, before compression:

| Tile | Records per probe | 2000 probes |
|---|---|---|
| 128² | about 250 KB | about 0.5 GB |
| 256² | about 1 MiB | about 2 GB |
| 512² | about 4 MiB | about 8 GB |

Records price against the probe budget, the probe stage's own cache category (§Eviction and pricing), default 8 GiB. At 2000 probes × 512² records alone reach that budget, so a level past it prices records off probe by probe and captures those probes without them.

**Hit-face summary.**
- **Contents:** the sorted, deduplicated stable ids of the faces a probe's primary rays hit or a fill shades from, at a few bytes per face.
- **Size:** it follows the faces in view, not tile area, so it fits at every size.
- **Role:** it is the light-edit invalidation key when records are priced off.
- **Derived inputs:** the lighting structures each face can read are derived when builds are compared, never stored. Lightmap blocks and emissive volumes are exact; SDF chunk cells and SH slots come from face bounds, a slight superset. Storing them would step outside the IP fence (`ip-check.md` §Summary scope).
- **Origin:** the validation review proposed the summary as a rival to records. The owner kept both (2026-12-07).

**Tile entries.**
- **Contents:** a per-probe entry holds its encoded tiles: the BC6H colour chain and the R16F distance tile. Before mips and compression that is about 55 KiB at 128², 210 KiB at 256² and 0.83 MiB at 512².
- **Why no floats:** the prefilter reads float mip-0 rows, so a colour-mip-count flip cannot re-prefilter from the encoded tile and stay exact. Keeping float mip 0 too would add about 4.5× (about 5.8 GiB at 2000 × 512²). A flip instead re-shades from records, or re-captures (owner, 2026-12-07).
- **Compression:** zstd's gain on BC6H tiles and on records is unmeasured.

**Unit and cutoff** (owner, 2026-12-07).
- **Per-probe parts:** SH records chunk per bucket. A probe needs no such split: a light re-shade and a geometry re-trace both read every record of an invalidated probe, so a per-face or per-row split would save no read. It would add states where part of a probe's records survive eviction, which PR4 would have to cover. Splitting tiles per face would also cross IP fences 5 and 7 (`ip-check.md`). At 512² a probe's records are about 4 MiB, a workable unit.
- **Geometry-only cutoff:** every existing cutoff measures how much of a diff's work a geometry change flags (`DenseSignal`: tiles per light, triangles per SH layer's reach, triangles map-wide for SH records, cut at 0.70). Past it, diffing costs more than the tracing it saves (`reach_geometry/dense.rs`). A light edit has no such crossover: each invalidated probe re-shades at 46–67% of capture (§Cost, Prior measurement), however many probes the edit reaches. Whether the probe signal is map-wide or per probe's reach is left to the build. The per-light and per-layer signals argue for per probe.

## Lifetime

`capture_probes` today:
1. Collects `rows: Vec<RowCapture>` for every probe: 12 B colour + 4 B distance per texel, about 4.5× the encoded tile.
2. Encodes tiles into `Vec<Vec<u8>>`.
3. Concatenates them into the section.
4. `cache_payload` serialises the section again.

`rows` lives until the function returns. At 2000 probes × 512² it is about 8 GB.

- **Alive throughout:** the BVH, `SceneTracer`, and the lightmap, SH, delta, animated and SDF samplers. Their sizes are unmeasured.
- **Working-set gates:** the stage has none (`--working-set-max-size` is per stage, default 16 GiB, and five readers implement gates). The per-probe pipeline bounds the transient by worker count. The encoded section stays, since the cap keeps it whole until streaming.
- **Copies to count:** for a full lifetime count (`development_guide.md` §1.4), count the section, the PRL pack copy and the cache payload. Pack's decode of id 54 is not traced.

## Modes and flags

- **Two bake modes** (`BakeMode`):
  - `--release`: bypasses the cache, forces high fidelity, rejects `--bake-fidelity`, and logs the exact ship path.
  - Interactive: the default.
- **Recipes:** `postretro dist` bakes every recipe with `--release`. `TOOL_OWNED_ARGS` bars `-o`, `--release`, `--bake-fidelity`, `--tui`, `--no-tui`, `--baked-root` and `--cache-dir`.
- **Project file:** prl-build reads no project file. Game build scripts call it with their own flags (`docs/external-projects.md`).
- **TUI:** choice rows toggle two values (`ConfigField::BakeFidelity`). The three-value tile choice needs a cycling arm.
- **Help sync:** `help_lists_every_flag_the_parser_accepts` scans flag literals in `parse_args_from` against the help text.
- **Fidelity exactness:** fidelity is exact within its mode, except that a low build reads cached high entries first. Reach joins `low` and follows that rule: a `low` build reads a probe's cached full-reach entry first, so its bytes are a function of its inputs plus the `high` entries cached.

## Reach

- **Default:** without the flag, a probe sees twice its box corner, the projection box's farthest corner from its capture point (owner, 2026-12-07). It scales with room size: arenas see farther, closets less. The flag takes metres, so the default and the flag use different units.
- **Floor:** with the flag, reach never falls below the box corner, so a probe's own room stays whole. Only views through openings beyond the box clip.
- **Prior art:** Godot 4.0's ReflectionProbe keeps its capture distance at least the probe's extents, the same floor rule (`ip-check.md` §Prior art).
- **Rejected defaults:** a fixed 32 m or 64 m needs a walk to tune and ignores room scale. The box alone shows nothing through any doorway.

## Fixtures

| Map | Brushes | Lights | Fluid volumes | Notes |
|---|---|---|---|---|
| `stress-warren-mini` | 270 | 76 | 0 | hand-placed squads; regenerating drops them |
| `stress-warren-lit` | 1134 | 157 | 0 | 157 rooms |
| `stress-env-volumes` | 2608 | 1281 | 574 | long bake; owner declined it as the scale fixture |

- **Glossy materials:** a material is glossy when its `.prm` specular slot has some texel with `_s` above 0 and smoothness at or above the floor (`glossy_opt_in.rs`). `_p` is mandatory. Neither warren map's concrete textures have a `_p` sibling.
- **Glossy textures:** reflecting ones live in `content/dev/textures/test/` (for example `metal_polished`, `concrete_carved_gloss`, `glass_gloss_tiles`).
- **Placement:** one glossy probe per (facing, plane height, matching fitted box) group. Roughly six per room with floor, wall and ceiling glossy. That puts the mini at a few hundred probes and the lit warren at 1000–2000 (unverified). The census line each glossy build prints gives the real count.
- **Tests pinning these maps:**
  - `compiler_cli_contract.rs`, `default_budget_fit.rs`, `oversize_lightmap_maps.rs` and `warm_equals_cold_heavy.rs` pin stress-warren variants.
  - `warm-build-fixed-costs/measure.sh` hard-codes edit indices on other maps.
  - Swapping texture names in place moves no index.

## Pin table

Orderings the Acceptance rows pin. "Equals cold" is defined in `index.md` Decisions, Per-probe cache entries.

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| PR1 | Light and brush edit in one build | Probe A reached only by the light change, B only by the brush, C by both; one build over a warm cache, records on | Equals cold. A re-shades, no primary ray traced. B re-traces only primary rays crossing the brush and re-shades if a hit face's shading changed. C re-traces crossing rays, then re-shades whole. Records written afterwards describe post-edit rays |
| PR2 | Edit touching every probe | A brush edit past the dense-change cutoff; separately, a light edit that invalidates every probe through its summary | Equals cold. The brush edit takes the cold path and leaves whole entries and records. The light edit re-shades every probe with records, traces no primary ray, and never takes the cold path |
| PR3 | Records priced on, off, on | Build 1 prices a probe's records on; build 2 shrinks `--cache-max-size` so they price off, with a light edit; build 3 restores the budget with a second light edit; build 4 with a third | Equals cold each time. Build 2 re-captures whole and writes no records. Build 3 re-captures whole and writes records. Build 4 re-shades |
| PR4 | Partial loss of one probe's set | After a warm build, evict only the entry, then only the records, then only the summary; each followed by a no-op build and by a light edit | Equals cold each time. A missing part costs locality, never bytes. No torn set yields a hit |
| PR5 | Stale record | A brush edit deletes the triangle a record names, then a light edit | The ray re-traces. Equals cold |
| PR6 | Low then high with records | `low` build at reach R; `high` build; light edit at `high` | `high` misses every clipped entry and re-shades only from records written at full reach. Equals cold `high` |
| PR7 | High then low, partly edited | `high` build; one brush edit near probe P; `low` build | Unedited probes serve their `high` entry, unmarked. P captures clipped and is marked approximate. Bytes are a function of inputs plus cached `high` entries; with none cached, equal cold `low` |
| PR8 | Reach grows with records | Reach 40, reach 60, then a light edit | Probes whose effective reach moved miss. No clipped-miss record from reach 40 is read at 60. Equals cold at 60 |
| PR9 | Edit past reach on a shadow segment | At `low`, a changed triangle beyond a probe's reach on a segment from an in-reach hit to a selected light | With records, the probe re-shades and traces no primary ray; without, it re-captures whole. Equals cold. An edit on no primary, shadow or box-fit segment leaves every entry hit |
| PR10 | Edit past reach on a box-fit ray | At `low`, an edit beyond reach on a placement box-fit ray, changing the box | Placement changes; the probe re-captures with its reach floor at the new farthest corner. Equals cold |
| PR11 | Tile size changed and changed back | 128, 256, 128, then a light edit at 128 | The 128 entries hit unless evicted. No record from another size is read. Equals cold at each size |
| PR12 | Mip count flips both ways | Water-only build; add one world-face probe; remove it; a no-op build after each | Flip up re-shades probes with records, tracing no primary ray, and re-captures the rest. Flip down serves cached chains truncated to mip 0. Each no-op build after does no probe work. Equals cold |
| PR13 | Global indices shift | Add an entity or light before every probe in the file; add an animated light no hit reaches | Every entry hits. Source-entity fields and share-table indices equal cold. Under a lowered cap, an edit that changes which probe the cap keeps captures only the newly kept one |
| PR14 | Re-save | Reverse brush and side order | Every entry hits and each probe's tiles equal the first build's. Section order follows placement order, so section 54 may permute; it equals a cold build of the re-saved map |
| PR15 | Capture point moves | An edit moves a probe's capture point, then a light edit | The entry misses; no record from the old point is reused. Equals cold |
| PR16 | Reach edges | Reach 0 at `low`; reach below every box's farthest corner; reach past the level diagonal | Each equals full reach wherever no ray clips. Reach 0 at `low` keys as full reach, shares `high` entries, and marks nothing approximate |
| PR17 | Release beside a warm cache | `--release` after interactive builds with clipped entries and records | Zero probe entry or record reads and writes; equals a `--no-cache` release |
| PR18 | Workers over a partial warm cache | Some probes hit, some captured, at `--jobs 1` and `--jobs 4` | Equal across worker counts and to cold. Progress cached plus fresh equals the total |
| PR19 | Stopped mid-stage | Cancel through the bake control after some probes finish, then rebuild | Each finished probe's entry, summary and records are whole or absent. The next build equals cold |
| PR20 | Probes with equal placement | Two reflection volumes giving the same placement and point | Equals cold at `--jobs 4`. Whether they share an entry is not asserted |
| PR21 | Probe budget beside SH | Scale fixture at 256² with the probe budget full | SH records' verdict is unchanged by probe entries; within the probe budget, records evict before entries and summaries |
| PR22 | Edit at the reach boundary | A changed triangle within the padding of a probe's reach | Bytes equal cold; the cache outcome is not asserted |
| PR23 | Reach through fidelity toggles | TUI: set reach 40, switch to `high` or Production, switch back to `low` | No reach argument at `high` or Production; at `low` the emitted value equals the row's |
