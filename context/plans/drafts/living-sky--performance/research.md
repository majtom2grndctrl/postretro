# living-sky--performance — research

Read at a67e16b75. Timings: GTX 1660 Super, Vulkan, profiling build, 2026-12-26. Sky pass alone, median of 240 frames after 120 of warm-up. Core clock held 1950 MHz throughout; repeats agree within 1%.

**Views.** *Banks:* the rooftop from (−13.0, 8.8, −13.0), yaw 180, pitch 20, FOV 100, eleven layers. *Gate:* `sky-perf` at the cost gate's pose.

## What the probes showed

Rewrites of the shader, run through a throwaway engine that read it from a file.

| Shader | Banks, 1080p | Gate, 1080p | Banks, 960×540 |
|---|---|---|---|
| At a67e16b75 | 4.47–4.49 | 3.91 | 1.37 |
| Leaner, same picture to the byte (on `main`, PR #806) | 3.23 | 2.82 | 1.01 |
| Horizon cells stored, decks live, four plain reads | 2.40 | — | — |
| Horizon cells stored, decks live, one filtered read | 2.13 | — | — |
| Horizon cells and decks' drift stored, four plain reads | 2.18 | — | — |
| Horizon cells and decks' drift stored, one filtered read | 1.87 | 1.50 | 0.58 |
| Every layer finished, one filtered read: the floor | 0.75 | — | — |
| Finding where each layer is met, and no more | 0.54 | — | — |

- Brick beside the gate view: 1.60, so the gate ratio goes 2.4, 1.8, 0.9 before the fill is counted.
- **The stored rows leave out the fill.** Guess: 0.2 ms, from 501,248 cells at what a cell costs today. Nothing has measured it.
- **The stop bar allows 2.42 ms with the fill in it.** Horizon layers alone, read four times, leave the fill 0.02; read once with a filter, 0.29. Those two rows ran without the skip map.
- The stored rows read real images in place of finished cells, so they have the right cover and reads and the wrong colours.
- A live shader split by kind of layer, storing nothing: 3.19, with 48 of 8.3 million channel values one step off.
- Dropping the skip map from the live path costs 0.23 ms; in the stored build with one filtered read it saves 0.12.

**The machinery costs more than the work.** A content-only stand-in gave every horizon layer a plain image with no light, helper, dither or drift, and still took 3.99 ms. Drawn alone, a skyline cost 0.71 as painted and 0.68 to 0.69 plain, and the stars, one plain image, 0.70. Giving the same layers a short path in the shader is what saved the time. A builder who stores cells and reads them through the old path will see almost nothing.

| Content, shader at a67e16b75 | Banks |
|---|---|
| Nothing drifts | 4.04 |
| No `dither` | 4.45 |
| Diagonal wind | 5.02 |
| Plain layers, still decks | 3.99 |
| The same, less stars and high deck | 3.20 |

## Sizes

The rooftop stores 370,176 horizon cells and 131,072 deck cells. At 8 bytes a horizon cell, and 8 more for a deck's slope and glow, that is 4 to 5 MB. One 8192 by 1024 image shared by sixteen layers would be 134 million cells, a gigabyte: `MAX_SKY_IMAGE_BYTES` bounds images, not their uses.

## Why a cell can be shared

By symbol, in `sky.wgsl` and `render-cpu`'s `sky`:
- A horizon cell's `shade_texel` reads its column, its row, the layer's record and its helpers. `order_at`, `frayed` and `left_at_end` take the same, and none takes the eye.
- `SkyFrame::pack` and `placed` give the main and mirror records different `across`, `down` and `plane` rows, and nothing else that a cell reads.
- An overhead layer's helpers, light and dither use the cell's place in the sky; its image repeats beneath them, so those cannot be stored per image cell. `Painted` can.
- `SkyMotion::slide` gives whole texels and 256ths from an `f64` drift that adds speed times elapsed time, so a cell is a function of the drift held, the clock and the controls. Frames drawn change it only by what the controls did between them.
- `carry_motion` keeps a layer's drift across a preview swap whatever its new speed, so a layer that no longer drifts can still stand part of a texel along. Drawn as now, it is right; read as if its image were its cells, it is not.
- `meet_horizon` holds a row to the image's last half row, but `reconstruct` on cells under a pixel can ask for the row after it. A stored layer needs that row filled as its own: it takes the last row's paint and helpers, but `frayed` gives it its own place in the dither.

## Pin table

| ID | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A level has two skies. The main view draws the first; the mirror draws both. | Main fills and draws the first; the mirror then fills the second before its own forward pass, and draws both. | Each sky fills once, before its own first draw. Whether one has filled says nothing of the other. |
| P2 | Nothing changes between two frames: one moment, one set of controls, one view. | Fill and draw; every stored cell is spoiled; fill and draw again. | The second fill writes every cell of every stored layer, in view or not. It asks neither what changed nor what is seen. |
| P3 | Two runs reach one moment, one through a storm and one without. | A control that drives speed moves at different times in each; the clock then reads the same. | Their drift differs, and so do their cells. That is correct. Runs through which every speed held still match to the byte, in one jump or many steps. A speed that moves is summed frame by frame, so its drift depends on the frames, as it does today. |
| P4 | Live preview swaps a sky that stores layers for one that stores fewer, or none; then the level unloads. | Draw; swap between frames; draw; unload. | After the swap only the new sky's textures are held, and its first frame reads none of the old cells. After the unload none are held. |
| P5 | A second level is built and waits while the first one draws. | Build the second; draw frames of the first; publish the second; draw. | No fill of the second is recorded before it is published. Its first drawn frame fills it in full. |
| P6 | An overhead layer drifts, and live preview sets its speed to 0. | Draw mid-drift; swap; draw. | The new layer stores nothing and stands where the old one stopped, part of a texel along if that is where it was. |

## Rivals

| Shape | Why not |
|---|---|
| Specialise the live shader only | 3.2 ms, against 2.1 to 2.4 with cells stored and the fill guessed in |
| One filtered read for the drift alone | A horizon layer's helpers switch each image texel before the blend, so a filter would blend first |
| Redraw a layer only when it changed | Saves part of the fill. In a storm the near deck changes every frame anyway. Re-opens S24 and S28 |
| Fill only columns in view | Saves part of the fill; S24 and S30 |
| A stored far picture | S31; softens cells |
| Store or draw live by screen size, each frame | S29 bars it, and stored cells still read cheaper at 960×540 (0.58 against 1.01, before the fill) |

Precedent: Quake's software renderer merged its two sky layers into one image and drew from that; its surface cache did the same for lit walls. Quake III drew each cloud stage on screen every frame. On AMD, compute over a full-screen draw is worth about 2% by the vendor's guide; `rgba16float` renders and filters everywhere wgpu runs.

**The water precedent.** `drafts/reflection-probe-cell-path/` spiked cells for reflections. It broke even at about one pixel a cell, and at one near view at 4K the 1660 paid 8.4 ms to read cells the Mac read freely. The sky's probes read finished images, not cells written that frame, so they do not rule that out.

**Strongest objection:** a fill pays for cells nobody sees. A sliver of sky, or one behind the player, may cost more than today: `draws_bucket` counts a range the GPU cull then empties. Hence the Manual row.

## Not verified
- Any figure on the Mac, for the leaner shader or for stored cells.
- The fill's cost anywhere.
- DX12 timings. Every run above used Vulkan.
