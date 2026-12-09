# reflection-probe-streaming — research

Derivations behind the brief's decisions. First read at 949a79411; glossy findings at e33d3c44c; re-anchored at 67047c20a (2026-12-03), §Re-anchor; re-anchored on the bake optimisation branch at 374829657 and main at f3fccfc6f (2026-12-09), §Re-anchor after bake optimisation.

## Why stream
Today a water probe is a 128² BC6H colour tile (16 KiB) plus an R16F distance tile (32 KiB). At the 256 cap the arrays cost 12 MiB, the table 61 456 B and the sums 24 576 B, plus 4 B of probe index per vertex (`resource_management.md` §5.3); the stress map fills the cap. On bytes alone streaming is not worth it, which is why `reflection-probes` ruled it out. Two other limits are what actually bind:

| Limit | Where | Effect today |
|---|---|---|
| Portable array layers (256) | `PORTABLE_MAX_TEXTURE_ARRAY_LAYERS`, one array, layer = probe | Level probe count ≤ 256 |
| One uniform binding (64 KiB) | `FLUID_PROBE_TABLE_BYTES` = 16 + N × 240 B, indexed by level probe id; the sums, N × 96 B, read as a uniform by fragments | Level probe count ≤ ~272 even with more layers |

`stress-env-volumes.map` keeps 256 probes and drops 460 derived past the cap (plus 262 inside-another-fluid drops, which are correct and stay). Lifting both limits means indexing the array and the table by something bounded that is not the level probe id. That is a pool slot, and once state is slot-indexed, what fills the slots is a residency policy. Streaming is that policy.

The bytes argument changes with format growth, which only adds to the record. The distance tile tripled it; on glossy levels the colour chain to 4² adds a third to colour, about 55 KB per probe; a 256² tile quadruples that, about 218 KB (§Findings from glossy-world-reflections). Whole-resident, those multiply against a level probe count that is no longer capped. At 2 000 probes and 55 KB, that is ≈104 MiB resident for the whole level, ≈416 MiB at 256², against the Low tier's 256 MiB for lightmap-shaped data (`large-map-spatial-residency.md`, owner 2026-09-28). The pools hold a footprint set by the level's worst camera cell, never its probe count.

## Budget
Superseded at authored tile sizes by §Budget by tile size; the figures below are 128² against the old 256-probe pool.

- Pool: slots × record bytes. One array pair (colour, distance) at the portable limit, one layer per unit: 256 slots, 12 MiB, or 13.3 MiB with the colour chain. The distance tile sits in its own array at the probe's layer, so it costs bytes, not slots. A unit taking more than one layer halves the slots, or takes a second array if the per-cell fit drops too much (decided then, with figures).
- Slot table: 16 + 256 × 240 = 61 456 B, unchanged, still one uniform. Per-slot rows upload with tiles: 240 B per install. The sums (24 576 B) are laid out at the cap as the table is, so they slot-index with it.
- Per-probe map: 4 B per level probe (slot + resident flag), vertex-stage only. A storage buffer is unbounded; a vertex-only uniform would cap the level at 16 384 probes. Fluid vertex storage is 5 of 8 (`fluid_pipeline_vertex_storage_and_sampled_textures_stay_within_limits`); fragment storage is 8 of 8.
- CPU: records 348 B + relation per probe; tiles are not retained in stream mode (today `LevelWorld.reflection_probes` keeps them all).
- Drain: one install is 49 KB, or 55 KB with the colour chain, plus the 240 B row; the in-play drain budget is 8 MiB, so probes never contend meaningfully with SH or lightmap installs. The drain rank still orders them, so a mandatory probe is never queued behind optional SH.
- Compile: superseded by bake optimisation's figures (§Re-anchor after bake optimisation, Compile cost). The relation bake is a face-bounds against cell-bounds pass.

Per-device sizing is unnecessary at 128² (see §Re-anchor after bake optimisation for authored sizes): the pool is a fixed 12–13.3 MiB, under the noise floor of any tier. It still counts against the tier when the tier planner lands. It is whole-resident from that planner's point of view, because it never grows and cannot usefully yield.

## Findings from glossy-world-reflections (landed 2026-11-25)
Sources: `../../done/glossy-world-reflections/plan.md` (Block, Corrections, Follow-ups for later briefs, Review panel, Tasks 3, 4, 7, 12); `resource_management.md` §5.3–5.4; `measurements/fluid-base-pass-cost/results-glossy-task12-m8.md`; `measurements/probe-capture-cost/README.md` on branch `scratch/probe-capture-cost`.

- **Ownership.** Probe records (arrays, table, sums) are level-owned, on the level's resource set; fluid and the glossy overlay borrow them. The sums dispatch ahead of forward for any probe-term draw, fluid or overlay.
- **Format.** Id 54 v3: six lobes (−Y last; water blends five), a colour mip count and a world binding list (Task 3). The colour mip count is section-wide: one world-face binding makes every probe carry the chain to 4², water's included, though water reads mip 0 alone (Corrections, Task 7). On mixed maps that is a third more colour bytes per water probe (21 840 B against 16 384 B) plus its prefilter time. A per-probe or per-class mip count would recover it; a format question for whoever owns probe size.
- **Per-probe bytes.** Colour chain + distance: about 55 KB at 128², about 218 KB at 256² (Follow-ups, `results-glossy-t256-experiment.md`; the experiment's id 54 grew 4.0×).
- **Slot demand.** World-face probes need far more slots than water's. The census estimates up to about 2229 on production-scale maps (Block). On the private project's largest map with the flag, the 256 cap filled and 1908 glossy probes dropped (M8).
- **Bake cost per probe.** Probe-capture-cost (dev profile, `-j 6`, at `27c25a13d`, before the prefilter hemisphere mask `68f601db9`): capture, 63 504 primary rays at 128², takes 19–52 ms per probe at 6 workers; the colour prefilter 72–85 ms of worker time per glossy probe. Re-shading recorded hits takes 46–67 % of capture, so tracing is the rest. M8, release, on the private project's largest map: the probe stage went 1.54 → 14.27 s with the flag and the cap filled, about 50 ms more per slot.
- **Wasted back-hemisphere rays (likely).** Glossy probes miss about half their capture rays (48–50 %), likely those passing through their own see-through reflector plane into solid; a miss is not shaded but still traverses the BVH. Since `68f601db9` the prefilter weights only the probe's facing hemisphere (`resource_management.md` §5.4 Colour mips), and runtime searches, taps and lookups turn about the face's axis (`rendering_pipeline.md` §7.3a Binding and hemisphere), so for glossy-only probes those rays are likely wasted. Unverified: mip 0 still stores them, the tile border's wrapped texels and bilinear taps at the horizon may read them, and water's lookup can sit a hair below the horizon (Corrections), which matters for probes binding water and glossy faces.
- **Cap cost.** Raising the cap multiplies these per-probe costs. The per-stage capture-size follow-up (64² draft, 128² default, 256² final, the size in the stage key) and the compiler cost cuts the review panel deferred (per-ray clone and union, the quadratic plane scan, per-probe prefilter setup) go to the owner's baker-hardening brief, after `local-edit-warm-builds`.
- **Gate.** Glossy placement stays behind `prl-build --glossy-reflections` until this brief, and its prerequisites, land (Block resolution; `resource_management.md` §5.4 Gate).

## Rivals
- **Whole-resident, several tiles per layer.** Pack 2×2 or 4×4 tiles per 256² or 512² layer and replace the uniform table with a texture or a bigger binding. That lifts the cap with no residency machinery and was proportionate at the record size when drafted (≈4–31 MiB up to 2 000 probes); with the distance tile and colour chain it is ≈104 MiB at 2 000. But VRAM grows with probe count times record size, and the fluid fragment stage has no free storage binding for a bigger table. The streamed pool cannot usefully yield either, so what separates the two is bounded versus growing VRAM, not reclaimable memory. Rejected by the owner on that growth, reaffirmed 2026-12-03: streaming is the runtime half of raising the count. Packing *inside* the streamed pool, a world-face slot class at a smaller tile, is chosen in the brief's Decisions (owner, 2026-12-03).
- **Fewer world-face probes.** Placement could group glossy faces more coarsely, one box-projected probe per room rather than one per facing, plane height and fitted box. It cannot replace streaming, but it is the first lever if the world-face census overfills its pool (brief, Capacity checkpoint).
- **Cross-entity grouping.** Suspected of inflating the stress map's count; it does not. Every generated fluid draws its own top height, so merging across entities at one height saves at most a few percent; merging across heights per room would fit the old cap, at a parallax cost on higher planes (`reflection-probe-seams` `research.md` §Grouping evidence). Not a substitute for streaming; real stress content will still outgrow one array.
- **All-resident below the pool.** Streaming only levels over the pool would spare ordinary maps reads, settle waits and fades. Rejected by the owner: every streamed map runs the full path, eviction included, so it stays exercised (`development_guide.md` §1.3).
- **Pool sized by device tier.** Needs the tier planner, which is unbuilt; its Auto heuristic is open (wgpu 29 has no portable VRAM query). Waiting on it buys nothing at 128²; at 512² the pools' bytes are the author's ship choice until the planner lands (§Budget by tile size).
- **Pool growth like SH and lightmaps.** Those pools grow past their caps for mandatory demand, up to the device layer limit. Here the per-cell fit guarantees mandatory demand fits, so growth would only serve a broken compile guarantee. A refusal-as-miss plus one log line covers that case.

## Fit set
The runtime's mandatory set is visible ∪ lead ≤ L ∪ pinned cells, where L is runtime-tunable (default `DEFAULT_LEAD_METRES` 16; the dev slider reaches the id-51 bake's `MAX_LEAD_METERS` 32). Id 51 holds, per camera cell, every cell within portal-path lead ≤ 32 m plus each such cell's sampled visible set dilated one hop, the camera cell's own visible set included (lead 0). Checking the fit over a camera cell's whole id-51 list, at the section's maximum lead, covers every L the runtime can use and id 51's sampled visible set. Id 51 is a lower bound of what a cell sees (`rendering_pipeline.md` §2), so a visible probe outside it is possible on valid content: it misses and fades in (S8). It is conservative: an open stress layout may drop more than a default-L check would. The brief keeps the sound choice and asks for the stress-map figures before the build passes the compiler slice.

The per-cell drop loop: while any camera cell's fit set exceeds its class's ceiling, drop the smallest-bound-area derived probe among the probes in over-full cells' sets (ties: fluid entity order, then face order), then recompute the affected cells. A cell still over with only authored probes refuses. It is deterministic because ordering is total and independent of `--jobs`. It runs after every other drop (`reflection-probes` Decisions §Drops and cap), replacing the level-wide cap step.

Face-to-cell relation: the fluid collector draws whole volumes when a volume's surface AABB touches a visible cell (`FluidSurfaceRenderCollector::collect`). Demand keyed per face rather than per volume is tighter. A canal through ten rooms then demands only the probes of the rooms in reach, and the faces in unreached cells are not seen, because the visibility contract makes the visible set a superset of what is seen (`rendering_pipeline.md` §2). A face whose cell is outside demand but drawn through its volume takes the miss policy: no reflection on a face the camera cannot see.

## Miss policy
On interior maps a miss should be rare: the per-cell fit plus settle means a miss needs travel outside the lead in one step (teleport, spawn, level script), a read slower than walking a lead's worth of distance, or a settle timeout. Three options were weighed:
- **Unbound look plus fade (chosen).** It reuses the existing "bound to no probe" path, which is pixel-pinned by the reflection-probes acceptance rows, and needs one per-slot install time and a scene clock in the shader. The landed SSR layers (fluid and glossy floor) and planar's probe fill share the probe gate (`fluid_reflection_gate` returns false on the no-probe sentinel; the overlay returns early on it), so a non-resident probe already reads as unbound across the stack. The fade must therefore scale the whole stack, not the probe term alone, or SSR and planar pop on install.
- **Hard pop.** Visible on big water at grazing angles, which is where Fresnel makes the reflection strongest.
- **SH in the reflected direction.** Blurry, can itself miss (SH streams), and adds the SH read the reflection-probes light-share design removed (`reflection-probes` `research.md` §Light share). It remains a candidate fill for faces whose probes are *dropped*, keyed by binding (`reflection-probes` `index.md` §Path); that is separate work.

Fade and light share are independent: the ratio multiplies the capture, and the fade multiplies the reflection weight F. A light switched during a fade shows at once.

## Lifecycle
```
install:   records + bindings + relation decoded (no tiles)
           pool, slot table, per-probe map (all non-resident), index buffer created
settling:  demand from presented pose → mandatory + drawn probes read (settling budget)
           → tiles + row uploaded to free slot, map entry set in that submission
           chokepoint: all mandatory + drawn resident → reveal (probes at full weight)
play:      camera cell / L change → demand recomputed
           departed probe: hysteresis → map entry cleared → slot freed
           arriving probe: read → drain admit → upload tiles + row → map entry set → fade from 0
unload:    pool, table, map, index buffer released; issuer route dropped with the level
```

## Pin table
| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| S1 | Slot reuse in one drain | Probe A's map entry cleared; B's tiles and row uploaded to A's old slot; B's entry set | No frame reads A's entry → B's data or B's entry → A's data |
| S2 | Install and evict one probe in one drain | Probe enters and leaves demand before its drain | Probe non-resident, slot free, no map entry set |
| S3 | Reinstall mid-fade | Probe installed at frame N, evicted at N+k before full weight, reinstalled at N+m | Weight restarts at 0 at N+m |
| S4 | Reveal frame | Probes installed during settling; reveal at frame R | Weight 1 at R, no fade |
| S5 | Teleport | Camera jumps to a cell with no resident probes | Faces render unbound; probes install within the drain budget and fade in; never a previous probe's tile |
| S6 | Light switch during fade | Light off at frame N while probe fades | Reflection darkens by the light's share at N; fade continues independently |
| S7 | Pre-relation section | Level built before this brief (version 3) | Load refused, naming a rebuild; no pool, table or tile is created |
| S8 | Runtime overflow | Mandatory probes exceed slots (a visible cell id 51's sampling missed, or a hand-built section) | Excess refused as misses, one log line, no crash, no eviction of a mandatory probe |
| S9 | Level change mid-read | A probe read in flight when the level unloads | Delivery dropped; no write into level B's pool |
| S10 | Drawn past the reflection distance | The settle pose draws a glossy face whose probe's bound faces all lie past the reflection distance of the camera cell | The probe is not in the settle set; reveal does not wait for it; it is never read |
| S11 | Mixed probe, one slot resident | A probe binding water and glossy faces: its water slot installs at frame N; its world slot is refused, deferred, or undemanded because its glossy faces lie past the reflection distance, then installs at frame M > N | Water faces reflect from N, fading from N; glossy faces render unbound until M, then fade from M; the install at M leaves the water faces' weight unchanged; a full world pool never delays a water install, nor the reverse |
| S12 | Cell crossing into new reflection reach | Camera moves from cell A into cell B; world probe P lies past the distance from A's bounds and within it from B's | P is mandatory demand from the first frame the camera cell is B; no fragment at non-zero distance weight has its probe outside that frame's demand; if P is not resident when its weight turns non-zero, its faces take the miss policy and fade in, never pop |
| S13 | Teleport into a full pool | Pool full with cell A's probes; camera jumps to cell B whose mandatory set needs more slots than are free | A's departed probes yield slots to B's mandatory installs in the next drain, band first, then hysteresis; no mandatory install waits on a hysteresis timer |
| S14 | Install on the reveal frame | Release decided at R-1; probe Q installs in frame R's drain (band, or a timed-out reveal's unsettled probe) | Q draws at weight 0 at R and fades in; every probe installed on a settling frame draws at weight 1 at R |
| S15 | Pool holds every probe | Stream mode; the level's probe count per class is within bound plus margin; a probe leaves demand | It evicts after hysteresis, unlike SH's whole-map exemption; a return reads, installs and fades from 0 |
| S16 | Pinned room | A level pins a cluster whose cells bind probes; the camera stands in the cell whose fit set sets the bound | The pinned water probes, and pinned world-face probes within the reflection distance of each camera cell (S19), count in every camera cell's fit set and in the bound; mandatory demand never passes bound plus margin; no refusal |
| S17 | Settle past the pool | The settle pose draws more probes of one class than its pool holds | Every probe that fits is resident; the refused excess counts as settled and reveals with the miss policy; no mandatory probe is evicted for a drawn one; one log line |
| S18 | Pool contention at settle and in play | At the settle pose, or in play, the drawn or visible probes outside the camera cell's fit set, together with the fit set's lead and pinned probes, pass a class's pool | The camera cell's mandatory fit-set probes take slots first, then other drawn or visible probes, then the band, which is trimmed before anything is refused; only probes outside the fit set are refused; a lead or pinned probe is never refused, so settle never waits out the timeout on one; the refused set is the same on every run at that pose, whatever order reads land in |
| S19 | Pinned past the reflection distance | A pinned cell holds a world-face probe whose bound faces all lie past the reflection distance of camera cell C | The probe is not in C's world fit set and does not raise the bound through C; from C it is never demanded; its faces draw at weight 0 there, resident or not |
| S20 | Camera within one cell | The camera moves inside one cell, never crossing its bounds; a probe leaves demand while the camera stays put, and another install needs a slot while several are free | Demand, rank and eviction order are identical at every camera point; the departed probe's hysteresis starts when it left demand; the install's slot is chosen from the free slots alone, never by the probe's or camera's position |

## Re-anchor (2026-12-03)
Read at 67047c20a, after glossy-world-reflections (11-25) and local-edit-warm-builds (12-01) landed. Changes from the 11-25 draft:

- **Seams retired** (owner, 2026-11-22). Nearby-probe demand, blend and the seams fit-set term are gone. No probe fills another's miss.
- **Three readers.** Fluid group 4 (arrays, table, sums), the glossy overlay's group 2 (the same, all fragment, no storage bindings) and the fluid reflection pass, which reads the table through its own group alone. Glossy placement stays gated behind `--glossy-reflections` until this lands (`resource_management.md` §5.4 Gate).
- **Class ranking.** `placement_cap.rs`: probes binding water keep slots first; derived water keeps largest bound area; world-only probes, authored or derived, share the rest by the same rule; only authored water past the cap refuses. The per-cell fit applies this per cell.
- **Sums.** The pass dispatches installed probes only, every frame a probe term draws; the no-amortisation fence (WO claim 14) holds per resident slot.
- **Byte meter.** `ReflectionProbeResidencyReport` exists and the capture report reads it; the load line and the Performance tab do not. The 11-25 "capture report gap" is closed.
- **Lightmap mode precedent.** Lightmap all-resident does not warn and stream: the compiler refuses a non-streamable level whose all-resident pool passes the device floor. The probe rule (warn, stream) is this brief's own: `all-resident` streams only past a class's ceiling.
- **Drain.** Byte budgets unchanged (8 MiB play, 32 MiB settling). `streaming-drain-time-budget` (draft) would charge per-resource µs; probes would need coefficients.
- **Cells.** `occluder-tier-locality` (landed 2026-12-03, #721) regrouped runtime cells and so every id-51 list. Fit-set figures from before it are stale.

### Fit-set risk
The fit set is a camera cell's whole id-51 list at maximum lead, which includes each listed cell's sampled visible set. On open content that is most of the map. Mean cells per camera cell at lead 0 / 16 after `occluder-tier-locality` (its plan, M8):

| Map | Interior cells | Lead 0 / lead 16 set |
|---|---|---|
| first-game showcase | 1 708 | ≈307 / ≈323 |
| kit_gallery_low (vista) | 363 | ≈354 / ≈354 |
| kit_gallery_mid | 611 | ≈498 / ≈498 |

On a vista map nearly every cell is in every camera cell's set, so the per-cell fit degenerates to the level cap. On the showcase, about a fifth of the map is in each set; a map with the census's larger estimates (1 745 and 2 229 probes) spread evenly would put about 350–450 in each set, past 256. Unmeasured: probes are not spread evenly, and these cell figures predate the relation. The census is the first slice for that reason.

### Third resource
`StreamResource` (`COUNT` = 2), `ReadRoutes` and the shared drain index by resource. Named two-resource seams: `LevelReadIssuer::spawn` (named routes, summed queue capacities), `SettleReport`, `SettleSetSize`, `DrainAdmission`, `prepare_drains` (explicit SH then lightmap), `DrainRank` constructors and the fixed SH-first tie-break, `StreamingRetirement`, and the settle timeout message. Tests build `SettleReport { sh, lightmap }` literally (settle, settling, lifecycle and seam fixtures). One decode pool and one issuer thread serve every resource; teardown order is fixed (SH workers, lightmap session, issuer last).

### Limits the pools accept
- **Probe size costs bytes, not slots.** Ceilings and bounds are equal at every authored size (owner, 2026-12-09), so a larger tile grows pool bytes with its area (§Budget by tile size) and never changes which probes a level keeps.
- **Variable-size payloads.** Per-probe extras of varying size, such as glow delta tiles (`drafts/dynamic-reflection-layer`) or two-pose mover captures (`drafts/mover-aware-reflection-captures.md`), would need their own allocator; one probe, one fixed unit holds only while records are fixed-size.
- **Drops are level-wide.** A probe dropped by one over-full cell is gone from the whole level.
- **The sums pass.** It measures under 0.04 ms today (`rendering_pipeline.md` §7.3a). Streaming bounding it is the owner's ruling for counts an order of magnitude larger, not a measured hot path now.
- **Water on open maps.** Water's ceiling is at least the old level cap and at most the 256-layer limit, so 256, and it has no reflection distance, so on vista maps its per-cell fit falls back to the level cap. The only evidence of water pressure is the generated stress map.

## Re-anchor after bake optimisation (2026-12-09)
Compiler facts read on `reflection-probe-bake-optimisation` at 374829657, which lands before this brief builds (owner, 2026-12-09). Runtime facts read on main at f3fccfc6f.

### What the optimisation changed
- **Authored tile size.** `ProbeTile::AUTHORED` is 128, 256 and 512, default 128; `--reflection-probe-tile` refuses 1024, though the decoder's `MAX_TILE_DIMENSION` accepts it. The distance tile shares colour mip 0's edge and border, R16F. The runtime already reads the edge from the header.
- **Per-probe cache.** Each probe's entry holds its whole encoded chain at its mip count, its distance tile and its share rows, keyed on placement output and stable-identity content (`IdentityScene::ray_key`, `DerivedScene::derive`). No key folds a placement index, layer, the cap or the probe count; the cap folds only into `placement_key`. So the per-cell fit, which replaces the cap inside `place_probes`, keys there, and changing it captures only probes newly kept (bake optimisation PR13 already proves this for a lowered cap).
- **Mip count at serve.** `colour_mip_count` is section-wide and checked at serve, not keyed; `ProbeCache::serve_entry` truncates a full chain to one mip. A per-class count serves the same way: water-only probes keep mip 0, so they need no prefilter even on glossy levels.
- **Stage order.** The probe stage runs after `run_cell_residency_set`, so id 51 and the runtime cells are at hand for the fit. No probe code reads runtime cells today.
- **Capture reach retired** (owner, 2026-12-09). The distance-0 sky caveat the optimisation brief passed to this one is gone with it.
- **Scale fixtures.** `stress-warren-mini-glossy` places 532 probes uncapped, 275 dropped at the cap (task 2); `stress-warren-lit-glossy` is unbuilt. `section_tap` takes the in-memory section before pack, past the 256 refusal in `from_bytes`.

### Budget by tile size
BC6H is one byte per texel; R16F two. Per slot, borders included, colour chain about 4⁄3 of its top mip:

| Authored edge | Water slot (mip 0 + distance) | World slot (edge ÷ 2, chain + distance) | Water pool at 256 | World pool at 1024 |
|---|---|---|---|---|
| 128 | 48 KiB | ≈14 KiB | 12 MiB | ≈14 MiB |
| 256 | 192 KiB | ≈54 KiB | 48 MiB | ≈54 MiB |
| 512 | 768 KiB | ≈218 KiB | 192 MiB | ≈218 MiB |

The columns at 256 and 1024 are the layer limits, not allocations. Each class's ceiling (owner, 2026-12-09) comes from the census and decides which probes a level keeps; each level allocates its compiled bound, its worst camera cell's fit set, plus a margin, as SH and lightmap pools do (owner, 2026-12-09), likely far below the ceiling on interior maps. Memory per level scales with tile area at that bound; the owner's aim is the least that keeps the world right where the player is, so two levels fit (E25 U3). A 1024 water slot is 3 MiB; a bound of 128 water slots would take 384 MiB, which is why the menu stays at 512.

### Mixed probes
An authored `reflection_volume` covering water and a glossy floor makes one up-facing probe binding both (`resource_management.md` §5.4 Authored probes); derived water and derived glossy probes never share. Water reads mip 0 only and glossy faces read from the minimum-blur mip down, so the two classes need disjoint tiles. A slot in each pool (owner, 2026-12-09) keeps every reader on one pool: fluid group 4 and the fluid reflection pass bind the water pool, the overlay the world pool. The probe installs twice and counts in both fit sets; it ranks as water, as `placement_cap.rs` ranks it today.

### Two resident levels
E25 U3 holds the active level and a prefetched one; its pre-commit settle already reads the next map's probe settle set (E25 index, U3 Pre-commit settle), and probes stream before U3 because whole-resident arrays are too large for two levels (owner, 2026-12-05). Who owns the pools:
- **Per load (chosen).** E25 D1 keys renderer resources per load and releases only its own level's at unload; its invariant I2 names a pre-commit settle writing into shared pools as a way to mix two levels' data. Peak probe memory during a seam is two pools.
- **Shared (owner's lean, if feasible and worth it).** One pool pair, slots tagged by load. It saves one pool's bytes during the overlap. Against it: the compile-time fit sees one map, so the active cell's fit set plus the next map's settle set has no build-time guarantee; the two maps' authored tile sizes can differ, and a pool's arrays have one edge; eviction then ranks across levels, which no controller does today. A shared pool needs a cross-map budget rule first; the owner may take that, for every streamed family, as its own brief. Per-load pools behind a level-owned type keep that door open.

### Compile cost
Bake optimisation's AC 35 on `stress-warren-mini-glossy` (256 probes, dev, `-j 6`): probe stage cold 15.8 s at 128² and 235 s at 512²; no-op 1.3–1.4 s; a one-light warm edit about 11 s at 128² and 180 s at 512². Capture and prefilter scale per probe, so the uncapped 532 roughly double the cold figures. The SH bake still dominates warm edit builds.
