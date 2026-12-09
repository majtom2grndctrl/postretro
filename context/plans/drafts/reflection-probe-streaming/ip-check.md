# reflection-probe-streaming — IP check

> **Engineering due diligence, not legal advice. 2026-12-09. Read at f3fccfc6f.** This compares the brief's new runtime elements against references already charted in the repo, to brief the owner and counsel. "Appears present", "appears absent" and "arguable" are engineering readings of claim text, not opinions on infringement, validity or freedom to operate. No new search was run. A negative result means "not found", never "clear".

Compared against `index.md` and `research.md` here (Decisions as they stood at this read; the brief is under revision). Builds on, and does not redo: `plans/done/reflection-probes/ip-check.md` (*probes check*), `plans/done/fluid-ssr-reflections/ip-check.md` (*SSR check*), `plans/done/planar-water-reflections/ip-check.md` and `plans/done/planar-water-spike/planar-water-spike-contract.md` (*spike contract*), `plans/done/glossy-world-reflections/ip-check.md` (*glossy check*), `plans/done/reflection-probe-fluid-pass-performance/ip-check.md` (*sums check*), `plans/in-progress/reflection-probe-bake-optimisation/ip-check.md` (*bake check*), and `rendering_pipeline.md` §7.3a.

**Sources and confidence.** Every claim reading below rests on those records. WO2026113651A1's claims were read there from machine translation, mostly as close paraphrase; CN117496039A at abstract level only; US20250218111A1 and US8633927B2 as summaries in the bake check. Where a reading needs claim text the repo does not hold, it says so and goes to counsel. Filings from the last 18 months are invisible to any search.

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

## Readings

| Element | Reference and claim (as held in the repo) | Reading | Confidence |
|---|---|---|---|
| S1 | WO 4–9 (paraphrase, probes check §1): "Generate the probe based on the camera position; move it when the camera moves past a threshold, changes grid cell, or dwells" | Appears absent: position, box, capture and bindings are fixed in the PRL; the camera picks which stored probes occupy GPU slots. **Closest new element of the brief.** Demand recomputes on a camera-cell change with hysteresis, the same triggers the claims name for moving a probe. Arguable only if "generate" reaches making a stored probe available. Claim text needed: counsel | Medium |
| S1 | WO 10, 19 (machine translation, sums check): update the collected illumination "When the update condition of the reflection probe is met", condition including relative position change | Appears absent: no probe's collected colour changes; a slot passes from one probe to another whole. Arguable if a slot is read as "the reflection probe" | Medium |
| S1 | WO 14 (paraphrase): polyhedral faces updated in turn over periods | Appears absent: one install moves a whole record; no reader sees a part (brief, Install ordering) | Medium-high |
| S1 | NVIDIA US8633927B2 cl. 1 (bake check summary): GPU-accessible object-indexed cache of per-point lighting with inputs, reused after a lighting change when inputs match | Appears absent: slots hold whole encoded tiles, no per-point or per-light result, no stored inputs; reuse follows camera demand, never a lighting change | Medium |
| S1 | Tencent US20250218111A1 (bake check summary): independent 1, 10, 19 voxelise and update light on a scene content change; "Dependents add camera-distance selection" | Appears absent on the independents: no voxels, no light update, no scene-change trigger. The dependents' camera-distance element now has a runtime analogue in demand; dependent claim text is not in the repo: counsel | Low-medium |
| S1 | Prior art | Red Dead Redemption 2 analyses (2018): "interiors prebuilt and streamed" (bake check, Prior art). PostRetro's own SH and lightmap streaming are design precedent, not dated art | — |
| S2 | NetEase CN117496039A (abstract, SSR check §5): static from probe, dynamic from planar | Appears absent: world faces have no planar layer (§7.3a Glossy world faces: "Very high and ultra add no planar layer to world faces"), and water has no reflection distance, so it never splits planar from probe. The whole glossy stack fades together | Medium (abstract only) |
| S2 | Microsoft '375 / '720 (verbatim, SSR check §3): "determining whether the reflection ray … is reflected back to a virtual camera position" | Appears absent: the fade reads camera-to-fragment distance, a position, as planar's R does; no direction quantity, branch or select | High |
| S2 | WO 4–9; bake fence l | Appears absent: the compile fit reads cell bounds, not a camera pose; drops are level-wide and fixed in the PRL; the distance clips no capture ray and changes no tile | Medium-high |
| S2 | Tencent US20250218111A1 dependents | As S1: never-demanded probes are residency, not a light update | Low-medium |
| S3 | WO 15–18 (paraphrase): if an occluder lies toward the intersection, complete the collected lighting (17: move the probe; 18: preset lighting library) | Appears absent: a miss is keyed to residency, not to an obstruction test, and nothing fills it: no other probe, no SH. The fade is a weight on the stack from install time alone, never a fill | Medium-high |
| S3 | SSR fence i | Holds: the fade multiplies F for the stack; SSR's coefficient gains no s, distance tile or probe colour | High |
| S4 | Fence b; WO 15 | Holds literally: candidacy and selection read bindings, never residency. A non-resident face shuts the reflecting gate (§7.3a Planar Gate: "it needs a probe-bound face"), so planar and probe drop and return together | Medium-high |
| S4 | Fence c; NetEase | Holds: residency never separates planar from probe; the split stays D and R | Medium (abstract only) |
| S5 | Fence d; WO 14; The Division (2016, sums check): "Relight two probe sectors every frame", art for amortised updates | Appears absent: no resident slot is skipped, rotated or budgeted. A non-resident probe has no reader, so leaving its sums unwritten amortises nothing. Arguable only if residency were ever chosen to spread sums cost | Medium-high |
| S6 | Fences f, k; WO 10–13; `resource_management.md` §9 (no runtime texture generation) | Appears absent: uploaded bytes equal the PRL's; no runtime re-shade, recapture or transcode | High |

## Invariants

1. Residency never changes a probe's capture point, box, tiles, share row or face bindings. The bytes a slot receives are identical whatever the camera, pose or time.
2. A probe is never placed, generated, moved or re-captured at runtime. Demand chooses among compile-time probes only.
3. An install moves one probe's whole record. No reader resolves a map entry to a slot until that slot holds the entry's probe complete; no face, octant, lobe or mip of a record installs across frames as a schedule.
4. The reflection distance weights by camera-to-fragment distance alone: no view or ray direction, Fresnel, s, distance tile or probe colour enters the fade, and it never branches between techniques.
5. The reflection distance applies to world-face probes only and fades the whole glossy stack, probe term and floor SSR together. Water never gains one, so it never touches the planar/probe split.
6. The compiler's per-cell fit reads cell bounds and bindings, never a camera pose. It drops probes level-wide, writes the result into the PRL, and never clips a capture ray or alters a kept tile.
7. A miss is keyed to residency alone, never to an occlusion or capture-shadow test. It draws as unbound: no probe, SH, lightmap or screen-space value fills it.
8. The install fade reads install time and the scene clock only. It multiplies the stack's weight, never a tile, share or sum, and it reads no s.
9. Planar candidacy and selection read bindings only. Residency gates planar and probe together through the reflecting gate; no state shows one while residency withholds the other.
10. The sums pass covers every resident slot on every dispatching frame. Residency is never chosen to bound or spread sums work, and a slot's sums are written each frame before any reader of that frame.
11. Tiles are read from the PRL and uploaded as stored. The runtime never writes, re-shades, recaptures or transcodes a tile. Residency is local presentation state and stays off the wire.
12. Until about 2027-06-08, slots hold whole encoded probe records only: no per-point or per-light result or its inputs, and no reuse decided by a lighting change (US8633927B2).

## For counsel

1. WO 4–9: is installing a compile-time probe's stored record into a GPU slot, on a camera-cell change with hysteresis, "generating" or "moving" a probe "based on the camera position"? The repo holds only paraphrase of 4–9; certified text needed.
2. WO 10 / 19: is a GPU slot passing from one fixed probe to another, on a relative position change, an update of "the illumination information collected by the reflection probe"?
3. US20250218111A1: read the dependent claims that add camera-distance selection. Can any stand apart from the independents' voxelise-and-update steps, and reach selecting stored probes for residency or a distance-faded weight? The repo holds a summary only.
4. CN117496039A: the "distance only" fence rests on the abstract. Read the claims for any split element a residency-gated stack or the glossy reflection distance could meet.
5. US8633927B2: confirm a fixed GPU pool of whole encoded tiles, filled by camera demand, is not its "object-indexed cache"; or that the 2027-06-08 expiry makes it moot before ship.

## Re-read watch

- WO2026113651A1: US national phase about 2027-05-28, EP regional phase about 2027-06-28 (probes check §5; bake check fence 8). Re-read 4–10 and 14 for claims on camera-driven probe availability or slot reuse.
- CN122115679A: no examination request listed at 2026-10-16 (probes check).
- US8633927B2: active to about 2027-06-08 (bake check).
- Microsoft EP3756162: text intended for grant 2026-07-16, opposition nine months from the mention of grant (SSR check §9; planar check).
- Nintendo US20250245909A1 prosecution (glossy check §7, Watch).
- Tencent US20250218111A1 and NetEase CN117496039A: pending; re-read on grant.
