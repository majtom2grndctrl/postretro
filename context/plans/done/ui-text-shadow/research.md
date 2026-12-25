# ui-text-shadow — research

Source read at 7ff16f83; glyphon 0.12.0 and cosmic-text 0.19.0 read from their published crates.

## GPU feasibility
Read from source, not run.
- `R8Unorm` and `Rg8Unorm` are core render targets on every backend the engine opens. Neither is a core storage format, so the passes are fragment, not compute.
- glyphon's atlas textures are crate-private and lack render-attachment usage, so masks need an engine-owned atlas.
- `record_ui_layer` hands `UiPass::encode` the frame's encoder before the UI pass opens, so mask passes can precede it in the same submit.
- UI shapes and text already record as one ordered command stream, so a shadow batch before each text span needs no pass split.
- UI text tests depth `LessEqual` and does not write it, so order within a layer follows submission.
- glyphon samples its atlas with nearest filtering, so it keeps up to 16 bitmaps per drifting glyph. An engine-owned atlas can keep one and sample it linearly.
- Letters rasterize on the CPU once more, for the mask. glyphon's copy cannot be read back.

## GPU cost estimate
Arithmetic, not measurement. Forty 72×80 masks are 0.23 M texels. At about 150 samples each for both blur axes and the outline, that is 35 M fetches, well under 1 ms on the target cards. The widest blur at 4K grows a tile past 300 px a side and its kernel past 250 taps, over a billion fetches for the same forty: a hitch unless wide blurs drop resolution.

## Outline: distance, and subpixel position
From the direction review's offline mock-up, not the engine: an 18 px "8" with a 1 px outline, left against right outline darkness across subpixel positions.

| Method | Range of left/right ratio |
|---|---|
| Snapped to whole pixels | 0.15 to 4.7 |
| One mask, linear sampling | 0.81 to 1.25 |
| Exact outline at each position | 0.76 to 1.38 |

A finished outline built by sampling a disk costs about 1,900 samples per texel at outline 8 and 4K. A distance build in two axis passes costs about 100 there, about 14 at outline 1, and can share the blur's passes. The reach follows the outline, so a mask with room for the widest outline would charge every letter for it. Distance should also survive reduced resolution better than a finished edge; not tested.

## Per glyph against per string
An offline mock-up drew JetBrains Mono at 36 px over repo textures: outline 1, Gaussian sigma 2 logical px, scale 2, linear blending. Overlapping per-glyph shadows with source-over, against blurring the whole string, differed by 1.5 of 255 on average where they differed at all, and 21 at most. They looked the same by eye. The outline did most of the work. This is not an engine frame.

## CPU build cost
Outline plus blur on synthetic letter masks, one thread, 2.1 GHz cloud Xeon. The second kernel only reorders loops over rows so the compiler can vectorize.

| Glyph | Mask | Direct loops | Row kernel (median) |
|---|---|---:|---:|
| 36 px (HUD, 1440p) | 49×55 | 0.43 ms | 0.07 ms |
| 54 px (HUD, 4K) | 72×80 | 1.5 ms | 0.21 ms |
| 120 px (title, 1440p) | 100×118 | 1.8 ms | 0.27 ms |
| 192 px (title, 4K) | 155×184 | 7.1 ms | 0.86 ms |

Forty new HUD glyphs at 4K take about 8.5 ms with the row kernel: half a 60 Hz frame. Cost grows with glyph count, size and blur width, all of which authors multiply. Letter rasterization and upload are not included.

## Rivals
- **Whole-string GPU blur.** Offscreen mask, two blur passes, composite, cached per string. Re-blurs on every value change, and a tweening counter re-blurs every frame. Better only for very wide blurs.
- **CPU masks through glyphon's `CustomGlyph`.** No engine atlas or draw path. But builds must stream or take a per-frame budget, so shadows arrive late: about nine frames for forty 4K glyphs at 1 ms a frame. glyphon keys custom glyphs by a 16-bit id, panics when atlas growth cannot re-request one, and fails a whole span, letters included, when its atlas fills. A later area's custom glyphs also draw over an earlier area's letters.
- **Offset copies of the text.** No masks, gives an outline or hard shadow only. Overlaps show under translucent colors.
- **SDF font.** Cheap shadows at any size, but replaces glyphon's shaping-to-atlas path.
- **Distance for the blur too.** One channel, but the falloff is not a CSS-style blur.
- **A per-frame build limit.** Bounds the worst frame, but shadows land after their text. The owner rejected visible text changes.
- **A worker thread.** The same late arrival, unless new text waits for its shadow.

## Surface
```typescript
// A: chosen. One object, one theme category.
Text({ content, textShadow: { color, outline: 1, blur: 4 } });

// B: outline and shadow as separate props. Clearer names, two categories to keep in step.
Text({ content, textOutline: { color, width: 1 }, textShadow: { color, blur: 4 } });

// C: CSS-style list. Most flexible, one mask per entry, and the outline becomes a trick.
Text({ content, textShadow: [{ color, blur: 0, spread: 1 }, { color, blur: 4 }] });
```
A lets a variant strengthen both parts with one token.

## Ordering pins
Reclaim means whatever frees room in the shadow atlas.

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| O1 | Live masks exceed the atlas, or one mask alone does; the screen holds still, then another text moves for many frames, then the excess leaves | full → reclaim → still full, on consecutive frames | one reclaim when the live set first overflows; later frames with the same live set reclaim nothing and rebuild nothing, moving text included; the same letters keep their shadows on every frame; the missing shadows return on the frame the live set fits |
| O2 | A static text's span is unchanged; a later span on the same frame needs a mask that does not fit | static span gated → masks built for earlier spans → atlas fills → reclaim → live masks kept or rebuilt, one submit | the static text's shadow instances follow any mask that moved without preparing its letters; letters uploaded before and after the reclaim never overwrite each other; the frame matches a fresh pass |
| O3 | A menu closes, other text fills the shadow atlas, the menu reopens with identical text | pop → reclaim → return | the returning text rebuilds the masks it lost on its return frame and draws its own letters' shadows; if it lost none, it builds none |
| O4 | A text run's letters fail to prepare after an atlas recovery while its masks exist | letter prepare fails → shadow batch would record | the run draws neither letters nor shadows; both return on the same frame |
| O5 | Two texts share face, size and blur, one with outline 1 and one with outline 8 | same frame; narrow first; wide first; the wide one appears frames later | both outlines draw whole in every order; the pair settles, never rebuilding in turn |
| O6 | Text drifts slowly on either axis | the letter snaps to a quarter pixel across and a whole pixel down; its shadow is placed on the same frame | the shadow follows where the letter drew, not where the text is; the outline keeps its shape between snaps and moves with each one |
| O7 | Spaces, empty text, a color-bitmap glyph; blur 0, outline 0, strength 0, each alone and together | one frame, mixed with ordinary letters | a glyph with no pixels builds no mask; blur 0 with an offset draws a hard-edged copy; outline 0 draws no rim; strength 0 leaves only the outline; a color glyph draws with no validation error and neighbors keep their shadows |
| O8 | Text fades from full to zero | opacity steps down each frame | the shadow darkens nothing at zero, falls at every step until it is too faint to store, and no single step drops it out |
| O9 | Live masks exceed the atlas and stay above it while a counter changes a digit on every frame | full → live set changes → still too large, on consecutive frames | no change reclaims the whole atlas; a letter that stays on screen keeps the shadow it had, or its lack of one; only the new digit may build a mask, and it draws without a shadow if it does not fit |

## Existing behavior
- `Text` has no shadow field; every run enters through `UiDrawData::push_text`.
- A container's fill draws from `container_backdrop`. Buttons and slider labels are `NodeContext::Text` leaves with no fill of their own.
- `Border.texture` is parsed and never bound: panels draw the white texel. `ui_quad.wgsl` also maps margins as a fraction of the rect, which stretches corners.
