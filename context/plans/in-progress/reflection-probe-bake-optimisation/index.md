# reflection-probe-bake-optimisation

Brief · resumable · reads: `context/lib/build_pipeline.md` §Compiler pipeline step 14, §Build Cache (Local-edit locality, Bake fidelity, Entry format, Eviction), §Ray traversal, §CLI flags · `context/lib/resource_management.md` §5 · `context/lib/rendering_pipeline.md` §7.3a · `context/lib/development_guide.md` §1.4, §Build and run · `context/lib/testing_guide.md` §Resource bounds · read at 20b82be30 · builds before `reflection-probe-streaming` (roadmap, seamless-transitions sequence)

## Problem
Owner-requested capability, the third step of the roadmap's seamless-transitions sequence. Large glossy maps want several times the per-level probe cap (census estimate, `research.md` §Scale). The streaming brief lifts the cap only if that many probes are practical to compile. Today they are not:
- **Measured:**
  - The probe stage is one cache entry keyed on whole-map digests, so any edit anywhere re-captures every probe.
  - Its cost grows faster than tile area, because the colour prefilter's share is quartic in tile edge (`research.md` §Cost).
- **Anticipated at scale:** capture holds every probe's float rows until the section encodes.

The owner also asked for a capability on the same stage. Each game picks its probe tile size: cheap while iterating, sharp for shipping. Today the size is a compile-time constant.

When this is done:
- A warm interactive build after a local edit re-captures only the probes that edit can reach. A light edit re-shades them without re-tracing their primary rays where their records fit.
- Cold capture cost grows with probe count times tile area.
- The stage's peak memory follows worker count, not probe count.
- `--bake-fidelity low`, the interactive default, clips capture reach: by default at twice each probe's box, or at an author-set distance. `high` and `--release` capture full reach as today. *Superseded 2026-12-09: capture reach is retired; see `plan.md`, Owner ruling: retire capture reach.*

## Decisions
- **Per-probe cache entries.**
  - Each probe's capture, with its encoded mip chain, is its own entry, keyed on its placement and on the stable-identity content of what its rays and shading reach.
  - A warm interactive build is byte-identical to a cold one at the same flags, with no higher-fidelity entries cached. This is the mover fidelity rule (`build_pipeline.md` §Build Cache, Bake fidelity). `--release` never reads the cache.
  - This reverses two `plans/done/local-edit-warm-builds` rulings, the stage's *Exempt* status and its index tie-breaks. That brief deferred both to the brief that raises tile size.
- **Capture ties on stable identity.** Closest-hit, fill and excluded-hull exit ties break on stable identity (`build_pipeline.md` §Build Cache, Stable identity, extended to brushes and brush sides). A re-save or a distant edit then moves no probe's tiles. SDF light selection keeps its light-order tie, because it mirrors the runtime's selection. *Residual recorded 2026-12-09: a distant edit can still move probes when it changes which face leads a glossy facing; see `plan.md`, Owner decisions after review panel 2.*
- **Hit-face summary always, records where they fit** (owner).
  - Every entry keeps a summary of the faces its rays hit or fill from, by stable identity. Its size follows the faces in view, not tile area.
  - A light-only edit invalidates every probe whose summary faces could read a changed input. The compiler derives those inputs from the faces when it compares builds: lightmap blocks and emissive volumes exactly, SDF chunk cells and SH slots by face bounds. The slight superset keeps the summary inside the IP fence (owner, `ip-check.md`).
  - Without records, an invalidated probe re-captures whole.
  - Records let a light edit re-shade a probe: its shadow rays re-trace, its primary rays do not. They also confine a geometry edit to the rays whose segments cross a changed triangle's padded box. Each probe's records are priced against the probe budget before tracing.
  - A record is one primary ray's outcome (IP fences). Distance is recomputed, never stored.
  - Probe entries, summaries and records form their own cache category (owner). Its budget is `--reflection-probe-cache-max-size`, default 8 GiB, outside `--cache-max-size` and the SH ray-record ceiling. Within it, records evict before entries and summaries.
  - The probe is the unit of every part (owner). Each probe keeps one entry, one summary and at most one record set, never split by face or row. Each part evicts whole. Every invalidated probe reads all its records, so a finer split saves no read and adds torn states. *Since fix loop 1 a fourth per-probe part, a filing (two key digests), names where the summary and entry were filed; see `review-1.md`.*
  - A probe without records takes geometry locality from its reach-scoped key. Every path ends in the same bytes. *Superseded 2026-12-09: capture reach is retired, so such a probe re-captures whole on any geometry edit; see `plan.md`, Owner ruling: retire capture reach.*
  - Only a geometry edit takes the cold path, past a dense-change cutoff, as the existing geometry cutoffs do (`reach_geometry::DenseSignal`). A light edit never does: re-shading costs less than capture (`research.md` §Cost), and retuning a light every probe sees is the loop this brief speeds up (owner).
  - When the section's colour mip count rises, each probe re-shades from its records, or re-captures without them. When it falls to one, cached chains are served truncated to mip 0, which is exact (owner).
- **IP fences (owner signed off 2026-12-07, `ip-check.md`):**
  - A record names only what a ray reached: its outcome kind and triangle. A fill also names the brush side that set its distance and, when different, the side that shaded it (owner).
  - A record stores no texture, material, normal, colour, distance or per-light value. A summary holds stable face ids only.
  - Shadow rays re-trace and are never recorded.
  - Re-shade runs only in the compiler, and its output equals a cold capture.
  - Records and summaries never reach the PRL or the engine. Tiles are fixed after compile.
  - An affected probe's tile is rewritten whole within one compile, never spread across compiles or scheduled per face.
  - Effective reach depends only on the author value and the probe's own box. No camera, player or runtime state enters it. *Superseded 2026-12-09: capture reach is retired; see `plan.md`, Owner ruling: retire capture reach.*
  - An entry holds its probe's whole encoded tiles. No entry or record holds lighting results per surface point or per light, or their inputs. Reuse is decided by key digests in the compiler, never on the GPU (US8633927B2, active to about 2027-06). *Amended 2026-12-08: entries also cache the probe's share table, kept in `EntryShare`; see `plan.md`, Owner ruling: share table in probe entries.*
- **Capture reach is part of bake fidelity `low`** (owner). It is the second approximation `low` carries, after mover bounce. Interactive `high` still equals `--release`. *Superseded 2026-12-09: capture reach is retired; see `plan.md`, Owner ruling: retire capture reach.*
  - At `low`, capture reach clips primary rays. Reach 0 means full reach.
  - `high` and `--release` capture full reach. The reach flag beside either is a usage error, and recipes may not name it.
  - A probe's effective reach is measured against its box corner, the projection box's farthest corner from its capture point. Without the flag it is twice the box corner (owner). With the flag it is the larger of the author's metres and the box corner. Either way the room a probe projects stays whole.
  - The key folds effective reach, and reach 0 keys as full reach.
  - A clipped ray is a miss: no colour, distance 0. Shadow rays and placement's box fit keep full reach.
  - Known limit: distance 0 is reserved for a later sky term (`resource_management.md` §5.2), which would paint clipped rays as sky. `reflection-probe-streaming` owns the format and inherits the limit.
  - As for movers, a `low` build reads a probe's cached `high` entry first. The Build Summary marks each clipped probe approximate, with its projected full-reach capture time.
- **Authored tile size**, folding in the roadmap's tile-size setting entry, which this brief retires.
  - A `prl-build` flag and a pre-bake TUI choice row: 128, 256 and 512, default 128. The menu stops at 512 until streaming, because 1024 whole-resident is too large at the cap (`research.md` §Scale).
  - Interactive and `--release` builds both honour it, so a `dist` recipe sets a game's ship size.
  - The runtime already reads the size from section 54's header (`resource_management.md` §5).
- **Glossy minimum blur stays a mip index** (owner). Polished glossy faces sharpen as tile size grows. The streaming brief therefore sizes its world-face pool from the authored size, not a fixed 64² (its Open questions, Probe tile sizes).
- **Exact prefilter.** The prefilter drops its quartic per-texel block scan. Its bytes are unchanged.
- **Bounded lifetime.** The stage's peak above its inputs is bounded by workers × one probe's float working set plus the encoded section (`development_guide.md` §1.4).
- **Observability.** Each build logs one probe cache line: probes hit, re-shaded, partly re-traced and captured whole, with entry and record bytes. It warns once when any probe's records are priced off.
- **The cap stays 256 in shipped builds.** The streaming brief lifts it.
- **Non-goals.**
  - Per-class tile sizes and any id-54 format change: `reflection-probe-streaming` owns the format.
  - A distance-tile size of its own: a follow-up. It is untested, and the distance tile is the larger share of probe bytes (`research.md` §Cost).
  - Lifting `--glossy-reflections`: the owner's call after streaming lands.
  - A game's defaults in `postretro.toml`: `prl-build` reads flags only. The roadmap's project bake settings entry owns the project file.

### Author surface

```bash
# Iteration build (fidelity low by default): small tiles; without the reach flag each probe sees twice its box
prl-build maps/e1m1.map -o maps/e1m1.prl --reflection-probe-tile 128 --reflection-probe-reach 40
# Full-reach preview at ship size, still cached
prl-build maps/e1m1.map -o maps/e1m1.prl --bake-fidelity high --reflection-probe-tile 512
# Ship build, from a dist recipe; --reflection-probe-reach here is a usage error
prl-build maps/e1m1.map -o maps/e1m1.prl --release --reflection-probe-tile 512
```

## Acceptance
Rows run on small in-memory or purpose-built fixtures in the routine suite unless marked *(heavy)*. A heavy row is `#[ignore]`-gated, with its run command in its test file. "Equals cold" is as defined in Decisions, Per-probe cache entries. Counters are `#[cfg(test)]`. Pin ids refer to `research.md` §Pin table.

### Automated
Prefilter
- [ ] At 128² and 256², the rewritten prefilter's chain is byte-identical to a retained full-scan reference run on the same float rows.
- [ ] Doubling the tile edge multiplies the source blocks examined per output texel, culled or not, by under 6, against 16 today. A count of only the blocks inside the lobe does not satisfy this row.

Per-probe locality: every build here equals cold, except a `low` build after a `high` one, which equals cold plus the `high` entries it serves. A clipped re-capture is one in which at least one primary ray clipped.
- [ ] A no-op build re-captures, re-shades and re-prefilters no probe.
- [ ] A brush edit in one room, checked against a brute-force oracle of every primary and shadow segment of a cold capture:
  - a probe whose primary segments cross the edit re-traces exactly those rays;
  - a probe whose only crossing segments are shadow segments re-shades with no primary ray re-traced;
  - every other probe hits.
- [ ] An edit past every probe's effective reach, on none of its primary, shadow or box-fit segments, re-captures nothing. An edit past a probe's reach on one of its shadow segments re-shades it with no primary ray traced when it has records, and re-captures it whole when it has none. An edit on a box-fit ray that changes its box re-captures it (PR9, PR10, PR22).
- [ ] Per shading input, an edit where a probe's hit samples it invalidates that probe, and the same edit outside every summary face's derived inputs leaves every entry hit. Inputs: lightmap (22), animated weight maps (25), SH base (34), SH deltas (27), depth tiles (59), the SDF light selection at a hit's chunk cell (23), emissive volumes and glow (62), and texture means. With records, a light edit traces no primary ray. With records priced off, it re-captures only probes the summary names.
- [ ] Re-saving with brush and side order reversed hits every entry, and each probe's tiles equal the first build's, on a fixture holding coincident faces with different textures, a fill whose covering sides tie and an excluded-hull exit tie across two brushes (PR14).
- [ ] A fill whose covering side is edited, with no triangle on its segment changed, re-shades or re-captures its probe and equals cold. With the side unedited, the probe hits.
- [ ] Adding an entity, light or animated light that no hit reaches, ahead of every probe in the file, hits every entry. Under a lowered cap, an edit that changes which probe the cap keeps captures only the newly kept one (PR13).
- [ ] A placement miss that changes no probe's placement hits every entry, and placement warnings replay identically.
- [ ] Adding the first world-face probe re-shades every probe with records, tracing no primary ray, and re-captures each without. Removing the last serves every cached chain truncated, with no capture work. A no-op build after each flip does no probe work (PR12).
- [ ] One build with a light edit and a brush edit does only each probe's own work by counter (PR1).
- [ ] A brush edit past the dense-change cutoff takes the cold path. A light edit that invalidates every probe through its summary re-shades every probe with records, traces no primary ray, and takes no cold path (PR2).
- [ ] Records priced on, off, then on across light edits, and the loss of only a probe's entry, only its records or only its summary, each cost locality and never bytes (PR3, PR4, PR5).
- [ ] Tile size changed and changed back hits the first entries and reads no record written at another size (PR11). The glossy gate misses every entry. A reach change misses exactly the probes whose effective reach moved.
- [ ] A `high` build after a `low` one reads no `low` entry or record. A `low` build after `high` and one brush edit serves every unedited probe's `high` entry unmarked and marks only clipped re-captures approximate (PR6, PR7, PR8).
- [ ] The probe cache line's counts and its entry and record bytes equal the test counters and the cache's byte tally. One warning names records priced off on PR3's build 2, and none on its other builds.

Fences and modes
- [ ] Record and summary sizes are asserted by type. A probe's record count equals its primary ray count. After a cold build with records priced on, each probe holds exactly one entry, one summary and one record set in the cache.
- [ ] Probe entries, summaries and records count against the probe budget only: filling it changes no SH ray-record verdict and evicts no SH or other stage entry, and within it records evict before entries and summaries (PR21).
- [ ] Grep gate: no PRL writer, `level-format` module, engine or renderer source names the record, summary or re-shade types.
- [ ] `--release` beside a warm cache with clipped entries and records performs zero probe entry or record reads or writes, by the cache's access tally, and equals a `--no-cache` release (PR17).
- [ ] Interactive `high` equals `--release`, glossy probes included.
- [ ] A probe whose box is wider than the reach captures its box's walls. On the glossy routine fixture *(heavy)*, a clipped capture differs from full reach in mip 0 and the distance tile only in texels whose full-reach hit lies past the reach, and the Build Summary marks exactly those probes approximate with a projected time.
- [ ] Grep gate: no production compiler source reads the tile constants outside the default's one definition.
- [ ] A test pins the minimum-blur mip index and the probe cap at their current values.

Flags and TUI
- [ ] The tile flag accepts each listed value and refuses any other. A negative, NaN, infinite or non-numeric reach is refused. Both flags pass the help-vs-parser test.
- [ ] The reach flag beside `--release` or `--bake-fidelity high` is a usage error, and a recipe naming it is refused. A recipe naming the tile flag bakes at that size.
- [ ] Each TUI row writes the matching argument. The reach row applies only at fidelity `low`, and a reach carried through a switch to `high` or Production and back emits the value the row shows (PR23).
- [ ] At each listed tile size a compiled section decodes with its header's size, and a grep gate shows no production runtime source reads the constant.

Scale, bounds and edges
- [ ] *(heavy)* With the cap raised in process, the glossy routine fixture places more than 256 probes. Its in-memory sections are byte-identical at `--jobs 1` and `--jobs 4`, compared before any decode. If the fixture places fewer, the plan of record names one that does.
- [ ] *(heavy)* At 512², the stage's peak above its inputs, from stage entry through the entry writes and the section's return, stays within workers × one probe's float working set plus the encoded section. Run alone with the counting allocator, it stays flat from N to 2N probes and grows with workers.
- [ ] By counter on a cold build, primary rays equal 4 × interior texels per probe at each size, and key work grows at most linearly with probe count.
- [ ] A partly warm build publishes cached plus fresh units equal to its total at each tile size. A build stopped mid-stage leaves each finished probe's entry, summary and records whole or absent, and the next build equals cold (PR18, PR19, PR20).
- [ ] Edges, each equal to cold:
  - a level with no probes writes no entry;
  - one probe hits on a no-op build;
  - reach 0 at `low` captures full reach and marks nothing approximate;
  - without the reach flag, a probe clips no ray inside twice its box corner and clips every ray past it;
  - a probe whose capture point moves re-traces every primary ray (PR15, PR16).

### Manual
- [ ] Timed scale run per `testing_guide.md` §Resource bounds on the glossy scale fixture: probe count, then cold, no-op, one-brush and one-light warm builds at 128², 256² and 512², at `low` with the default reach and at `high`, plus a `--release` cold build. Capture, prefilter and re-shade each carry their own timer. Report cache entry, summary and record bytes per probe. Measure and report; the first run sets the ceilings.
- [ ] Reach default: the owner walks the glossy fixture and a water map at the default reach against full reach, and confirms no visible loss.
- [x] Owner IP review of `ip-check.md` before build (signed off 2026-12-07).

## Path
- **Precedents.**
  - SH records: `surface_radiance/ray_record/` (`ray_record_price`, `RayRecordVerdict`, the dense-change cutoff, the map-wide ceiling in `footprint.rs`), `chunk_memo.rs`, `reach_geometry` (`reach_triangles`, `reach_digest`).
  - Per-light memos: the direct probe-point bakes.
  - Summary entries that list their children for eviction: the id-34 volume entry.
  - Modes: `BakeMode`, `TOOL_OWNED_ARGS`, `ConfigField::BakeFidelity`, `help_lists_every_flag_the_parser_accepts`. The mover fidelity summary block shows the approximate-marking precedent.
- **Today's stage.**
  - `bake_or_load_with`, `cache_key_from`, `world_prefix_with`, `capture_probes`, `capture_row`, `CaptureScene::shade`, `SdfLights::select`, `prefilter_mip`, `colour_mip_count`, `encode_bc6h_rgb_from_f32_rgba`.
  - Ties: `hit_order`, `capture_fill::nearest_on_face`, `capture_bounds::nearest_held` (exclusion slots follow brush index).
  - Fills: `capture_fill` takes distance and UV from the covering side's plane, not the recorded triangle.
- **Implementation notes.**
  - Ordinals and bindings come from memoised placement, so the section assembles without re-capture.
  - Every compiler read of the tile constant (`TILE_INTERIOR`, `CAPTURE_MIP0_TEXEL_ANGLE`, the header write, both stage keys) becomes a stage input.
  - The prefilter rewrite keeps today's taps, cutoff test and summation order.
  - Each probe runs capture, prefilter and encode in sequence, then releases its float rows.
  - Scale runs raise the stage's cap input in process and measure before encode. `from_bytes` refuses more than 256, cache hits included.
- **Key indices.**
  - Placement and the key name entities, faces and excluded brushes by global index today.
  - Brush and side identities can build on `SourceSideDigest` and burying's per-brush digest.
  - The SDF tie keeps light order, so a key folds the relative order of the lights a hit weighs, never absolute indices.
  - The chunk light grid anchors to the map bounds. An edit that grows the bounds re-keys every probe's light selection, which costs locality, not bytes.
- **Retire** `stage_key_legacy.rs` with the whole-section key.
- **Shape and rival.**
  - Chosen: per-probe entries with a hit-face summary, plus records where the budget admits them. Reach bounds the keys of probes without records.
  - Rival: summary and reach-scoped keys, no records. It is smaller and stores less, but each affected probe re-captures whole on a light edit (`research.md` §Cost).
- **First slice.** Split timers plus the exact prefilter on today's stage at 128² and 256², which falsifies the cost model (`research.md` §Cost) before any cache work.
- **Fixtures** (owner).
  - Routine: `stress-warren-mini` with glossy floor, wall and ceiling textures from `content/dev/textures/test/`, swapped in place so its hand-placed squads survive.
  - Scale: `stress-warren-lit`, made glossy the same way.
  - Scale runs warm every other stage once, then re-run the probe stage alone.
- **Large files.** `level-compiler/src/main.rs` and `tui/tui_config.rs` are past 800 lines. If the work grows them, split the flag parse or the TUI rows first, behaviour-preserving. `reflection_probes/mod.rs` nears the limit.
- **Docs at landing.** Promotion left planned notes in `build_pipeline.md` (step 14; §Build Cache: Local-edit locality, Bake fidelity, Eviction) and `resource_management.md` §5. Landing makes them current and updates:
  - `build_pipeline.md`: the same sections and the flag table.
  - `development_guide.md` §Build and run, on what `low` approximates.
  - `resource_management.md` §5.
  - `docs/level_design.md`: Common options and Fluid reflections.
  - The roadmap: retire the tile-size entry and re-point the streaming entry's pool sizing.

## Boundary inventory

| Name | CLI | TUI row | Recipe args |
|---|---|---|---|
| Tile size | `--reflection-probe-tile <128\|256\|512>` | "Reflection probe tile" (choice) | allowed |
| Capture reach | `--reflection-probe-reach <metres>`, 0 = full; absent = twice each probe's box corner; `low` fidelity only | "Reflection probe reach" (number, fidelity `low` only) | tool-owned, refused |
| Probe cache budget | `--reflection-probe-cache-max-size <size>`, default 8 GiB, same size syntax as `--cache-max-size` | none | tool-owned, refused (release reads no cache) |

## Open questions
- The probe dense-change cutoff's signal (a share of the map or of each probe's reach) and its threshold, measured on the routine fixture, and how probe parts pack into cache files — **delegated**: report in the plan of record
