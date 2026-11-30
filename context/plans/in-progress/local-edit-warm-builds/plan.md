# local-edit-warm-builds — plan of record

mode: resumable
status: approved
read at: 3ccd7dc43

## Corrections
Source re-read at 3ccd7dc43 for every symbol the Decisions and Path cite. No Decision premise is false. Clarifications that keep the Decisions' meaning:

- **Chart seed.** `chart_raster::chart_texel_seed` (`chart_raster.rs:149`) folds the chart's world-space frame and its chart-grid texel, never placement or face index. "Chart-local" means exactly that, so the lightmap diff re-derives segments from it unchanged. A `_lightmap_scale` edit changes the frame, so RW-6 re-traces that brush's charts by construction.
- **Block order.** `pack_cell_blocks_within` (`lightmap_bake/block_layout.rs:202`) packs cells in parallel, each on its own. A single `pack_groups_into_layers` call then places the blocks in block-id order, which is cell-sort order (cluster-major), with each block a one-member group. Research said "cluster order"; it amounts to the same thing. The delegated packing-anchor question is measured against this.
- **Closest-hit loops.** Beyond `sh_bake/trace.rs::closest_hit` (visit-order ties), the loops a warm build may reuse are:
  - `mover_probe_channel/posed_solid.rs:183::nearest_hit`: tie rule not yet read. It feeds the mover pose memos, which go per-entry, so it falls under the locality rule. I will read it in Task 2 and move its ties to stable identity if needed.
  - `capture_bounds::nearest_held` (`min_by`, iterator-order ties) and `SceneTracer::nearest` (triangle-index ties): both in the exempt reflection-probe stage. They stay as they are.
- **Reflection-probe key.** `stage_key.rs::cache_key` also folds ids 52, 60, 18 and 23, the animation descriptors and the exclusion constants, beyond research's list. Commits b3bd04f94 and e4c871231 changed only how the lookup is wired (the key is computed only when a cache exists), not what it folds. The stage stays one entry (owner).
- **Placement memo inputs.** `place_probes` (`reflection_probes/placement.rs:279`) reads:
  - geometry and BVH primitives;
  - id 52;
  - authored `reflection_volumes`;
  - glossy `world_faces` (geometry, texture keys, `.prm`, the gate);
  - the BSP tree and exterior leaves;
  - the cap.

  It reads no lighting section, so a placement memo on those inputs hits on a light-only edit. It must replay the warnings `authored.rs`, `derived.rs`, `front_side.rs` and `placement_cap.rs` emit. The capture-visibility "sees X%" warning runs after capture and is not placement's.
- **Undeclared mover handles.** Research named only the mover direct half. In fact three handles are never declared and publish no total: `mover_light_stage.rs:83` (static rows), `mover_light_stage.rs:233` (animated rows) and `mover_probe_stage.rs:120`. The "every stage publishes a total" row covers all three.
- **"Payload cap" after id 34** is the `--sh-delta-max-size` post-drop cap on ids 27, 41 and 45. Id 34 has no separate cap. The drop policy is `apply_exact_zero_drop_policy` (`delta_sections.rs:99`).
- **Whole-world keys.**
  - `direct_cache_key` (id 35) and both billboard scatter keys fold `geometry_content_hash`.
  - `weight_map_cache_key` folds the raw postcard bytes of `GeometryResult`.
  - The SH patch-layer `layer_geometry_digest` hashes every vertex and the whole index buffer.

  This matches the brief's "whole-world keys" reading.
- **Warm-equals-cold comparison.** BC6H is deterministic for the same input, so a whole-PRL `cmp` proves pre-encode equality. Where a PRL differs, the test falls back to pre-encode chart dumps, which locate the difference. `--dump-chart-*` requires `--no-cache` today, so Task 1 adds a test-only pre-encode capture for warm builds. It writes nothing and changes no output byte.

- **BSP splitter ties** (measured in Task 1) → `select_splitter` breaks score ties by brush and side order (strict `<`). On a sealed 8-brush room, rotating plane points kept 38/38 face ids and reversing brush order kept 38/38. Reversing each brush's side order kept 9/38, because the splits moved. L6 reads "moving no BSP split", so this stays outside it; L6 tests isolate identity from the BSP. A stable splitter is the brief's follow-up and is now measured.
- **Chart frame read vertex 0** (`lightmap_bake/charts.rs`): origin, u-axis and the `_lightmap_scale` region test came from the parser's first corner. Canonical order now fixes them, and that is the main one-time lightmap byte move.
- **Doc lines to restate at landing:** `build_pipeline.md` §Ray traversal "Tie order" and §Build Cache SH base (the volume key folds whole face ids, not cell ids; the layer digest folds geometry ids).
  - From Task 2: §Ray traversal Answer contract (line ~715) drops "Decided, not yet built". It names the SH and posed tracers, and says "meet the segment" means the traversal's own padded-box query with prune slack. The posed inside-brush rule is the stated exception. Step 12 *Posed occluder* gains canonical fans and stable-id ties.
  - From Task 4: §Build Cache Local-edit locality heading; *Ray-record footprint*, *Record eviction*, Budget observability, the `--cache-max-size` row, Entry format (`ray-records/chunks|refs`, `baselines/`), Eviction (two-phase; "except its ray records"), Records (`evicted-chunks`), §Progress reporting Build Summary ("Build cache:" block).
  - From Task 3: *Stable identity* states the lattice (g+½, snapped to 4). Line ~687, *Selection, by geometry*, becomes "every probe with a valid neighbour across the door".
  - From Task 6: §Build Cache *Lightmap — per-light, per-atlas-layer partitions* (line ~790) becomes: keyed on the light's geometric fields, its reach geometry (triangles whose padded bake-tree boxes meet the influence bound, by stable identity), its embedded-emitter flag, sample count, floor switch and tracer epoch, plus the stable id and frame of each chart the light reaches on that layer; intensity, colour, placement and atlas layout are in no partition key. A partition stores per chart its id, frame, tile verdicts and chart-relative 8-byte records (interior index, raw visibility) of geometrically reached texels; the fold remaps them through current placement and applies the photometric presence test; a dark light stores nothing. A per-light `"lightmap_light"` directory, filed under the light's geometric identity, names the reach geometry and each partition's charts.
    - *Local-edit locality* lightmap bullet: a texel re-traces when its chart has no baseline record with the same id and frame, when a segment (light-ward, footprint clip, lead-in, re-derived from the chart-local seed) meets a changed triangle's τ-padded box, or when its tile's exact-skip verdict changed while a changed triangle lies in that tile's cull query. An embedded-emitter flip re-bakes the light whole; a tint or intensity edit re-traces nothing.
    - Key composition `stage_id` list and the tracer-epoch list gain `lightmap_light`. Step 12 chart cull (line ~283): "The partition key's chart set, the texel-step detector and the shadowmask cut-face estimate keep the range-only reach test, so keys never move." ShadowmaskAtlas (line ~792): "a one-light geometric edit re-traces only that light's affected texels; a tint or intensity edit re-bakes none." Eviction (line ~864): a section-memo hit also counts as use of each light's directory.
  - From Task 7: line ~276 texel-step check: "It runs over every partition a `lightmap_section` miss bakes or loads on a layer no encode memo served; a served layer replays its stored scans, merged in layer, light, face order, so warnings match a cold build." After line ~791 add *Lightmap — encoded layers*: one `"lightmap_layer_encode"` entry per bake layer, keyed on its charts' stable ids, frames and placements, the layer size, its blocks, the cut faces on it, each contributing light's partition key, colour and intensity, and the encode parameters (density, irradiance format, direction scale, codec, step threshold), never the layer index or the whole-atlas layout; it stores the layer's encoded blocks and texel-step scans, and a hit folds and encodes nothing and replays the scans.
    - Line ~792 ShadowmaskAtlas: on a miss, each cut face's owner estimate comes from its `"shadowmask_cut_estimate"` entry (keyed on the cut's sub-faces, estimate parameters, clip neighbourhood, and per reaching eligible light the fields it reads and the triangles its segments toward that light can meet) or is traced; each layer's `"shadowmask_layer"` entry (placements and blocks, eligible partitions with spec index, id-40 membership, colour and intensity, and each cut face on it with its estimate and the partitions of every layer it spans) serves that layer; a layer sharing a cut face with a missed layer re-bakes; the fill bakes only unserved layers.
    - Key composition and tracer-epoch lists gain `lightmap_layer_encode`, `shadowmask_layer`, `shadowmask_cut_estimate`. Eviction (line ~864): a section-memo hit counts as use of the partitions, directories, layer memos and cut-face estimate memos it summarizes; a layer memo hit counts as use of the partitions it folds.
  - From Task 8: §Build Cache *SH base — per-light patch layers* (line ~793): keyed on the light's content digest (never list position), its own effective embedded-emitter flag, the patch and soft-visibility constants and tracer epoch, and its reach: each in-reach patch's digest (face geometry id, cell, centroid, normal, seed, resolved bounce albedo) in stable order and its reach geometry by stable id. The entry stores radiance (colour and intensity baked in) per patch digest and side, then the reach geometry it was shaded against, filed under the light's content identity as the baseline a later miss diffs against. The volume entry lists each summed layer's key input, so a volume hit marks them used without keying them. "An edit to that geometry, a texture mean or the saturation re-keys every layer … Decided, not yet built" becomes "a geometry edit re-keys the volume and the layers whose reach holds it; a texture-mean or saturation edit re-keys the layers with an in-reach patch of that texture, the volume and every indirect delta entry"; bounce albedo enters a layer key as each in-reach patch's resolved albedo, and the volume key as the snapped means.
    - *What re-traces*, first bullet: an SH patch-direct layer finds its baseline by its light's whole content, since it stores radiance, so a re-tinted or dimmed light re-shades whole, as does an embedded-emitter flip. Otherwise a patch the baseline lacks shades, a side any of whose full-lattice segments meets a changed triangle's padded box re-traces, and every other side copies its stored radiance. A baseline past twice the layer's patches or triangles (+64) is not read. Eviction: an id-34 volume hit counts as use of every patch layer its entry lists.
  - From Task 9: line ~805 heading drops "(decided, not yet built)"; its opening "Today any geometry edit misses every geometry-keyed entry" becomes "A geometry edit re-traces only what it reaches in the lightmap, shadowmask and SH base stages; the *Exempt* stages re-run whole." SH base bullet (~793) adds: the gathered volume lists the key input of the build's `"sh_ray_records"` manifest, and a hit marks that manifest used. *What re-traces*, SH bullet (~810): records stream per bucket (a 4 m world cell of patches, a 4-probe lattice brick) under one manifest per build, keyed on the triangle set, probe grid and validity, ray constants and tracer epoch; later bounces re-evaluate from the chunk the first bounce leaves; counts go to one `[cache] sh_ray_records` line. *Ray-record footprint* (~813): the SH base gate prices the record session whether or not a cache keeps records, so its bound is the same cold and warm; past the ceiling the build warns by name and leaves a manifest with no chunk. `stage_id` list (~827) and tracer-epoch list (~833) gain `sh_ray_records`. *Eviction* (~864) drops "Decided, not yet built" for unspared chunks. Line ~269 later bounces: "(a warm build re-evaluates them from per-ray hit-triangle records; §Build Cache)".
- **Lattice phase** (Task 3, executor) — probes sit half a step off the world origin. A lattice through 0 lays a probe plane on every z-0 floor, which made `mover-setpiece` warn of a mover face running along 28 probes. ½ still meets the Decision's world-fixed lattice snapped at the affinity multiple.
- **Follow-ups seen, not in scope:**
  - Posed piece order and cuts depend on brush and plane order, so an overlapping mover's face ids can move under a side reorder. That is exact, and is treated as a re-cut.
  - Task 10 must cover three things Task 3 left:
    - Probe-point soft-visibility seeds still read the linear probe index (ids 35, 45, billboard scatter, mover `direct.rs`, delta bake `cell × 64 + local`). Seed from `ProbeLatticeCoord`.
    - The mover pose memo folds linear probe indices (`domain_probes`).
    - SH hierarchy scale-1+ nodes pair even bricks counted from the snapped grid origin, not from lattice 0, so a one-brick origin shift re-pairs every node. Align them to the world lattice.
  - `PosedSolid::fold_key` folds vertices in emission order, so a mover side reorder still misses its pose memos. Task 10 may sort by face id.
  - Texel-step scans (pre-existing, carried into Task 7's replay): a scan's separation segment between adjacent reached texel centres is assumed to lie inside the contributing lights' reach geometry. With the receiver floor off, a `_lightmap_scale` pitch past the 0.5 m padding could break that.
  - Task 5 budget: per-layer encode entries duplicate the section memos' encoded bytes (stress-street cache 686 MB after base, 1.0 GB after one warm build). Count it when measuring the default `--cache-max-size`.
  - Task 8: the working-set gate now always computes `reach_triangle_bounds` (O(lights × faces) box tests), a small new fixed cost on cold builds too. `MoverBounceOutcome.patch_direct` is wired for Task 12 and not yet read by `pipeline.rs`.
  - Task 9: `RayRecordLocality::retrace_set` and `MoverBounceOutcome.ray_records` are `cfg_attr(not(test), allow(dead_code))` until Tasks 12–13 read them. No stress-street figure was taken; Task 11 measures it.

## Delegated answers
Provisional until the named task measures; each final answer is recorded here when its task lands.

- **Content-derived identity** (final, Task 1) — `StableFaceId { geometry: u128, variant: u64 }`, ordered geometry first (`geometry/identity.rs`).
  - `geometry` is blake3 over the source side's polygon (`SourceSideDigest`, f32 corners in canonical order, computed in `face_extract` from `BrushSide.vertices`) and the fragment's own f32 corners in canonical order. `variant` is blake3 over the texture name, plus the occurrence number among faces equal in both.
  - Canonical order starts at the least rotation of the cyclic f32 corner sequence (`total_cmp` x, y, z) and keeps the winding; −0.0 narrows to 0.0. Sub-face k of the oversize cut takes `H(parent.geometry, k)` and the parent's variant. A triangle is `(face id, fan ordinal)`.
  - Seeds and the SH patch-layer digest read `geometry` only, so a retexture moves no noise (`area_glow_compile::white_and_red_glass_bake_byte_identical_lighting` pins that). Closest-hit ties and the SH volume key read the whole id, so RW-5's coincident faces still differ.
  - *Reason:* the side polygon names the source side as narrowly as the plane set would, survives side and plane-point reorder, and needs no format vocabulary. Splitting the texture into its own part keeps a retexture from moving noise while still telling coincident faces apart.
- **Baseline "nearest"** (Task 4) — the entry most recently written or hit under the same `EntryIdentity`. Map-scoped identities use the input file *name*, so worktrees of one map share baselines (RW-16); a name two maps share costs only locality, since every diff is exact. *Reason:* the narrowest rule meeting RW-1/RW-4/RW-16 without content similarity search.
- **RW-11 return trip** — Task 9 writes a zero-chunk manifest on the past-ceiling path, so the first build back under the ceiling traces SH whole as RW-11 expects.
- **Ray-record ceiling** — The map's ceiling is `--cache-max-size` less the spared set of every other map's record, less this map's own non-record entries from its last build. It is priced at the SH base gate from patch and probe ray counts × 4 B, before compression. *Reason:* this is the budget rule taken literally; compression only adds headroom. Final at Task 5.
- **Default `--cache-max-size`** — set to the smallest round GiB that holds every `content/dev` map's spared set plus stress-warren-crates' records (about 943 MiB raw), with 25% headroom. That is probably 12–16 GiB; measured in Task 5 (RW-18). *Reason:* the rule names the workspace case as the floor.
- **Packing anchor** (final, Task 7) — stable identity alone; no anchoring. On stress-street after the arm edit, 45 of 46 layers kept identical placements and size (the changed one is the arm's own layer) and no chart changed layer. 33 of 46 layers hit both encode memos; the 12 other misses hold partitions of the two lights whose reach holds the arm (their partition keys fold the reach digest, so every partition re-keys, even those rebuilt by copy). None missed on a placement shift. RW-7 fixture: the held layer missed only on layer size, as expected. *Reason:* the measured placements are already stable; keying layers on partition *contents* would recover the 12 but is unsound for the replayed step scans, which read geometry near the texels.
  - *Layer-membership caveat (Task 6):* a lightmap partition is per (light, atlas layer), so a far edit that moves one of a light's charts to another layer misses that light's two partitions. They are rebuilt by copy with zero re-trace (`a_far_edit_moving_a_chart_to_another_layer_rewrites_two_partitions_by_copy`). L1's "hits every entry" holds exactly while layer membership holds; Task 7's packing measurement reports how often far edits move membership.
- **Lightmap partition shape** (final, Task 6) — one partition per (light, atlas layer), keyed on the light key (geometric fields, reach-geometry digest, embedded flag, sample count, floor, epoch) and the sorted (stable chart id, chart frame digest) list. No placement, intensity or colour. A per-light `lightmap_light` directory, filed under the light's identity (geometric digest + occurrence, plus samples and floor), is the warm baseline. *Reason:* a per-light whole entry would re-read a sun's ~800 MB once per layer it spans; this split keeps one read per partition and gives the baseline a stable name.
- **SH patch-layer baseline identity** (final, Task 8) — the light's full content digest (`LightDigest`), not Task 6's geometric identity: SH layers dedupe per distinct content (equal lights share one layer the sum adds per occurrence), and a layer stores radiance, so only a same-content baseline can be copied from. A tint or intensity edit therefore finds no baseline and re-shades whole, as the Decision says. The embedded flag stays out of the identity so a flip finds the other flag's baseline and re-shades whole explicitly.
- **Record pricing without a cache** (Task 9) — the SH base gate prices the ray-record session whether or not a cache keeps records. *Reason:* the existing contract `sh_base_working_set_gate_refuses_by_name_at_exact_boundary_cold_and_warm` requires the gate's bound to be the same with no cache and with one; it costs a few MB per worker of headroom on tiny maps. `animated_only_map_compiles_at_sh_budget…` now budgets at the dearer SH gate, as its sibling does.
- **Record identity collisions** (Task 9) — a record stores the stable triangle id folded to 32 bits. A value two current triangles share resolves to the nearest accepting candidate by the `kept_over` tie rule, exact whenever the recorded triangle is still present; an unresolvable value re-traces.
- **Cache-entry equality** (Task 6) — the brief's byte-identity is over build output. A warm partition may carry the baseline's tile verdict for a tile this build never tested, so its entry bytes can differ from a cold build's under the same key while its texel records and the PRL match. Either entry serves. *Reason:* a carried verdict holds for the current geometry whenever no changed triangle met that tile's query, the only case in which it is carried.
- **Retexture and the lightmap** (Task 6; corrected at Task 8) — texture coordinates are in no lightmap key, so a texture-scale edit is a `lightmap_section` hit (`tests/mover_light_gate_cache.rs`, warm equals cold). A texture *name* change does move keys: the shared `reach_digest` and `ChangedTriangles` fold whole stable triangle ids, variant included, so lights whose reach holds the face miss and diff, re-tracing the segments that cross its triangles. Exact, wider than visibility needs; not an Acceptance row. Narrowing it would need geometry-only ids in the diff, which coincident faces (RW-5) make a multiset; left as a follow-up. A retexture that changes a chart's frame (`_lightmap_scale`) changes its frame digest and misses.

- **Re-trace floor wording.** Research's 599 patches / 589 probes counted rays crossing the edit's bounding box. The exact set crosses changed triangles' τ-padded boxes, so it is a subset (499 / 505 on the arm edit). Locality rows compare against the box-by-segment count (696 / 632) as an upper bound.
- **`--dump-chart-*` on cached builds.** Task 1 lifted the `--no-cache` requirement: with a dump on, a cached build composes the lightmap and ShadowmaskAtlas sections from per-light layers, skipping the section memos, so warm and cold dumps compare (`build_pipeline.md` CLI row updated).

## AC-to-proof

Heavy-map rows run as `#[ignore]` harnesses on demand (`testing_guide.md` §Slow suites). Small fixtures are purpose-built maps under `crates/level-compiler/tests/fixtures/`, edited programmatically between a cold baseline and a warm build from a copy of its cache.

| AC | Proof | Status |
|---|---|---|
| W1 brush moved in one room | `warm_equals_cold` fixture matrix (PRL `cmp` + pre-encode capture) | achievable as stated |
| W2 brush added earlier, renumbering | same matrix | achievable as stated |
| W3 upper BSP split changed | same matrix | achievable as stated |
| W4 bounds grown | same matrix | achievable as stated |
| W5 seal → leak → back | same matrix | achievable as stated |
| W6 light add/delete/move/re-tint/dim to zero | same matrix | achievable as stated |
| W7 sun moved | same matrix | achievable as stated |
| W8 single-instance linked-group brush edit | same matrix, fixture with a TB linked group | achievable as stated |
| W9 TB transform-and-reclone, rotated instances | same matrix, reclone written as TB writes it | achievable as stated |
| W10 coincident faces, then renumbering (RW-5) | same matrix | achievable as stated |
| W11 `_lightmap_scale` on one brush (RW-6) | same matrix + charts-hit assertion | achievable as stated |
| W12 layer size changes, one layer's placements unchanged (RW-7) | same matrix + layer memo assertion | achievable as stated |
| W13 all lights zero → brush edit → one restored (RW-12) | same matrix, three-step chain | achievable as stated |
| W14 glossy on: brush edit before glossy wall; probe-cap edit | same matrix on `glossy-reflections-test`, with a test-only lowered probe cap | achievable as stated |
| W15 two chained warm edits (RW-1) | chain test with re-trace counts from cost telemetry | achievable as stated |
| W16 two edits, one build (RW-14) | union assertion over re-trace sets | achievable as stated |
| W17 two worktrees, one cache (RW-16) | two map paths, alternating builds on one cache dir | achievable as stated |
| L1 light outside edit hits every lightmap entry | cache-hit assertions from `[cache]` telemetry | achievable as stated |
| L2 renumbering-only edit hits per-light lightmap, SH delta, mover entries | same | achievable as stated |
| L3 upper-split edit re-traces only re-cut and diffed samples; Summary names re-partition | counts + Summary text assertion | achievable as stated |
| L4 patch-direct layer localizes; outside light hits | counts + hit assertion | achievable as stated |
| L5 tint/intensity re-traces no lightmap visibility | trace-count assertion | achievable as stated |
| L6 plane-point reorder, side reorder, rotated re-clone: same corners, hits all but exempt | corner-order unit test + hit assertions | achievable as stated |
| L7 edit meets only footprint clip or lead-in: texel re-traces | targeted fixture | achievable as stated |
| L8 bounds growth moves no probe; SH re-trace = re-trace set | lattice unit test + count assertion | achievable as stated |
| L9 SH deltas, mover pose/light-probe/probe-direct memos outside edit hit | hit assertions | achievable as stated |
| L10 cut-face estimate / id-40 membership re-bakes the right ShadowmaskAtlas layers | targeted fixture spanning two layers | achievable as stated |
| L11 camera cells, id 35, scatter, weight maps, cut-face estimates localize | hit/miss assertions per entry | achievable as stated |
| L12 unchanged layers hit encode memo, equal cold, replay texel-step warnings | memo assertion + log capture | achievable as stated |
| L13 cluster payload memo hit equals cold | byte assertion | achievable if Task 11's measurement picks a memo; if it picks parallelism alone, the row goes to the owner |
| L14 light re-traces only the named texels; count reported | count assertion vs an independent diff oracle | achievable as stated |
| L15 scene-wide shaft-cull bound change far away re-traces nothing local | targeted fixture | achievable as stated |
| L16 triangle enters a culled tile's shaft margin: tile re-traces | targeted fixture | achievable as stated |
| L17 SH rays re-traced = re-trace set; count reported | count vs oracle crossing set | achievable as stated |
| L18 reversed re-save on water + glossy maps equals cold (RW-22) | matrix on `glossy-reflections-test`, `reflection-lake-test` | achievable as stated |
| R1 stale stage version / corrupt or truncated record misses | cache unit tests | achievable as stated |
| R2 epoch or stage bump: no baseline serves (RW-2) | test-only epoch override | achievable as stated |
| R3 kill mid-record write (RW-15) | partial-write harness (records without SH entry) | achievable as stated |
| R4 far edit never re-traces a ray; crossing edit always does | record unit tests | achievable as stated |
| R5 tracer locality pin incl. ties + full renumber | tracer test vs brute-force reference | achievable as stated |
| F1 Summary reports cache and ray-record footprint vs ceiling | Summary text assertion | achievable as stated |
| F2 stress-street records under ceiling at default; local edit, no warning (RW-17) | `#[ignore]` heavy harness | achievable as stated |
| F3 every dev map built, stress-warren-crates local at default (RW-18) | `#[ignore]` heavy harness, one long on-demand run | achievable as stated |
| F4 past ceiling: SH whole, equals cold, named warning; ceiling ≤ budget − spared | test-only small budget | achievable as stated |
| F5 all records evicted: Summary says SH traced whole because of it | sweep fixture | achievable as stated |
| F6 some chunks evicted: Summary names those rays apart from the re-trace set | sweep fixture | achievable as stated |
| F7 sweep eviction costs one full trace, then local (RW-3) | sweep fixture | achievable as stated |
| F8 revert hits everything; with eviction, re-bakes only evicted (RW-4) | chain test | achievable as stated |
| F9 interleaved two maps stay cold-equal; no overwrite | two-map test | achievable as stated |
| F10 cross-map record eviction (RW-19) | two-map sweep chain | achievable as stated |
| F11 referenced chunks outlive orphans (RW-20) | sweep-order unit test + chain | achievable as stated |
| F12 referenced chunks outlive every orphaned entry (RW-21) | sweep-order unit test + chain | achievable as stated |
| F13 missing or mismatched chunk misses; carried chunk serves (RW-13) | chunk tests incl. mid-bake removal hook | achievable as stated |
| F14 warm build writes only chunks with a re-traced ray | write-set assertion | achievable as stated |
| F15 ceiling crossing out and back (RW-11) | test-only budget chain | achievable as stated |
| F16 streaming peak within SH gate prediction; ≤1 chunk per worker | resource-bound test (`testing_guide.md` §Resource bounds) | achievable as stated |
| I1 record = one 4 B triangle id per fixed ray, no sample/light value | format unit test | achievable as stated |
| I2 ray directions identical with records present/absent/corrupt | direction-equality test | achievable as stated |
| I3 no PRL writer reads ray records | source-scanning grep test | achievable as stated |
| P1 accounting correct for every stage kind (RW-9) | `StageProgress` unit tests | achievable as stated |
| P2 every stage publishes a total (incl. probe hit, no probes, prefilter, all three mover handles) | pipeline test over `ORDERED_STAGES` + mover handles | achievable as stated |
| P3 probe placement memo: no-op, one-light, brush edit, drop warning, capture-point warning | glossy-map test + log capture | achievable as stated |
| P4 ETA from fresh rate; pause excluded; all-cached no ETA (RW-8) | deterministic-clock unit tests, TUI + plain | achievable as stated |
| S1 bar at every width ≥ 3, full + compact; narrower omits | render unit tests | achievable as stated |
| S2 `NO_COLOR` keeps glyph distinction | render test | achievable as stated |
| S3 number format cases | unit test | achievable as stated |
| S4 1-in-a-million fresh shows one cell; zero shows none | render test | achievable as stated |
| S5 local edit reads mostly cached | heavy harness counts | achievable as stated |
| S6 plain, Summary, telemetry carry same counts; null when no total (RW-10) | telemetry assertions | achievable as stated |
| S7 Summary totals: fully cached stages + fresh compute; telemetry carries both | Summary + telemetry assertions | achievable as stated |
| S8 cost lines name the changed light / brush only | Summary text assertion | achievable as stated |
| D1 `build_pipeline.md` contract text | doc review in review panel | achievable as stated |
| D2 `docs/level_design.md` reading guide, no diagnostic flag | doc review + grep | achievable as stated |
| M1 non-reference machine: one-brush / one-light ≤ 2× no-op | executor timing on this Mac (default `-j`, default budget, copied cache) | manual, executor-run |
| M2 4-core reference container targets (≤ 12 s, ≤ 45 s) | reference container | manual, owner or cloud session — not runnable on this Mac |
| M3 23-instance edit reported beside one-instance | executor timing with per-stage re-trace counts | manual, executor-run |
| M4 stress-warren-crates on reference setup | reference container | manual, owner or cloud session |
| M5 Mac, SDK release-profile prl-build | executor timing | manual, executor-run |
| M6 glossy map runs with probe-stage time | executor timing | manual, executor-run |
| M7 light/dark themes, `NO_COLOR`, compact layout; glyph tuning | owner, in-terminal | manual, owner |

## Tasks

Each "split first" names a pure-move commit landed before the behaviour change (`development_guide.md` §2.5). Timing runs follow the Mac measurement memory rules: caffeinate, screen-saver checks, and nice'd cargo capped at 6 jobs while the owner is at the machine.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | **First slice (riskiest premise).** Split `geometry.rs` first. Stable face/triangle identity through the format adapter; canonical corner order; stable-identity ties in `sh_bake/trace.rs::closest_hit`; stable `patch_seed_id`. Prototype the SH ray record (4 B triangle id, distance re-intersected) over later bounces and the gather. Build the warm-cache harness and the pre-encode warm capture. On stress-street, measure: warm == cold after the arm edit; re-trace count vs re-trace set (crossing-count floor 599 patches / 589 probes); re-evaluation time; record bytes; light origins moved by a 23-instance re-save; lights whose reach holds a one-instance edit; BSP splits moved and faces re-cut. **Stop gates:** a re-intersected distance not bit-exact → owner check on 8 B; re-evaluation not cheap → stop and report before the rest of the SH half. | integrating executor | — |done. 1a: split da351b94c, identity 65d1903ca. 1b (ray-record prototype `surface_radiance/ray_record/`, env-gated probe, warm pre-encode chart dump, `warm-harness.sh`) on stress-street arm edit, dev profile, Mac i9 -j6: **warm == cold** (PRL cmp, 129,244,483 B); re-trace set 3,076 of 20.37 M patch rays (499 patches) + 578 of 57.98 M probe rays (505 probes), below the 599/589 box-crossing floor because it crosses changed triangles, not the edit box; **0 mismatches** of 78.34 M re-evaluated rays (triangle, distance bit-exact, point, normal, texture); re-evaluate+crossing vs fresh trace of the same rays 4.0 s vs 20.5 s patch (5.1×), 11.8 s vs 48.7 s probe (4.1×) busy-s; records 298.9 MiB raw at 4 B; 23-instance re-save moves 0 light origins (by analysis, owner to confirm TB); 2 of 25 lights reach the arm; BSP: no split moved, only the arm and its two touching brushes changed face ids. Stop gates clear. Full suite 3,221 pass. |
| 2 | **Tracer locality contract.** τ-padded-bounds locality and stable-identity ties in every reused closest-hit loop (incl. `posed_solid::nearest_hit`). Tracer pin test (R5). `TRACER_EPOCH` bump lands in the branch's last answer-changing commit. | integrating executor | 1 |done. Audit: the SH closest hit already met the contract after Task 1 (bound fixed at max distance, prune keeps ties); `PosedSolid::nearest_hit` did not. It now ties by stable id, bounds at `kept.next_up()`, and fans sides from the canonical corner (mover bounce memo 13→14; no fixture byte moved). The inside-brush rule is the documented exception (its pose memo keys brushes whole). Any-hit loops are order-free; the reflection-probe tracers are exempt. R5 pins: `sh_bake::trace_locality_tests` (16,408 comparisons, 72 ties) and `mover_probe_channel::posed_locality_tests`; each fails under the old rule. Golden row closet-two-doors-corrupt-high/low recaptured (the corrupted pose moved with the key rename). Focused 85 pass; full suite 3,172 pass. **Answer changes since main for the end-of-branch `TRACER_EPOCH` bump:** SH ties (Task 1), posed ties and fans (Task 2). |
| 3 | **World lattice.** Probe and affinity grids anchor to one world-fixed lattice snapped at the affinity multiple; chunk light-list keeps its anchor and pad. Probe identity = lattice coordinate; validity diff; `DepthTileSelector` and compaction tie by it (L8). | integrating executor | 1 |done. Lattice and identity:
- `sh_bake/lattice.rs`: probe g sits at (g+½)·spacing; a grid's first coordinate snaps down to a multiple of 4 (the affinity factor). Positions come from coordinates alone, so growth on any side moves no probe and no affinity cell.
- `ProbeLatticeCoord` is the probe's identity (also `ProbeSampleKey`); `AffinityCellCoord` is reserved for Task 10.
- `validity_diff` returns gained and lost probes.
- `DepthTileSelector` ties by coordinate; compaction order is proven under an index shift.

Versions bumped:
- SH base volume 4→5
- indirect delta 5→6
- direct SH 6→7
- direct delta light and animated direct delta light 2→3
- billboard scatter 4→5 and animated scatter 3→4

Fixtures:
- The mover-closet door moved 32 u south in all five maps, so probe planes straddle it again.
- The mover cache plate was raised.
- forced_hierarchy runs at 0.5 m spacing.
- Two expectations were restated with evidence: closed-door tiles (pit-rim probes change visibility ≤0.005) and live-tile cap (the cap must keep id 59's own tiles).
- Mover goldens recaptured; hinted-door PRL regenerated.

Tests:
- Full compiler suite: 3,339 pass.
- level-loader `lightmap_stream`, postretro `sh_streaming` and tool `camera_route` pass.
- Clippy clean.

L8's count half is pending Task 9. |
| 4 | **Cache contract substrate.** Full-content-key writes; baseline lookup by (stable identity, stage version, tracer epoch); digest-named record chunks; age by last reference; sweep order; records unspared; corrupt or missing chunk is a miss; footprint pricing and ceiling; Summary footprint and eviction lines (R1–R3, F1, F4–F15). | integrating executor | 1 |cache side done. Split 911fc6448. API:
- **Identity:** `EntryIdentity` (stage, version, epoch, stable id) beside the content key.
- **Entries:** `get_identified` / `put_identified`.
- **Baselines:** `find_baseline` (nearest = most recently written or hit; corrupt or undecodable entries skipped).
- **Chunks:** `write_chunk` / `read_chunk`, digest-named, zstd-framed.
- **Manifests:** `put_manifest` refreshes every referenced chunk's age; `mark_manifest_used`.
- **Footprint:** `check_ray_record_footprint` and the named past-ceiling warning; `note_ray_eviction_cost`.
- **Sweep:** two phases (unspared entries + unreferenced chunks, then referenced chunks) with a per-map `evicted-chunks` log.
- **Summary:** "Build cache:" lines.

Rows:
- Cache-side tests for R1–R3 and F1, F4–F16 (`cache/{baseline_tests,sweep_order_tests,ray_records/tests}.rs`).
- F10–F12 done.
- F1 end to end (`cache_prune_tests::cached_build_summary_reports_…`).
- Consumer halves (equals cold, ray counts, gate pricing) pending Tasks 9 and 14.

Full suite 3,328 pass; clippy clean. |
| 5 | **Default budget and RW-17/18.** Measure every dev map's spared set and the records; set the default `--cache-max-size`; record the answer above (F2, F3). | integrating executor | 4, 9 | |
| 6 | **Lightmap per-sample locality.** Split `pipeline/lightmap_stage.rs` and `lightmap_layer.rs` first. Per-light partitions keyed on geometric fields + reach geometry; chart-relative texels remapped at fold; reach-geometry diff; segment re-derivation; tile-verdict rule; embedded-emitter flip (L1, L5, L7, L14–L16). | integrating executor | 2, 4 ||done. Split ecd51e8c7. Partitions per (light, layer) with a `lightmap_light` directory as baseline (`lightmap_layer/{light_keys,light_directory,chart_records,texel_diff}.rs`); chart-relative records remapped at fold (`assemble_layer`). Shared reach-geometry diff for Task 8 in `reach_geometry.rs` (`ChangedTriangles::between`, `crosses_segment`, `crosses_front_segment`, `meets_box`). Segment superset via `TexelSampler::for_each_segment`. `FusedLightingOutput.locality` reports per light; `copied_partitions` is Task 12's counter. `LAYER_FORMAT_VERSION` 14→15; no golden moved. Proof (`pipeline/lightmap_stage/tests/warm_diff_tests.rs`, each warm == cold lightmap and ShadowmaskAtlas): L1 + L14 `a_far_light_hits_every_partition_and_a_near_light_retraces_only_the_named_texels` (re-traced set == brute-force oracle); L1 layer move `a_far_edit_moving_a_chart_to_another_layer_rewrites_two_partitions_by_copy`; L5 `tint_and_intensity_edits_retrace_no_lightmap_visibility`; L7 `an_edit_meeting_only_clip_segments_or_lead_ins_retraces_the_texel`; L15 `a_far_scene_wide_shaft_bound_change_retraces_nothing_local`; L16 `a_triangle_entering_a_culled_tiles_shaft_margin_retraces_the_tile`; `an_embedded_emitter_flip_rebakes_the_light_whole`; `a_corrupt_baseline_partition_retraces_exactly_its_charts`. Full crate 3,356 pass / 0 fail; clippy clean. |
| 7 | **Per-layer encode memos.** Lightmap and ShadowmaskAtlas per atlas layer; cut-face estimate per cut parent; texel-step replay; measure the packing-anchor question (L10, L12, W12). | integrating executor | 6 ||done. Stages `lightmap_layer_encode`, `shadowmask_layer`, `shadowmask_cut_estimate` (v1 each; no existing version moved, no golden moved): `pipeline/lightmap_stage/layer_memo.rs`, `shadowmask_bake/{layer_memo,estimate_memo}.rs`; step replay in `texel_steps.rs` (merged layer, light, face order). The whole-section memos stay as the no-op fast path. Proof (`pipeline/lightmap_stage/tests/layer_memo_tests.rs`, each warm == cold on ids 22/42, step report and warnings): L12 `an_unchanged_layer_hits_its_encode_memo_and_replays_its_texel_steps`; W12 `a_layer_size_change_misses_a_layer_whose_placements_held`; L10 `a_cut_estimate_change_rebakes_every_layer_the_cut_face_spans`, `an_id40_membership_change_rebakes_every_layer_holding_that_light`; L11 (estimate piece) `a_far_edit_keeps_the_cut_estimate_and_every_layer_it_spans`. Stress-street arm edit: warm 102 s vs cold 183 s, PRL `cmp` identical, 33/46 layers hit; no-op 21.4 s. Full crate 3,361 pass / 0 fail; clippy clean. |
| 8 | **SH patch-direct localization.** Same diff as the lightmap; key folds reach geometry only (L4). | integrating executor | 2, 4 ||done. `surface_radiance/{light_reach,layer_entry,layer_diff}.rs`; key folds the light's content, its flag and its reach (in-reach patch digests + reach triangles via `reach_geometry::reach_digest`; influence box shared with the lightmap through `lightmap_layer/influence.rs`); payload `SRL2` radiance per patch digest and side plus reach boxes; baseline via new `StageCache::find_baseline_within` (size-capped); diff via `ChangedTriangles::between` + `for_each_side_segment` (full lattice, early-out off). Counts in `MoverBounceOutcome.patch_direct` (`PatchDirectLocality`) and `[cache] sh_patch_layer` lines. `SH_PATCH_LAYER_STAGE_VERSION` 3→4, `SH_BASE_VOLUME_STAGE_VERSION` 5→6; golden `mover_bounded_bake_goldens` `closet-two-doors-corrupt-high` recaptured (corrupted pose chosen by key name, as in Task 2). Proof L4 (`surface_radiance/patch_direct_diff_tests.rs`, each warm == cold on id-34 tiles, moments and every layer entry): `a_brush_edit_in_one_lights_reach_retraces_only_the_named_samples_and_the_far_light_hits` (re-traced set == brute-force oracle; far light hits, 0 re-traced); `a_far_face_added_ahead_renumbers_every_patch_and_both_layers_hit`; `a_tint_edit_reshades_only_that_lights_layer`; `an_embedded_flip_reshades_the_layer_whole`. Stress-street arm edit: 21/23 layers hit, lights 0 and 14 re-traced 3,124/13,499 and 66/9,959 samples, layer phase 0.12 s, SH Bake warm 41.3 s vs cold 59.2 s, PRL `cmp` identical. Full crate 3,365 pass / 0 fail; clippy clean. |
| 9 | **SH ray records, full.** Streamed per-chunk records; re-trace set; re-evaluation in cold order; top-K reselected each build; RW-12 zero-source case (L17, F16, I1–I3, R4). Split `pipeline.rs` first. | integrating executor | 3, 4, 8 ||done. Split first (8e6a745c1: `pipeline/sh_base_stage.rs`, `working_set/tests.rs`, `stage/hit_radiance.rs`). `surface_radiance/ray_record/{buckets,items,locality,manifest_body,price,probe_gather,session,stage_records}.rs`; prototype driver and env probe removed. Record = `RayRecord(u32)`, the hit's stable triangle id folded to 32 bits (0 = miss); patch keys (face content geometry, cell, seed), probe keys a lattice coordinate; chunks per bucket (4 m patch cell, 4-probe brick); one `"sh_ray_records"` manifest per build (v1), baseline nearest under the map identity, read up to 2× counts + 64. Re-trace set = new samples + rays whose segment crosses a changed triangle's padded box (+ unresolvable records); the rest re-evaluate bit-exactly via `rehit`, scattered in cold order; top-K reselected every build. Later bounces re-evaluate from this build's chunk. Counts on `MoverBounceOutcome.ray_records` and one `[cache] sh_ray_records` line. `SH_BASE_VOLUME_STAGE_VERSION` 6→7; golden `closet-two-doors-corrupt-high`/`low` recaptured (pose-key order, as at v6). Proof (`surface_radiance/ray_record_tests.rs`, every warm == cold on ids 34 and 59): L17 `an_edit_retraces_exactly_the_oracle_set_and_reports_the_count`; L8 `growing_the_bounds_moves_no_probe_and_retraces_exactly_the_oracle_set`; R4 `a_light_edit_or_a_revert_retraces_no_ray` + `ray_record/tests.rs` units; I1 `a_ray_record_chunk_holds_one_four_byte_triangle_identity_per_fixed_ray`; I2 `ray_directions_are_identical_with_records_present_absent_or_corrupt`; I3 `no_prl_writer_reads_ray_records`; F4 `past_the_ceiling_sh_traces_whole_keeps_no_record_and_warns_by_name`; F5 `evicting_every_chunk_traces_whole_once_and_the_summary_names_it`; F6 `evicting_some_chunks_retraces_at_most_their_rays`; F13 `lost_chunks_retrace_their_rays_and_carried_chunks_serve`; F14 `a_warm_build_writes_only_chunks_holding_a_retraced_ray`; F15 `crossing_the_ceiling_and_back_traces_whole_once_then_locally`; F16 `a_warm_recorded_bake_stays_within_the_gate_with_one_chunk_per_worker`; W13 `zero_sources_then_an_edit_then_one_restored_each_equal_cold`. Full crate 3,378 pass / 0 fail; clippy clean. |
| 10 | **Cascade stages per entry.** Ids 27/41/45 over reach-local geometry; mover pose, light-probe and probe-direct memos; cell residency per camera cell; id 35 and scatter per light or probe; weight maps per (face, light) (L2, L9, L11). | delegated worker per stage group, integrated by executor | 3, 4 | |
| 11 | **Fixed warm costs.** Measure Packing's parts; memoise or parallelise the spool and the uncached passes after id 34; reflection-probe placement memo with warning replay (L13, P3). | delegated worker; executor decides memo vs parallel from measurement | 4 | |
| 12 | **Progress accounting.** Cached/fresh in `StageProgress`/`BakeControl`; every stage including the three mover handles, probe hit, no probes and the prefilter; ETA over unpaused fresh time (P1, P2, P4). | integrating executor | — | |
| 13 | **Progress presentation.** Split `tui/tui_render.rs` first. Bar, glyphs, `NO_COLOR`, SI counts, width degradation, sidebar cached mark, plain reporter, telemetry, Summary cached share/totals, cost-cause lines (S1–S8). | delegated worker (TUI), executor owns the counts contract | 12 | |
| 14 | **Acceptance matrix.** Warm-equals-cold fixtures and pin-table chains not already landed with their tasks (W1–W17, L3, L6, L18, F8–F13). | integrating executor | 6–11 | |
| 15 | **Durable record.** `build_pipeline.md` (§Build Cache, §Ray traversal, §Progress reporting) and `docs/level_design.md` §Compiling Your Map (D1, D2). | integrating executor | 14 | |
| 16 | **Manual measurements.** M1, M3, M5, M6 on this Mac; hand M2, M4 to the owner or a cloud session; M7 to the owner. | integrating executor | 13, 14 | |
