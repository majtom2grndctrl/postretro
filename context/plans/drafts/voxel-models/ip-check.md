# Voxel Models — IP and Prior-Art Check

**Date investigated:** 2026-12-26.
**Status:** Engineering triage for counsel, not legal advice. "Appears absent" and "arguable" are engineering readings of claim text, not opinions on infringement, validity or freedom to operate. A negative result means "not found", never "clear". Filing status is Google's.

> **Read this when:** building or changing how voxel models are compiled, stored or drawn.
> **Related:** `index.md` · `research.md` §2 (techniques compared)

---

## Design rules

Every building agent gets these in full.

1. **Store and draw only a frame's exposed faces**, by exact range. Never fold, collapse or zero the vertices of a missing voxel or an unused face, and never pad a draw to a maximum.
2. **Store packed face records**: cell, face direction, material and, for `edge`, a surface direction with its strength. Never build or store a buffer of face vertex positions.
3. **A face's colour comes straight from its own record.** No shifted or distorted lookup that corrects for removed voxels. The surface direction only sets the mix of its own voxel's two colours: it moves no vertex, looks up nothing and is never interpolated between voxels.
4. **One uniform grid.** No octree, and no second resolution of the same frame.
5. **Choose frames, copies and any face directions by CPU draw range.** Do not split the vertex shader into a cull part and a shading part.
6. **`extrude` uses the authored depth.** No depth from colour in this brief. A later brightness-to-depth option is open, if it has no colour segmentation with gradient removal by flood fill.
7. **The engine has no flame feature.** The flame shipped in the dev mod and `docs/` comes from noise, offline, with no flame particle simulation.
8. **A new check comes before** any grid march, splat, point rendering or perspective shortcut for distant models.

Rule 1 is stricter than the claims need. It rules out one rival, a glTF joint per frame, which cost already ruled out (`research.md` §2).

## Pieces under review

1. An offline compiler that writes each frame's exposed faces as packed records.
2. A vertex shader that builds each face's corners from its record.
3. Instanced copies grouped by model and frame, with shared loop start points.
4. A script function, run offline, that fills cells over time. It may read the part's drawn art. The shipped flame is one, grown from noise.
5. Solid shapes from `.vox`, extruded PNGs and PNG slices.
6. A surface direction per voxel, found offline from the empty cells around it. The shader compares it with the eye direction to mix an unlit voxel's `color` and `edge`.

## Closest filings

Independent claims read on Google Patents except where *Reading* says otherwise. CN105513118B was read in machine translation.

| Filing | Owner | Priority | Status | Independent claim requires | Reading |
|---|---|---|---|---|---|
| [US11488347B2](https://patents.google.com/patent/US11488347B2/en) | My Virtual Reality Software AS | 2020-07-06 | Active | Many arrays of eight or more voxels in one draw; hidden voxels folded away by folding vertices to a point; a distortion computed from the removed voxels and used to look up attributes | Folding and distortion appear absent (rules 1, 3). The octree is only a dependent claim, so its absence is not what separates us |
| [EP3937135B1](https://patents.google.com/patent/EP3937135B1/en) | Same | 2020-07-06 | Active | As above, plus octree traversal per view | Appears absent (rules 1, 3, 4) |
| [CN105513118B](https://patents.google.com/patent/CN105513118B/en) | Beijing Pixel Software Technology | 2015-11-26 | Active, China | For each voxel, find whether it is outward; compute the vertex positions of its outward faces; store them in a vertex buffer; render from it | **Show counsel.** Finding outward faces appears present. Storing vertex positions appears absent (rule 2). Broad, and predated by the art below |
| [US11711494B1](https://patents.google.com/patent/US11711494B1/en) | Katmai Tech | 2022-07-28 | Active | Find repeated identical models; issue one draw instruction for them. Claims 1 and 10 add a browser JavaScript library; claim 20 does not | **Show counsel.** Claim 20 is arguable at its level of generality. The engine's glTF instancing already meets it to the same degree, so this brief adds nothing new. Predated by the art below |
| [US10204447B2](https://patents.google.com/patent/US10204447B2/en) | Microsoft | 2015-11-06 | Active | Segment an image by colour; find gradients around the object; flood-fill them away; make a height map; build a mesh | Appears absent (rule 6) |
| [CN118864679A](https://patents.google.com/patent/CN118864679A/en) | Wuzhou University | 2024-06-26 | Pending | A flame particle model; a flame shader; simulated flame particles; a visual control interface | Particle model and interface appear absent (rule 7). Its claims can still change |
| [US8564616B1](https://patents.google.com/patent/US8564616B1/en) | NVIDIA | 2009-07-17 | Active to 2032 | A shader split so a first part fetches culling attributes and decides whether the second runs | Appears absent (rule 5) |
| [US11100696B2](https://patents.google.com/patent/US11100696B2/en) | Case Western Reserve | 2019-04-25 | Active | Ray march of a coarse, then a finer, representation | Appears absent (rules 4, 8) |
| [US11132829B2](https://patents.google.com/patent/US11132829B2/en) | EPFL | 2017-07-31 | Active | Voxels drawn as points, then per-pixel candidates from neighbouring pixels | Appears absent (rule 8) |
| [US9842425B2](https://patents.google.com/patent/US9842425B2/en) | Euclideon | 2012-09-21 | Active to 2033 | Orthographic drawing of parts whose box shows under a pixel of perspective | Appears absent (rule 8) |
| [US8810590B2](https://patents.google.com/patent/US8810590B2/en) | AMD | 2008-07-11 | Active to 2032 | GPU spatial binning of item identifiers | Appears absent |
| [US12254556B2](https://patents.google.com/patent/US12254556B2/en) | NVIDIA | 2021-09-02 | Active | Trace rays; compute normals of several adjacent voxels where a ray hits; interpolate them; shade | Appears absent: no ray and no interpolation (rules 3, 8). Claims read in part |
| [US9082218B2](https://patents.google.com/patent/US9082218B2/en) | Roblox | 2012-03-23 | Active | Move each vertex of a voxel by the ratio of filled to empty cells around it. From a summary; the claim text would not load | Appears absent: cells stay cubes and no vertex moves (rule 3). **Read the claims before the build** |
| [US12079922B2](https://patents.google.com/patent/US12079922B2/en) | Not confirmed | 2020-12-30 | Active | Terrain voxels from map tiles and contour lines | Appears absent |
| [US12141921B2](https://patents.google.com/patent/US12141921B2/en), [US12437479B2](https://patents.google.com/patent/US12437479B2/en) | Roblox | 2022-06-02 | Active | Meshes that approximate smooth surfaces, by root finding or volume error | Appears absent |

Not in force: US9934602B2 (voxel modelling in a browser, common faces removed), US20050151734A1 (boundary voxels only, abandoned), US7995863B2 and US8116591B2 (sprite inflation), US20100091018A1 (crowds, abandoned), US8125480B2 (tiled slices). NovaLogic's US6020893A and US6700573B2 (voxel terrain) have expired; their claims were not reviewed.

## Prior art

| Technique | Public since | Source |
|---|---|---|
| Storing only the visible shell of a voxel object | 2004–05 | US20050151734A1 |
| Game voxel models drawn from exposed faces | 2010 copyright on the file | GZDoom `models_voxel.cpp` (`AddFace`, `MakeSlabPolys`); its history was not walked to that date |
| Packed faces of 4 to 20 bytes, held in a buffer the vertex shader reads | 2015-02-22, first commit | `stb_voxel_render.h` |
| Vertices built in the shader from buffer data | 2012 | Rákos, *OpenGL Insights* |
| Merging coplanar faces | 2012 | Lysenko, "Meshing in a Minecraft Game" |
| Instanced copies at their own animation offset | filed 2008, published 2010-04-15 | US20100091018A1 |
| A whole mesh per animation frame | 1996 | Quake `.mdl` |
| A voxel's surface direction taken from its neighbours | filed 1986 | US4835712A (expired), claim 1; Levoy, "Display of Surfaces from Volume Data", 1988 |
| Rim light from the angle between surface and eye | 2007 | Mitchell et al., on *Team Fortress 2* |
| Appearance that depends on viewing angle | 1983 | US4727365A (expired) |

The Rákos, Lysenko, Quake and Mitchell entries come from general knowledge and search results; their texts were not re-read for this check.

## Limits
- Keyword searches only. No classification-code or assignee sweep, and no register check.
- No filing was found for per-frame ranges of packed voxel faces, or for flame colours driven by height and viewing angle. None was found for a rim colour on a voxel by its surface direction, in a few searches on 2026-12-27. Cells filled by a script function were not searched for on their own.
- Some later dependent claims were not read.

## For counsel, before a commercial release
- CN105513118B, for a release in China: how "vertex position" and "vertex buffer" are read against packed records, and what the 2010 and 2015 art does to the claim.
- US11711494B1 claim 20, for the engine's instancing as a whole.
