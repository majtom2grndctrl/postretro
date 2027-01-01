# living-sky — IP check: baked sky reflections read by direction

> **Engineering triage, not legal advice. 2026-12-26.** "Present", "absent" and "arguable" are engineering readings, not opinions on infringement or validity. Statuses and expiries are those shown by Google Patents or PatSnap, unconfirmed at any patent office. "Not found" never means "clear". This is not a clearance.

**Technique, as first checked.** A bake ray that meets a sky face stores distance 0 (a miss) and the sky's colour in that direction. At run time a miss texel is read by the plain reflected direction. A texel with a real distance keeps the box and distance correction. A pixel may read twice; a blend at the edge is undecided. On 2026-12-31 the design changed: the sky became a picture of its own, with one for each state a script asks for, and sky faces became area lights. §Later checks covers both, and the rules below are current.

## Bottom line
- **Build with rules** (S15–S22, S32–S49). No filing found claims choosing corrected or uncorrected lookup by a stored miss. No reading calls for a different design.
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

## Later checks
2026-12-31. Three checks by one reviewer, claims read through a summarising tool. No new classified search.

| Design | Verdict | Nearest filing, and what keeps it away |
|---|---|---|
| One sky picture shared by captures, a baked share beside the walls | Build with rules S15–S22, S32–S38 | Tencent WO2026113651A1 and its US filing US20260398329A1 (published 2026-12-10): nothing supplements a blocked ray |
| Whole-sky states a script's call picks, changed by a timed fade | Build with rules S36, S39–S44 | US12293451B2: no baked coefficient, no control or light in a weight. Hulu US11120615B2: nothing is redrawn |
| States that follow a control's value | Not built. One step nearer US12293451B2 | — |
| One difference per control, a live layer recomposite, a sky redrawn in play | Not built. Owner and counsel first | US12293451B2; Hulu |
| Sky faces as fixed area lights | Build with rules S45, S47, S48 | CN116524063B (China) needs stored spherical harmonics |
| The same, direct light faded by a script, bounce fixed | Build with rules S46–S49 | US12293451B2 claims indirect light; this is direct |
| The same, bounce faded too | Not built. Owner and counsel first | US12293451B2: the shape of id 27 |

The states were checked as ones an author names. On 2027-01-01 the owner let the call list a state's control values instead, and reworded S36 and S40. The pictures, the explicit call and the timed fade are as checked, so no new check ran.

Also read: CN113368496B places a flat weather picture on the screen image. That is not a light or a reflection, but the sky on screen has not been checked against it.

| Prior art | Date | Shows |
|---|---|---|
| [Square Enix, Final Fantasy XV talk](https://www.jp.square-enix.com/tech/library/pdf/s16_final.pdf), p. 23–30, 39 | 2016-07 | **Best for the shared picture.** Local captures over a shared sky, by a stored sky part |
| Quake III Arena Shader Manual, revision 12 | 1999-12-23 | An example sky shader with `q3map_surfacelight`: a sky that gives area light |
| Quake III `q3map` source | Copyright 1999–2005 | Any shader with a light value becomes area lights, skies included |
| Quake 2 `qrad3` source | 1997, from general knowledge | A flagged sky face emits. Direct light is kept per style; **bounce goes to the unswitched style** |
| Half-Life `qrad` source | 1998, from general knowledge | A sky light can carry a style; **bounce goes to the unswitched style** |
| q3map2 source, `q3map_skylight` | Changelog 2003-12-01 | Sky light that carries a light style |

## Design rules
Numbered on from S14. S23 is in `ip-check.md`, S24–S31 in `living-sky--performance/ip-check.md`. S15, S16, S18–S20 and S22 were reworded, and S32–S49 added, on 2026-12-31, when the owner chose both designs (§Later checks). S36 and S40 were reworded on 2027-01-01 (owner).

| # | Rule | Reason |
|---|---|---|
| S15 | The weight between walls and sky comes from the probe's baked sky share alone. Never from the ray's angle to the camera, roughness, or a screen-space result. Sharpness picks how blurred a copy is read, nothing more. | Microsoft's claims turn on ray direction. |
| S16 | The walls' colour, the stored distance and the sky share come from the one capture the face is bound to. The sky's colour comes from the baked sky pictures assigned to that probe at build (S35–S37). Nothing else is read. A miss, a block or a shadow never brings in another probe, another sky, a light library, the lightmap, light probes, a ray trace or screen space. | Tencent WO 17–18; InterDigital's ray-traced-or-substitute choice. |
| S17 | The capture shadow runs first and is unchanged. Its weight scales the sky read as it scales the corrected one, so a withheld fragment gains no sky. | Tencent WO 15: adding light where a blockage was found. |
| S18 | A miss means the bake ray left the level through a sky face. It is never set for a blocked, unknown or invalid texel, and the sky share counts those as wall. Docs never say the reflection "fills" or "completes". | Keeps a miss apart from WO 15–16's blocked ray. |
| S19 | Nothing draws, rewrites, tints or scales a sky picture at run time: no live-light ratio, no control value, no exposure or time of day of its own. The one change allowed is from one baked sky state to another (S39–S44). The ratio multiplies the walls' part only. The capture shadow, Fresnel, material strength and the install and distance fades weigh the whole sum alike, and are not scaling in this sense. | US12293451B2 and WO 10–14. **Needs a shader change.** |
| S20 | The weight is the baked share of sky rays, blurred at bake by the same lobe as the colour beside it, used directly or through one fixed curve. Never likeness of normals, roughness or lobes between pixels. | Square Enix; EA's roughness-gated reuse. |
| S21 | The box hit stays computed per fragment. No table of hits by box position and direction. The miss value is never read as transparency along a view line. | Arm's two patents. |
| S22 | The screen-space pass never reads the stored distance, the sky share or a sky picture. | Existing rule, `rendering_pipeline.md` §7.3a. |
| S32 | The sky share is baked: the share of the probe's own rays that left through a sky face, blurred by the surface's lobe. Nothing at run time computes, changes or replaces it. | Keeps the weight apart from WO 16's test. |
| S33 | Walls and sky are added at every pixel. No branch, threshold or maximum swaps one for the other. Skipping a zero share is allowed only where the pixel comes out identical. | WO 15–18 and InterDigital turn on a condition or a choice. |
| S34 | Nothing tests whether the plain direction meets a wall, and nothing stands in when it does. The sky is stored unoccluded, so the question never arises. | WO 15. |
| S35 | A sky picture holds sky alone: no wall, bounce, lamp, depth, position or box. It is read by direction only. | Keeps it from being WO 18's library. |
| S36 | A sky's pictures are baked at level build: one at its controls' start values, and one for each state, a list of control values in a level script's call. They ship in the level and stay loaded while it does. None is drawn, refreshed or rewritten in play. | US12293451B2 claim 1; Hulu. |
| S37 | Which sky a probe reads is fixed at build and stored with it. All states belong to that one sky. Never picked by direction, position, camera or shadow. | WO 17–18. |
| S38 | No part is divided by a sky or light colour at bake to be multiplied back. Sky and walls are never packed as one key colour and a ratio. | US12293451B2; Square Enix's own packing, whose patent position is unknown. |
| S39 | Every state is a whole, finished sky. No picture holds a difference, one control's effect or one layer. | US12293451B2's coefficient. |
| S40 | A script's call gives the state to show, as a list of control values. Nothing else picks a state: no control's movement or present value does. The call may move those controls too, each on its own ramp. The reflection's change is a cut, or a fade that runs on the clock for a length the author fixed. At most two pictures are read, and their weights add to 1. No control value, light value, light curve or sun angle enters a weight. | US12293451B2's coefficient. |
| S41 | The mix is worked out per pixel, every frame. It is never written to a texture or kept, and never worked out per vertex. | Hulu; Suntracker US10290148B2. |
| S42 | States change the sky seen directly, and nothing else. The walls' picture, the sky share, light probes, lightmaps and any sky light on a surface take nothing from a state. | US12293451B2's indirect light. |
| S43 | A sky state never sets, scales or times a lamp, and no lamp value reaches a sky weight. A script may start both. | Keeps the lamps' open question off the sky. |
| S44 | No light is worked out at run time from a sky picture: no diffuse colour, spherical harmonics or probe values. | CN116524063B; US12293451B2 claim 7. |
| S45 | An unasked sky light's colour is worked out once, at level build, from the authored sky at its start values. No control, state, curve or clock reaches it in play. | US12293451B2's light change. |
| S46 | A curve, from a script or the light's own keys, scales a sky light's baked direct light only. Its bounce is baked once into the fixed probes, and it writes no id 27 entry. Scaled bounce needs the owner and counsel first. | US12293451B2's indirect light. |
| S47 | A sky light is a polygon with a fixed place, a fixed facing and one colour. A curve changes its brightness or colour only. No sun angle, no spherical harmonics or other basis, no blend between light baked for several times or states. | US12293451B2 claims 7, 8, 16, 20; CN116524063B. |
| S48 | A capture ray that meets a sky face stores a miss, never a light's glow. The live-light ratio scales only that light's part on walls, and its stored share counts its direct light only. | S19; otherwise the ratio scales fixed bounce. |
| S49 | Only a script or the light's own authored curve drives a sky light. No sky picture, control or state sets it, and light layers are never summed per vertex. | S43; Suntracker. |

**Nearest variant.** The first design read one capture twice and chose by the stored miss. It could not serve a blurred texel that mixes wall and sky. A separate sky picture has the older prior art.

**For the builder, not IP.**
- The sky's own light leaves the baked light shares: S48, and the contract's Track 9.

## For counsel
1. Tencent's WO, CN and EP claims as they stand now. Does an uncorrected read of a texel marked "nothing seen" fall outside "parallax-corrected"? Could it count as supplementing blocked light under claim 15? Weigh Arm 2016 and GPU Gems 3.
2. US12293451B2: if the ratio keeps scaling baked sky colour, does the sky become indirect light from a stored transfer? S19 avoids the question.
3. US10636201B2: does "physical movement of a user" cover a mouse or gamepad, and can a game frame that uses a baked probe be "reconstructed" from it? This concerns every probe here, not the sky.
4. US8817025B1: read the claims. Expiry is shown as about 2028.
5. Whether a classified search is worth its cost before a commercial release.
6. CN116524063B before a release in China: does a sky light worked out once at build meet its static branch?
7. Square Enix's 2016 talk shows the shared picture. Does it hold a patent on its own packing (S38)?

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
