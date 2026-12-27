# living-sky — IP check

> **Engineering triage, not legal advice. 2026-12-22. Design read at b95ea158.** An outside review the owner commissioned read the claims in full on Google Patents. This file summarizes that review; the claims were not re-read here, since the patent sites are unreachable from this session. Statuses are Google's and unconfirmed at the USPTO, EPO or CNIPA. The Chinese claims are machine translations. This is not a clearance.

## Bottom line
- On the review's reading, every independent claim needs at least one element this design lacks. None needs a change of design.
- The nearest contact was a hashed stutter, against the window-lighting family. The design no longer has one: S4.
- No filing surfaced that claims flat cloud planes, light quantised to texels, a still cell lattice, horizon layers, or sky faces in a bake. That search was shallow, and one extra query turned up a filing nobody had listed.

## Filings

| Filing | Status | What every independent claim needs | This design | Confidence |
|---|---|---|---|---|
| US10380790B2, procedural window lighting. Robert Bosch | Active; est. expiry 2035-12-22 | Floor boundaries found from a facade texture's window areas; a window layer generated from them; a pseudo-random function against a threshold, per pixel along each floor; combined through a transparency cutout | No boundaries, no generated layer, no cutout, no pseudo-random function (S4) | High |
| EP3238179B1, same family | **Granted 2026-02-11**; est. expiry 2035-12-22 | All that, plus a 3D building model, ray-traced room interiors and an in-vehicle navigation application | Absent | High |
| WO2016106365A1, same family | Ceased | Room or floor boundaries, a generated layer, a cutout | Absent | High |
| US9582929B2, dynamic skydome. Wolfgang Engel, once Confetti | Active; est. expiry 2035-02-10 | Blending depth and weight into a buffer by given formulas, then lighting from the rebuilt depth. Volumetrics and scattering are in dependent claims only, so lacking them is not what separates this design | Absent under S11 | High |
| US6999093B1, time-of-day sky. Microsoft | **Expired**; adjusted expiry 2024-03-17 | A grayscale sky recoloured from colour data that varies with a parameter. Claims 1 and 14 need neither time nor a table | Nothing to avoid once the USPTO confirms | Medium on status |
| CN118142175A, dissolve. NetEase | Pending; claims can change | A generated gradient texture, and particles | Absent | Medium-high |
| CN114359081B, liquid dissolve. NetEase | Granted 2025-08-15; est. expiry 2041-12-24 | A normal map built from the dissolve map's shifted copies, fused with the original normals | Absent under S12. The threshold half is close | Medium-high |
| US10621950B2, video flash correction. Interra Systems | Active; est. expiry 2038-03-01 | Finding flashes in a video stream's frames and changing pixel luminance | Absent under S6 | High |
| US11684852B2, skyboxes. Sony Interactive Entertainment | Granted 2023; claims not read | — | Unrelated on the abstract | Low |

Seen, not charted: CN116637366A (not found); US8274516B2 (shader animation from a timing tree held in a texture); US7212206B2 and US12499607B2 (lighting at texel centres, for precomputation and light maps); EA's accessibility patent pledge, whose numbers and terms were not obtained.

## Prior art
Dates are release or publication years, some from general knowledge. Confirm before relying on one.

| Work | Date | Shows |
|---|---|---|
| Jump Bug | 1981 | Parallax clouds over a fixed sky |
| Palette cycling, LucasArts era | 1990s | Cyclic animation of a still image |
| US5515110A, video wipes. Adobe; shown expired | 1996 | **Best for the order map:** a user-made pattern, a moving threshold per pixel, and an adjustable soft edge, together |
| After Effects, Gradient Wipe | CS3 era; page undated | Dark areas of a grayscale layer go first |
| *Sacred 2* pulse shader write-up | 2013-02-04 | **Best for `blink`:** a texture holds each pixel's start delay, on time and off time |
| Van Dongen, "Interior Mapping" | 2008 | Noise against a threshold lights rooms behind alpha-marked windows. Cited in the Bosch US file, and allowed over |
| Polycount and GameDev.net threads | 2006, 2009 | Normal maps on flat cloud textures |
| US6999093B1's description | 2006-02-14 | Script-driven sky recolouring, a lightning flash among its examples |
| Quake sky | 1996 | Scrolling layers at different speeds on sky brushes |
| Half-Life `light_environment` | 1998 | Sunlight entering from sky brushes |
| Quake III shader manual | about 1999 | Cloud height, scrolled cloud stages, sky lighting in the light compiler |
| EP1224811A1 / WO2001022739 | about 2000–2002 | A per-pixel table of when each pixel changes |
| Green, "Improved Alpha-Tested Magnification", Valve | 2007 | Thresholding an authored texture |
| WCAG 2.0, SC 2.3.1 | 2008 | At most three flashes in any one second |

## Design rules

| # | Rule |
|---|---|
| S1 | Clouds are flat planes hit analytically, or authored horizon images. No ray march, volume, scattering model or runtime noise. |
| S2 | Sky and cloud colour comes from the textures and the sky's light colours. Its reason, US6999093B1, is shown as expired; a later time-of-day sky may drop this rule once the USPTO confirms. |
| S3 | Switch times come from the authored maps. No code, compiler included, detects facades, rooms, floors or windows, or generates a window layer to composite through a cutout. |
| S4 | The stutter is one fixed pattern of the control's travel past a texel's painted place. No random or pseudo-random function, and no input from a texture coordinate, row, or floor, window or building number. The paint alone sets both end states. |
| S5 | One control number drives switching. Never build a texture from a timing tree of animations. |
| S10 | The skip map records only whether a tile can show. It never sets timing or light, and never groups texels into windows or buildings. |
| S9 | An order map on `visible` stores order alone. Edge width, softness and speed never come from the map's values: they are fixed or authored numbers. |
| S6 | The flash limiter acts only on control values and streak starts. It never reads, classifies or recolours rendered frames. |
| S7 | Layers composite in list order. No cloud layer tests level or skyline depth. |
| S11 | No cloud pass blends depth and weight into a buffer and lights from the result. |
| S12 | No normal, edge light or edge thickness is derived from an order map. A lit edge on parting clouds is painted into the cloud normals. |
| S13 | No shipped tool fills an order map by window, or finds windows in an image. |
| S23 | A `dither` tile is a painted image that stores order alone, fixed to the grid. How far it frays is one engine constant (S9), and no code generates the tile (S1). |
| S14 | Order maps drive flat sky images only. Using one on a building's walls in the level needs a new check. |
| S8 | A bake treats a sky face as the end of a ray, with a colour, as Half-Life and Quake III did. |

The limiter is a safety measure. Capping one number does not prove the picture meets WCAG.

## For counsel
Worth asking before a commercial release:
- US10380790B2: could an order map count as an equivalent of the cutout layer? Does an artist painting noise into one count as the pseudo-random function? What did the applicant argue to get the floor limits allowed?
- US6999093B1: confirm the expiry.
- The NetEase filings, if the game ships in China: a native reading of CN114359081B, and a watch on CN118142175A.
- Whether a wider search is worth its cost.

A baked reflection read by direction where its distance is a miss is screened in `ip-check-reflections.md`: build with rules S15–S22. Baked sky light scaled live by a control meets a rule the project already has: `context/research/gi-rtx-lite/ip-check.md` §Design rules, on US12293451B2.

## Searches with nothing on point
English and some Chinese queries: parallax cloud skyboxes; cloud normal-map lighting by game companies; texel-quantised lighting; still-lattice clouds; cylindrical skylines; sky brushes in light bakes. The outside review found no dated example of lightning revealed from a painted order; it did not search for lit cloud under a bolt, still cells, or tile classification.
