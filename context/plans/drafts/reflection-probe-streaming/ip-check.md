# reflection-probe-streaming — IP check

> **Owner signed off 2026-12-09.** Engineering due diligence, not legal advice. 2026-12-09. Read at f3fccfc6f.** This compares the brief's new runtime elements against published claims and dated prior art, to brief the owner and counsel. "Appears present", "appears absent" and "arguable" are engineering readings of claim text, not opinions on infringement, validity or freedom to operate. A negative result means "not found", never "clear".

Compared against `index.md` and `research.md` here (Decisions as they stood at this read; the brief is under revision). Builds on, and does not redo: `plans/done/reflection-probes/ip-check.md` (*probes check*), `plans/done/fluid-ssr-reflections/ip-check.md` (*SSR check*), `plans/done/planar-water-reflections/ip-check.md` and `plans/done/planar-water-spike/planar-water-spike-contract.md` (*spike contract*), `plans/done/glossy-world-reflections/ip-check.md` (*glossy check*), `plans/done/reflection-probe-fluid-pass-performance/ip-check.md` (*sums check*), `plans/in-progress/reflection-probe-bake-optimisation/ip-check.md` (*bake check*), and `rendering_pipeline.md` §7.3a.

**Sources and confidence.** Claim text marked *verbatim* was extracted from Google Patents page HTML on 2026-12-09: English for US filings, Google's machine translation for CN and WO, with the Chinese original kept where it carries the reading. Rows not so marked rest on the prior records above. Google Patents' query endpoint was blocked this session, so new searches were web searches plus direct page fetches, in English and Chinese, without assignee, class or inventor filters: recall is thin. Not reached: Espacenet, CNIPA, Patentscope, GDC Vault, Epic's engine source and docs, web.archive.org. No certified translation was read. Filings from the last 18 months are invisible to any search.

## Elements under review

| # | Element |
|---|---|
| S1 | **Residency.** Slot pools, one per class (water, world-face), each sized once at load from a bound the compiler stores. Which compile-time-fixed probes are resident follows the camera cell's id-51 list and the level's compiled pins: visible cells, then portal-path lead, mandatory within L, optional beyond. Hysteresis and eviction follow the SH controller. A probe is never moved, re-captured or re-shaded; only its residency changes |
| S2 | **Reflection distance.** Engine-owned, world-face probes only. A glossy fragment's probe term and floor SSR fade to 0 over a band by camera-to-fragment distance. A world-face probe whose bound faces all lie past the distance from the camera cell's bounds is never demanded. The compiler stores the distance in section 54's header and uses it in a per-cell fit that drops probes at build time. Water has none |
| S3 | **Miss policy.** A face whose probe is not resident renders exactly as a face bound to no probe: probe term, SSR layer and planar probe fill drop. On install the whole stack fades 0→1 over a fixed engine duration. No other probe fills the miss |
| S4 | **Planar under residency.** Candidacy and selection read bindings only, never residency (owner ruling, 2026-12-09; brief, Miss policy). The mirror's probe fill fades with the stack |
| S5 | **Sums.** The live-lighting sums pass covers every resident slot on every dispatching frame |
| S6 | **Tiles.** Read positionally from the open PRL and uploaded as stored; fixed after compile |

## Carried fences

Quoted verbatim from their sources. Each still holds under the brief as read.

| # | Fence | Source | Avoids |
|---|---|---|---|
| a | "Probes placed and captured at compile time; never placed by or moved with the camera" | probes check §4 | WO 4–9 |
| b | "Routing and selection read only whether a face binds a probe (Tencent WO2026113651A1 claim 15)." | `rendering_pipeline.md` §7.3a Planar layer, IP rules | WO 15 |
| c | "The mirror always draws the static world; any planar/probe split is by distance only (NetEase CN117496039A)." Origin: "Split planar from probe by **distance only** (D, R). The mirror always draws the static world, never only dynamic content." | §7.3a Planar layer, IP rules; spike contract row 1 | NetEase CN117496039A |
| d | "Every installed probe, every dispatching frame. No probe, face or lobe subset is amortised across frames (WO claim 14)." | §7.3a Per-probe sums, IP rules | WO 14 |
| e | "The sums never write a probe tile, the share table or any record the capture owns (Tencent WO2026113651A1 claims 10, 13, 19)." | §7.3a Per-probe sums, IP rules | WO 10, 13, 19 |
| f | "Never rewrite, re-shade or time-slice the stored tile at runtime; live lighting stays a post-sample scalar ratio" | probes check §4 | WO 10–14, 19 |
| g | "Capture-shadow water draws **no** term, rather than being filled" | probes check §4 | WO 15–18 |
| h | "Probe binding is hard and per face; no lookup-direction value picks the probe or the axis. The capture shadow is withheld, never filled from SH, a lightmap, screen space or another probe." | §7.3a Glossy world faces, IP rules | WO 15–18 |
| i | "SSR never reads s, the distance tile or probe colour: the pass binds no probe colour or distance array and reaches no capture-shadow function, and F·c·SSR is the same at every s." | §7.3a Screen-space layer, IP rules | WO 15 |
| j | "Mask, resolve and weight cut on coverage, occlusion and distance, never Fresnel or view direction (Microsoft US10586375B2)." Also: "The march and c read no ray- or view-direction quantity." | §7.3a Planar and Screen-space IP rules | Microsoft '375 / '720 |
| k | "Records never reach the PRL, and the engine never reads them. Tiles are fixed after compile." | bake check, fence 4 | WO 10–13 |
| l | "Effective reach depends only on the author value and the probe's own box from its capture point. No camera, viewpoint, player or runtime state enters it. Only the compiler clips, at `low`." | bake check, fence 6 | Camera-dependent capture (bake check E1) |
| m | "Until about 2027-06-08 (US8633927B2), an entry holds its probe's whole encoded output. No entry or record stores per-surface-point or per-light results or their inputs. Reuse is decided by key digests in the compiler, never on the GPU." | bake check, fence 7 | NVIDIA '927 |

## Documents

| Document | Applicant | Priority | Status (Google Patents, 2026-12-09) | Read |
|---|---|---|---|---|
| WO2026113651A1 / CN122115679A | Tencent; inventor 顾得桢 | 2024-11-28 | Pending. **EP regional phase entered 2026-08-19** (EP 25896947). No US national phase listed (deadline ≈2027-05-28). CN: publication only | Verbatim, machine translation |
| US20250218111A1 / EP4583060A1 | Tencent | 2023-03-21 | Pending; non-final rejection mailed 2026-08-05 | Verbatim |
| CN117496039A | NetEase | 2023-11-07 | Pending; substantive examination from 2024-02-23; no foreign family seen | Verbatim, machine translation |
| US8633927B2 | NVIDIA | 2006-07-25 | Granted; 12th-year fee paid 2025-06-20; expires 2027-06-08 | Verbatim |
| **US11195250B2** (new) | Unity Technologies (from Graphine) | 2014-11-03 | Granted 2021-11-17; 4th-year fee paid 2025-05-13. Continuation of the national stage of PCT/EP2015/075249 (filed 2015-10-30), so expiry ≈2035-10-30 plus any adjustment. Family EP3016075A1, EP3216011A1 | Verbatim |
| **CN114549723B** (new) | Perfect World | 2021-03-30 | Granted 2025-02-18, CN only; licence recorded 2022-09-02 | Verbatim, machine translation |
| **US7884830B1** (new) | NVIDIA | 2006-07-12 | Granted; Google shows expiry 2028-10-14 | Verbatim |

URLs: `https://patents.google.com/patent/<number>/en`.

Screened and set aside, each appearing absent on an element the brief lacks: miHoYo CN117710570A (granted 2026-10-27; selects probes to re-light, not residency); Imagination GB2571656B (per-frame ray-traced probe updates); Primal Space US9489762B2 family (server-to-client mesh delivery from silhouette-wedge visibility); NVIDIA US10008034B2 and US12614345B2 (server-computed lighting, light-field deltas); Google US8654124B2 (temporal LOD texture fade; lapsed 2022-03-28, so free art for S3).

Not found: any claim on a timed fade-in of streamed reflection data, rendering a non-resident probe as unbound, a camera-to-fragment fade spanning probe and SSR, or a per-cell build-time probe budget.

## Tencent WO 4–10 in claim text

Verbatim (machine translation):
- **4:** "Obtain the position of the virtual camera in the virtual scene; The reflection probe is generated based on the position of the virtual camera." (基于所述虚拟相机的位置，生成所述反射探针)
- **5:** "In response to the virtual camera's position changing from a first position to a second position, the position of the reflection probe is updated based on the second position of the virtual camera."
- **6:** "In response to the difference reaching a difference threshold, the position of the reflective probe is updated."
- **7:** "the virtual scene is divided into at least two grid cells … In response to the virtual camera changing from being in the first grid cell to being in the second grid cell, the position of the reflective probe is updated based on the second grid cell."
- **8:** "Obtain the duration for which the virtual camera is in the grid cell; When the duration reaches the target duration, the position of the reflection probe is updated."
- **9:** attributes "the type, size, sampling range, and intensity"; "the reflection probe is generated at the associated location of the virtual camera."
- **10:** "When the update condition of the reflection probe is met, the illumination information collected by the reflection probe is updated", the condition being a change in "the relative positional relationship between the parallax-corrected reflection probe and the virtual objects within the target range" or in "the light at virtual objects within the target area".

The description fixes what "generate" and "update the position" mean:
- ¶0106: with no probe in the scene, generate one "based on the position of the virtual camera"; "when there are already reflection probes in the virtual scene, the process … is simply to directly obtain the already generated reflection probes."
- ¶0107: generated "at the associated position of the virtual camera", meaning "the surrounding area of the virtual camera".
- ¶0123: a grid-cell update "is to place the reflection probe at the associated position of the second grid cell", around or in the middle of that cell.
- **¶0132, the passage closest to slot reuse:** a position update may place "the original reflection probe in the new position", or delete "the original reflection probe" and generate "a new reflection probe at the new position". The new position is an associated position of the camera's second position, the second grid cell or the camera's real-time position.
- ¶0214: the method "automatically maintains a globally unique reflection probe", so artists need not "manually place hundreds or thousands of reflection probes", and VRAM falls "from several hundred probes to one". ¶0112, ¶0126 and ¶0131 contrast it with "related technologies" that place "a large number of reflection probes".

The application names many pre-placed probes as its related art. The brief is that arrangement, with residency added.

## Readings

| Element | Reference and claim | Reading | Confidence |
|---|---|---|---|
| S1 | WO 4, 9 | Appears absent: every probe's capture point and box come from the compiler; none is generated at "the associated position of the virtual camera" | Medium-high |
| S1 | WO 5, 6 | Appears absent: no probe's position changes on a camera displacement; demand reads the camera cell, not a displacement threshold | Medium-high |
| S1 | WO 7 with ¶0132 | **Closest reading. Arguable.** The trigger matches: demand recomputes when the camera changes cell, and an eviction plus install could be argued as deleting a probe and generating one "at the new position". Absent on a plain reading: 7 depends on 4; the installed probe's position comes from the PRL, not from "the associated position of the second grid cell"; readers address probes by level probe id, whose position never changes, so a slot is storage, not "the reflection probe". Counsel question 1 | Medium |
| S1 | WO 8 | Appears absent: hysteresis delays eviction after a probe leaves demand; nothing happens because the camera stayed in a cell | Medium-high |
| S1 | WO 10, 19 | Appears absent: no probe's collected colour changes; a slot passes from one probe to another whole, and the bytes it receives are the PRL's. Arguable only if a slot is read as "the reflection probe" | Medium |
| S1 | WO 14 (paraphrase): polyhedral faces updated in turn over periods | Appears absent: one install moves a whole record; no reader sees a part (brief, Install ordering) | High |
| S1 | NVIDIA US8633927B2 cl. 1, verbatim: lighting results stored "in a 3D graphics object-indexed cache on a per-3D graphics object point basis … further to store one or more input values", reused on re-render after "a lighting change specified by a user" | Appears absent: slots hold whole encoded tiles, no per-point result and no stored input; installs follow camera demand, never a lighting change | High |
| S1 | Tencent US20250218111A1. Independents 1, 10, 19, verbatim: "performing voxelization processing on a virtual scene … selecting at least one voxel … in response to the content change … updating light information carried in the at least one selected voxel". Dependents 2–3, 11–12, 20 only choose voxels: "determining a voxel distance between the camera position and the voxel position; and selecting at least one voxel … based on the voxel distance" | Appears absent: every claim needs voxelisation and a light update on a scene change; the camera-distance dependents select voxels to relight and cannot stand apart | High |
| S1 | **Unity US11195250B2** cl. 1, verbatim: "analyzing the received data using a plurality of predictors, the analyzing including applying a different prediction scheme according to each predictor … to identify a predicted set of subregions belonging to streamable objects …; combining the predicted sets of subregions into a working set …, the combining based on an analysis of output from each predictor; determining priorities of steering instructions for loading subregions of the working set into a streaming cache memory …, the determining of the priorities based on an analysis of output from each predictor; and outputting the steering instructions to a streaming engine". Cl. 9: sets chosen "within a predetermined virtual distance from a position"; cl. 15: "selecting memory slots to be reused" | **Arguable** on predictors (Visible, Pinned, Lead, Band and Hysteresis all derive from one id-51 list, pins and the relation), on "subregions" (the description means LOD tiles of textures or models), and on combining and priorities "based on an analysis of output from each predictor" (fixed class ranks; leans absent if the phrase needs each predictor's output inspected). Prioritised loading into a cache and slot reuse appear present. **Not new to this brief:** the same structure is the shared cell-demand stage SH and lightmap streaming already ship on, uncharted until now. Counsel question 5 | Low-medium |
| S1 | **Perfect World CN114549723B** cl. 1, verbatim: "Arranging a probe grid for spatial voxels …; Update the lighting probe of the corresponding viewpoint position … and capture the lighting information of the viewpoint position; … a resource texture and an indirect texture, wherein the resource texture has a storage structure composed of a plurality of textures having the same block size layout … used to implement indirect addressing …, and the hierarchical relationship of the probe data … is recorded in the indirect texture"; the GPU samples "according to the position information of the surface sampling points" | Appears absent: no voxel probe grid, no capture at the viewpoint, a flat id→slot map with no hierarchy, a lookup keyed by the face's binding rather than a sample position. The equal-block pool with indirection is the one shared element | Medium-high |
| S1 | NVIDIA US7884830B1 cl. 1, verbatim: "utilizing another cube map texture as an address map in which said graphics processor utilizes an intersection of a three-dimensional vector with a face of said another cube map texture to identify texture coordinates within said array of cube map textures" | Appears absent: the map is indexed by probe id, never by a direction through an address cube map; tiles are octahedral | Medium-high |
| S2 | NetEase CN117496039A cl. 1, verbatim: "acquiring a static object and a dynamic object positioned in front of a reflecting object, and generating a plane reflecting map of the dynamic object; sampling the static object by using a reflection probe …; … mixing the target plane reflection map and the reflection probe map" | Appears absent: the split is by object class, planar for dynamic objects only. World faces have no planar layer (§7.3a Glossy world faces), water has no reflection distance, and the mirror draws the static world. The whole glossy stack fades together | Medium-high |
| S2 | Microsoft '375 / '720 (verbatim, SSR check §3): "determining whether the reflection ray … is reflected back to a virtual camera position" | Appears absent: the fade reads camera-to-fragment distance, a position, as planar's R does; no direction quantity, branch or select | High |
| S2 | WO 4–9; bake fence l | Appears absent: the compile fit reads cell bounds, not a camera pose; drops are level-wide and fixed in the PRL; the distance clips no capture ray and changes no tile | Medium-high |
| S3 | WO 15–18 (paraphrase): if an occluder lies toward the intersection, complete the collected lighting (17: move the probe; 18: preset lighting library) | Appears absent: a miss is keyed to residency, not to an obstruction test, and nothing fills it: no other probe, no SH. The fade is a weight on the stack from install time alone, never a fill | Medium-high |
| S3 | SSR fence i | Holds: the fade multiplies F for the stack; SSR's coefficient gains no s, distance tile or probe colour | High |
| S4 | Fence b; WO 15 | Holds literally: candidacy and selection read bindings, never residency. A non-resident face shuts the reflecting gate (§7.3a Planar Gate: "it needs a probe-bound face"), so planar and probe drop and return together | Medium-high |
| S4 | Fence c; NetEase | Holds: residency never separates planar from probe; the split stays D and R | Medium-high |
| S5 | Fence d; WO 14; The Division (2016, sums check): "Relight two probe sectors every frame", art for amortised updates | Appears absent: no resident slot is skipped, rotated or budgeted. A non-resident probe has no reader, so leaving its sums unwritten amortises nothing. Arguable only if residency were ever chosen to spread sums cost | Medium-high |
| S6 | Fences f, k; WO 10–13; `resource_management.md` §9 (no runtime texture generation) | Appears absent: uploaded bytes equal the PRL's; no runtime re-shade, recapture or transcode | High |

## Prior art

Dates are publication dates; "local" means the quote was checked against the downloaded source text.

| Element | Disclosure | Date | Shows | Lacks |
|---|---|---|---|---|
| S1 | Funkhouser, "Database Management for Interactive Display of Large Architectural Models", Graphics Interface '96; tech report UCB/CSD-93-771 | 1993, 1996 | "precomputed cell-to-cell and cell-to-object visibility"; predicting observer motion to "pre-fetch objects from disk" into a bounded cache | Probes, GPU slots |
| S1 | Unity HDRP `ReflectionProbeCache.cs` and `TextureCache.cs`, Unity-Technologies/Graphics (path history from 2018-01-24; read at b6e7969d3, 2022-02-02) | 2018 | Fixed cubemap-array cache, id→slice dictionary, least-recently-used slice reuse, `-1` when no slice (local) | Frustum culling, not visibility; in-memory textures, re-convolved |
| S1 | Silvennoinen & Timonen, "Multi-Scale Global Illumination in Quantum Break", SIGGRAPH Advances | 2015 | "one thousand specular probes per level … stored in a global atlas"; "128-by-128 meter cells"; "global arrays per data type … streamed in and defragmented on the fly" (local) | Visibility-driven demand, stored bound |
| S1 | Stefanov & Gilabert, "Deferred Radiance Transfer Volumes" (Far Cry 3), GDC | 2012 | "a maximum of 51 sectors around the player loaded in memory at any one time" | Relit SH probes, radius-based; mirror deck, not confirmed as the GDC file |
| S1 | Unity Adaptive Probe Volumes, `ProbeReferenceVolume.Streaming.cs` (first commit 2022-02-18; read at 7ec51fcf, 2023-02-07) | 2022 | Fixed GPU pool, camera-distance score, `kMaxCellLoadedPerFrame = 10` (local) | SH probes |
| S1 | Unreal Engine 4 reflection captures (Epic docs; forum threads 2018-12-07 and 2019-08) | ≤2018 | "at most 341 reflection captures enabled at one time"; loaded sublevels' captures hold array slots | Primary source not read |
| S1 | Red Dead Redemption 2 analyses (bake check, Prior art) | 2018 | "interiors prebuilt and streamed" | — |
| S2 | Unity HDRP `HDProbe.fadeDistance` (in source from b0e436195, 2019-10-07; HDRP 8.1 API docs) | 2019 | "The distance at which reflections smoothly fade out before HDRP cut them completely" | Per probe; SSR not faded with it; not tied to loading |
| S3 | Majercik et al., "Scaling Probe-Based Real-Time Dynamic GI for Production", §7, arXiv 2009.10796 v1 | 2020-09-22 | Newly covered points "gradually transition between volumes as the camera moves" (local) | Spatial, not timed; other volumes fill |
| S3 | Google US8654124B2 (lapsed) | 2012 | "temporal level of detail fade … adjusting an interpolant value over time" | Texture LOD, not probes |

Against WO 4–8 themselves (validity, counsel's): Kaplanyan, "Light Propagation Volumes in CryEngine 3", SIGGRAPH Advances 2009 ("camera-attached" cascades; "One-cell 3D grid snapping for radiance volume movement"; local); Far Cry 3 DRTV, GDC 2012 (update when "the volume map has moved more than one texel in world space"); Godot SDFGI, commit 201d606b3, 2020-06-26 (cascade re-centres when the camera leaves `drag_margin`; local); NVIDIA RTXGI 1.1 blog, 2020-09-01 ("attach and center a single volume to a player or camera"; infinite scrolling); Majercik et al. §7.2, 2020-09-22 ("if it moves further from the center than the distance between two probes … a new plane of probes spawns in front of it"; local). All are irradiance or GI volumes, not reflection probes. Not found: a dated camera-generated reflection probe, or a dwell-time trigger (WO 8).

Not found: a dated statement that a missing probe renders as unbound, or a timed fade-in of a streamed reflection probe.

## Invariants

1. Residency never changes a probe's capture point, box, tiles, share row or face bindings. The bytes a slot receives are identical whatever the camera, pose or time.
2. A probe is never placed, generated, moved or re-captured at runtime. Demand chooses among compile-time probes only.
3. Readers address a probe by its level probe id. A slot is storage and has no position. No probe's capture point or box is derived from, or chosen relative to, the camera's position (WO 4–9, ¶0132).
4. Demand, ranking and eviction read cell-graph facts only: id-51 lists, lead depth, pins, priority and recency. None reads the distance from the camera point to a probe. The reflection-distance test reads the camera cell's bounds; the fade is a weight, never a selection.
5. Nothing installs, evicts or reorders because of how long the camera has stayed in a cell (WO 8). Hysteresis times a probe's absence from demand, not the camera's stay.
6. The level-id→slot map is a flat table keyed by level probe id, holding no probe hierarchy, and is resolved from a face's binding, never from a sample position (CN114549723B).
7. An install moves one probe's whole record. No reader resolves a map entry to a slot until that slot holds the entry's probe complete; no face, octant, lobe or mip of a record installs across frames as a schedule.
8. The reflection distance weights by camera-to-fragment distance alone: no view or ray direction, Fresnel, s, distance tile or probe colour enters the fade, and it never branches between techniques.
9. The reflection distance applies to world-face probes only and fades the whole glossy stack, probe term and floor SSR together. Water never gains one, so it never touches the planar/probe split.
10. The compiler's per-cell fit reads cell bounds and bindings, never a camera pose. It drops probes level-wide, writes the result into the PRL, and never clips a capture ray or alters a kept tile.
11. A miss is keyed to residency alone, never to an occlusion or capture-shadow test. It draws as unbound: no probe, SH, lightmap or screen-space value fills it.
12. The install fade reads install time and the scene clock only. It multiplies the stack's weight, never a tile, share or sum, and it reads no s.
13. Planar candidacy and selection read bindings only. Residency gates planar and probe together through the reflecting gate; no state shows one while residency withholds the other.
14. The sums pass covers every resident slot on every dispatching frame. Residency is never chosen to bound or spread sums work, and a slot's sums are written each frame before any reader of that frame.
15. Tiles are read from the PRL and uploaded as stored. The runtime never writes, re-shades, recaptures or transcodes a tile. Residency is local presentation state and stays off the wire.
16. Until about 2027-06-08, slots hold whole encoded probe records only: no per-point or per-light result or its inputs, and no reuse decided by a lighting change (US8633927B2).

## For counsel

1. WO 7 with ¶0132: is installing a compile-time probe's stored record into a GPU slot, after the camera changes grid cell, "deleting the original reflection probe, and generating a new reflection probe at the new position", when that position comes from the level file and not from the camera or the cell? Claim text above is Google's machine translation; certified text needed.
2. WO 10 / 19: is a GPU slot passing from one fixed probe to another "updating the illumination information collected by the reflection probe"?
3. CN117496039A: on grant, confirm claim 1 keeps its object-class split (planar map of dynamic objects, probe for static).
4. US8633927B2: confirm a fixed GPU pool of whole encoded tiles, filled by camera demand, is not its "object-indexed cache", or that the 2027-06-08 expiry makes it moot before ship.
5. US11195250B2 (Unity): does a fixed-rank union of baked, visibility-derived target classes meet "a plurality of predictors … applying a different prediction scheme" and "combining … based on an analysis of output from each predictor"? The answer bears on the shipped SH and lightmap streaming as much as on this brief. Prior art to weigh: Funkhouser 1993/1996; id Tech 5 virtual texturing (not re-read).

US20250218111A1 needs no counsel question: every claim requires voxelisation and a light update on a scene change.

## Re-read watch

- WO2026113651A1: EP 25896947 entered 2026-08-19; read its claims when the EP publishes them or on any amendment. US national phase ≈2027-05-28; re-read 4–10 and 14 for claims on camera-driven probe availability or slot reuse.
- CN122115679A: no examination request listed at 2026-12-09.
- US20250218111A1: non-final rejection 2026-08-05; re-read on allowance.
- CN117496039A: in examination; re-read on grant.
- US11195250B2: active to ≈2035-10-30; watch for continuations in the family.
- US8633927B2: active to about 2027-06-08.
- Microsoft EP3756162: intention to grant 2026-07-16 (announced 2026-08-19); no B1 yet; opposition runs nine months from the mention of grant (SSR check §9; planar check).
- Nintendo US20250245909A1 (glossy check §7, Watch): **notice of allowance mailed 2026-11-09**; read the claims as granted. Published claim 1 needs a second depth buffer for a first type of object.
