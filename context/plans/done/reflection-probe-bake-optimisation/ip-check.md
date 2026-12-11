# reflection-probe-bake-optimisation — IP check

> **Engineering due diligence, not legal advice. 2026-12-07. Read at 20b82be30.** This compares published claims and dated prior art against the brief's techniques, to brief the owner and counsel. "Appears present", "appears absent" and "arguable" are engineering readings of claim text, not opinions on infringement, validity or freedom to operate. A negative search means "not found", never "clear". **Owner signed off 2026-12-07.** The counsel questions below stay open and do not block build.

Compared against `index.md` here, `plans/done/local-edit-warm-builds/research.md` §Reflection probes (its 2026-11-24 IP read) and `build_pipeline.md` §Build Cache (the SH records' IP shape). Builds on `plans/done/reflection-probes/ip-check.md`, `plans/done/reflection-probe-fluid-pass-performance/ip-check.md` and `plans/done/glossy-world-reflections/ip-check.md`, and does not redo them.

**Sources and confidence.** Three research passes, 2026-12-07.
- Google Patents pages answered; one pass met HTTP 503 near its end, and its query endpoint was blocked in another. Searches were therefore web searches, not filtered by patent class or assignee.
- The fetch tool returned some claims as close paraphrase, not verbatim text. WO2026113651A1's claims 10–14, and their dependence on claim 1, were read only as paraphrase.
- CN117710570A's dependent claims are unread.
- Filings from the last 18 months are invisible to any search.

## Techniques under review

| # | Element |
|---|---|
| R1 | The offline compiler captures each reflection probe by tracing rays from a fixed capture point and shading hits from baked data |
| R2 | Per primary ray it stores a record: outcome kind (miss, hit, leak guard, fill) and stable triangle id. A fill also names, by stable identity, the brush side that set its distance and, when different, the side that shaded it. Per probe it keeps a summary of hit faces' stable ids. No texture, material, normal, colour, distance or per-light value |
| R3 | After a light-only edit, a later compile re-intersects each recorded ray with its triangle, re-traces shadow rays and re-shades. The tile is byte-identical to a fresh capture |
| R4 | After a geometry edit, it re-traces only rays whose segments cross a changed triangle's padded box |
| R5 | Records live only in the compiler's build cache, never in the PRL. The runtime never rewrites or re-shades a tile; live lighting stays a post-sample ratio from the per-probe share table |
| E1 | Capture reach at bake fidelity `low` only: primary rays clip at twice the probe's box corner, or at the larger of an author distance and the box corner. Clipped rays store as a miss. `--release` captures full reach. **Note (2026-12-09):** retired; no longer shipped; every probe captures at full reach |
| E3 | Authored tile size per build, and an exact prefilter that skips source blocks outside the filter lobe while keeping the same taps |

## Summary

| Reference | Status as shown | Closest claim and element | Reading | Confidence |
|---|---|---|---|---|
| **Tencent WO2026113651A1** (CN122115679A) | PCT pending; priority 2024-11-28; published 2026-06-04. US due about 2027-05-28, EP about 2027-06-28 | **1:** parallax-correct the probe from object position and camera viewpoint, collect illumination through it, take the object's texture image, compute pixel colours, render a reflection image. **10:** update the probe's collected illumination when position or in-range lighting changes. **11–13:** refresh stored "texture information" and recompute colour; 13 on a light change. **14:** polyhedral faces updated in turn | The compiler performs no claim-1 step. 10–13 depend on 1. The description is runtime throughout: it refreshes one face every 10 frames, offered as a way to avoid baking cube maps by hand. Arguable: a warm compile read as 10/13's update of a probe the runtime later uses under 1. Against it: the re-shaded tile equals a fresh capture, and compiler and runtime are different actors. For E1, a clipped texel reads as beyond the box, not a hit, which moves away from claim 2. **Note (2026-12-09):** the E1 part is retired; no longer shipped; every probe captures at full reach | Medium |
| **NVIDIA US8633927B2** | Granted 2014-01-21; priority 2006-07-25; Google shows active to 2027-06-08 | **1:** a GPU-accessible object-indexed cache stores lighting contributions per object point with their inputs; after a user's lighting change, a GPU re-render reuses results whose inputs match | Appears absent: entries hold whole encoded probe tiles, not per-point or per-light results; records store no lighting value; the compiler runs on the CPU. Bears on R3 more than R4. **Note (2026-12-09):** each entry also stores, kept in one isolated part of the entry (`EntryShare`), by owner ruling 2026-12-08 (see `plan.md`): per stored slot (up to K = 4, `REFLECTION_PROBE_LIGHTS_PER_PROBE` in `level-format`), the light's reference RGB value at the capture's reference state and its per-lobe shares, with each light named by its rank among the lights the probe's shading reads, not a roster index; plus a share report used only for the build log: how many animated lights the capture saw, the fraction of their captured light the stored slots hold, and each stored slot's fraction of the probe's whole captured light. No per-point value is stored, and no per-light value outside `EntryShare`. Reuse is still decided by key digests on the CPU | Medium |
| Tencent US12293451B2 | Granted; priority 2021-04-02 | Runtime light change applied as transfer parameter × coefficient | Appears absent: no runtime relight. Per-light stored values would move closer; R2 stores none. **Note (2026-12-09):** true of records and summaries; entries now store per-light values in `EntryShare` (see the US8633927B2 row and fence 7; by owner ruling 2026-12-08), and counsel question 7 asks about it. **Note (2026-12-09):** "no runtime relight" describes the record and re-shade technique only. The engine has relit probes at runtime since `reflection-probes` shipped: baked per-light lobe shares × current / reference value. That runtime step is charted against claim 1(c) in `plans/done/reflection-probes/ip-check.md` and is its counsel question; this brief adds no runtime step | Medium |
| Tencent US20250218111A1 | Pending; priority 2023-03-21 | Independent 1, 10, 19: on a scene content change, voxelise, select voxels, update their light and viewpoint light. Dependents add camera-distance selection, weighted sums, screen probes and corrections | Appears absent: runtime throughout. No dependent claim reaches an offline re-bake, the shipped SH warm path included | Medium |
| Tencent WO2025138826A1 | Published 2025-07-03; priority 2023-12-25; a US entry (19/562,410) listed, unconfirmed | 1: bake each node of a scene tree whose element counts meet a baking condition, over the node's, ancestors' and descendants' elements | Appears absent: per-probe content keys, no tree, no count condition. No claim covers edits, caching, distance, quality or resolution | Medium-high |
| miHoYo CN117710570A | Priority 2023-12-18 | 1: runtime, on-demand probe update selected by ray intersection, called during rendering | Appears absent on claim 1. Dependent claims unread | Low |
| 粒界 CN116758208A | Pending; priority 2023-06-02; cited in the WO search | Runtime probe cube map, updated periodically or prebaked | Appears absent: no stored hit data | Medium |
| Nintendo US20250245909A1 | — | Rays past a first distance, in runtime screen-space reflection | Appears absent for E1: runtime SSR, not capture. **Note (2026-12-09):** E1 retired; no longer shipped; every probe captures at full reach | Medium |
| Crytek US20140327673A1 | Abandoned 2017 (prior record) | Recompute only intersections tied to an edit | Prior art for R4 | Medium |

No filing found claims any of:
- an offline bake that stores per-probe-texel triangle ids and re-shades them in a compiler;
- a probe capture distance tied to the probe's box;
- a preview-versus-final probe bake tier.

## Prior art

| Source | Date | What it shows |
|---|---|---|
| Séquin and Smyrl, "Parameterized Ray-tracing", SIGGRAPH | 1989 | Per-pixel shade expressions re-evaluated for new lights without re-tracing (R3) |
| Bala, Dorsey and Teller, EGWR | 1999 | An edit's bounding box tested against cached ray segments, re-tracing only those it crosses (R4) |
| Pellacini et al., Lpics (Pixar), SIGGRAPH | 2005 | Offline cache of position, normal and material per pixel, relit interactively (R3) |
| AMD CubeMapGen | about 2005–06 | Filtering only the texels inside each face's bounding box of the filter cone (E3) |
| McAuley, "Rendering the World of Far Cry 4", GDC | 2015 | Cube-map G-buffer, albedo and normal, relit every frame at runtime |
| Unity Reflection Probe, 5.3 | 2015-12 | Per-probe near/far "Clipping Planes" and per-probe resolution (E1, E3) |
| Final Fantasy XV, SIGGRAPH | 2016 | Describes runtime-relit mini-G-buffer cube maps as prior work |
| The Division, GDC | 2016 | Surfel lists per probe, relit every frame |
| Call of Duty: Infinite Warfare | 2017 | Probe colour rescaled by ambient SH, the shape of the shipped share ratio |
| Red Dead Redemption 2 (analyses) | 2018 | Thin G-buffer per probe, interiors prebuilt and streamed, relit on time-of-day change |
| Unreal Lightmass Preview to Production; Source 2 "Preview Baked Lighting" | Unreal 4.26 docs and earlier | Preview-versus-final bake tiers (E1) |
| Unreal "Reflection Capture Resolution" | project setting | Authored probe resolution, default 128 (E3) |
| Godot ReflectionProbe `max_distance`, 4.0 docs | 2023-03 | A capture distance that "is always at least equal to the probe's extents", the brief's floor rule with extents for farthest corner (E1) |
| Shake (ICFP 2012); "Build Systems à la Carte" (ICFP 2018); Unity GI cache (2018.3); UberBake (TOG 2020) | 2012–2020 | Dependency-keyed incremental builds and bakes |

**Correction to a prior record.** `plans/done/reflection-probe-fluid-pass-performance/ip-check.md` says McAuley's Far Cry 4 slide text has no cube-map G-buffer. The archive.org full text describes one, possibly from speaker notes. The owner accepted the archive.org text as the source, and the row was corrected at this brief's promotion (2026-12-07).

## Summary scope

The summary keeps stable face ids only (owner, 2026-12-07). Storing the lighting-structure ids its hits read would step outside fence 1: those are what shading read, not what a ray reached.
- A chunk cell resolves to a set of lights, against the SH records' IP shape, which allows no per-sample list of lights (`build_pipeline.md` §Build Cache).
- A lightmap block id addresses a texture, the weakest point against WO claims 11–13.
- Claim 10's update condition reads on the face-id summary and a widened one alike, and still depends on claim 1.

The compiler therefore derives lighting structures from the faces when it compares builds, accepting a slight superset of re-captures.

## Fences

1. A record names only what a ray reached: outcome kind and stable triangle id. A fill adds the stable ids of the brush side that set its distance and, when different, the side that shaded it. A summary holds stable face ids only. Neither stores texture, material, normal, colour, distance or per-light value (WO claim 13's "texture information"; '451's per-light values). **Note (2026-12-09):** true of records and summaries; entries store per-light values in `EntryShare` (see fence 7 and the US8633927B2 row; by owner ruling 2026-12-08), and counsel question 7 asks whether '451 reaches that.
2. Shadow rays re-trace on every re-shade and are never stored as visibility.
3. Re-shade runs only in the compiler process, never triggered by game light state. Its output equals a fresh capture.
4. Records never reach the PRL, and the engine never reads them. Tiles are fixed after compile. Live lighting stays the post-sample ratio (`rendering_pipeline.md` §7.3a, Per-probe sums).
5. Every affected probe's tile is rewritten whole within one compile. No update is spread across compiles or scheduled per face or octant (WO claim 14).
6. Effective reach depends only on the author value and the probe's own box from its capture point. No camera, viewpoint, player or runtime state enters it. Only the compiler clips, at `low`. **Note (2026-12-09):** retired; no longer shipped; every probe captures at full reach.
7. Until about 2027-06-08 (US8633927B2), an entry holds its probe's whole encoded output. No entry or record stores per-surface-point or per-light results or their inputs. Reuse is decided by key digests in the compiler, never on the GPU. **Note (2026-12-09):** each entry also stores, kept in one isolated part of the entry (`EntryShare`), by owner ruling 2026-12-08 (see `plan.md`): per stored slot (up to K = 4, `REFLECTION_PROBE_LIGHTS_PER_PROBE` in `level-format`), the light's reference RGB value at the capture's reference state and its per-lobe shares, with each light named by its rank among the lights the probe's shading reads, not a roster index; plus a share report used only for the build log: how many animated lights the capture saw, the fraction of their captured light the stored slots hold, and each stored slot's fraction of the probe's whole captured light. No per-point value is stored, and no per-light value outside `EntryShare`. Reuse is still decided by key digests on the CPU. A fourth per-probe part, a filing, holds only two key digests (the geometry stamp and the derived-input digest) naming where the probe's summary and entry were filed; it holds no lighting value.
8. Re-read WO2026113651A1 when its US and EP filings publish (about 2027-05/06), above all for a new independent claim on light-change re-shading without claim 1's render steps. Confirm WO2025138826A1's US entry and watch for claims that drop its tree-and-count condition.

## For counsel

1. Is a compiler-side re-shade, whose output equals a fresh capture, an "update of the collected illumination" under WO 10/13, when the runtime that performs claim 1 is a different actor on a different machine?
2. Does a re-capture decision keyed on lighting structures derived from face ids change the claim-10 reading against face ids alone?
3. Does naming a fill's covering brush sides, identities rather than surface data, stay outside claim 13's "texture information"? (Owner chose it over re-tracing fill rays, 2026-12-07.)
4. Does US8633927B2 claim 1 reach a CPU build cache keyed on input digests whose entries are whole probe tiles? Does its 2027-06-08 expiry make the question moot? **Note (2026-12-09):** each entry also stores, kept in one isolated part of the entry (`EntryShare`), by owner ruling 2026-12-08 (see `plan.md`): per stored slot (up to K = 4, `REFLECTION_PROBE_LIGHTS_PER_PROBE` in `level-format`), the light's reference RGB value at the capture's reference state and its per-lobe shares, with each light named by its rank among the lights the probe's shading reads, not a roster index; plus a share report used only for the build log: how many animated lights the capture saw, the fraction of their captured light the stored slots hold, and each stored slot's fraction of the probe's whole captured light; no per-point value is stored, and no per-light value outside `EntryShare`, and reuse is still decided by key digests on the CPU. So ask: does claim 1 reach a CPU build cache keyed on input digests whose entries hold whole probe tiles plus that per-light share table and the log-only share report?
5. Is Godot's extents floor (2023) enough art for the farthest-corner variant? **Note (2026-12-09):** moot; the reach it concerns is retired; no longer shipped; every probe captures at full reach.
6. Do CN117710570A's dependent claims reach offline re-bakes?
7. The runtime share ratio is counsel's question in `plans/done/reflection-probes/ip-check.md`. Does caching the same per-light share table in a CPU build cache, inside per-probe entries beside the whole encoded tiles and reused only when key digests of all inputs match, add anything under Tencent US12293451B2 beyond that shipped runtime step?
