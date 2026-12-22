# living-sky — IP check

> **Engineering triage, not legal advice. 2026-12-22. Read at b95ea158. INCOMPLETE: no claim text was read for any filing below.** The patent sites were unreachable from the session, so every entry rests on search summaries of titles, abstracts or database pages. "Appears absent" is an engineering reading of a summary. This is not a clearance. The brief holds the unread claims as a build blocker.

## Bottom line
- No filing surfaced that claims flat cloud planes, light quantised to texels, a still cell lattice, horizon strips, or sky faces in a bake. Coverage was shallow.
- Older public work covers most of the parts.
- Read before build: **window lighting** (US10380790B2 / EP3238179A1), and **sky lighting** (US9582929B2, US6999093B1).

## Filings

| Filing | Seen, in summaries only | Status | This design |
|---|---|---|---|
| US10380790B2; EP3238179A1; WO2016106365A1. Procedural window lighting. Assignee unconfirmed | A method: read a facade texture, find room or floor boundaries in its window areas, generate a window lighting layer, combine it with the facade through a window cutout. The description thresholds a pseudo-random window function per pixel | US granted; EP unverified | Boundary finding and a generated layer appear absent: the author paints the maps. Closest to what a player sees in the windows, so read first |
| US9582929B2, "Dynamic skydome system". Confetti Interactive, later an inventor | One-pass dynamic lighting, sky colour in the vertex shader, volumetric cloud lighting. Claim not seen | Listed active, expiry estimated 2035 | Cannot chart. No volumetrics and no scattering here |
| US6999093B1, "Dynamic time-of-day sky box lighting" | A luminance-only sky texture modulated by a colour table indexed by time and altitude or azimuth | Granted; current status unknown | Appears absent under S2 |
| CN118142175A, dissolve effect | A grayscale map drives a threshold dissolve; map values set edge width | Application; status unknown | Closest to the order map. Cannot chart |
| US10621950B2, flash correction | Finds flashing sequences in video and adjusts pixel luminance | Granted; status unknown | Appears absent under S6 |
| US11684852B2, skyboxes. Sony Interactive Entertainment | A character approaching a sky box, and remastering it | Granted 2023 | Unrelated on the abstract |
| CN116637366A | Not found | Unknown | Not assessed |

Seen, not charted: US8274516B2 (shader animation from a timing tree held in a texture); US7212206B2 and US12499607B2 (lighting at texel centres, for precomputation and light maps); EA's accessibility patent pledge, whose numbers and terms were not obtained.

## Prior art
Dates are release or publication years, some from general knowledge. Confirm before relying on one.

| Work | Date | Shows |
|---|---|---|
| Jump Bug | 1981 | Parallax clouds over a fixed sky |
| Palette cycling, LucasArts era | 1990s | Cyclic animation of a still image |
| US5515110A, video wipes | 1990s | A stored wipe pattern compared with a threshold |
| Quake sky | 1996 | Scrolling layers at different speeds on sky brushes |
| Half-Life `light_environment` | 1998 | Sunlight entering from sky brushes |
| Quake III shader manual | about 1999 | Cloud height, scrolled cloud stages, sky lighting in the light compiler |
| EP1224811A1 / WO2001022739 | about 2000–2002 | A per-pixel table of when each pixel changes |
| Green, "Improved Alpha-Tested Magnification", Valve | 2007 | Thresholding an authored texture |
| WCAG 2.0, SC 2.3.1 | 2008 | At most three flashes in any one second |

## Design rules

| # | Rule |
|---|---|
| S1 | Clouds are flat planes hit analytically, or authored strips. No ray march, volume, scattering model or runtime noise. |
| S2 | Sky and cloud colour comes from the textures and the sky's light colours. Never modulate a luminance-only sky texture by a colour table indexed by time and altitude or azimuth. |
| S3 | Switch times come from the authored maps. No code, compiler included, detects facades, rooms, floors or windows, or generates a window layer to composite through a cutout. |
| S4 | The stutter hash only jitters the timing of an authored switch. It never decides which windows are lit. |
| S5 | One control number drives switching. Never build a texture from a timing tree of animations. |
| S10 | The skip map records only whether a tile can show. It never sets timing or light, and never groups texels into windows or buildings. |
| S9 | An order map on `visible` stores order alone. Edge width, softness and speed never come from the map's values: they are fixed or authored numbers. |
| S6 | The flash limiter acts only on control values and streak starts. It never reads, classifies or recolours rendered frames. |
| S7 | Layers composite in list order. No cloud layer tests level or skyline depth. |
| S8 | A bake treats a sky face as the end of a ray, with a colour, as Half-Life and Quake III did. |

The limiter is a safety measure. Capping one number does not prove the picture meets WCAG.

## For counsel
- US10380790B2 and EP3238179A1: every independent claim against the order maps, `drivenBy`, `blink` and the stutter; assignee and status.
- US9582929B2: claims against cloud planes and their light.
- US6999093B1: the colour-table limitation, and status.
- US10621950B2, and any live flash-mitigation filing.
- CN118142175A: claims against texels vanishing by an authored order (the collapsing tower, clearing clouds). Matters more since `visible` joined glow.
- CN116637366A, if China matters.
- Not screened yet: baked sky light scaled live by a control; a baked reflection read by direction where its distance is a miss.

## Searches with nothing on point
English and some Chinese queries: parallax cloud skyboxes; cloud normal-map lighting by game companies; texel-quantised lighting; still-lattice clouds; cylindrical skylines; sky brushes in light bakes.
