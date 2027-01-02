# living-sky--performance — IP check

> **Engineering triage, not legal advice. 2026-12-26.** A shallow web search and a claim-by-claim comparison. Claims were read through a tool that summarises pages, never verbatim, so re-read any claim before relying on it. Statuses and dates are Google's. This is not a clearance.

## Bottom line
- **Storing each layer's cells, all of them, every frame:** each claim seen needs at least one element this design lacks.
- **A stored picture of the far layers, refreshed every few frames:** a live claim appears to read on it. Not built (S31).
- No claim surfaced on redrawing, in full, one texel per painted cell with drift, thresholds and dither.

## Filings

| Filing | Status | What the claim needs | This design lacks | Read |
|---|---|---|---|---|
| US9728002B2, AMD | Active | Shading only a subset of texels, chosen by what another frame cached | Any subset, any reuse | Claim |
| US10535186B2, Intel | Active to 2036 | A pass that computes a shading rate; asking whether texels are already shaded | Both | Claim 1 |
| US10354432B2, Intel | Active | Ray tracing with texture-space caching over filter footprints | Ray tracing, a cache | Claim summary |
| US9747718B2, US9754407B2, NVIDIA | Active | A shading grid whose elements follow the primitive's shape | Cells are the painted image's own | Claim 1 |
| US11436783B2, Oxide | Active | Raster and shade loops at different rates, and a buffer of misses | One loop, no miss path | Summary of claim 1 |
| US12136166B2, Qualcomm | Active | Meshlets, with visibility and atlas layout for each | All of them | Claim 1 |
| US11721064B1, Meta | Active | A server that builds a view-dependent atlas and reshades part of it | Server, view, subset | Claim 1 |
| US12673266B2, Tencent | Active to 2042 | Weather maps, removing one outside the character's view | Any removal by view | Claim 1 |
| US20250111601A1, AMD | Pending | Not read. The description has a visibility pass and a rate controller | — | Description |
| **US11120615B2, Hulu** | **Active, listed to 2038** | Claim 16: draw one set of objects every frame, draw a second once and show it for N frames, then renew it | **Nothing, for a stored far picture.** For this design: no second rate | Claims 1, 16 |

Not read: US12825011B2, US11676324B2, US12322029B2, US11804008B2, US12412332B2, US20200364926A1, CN108694738B. Not done: a Chinese search, a search by class, a USPTO status check, any file history.

## Prior art

| Work | Date | Shows |
|---|---|---|
| Reyes, Cook and others | 1987 | Shading on the surface, apart from pixels |
| Quake's surface cache | 1996 | Texture and light combined into a stored lit surface, then drawn |
| Quake's software sky | 1996 | Two scrolling layers merged into one image, which the screen then reads |
| Borshukov and Lewis | 2003 | Lighting in texture space, then sampled |
| Schaufler, impostors | 1996 | A distant picture kept across frames |

## Design rules
S1–S23 are `living-sky`'s.

| # | Rule |
|---|---|
| S24 | A fill writes every cell of every stored layer, every frame its sky draws. Nothing picks cells or layers by view, visibility or an earlier frame. Whether a sky is in view at all is the frame's draw list, as it is for its draw. |
| S25 | No pass marks, requests or asks which cells are needed or done. |
| S26 | No shading rate is computed or varied, by tile, layer, primitive or frame. |
| S27 | The cell grid is the painted image's own, never derived from mesh, primitive or meshlet. |
| S28 | A fill reads no earlier output: no history, no blend over it, no reprojection. |
| S29 | One loop at one rate. A layer is stored or live from load, by size, and no missing cell sends a pixel to the live path. |
| S30 | No layer or map is left out for lying outside the view. The skip map tests paint, not view, and stays. |
| S31 | No stored picture of far layers until counsel answers on US11120615B2. A sky picture baked at level build under S36 is not one. |

## For counsel
- US11120615B2, claim 16: does it reach a stored sky layer in a game? The impostor papers above predate it.
