# living-sky — IP check: baked sky reflections read by direction

> **Engineering triage, not legal advice. 2026-12-26.** "Present", "absent" and "arguable" are engineering readings, not opinions on infringement or validity. Statuses and expiries are those shown by Google Patents or PatSnap, unconfirmed at any patent office. "Not found" never means "clear". This is not a clearance.

**Technique.** A bake ray that meets a sky face stores distance 0 (a miss) and the sky's colour in that direction. At run time a miss texel is read by the plain reflected direction. A texel with a real distance keeps the box and distance correction. A pixel may read twice; a blend at the edge is undecided.

## Bottom line
- **Build with rules** (S15–S22). No filing found claims choosing corrected or uncorrected lookup by a stored miss. No reading calls for a different design.
- The idea is old in public. Arm described both lookups in one shader in 2016: walls corrected, sky by the plain vector.
- The nearest filing is still Tencent's pending probe application. The sky read adds none of its elements.
- **One premise is false today.** The sky's light is meant never to be scaled by a live value. The shipped shaders multiply the whole capture by the live-light ratio, so nearby flickering lights would scale the sky too. See S19.
- The search was thin. Google Patents refused most pages after the first few, so several claims are unread.

## What earlier checks settle
Not repeated here.

| Question | Settled in |
|---|---|
| A bake treats a sky face as the end of a ray, with a colour | `living-sky/ip-check.md` S8 |
| Box correction, stored distance, the search, the capture shadow | `reflection-probes/ip-check.md` §1–§3 |
| The live-light ratio and its per-probe sums | `reflection-probe-fluid-pass-performance/ip-check.md` §Lever A |
| Blur by exponent; screen-space reflections beside a probe | `glossy-world-reflections/ip-check.md` §3, §7 |
| Baked light scaled by a live value | `gi-rtx-lite/ip-check.md` §Design rules |

## Filings

**Read** says how the claims were seen. *Full*: independent claims read as text on Google Patents this session. *Prior*: taken from an earlier check here. *Second-hand*: PatSnap page through a summarising tool. *Unread*: abstract, summary or search excerpt only.

| Filing | Status; est. expiry | What every independent claim needs | This design | Read | Confidence |
|---|---|---|---|---|---|
| WO2026113651A1 / CN122115679A, probe reflections. Tencent | Pending; priority 2024-11-28. **New: EP4844690A1, published 2026-11-25, pending** | Correct a probe's parallax from the object's position and the camera's view; collect reflected light through it; get the object's texture image; combine them; render | Arguably present already for corrected reads. The sky read is uncorrected, so it adds nothing. Claims 15–18, filling in light found to be blocked: absent under S16–S18 | Prior; EP claims unread | Medium |
| US12293451B2, transfer times light coefficient. Tencent | Active; ≈2043-01-19 | Light-change information; a current coefficient; indirect light from a stored transfer and that coefficient; direct light; render | A sky colour baked once has no coefficient. **The shipped ratio would give it one**: S19 | Prior | Medium |
| US10636213B2, intersections by lookup. Arm | Active; 2036-08-27 | Find where a vector meets a second volume; use that position and the direction to look up a precomputed intersection with the first volume | Absent. The box hit is computed; the distance is stored per direction from one point, not per position and direction. Its description, not its claims, uses infinity to mark "no intersection" | Full | High |
| US10089776B2, light through a transparency cube. Arm | Active; ≈2036-08-25 | Sample points along the line to the viewer; at each, a box-corrected read of a texture of the volume's transparency toward an outside light; colour from those values | Absent. No points along the view line, no transparency, no outside light | Full | High |
| US10636201B2, compressed light fields. Disney | Active; 2038-05-26 | Place virtual cameras; render colour and depth offline; compress both; decompress; rebuild video frames in real time from a viewpoint set by the user's physical movement | Placement and offline colour and depth are present. Appears absent on frames rebuilt from that data, and on physical movement: the engine draws level geometry from game controls. A headset would weaken the second point. The sky read changes nothing | Full | Medium |
| US12664719B2, hybrid ray tracing. InterDigital | Granted 2026-06-23; ≈2042-09-26 | Substitute images or proxies with colour and depth per object; a hybrid ray-tracing structure; an indicator per reflective object choosing ray-traced or substitute colour | Absent: no run-time ray tracing, no such structure or indicator. Its description, not its claims, treats a depth at the far plane as "nothing hit" and draws no colour there | Second-hand | Medium |
| US12322037B2, same owner | Granted 2025-06-03; ≈2041-08-08 | A boundary per object chosen from object type and an importance weight; light per plane of that boundary | Absent: the box comes from the room | Second-hand | Medium |
| US10586375B2 / US10360720B1. Microsoft | Granted | Choosing a reflection technique by whether the ray heads toward the camera | Absent under S15 | Prior | High |
| US9342926B2, upsampling by lobe likeness. Square Enix | Granted; ≈2034 | A low-resolution reflection buffer, raised in resolution by weights from lobe likeness | Absent under S20 | Prior | Medium-high |
| US8817025B1, cube maps with depth. J. M. Urbach | Shown active; ≈2028-02-20 | Not known. The abstract is about streaming server-drawn views. Its description traces rays into cube maps with stored depth | — | **Unread** | Low |

Seen, not charted, claims unread:
- US7256779B2, Nintendo: play against a pre-drawn cube map with depth; priority 2003-05-08.
- US11694392B2, Apple: filling missing parts of an environment map from a camera.
- US20260065584A1, Samsung: reflections in augmented reality; pending.
- US10950030B2, Snap: hybrid ray tracing.
- US10614619B2, Arm: transparent objects inside a bounding volume.
- CN116758208A, Lijie: a probe's cube map used for global light; pending.

## Prior art
Best first. The dates to beat are 2024-11-28 (Tencent) and 2021-07-16 (InterDigital).

| Work | Date | Shows |
|---|---|---|
| [Arm, combined reflections](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/combined-reflections-stereo-reflections-in-vr) | 2016-03-10 | **Best.** One shader reads a local cube map with box correction and the sky by the plain reflection vector, because the sky is very far. Two maps, not one; how they blend is not stated |
| [Unreal forum, stationary sky light](https://forums.unrealengine.com/t/stationary-skylights-metal-brighter-than-static/375058) | 2016-11-01 | A reflection made from two maps, split by distance: the local capture up to a threshold, the sky's map beyond it. A user's account |
| [Unreal docs, sky distance threshold](https://docs.unrealengine.com/4.27/en-US/API/Runtime/Engine/Components/USkyLightComponent/SkyDistanceThreshold/index.html) | 4.27 page, undated | Geometry past a distance counts as sky; reflection captures use the same value |
| [Article on Unreal mobile reflections](https://www.kungfu-frog.com/uelist/876/) | Undated; images from 2022-05 | **Per-texel sky flag:** a capture's alpha falls from 1 to 0 near the threshold, so sky texels hold 0. Second-hand; the engine source was not read |
| [Unreal forum, localized reflections, posts 70–74](https://forums.unrealengine.com/t/localized-ibl-implementation/112710?page=4) | 2018-08-03 and 04 | **Per-texel sky flag:** store sky or not in a cube map's alpha, by a depth threshold if wanted; the filtered share blends local and sky reflections. Says Frostbite does this |
| [Blender 4.2, sphere-probe remap](https://raw.githubusercontent.com/blender/blender/v4.2.0/source/blender/draw/engines/eevee_next/shaders/eevee_lightprobe_sphere_remap_comp.glsl) and [lookup](https://raw.githubusercontent.com/blender/blender/v4.2.0/source/blender/draw/engines/eevee_next/shaders/eevee_lightprobe_eval_lib.glsl) | Tag v4.2.0; 2024 from general knowledge | Per-texel opacity mixes the world's colour into a local capture. Local probes are corrected; the world probe is read uncorrected |
| [GPU Gems 3, ch. 17](https://developer.nvidia.com/gpugems/gpugems3/part-iii-rendering/chapter-17-robust-multiple-specular-reflections-and-refractions) | 2007 | **A miss marker in a distance cube map:** cleared to a negative distance; the sign is tested at run time during the search. No sky fallback |
| [Arm, local cube maps in Unity](https://developer.arm.com/community/arm-community-blogs/b/mobile-graphics-and-gaming-blog/posts/reflections-based-on-local-cubemaps-in-unity) | 2014-08-07 | Distant surroundings such as sky need no correction; local ones do |
| [Lagarde, image-based lighting](https://seblagarde.wordpress.com/2012/09/29/image-based-lighting-approaches-and-parallax-corrected-cubemap/) | 2012-09-29 | Infinite and local cube maps side by side; only local ones need correction |
| [three.js forum, reflection system](https://discourse.threejs.org/t/general-reflection-system/39411) | 2022-06-19 | Marching a depth cube map, with a second map for rays that hit nothing |
| [Enlighten 3.10 docs](https://documentation.enlighten.siliconstudio.co.jp/wiki/spaces/SDK310/pages/904999333) | 2019-11-21 | Sky held through a cube map's alpha, on the same page as box projection |
| [Frostbite slides 73–75](https://www.slideshare.net/slideshow/moving-frostbite-to-physically-based-rendering/41070721) | 2014 | Local probes composed over a distant sky probe; the slide shows an alpha image without explaining it. Course notes not opened |

**Gap.** No single source shows all of it: one map, a stored miss, and an uncorrected second read of that same map. Arm 2016 plus GPU Gems 3 or the 2018 forum posts cover the parts.

## Design rules
Numbered on from S14.

| # | Rule | Reason |
|---|---|---|
| S15 | The choice between the two reads comes from the probe's stored distance alone. Never from the ray's angle to the camera, roughness, or a screen-space result. | Microsoft's claims turn on ray direction. |
| S16 | Both reads use the one capture the face is bound to. A miss never switches to another probe, a light library, the lightmap, light probes, a ray trace or screen space. | Tencent WO 17–18; InterDigital's ray-traced-or-substitute choice. |
| S17 | The capture shadow runs first and is unchanged. Its weight scales the sky read as it scales the corrected one, so a withheld fragment gains no sky. | Tencent WO 15: adding light where a blockage was found. |
| S18 | A miss means the bake ray left the level. It is never set for a blocked, unknown or invalid texel. Docs say the reflection "reads the sky the capture stored", never "fills" or "completes". | Keeps a miss apart from WO 15–16's blocked ray. |
| S19 | The sky is baked once. Nothing rewrites it or scales it at run time: no sky control, and no live-light ratio on the sky read. In a blend, the ratio touches the corrected share only. | US12293451B2 and WO 10–14. **Needs a shader change.** |
| S20 | A blend's weight is the filtered share of miss texels, through a fixed curve. Never likeness of normals, roughness or lobes. | Square Enix; EA's roughness-gated reuse. |
| S21 | The box hit stays computed per fragment. No table of hits by box position and direction. The miss value is never read as transparency along a view line. | Arm's two patents. |
| S22 | The screen-space pass never reads the stored distance or the miss. | Existing rule, `rendering_pipeline.md` §7.3a. |

**Nearest variants.** None is needed. A separate sky map read by direction has the better prior art, but it reads a second source, so it sits nearer WO 18. Moving the choice into the bake is impossible: it depends on the viewer.

**For the builder, not IP.**
- The distance tap is bilinear. It reads exactly 0 only when every texel it touches is a miss. Beside an edge it returns a false far distance.
- The plain direction can land on a wall texel even where the corrected one was a miss. Settled in the contract: the corrected read's colour stands.
- The search already taps the distance at the box hit, so the choice may need no extra tap.
- If the ratio skips the sky, decide whether the baked light shares still count sky light in their totals.

## For counsel
1. Tencent's WO, CN and EP claims as they stand now. Does an uncorrected read of a texel marked "nothing seen" fall outside "parallax-corrected"? Could it count as supplementing blocked light under claim 15? Weigh Arm 2016 and GPU Gems 3.
2. US12293451B2: if the ratio keeps scaling baked sky colour, does the sky become indirect light from a stored transfer? S19 avoids the question.
3. US10636201B2: does "physical movement of a user" cover a mouse or gamepad, and can a game frame that uses a baked probe be "reconstructed" from it? This concerns every probe here, not the sky.
4. US8817025B1: read the claims. Expiry is shown as about 2028.
5. Whether a classified search is worth its cost before a commercial release.

## Searches with nothing on point
English and some Chinese keyword queries, on Google Patents until it refused and then by web search: box-projected and parallax-corrected cube maps; probes with sky, depth or distance; sky or background as infinitely far; a per-texel mask, alpha or flag choosing the lookup; local probes blended with a distant one; marching a cube map's depth. None was filtered by owner or class. Filings from the last 18 months are mostly invisible.

## Not opened
- **Google Patents** returned 503 for most of the session. Unread there: EP4844690A1, US8817025B1, US12664719B2, US7256779B2, US11694392B2, CN116758208A. Nine keyword queries failed the same way.
- **FreePatentsOnline and Justia** refused (403). An Official Gazette page for US12322037B2 was not found.
- **Frostbite 2014 slides and course notes**: files too large for the tool. The alpha's meaning rests on a forum post.
- **NVIDIA's 2017 light-field probe paper**: too large. How it treats a miss is unknown.
- **Arm's guide to local cube maps**: opened as a PDF, text not readable here.
- **Blender's developer docs** (403). The source files were read, through a summarising tool.
- **Unreal's own shader source**: not sought; it is licensed.
