# ui-text-shadow — research

Source read at 7ff16f83; glyphon 0.12.0 and cosmic-text 0.19.0 read from their published crates.

## glyphon
- `prepare_with_depth_and_custom` draws each `TextArea`'s custom glyphs before that area's letters, clips both to `TextBounds`, and takes depth from `metadata`. A later area's custom glyphs therefore land over an earlier area's letters. Emitting shadow-only areas first, over an empty buffer, fixes the order within a span.
- UI text tests depth `LessEqual` and does not write it, so order within a span is submission order.
- Cache key: `u16` id, width, height, subpixel bins. The id must stand for face, glyph, size and shadow shape. Reusing an id while its old mask is still cached draws the wrong mask.
- `InnerAtlas::grow` re-requests every cached glyph and panics when the rasterizer returns `None`. glyphon never reports evictions. Dropping a mask needs either an atlas reset or a blank mask of the same size returned for its retired id: `validate` checks only size and content type.
- The rasterizer callback runs while the font system is borrowed, so letters must be rasterized before `prepare`.
- `PrepareError::AtlasFull` fails the whole span, letters included. The fallback re-prepares without shadows.
- `SubpixelBin` has four steps per axis: up to 16 masks per glyph for text that drifts.

## Per glyph against per string
An offline mock-up drew JetBrains Mono at 36 px over repo textures: outline 1, Gaussian sigma 2 logical px, scale 2, linear blending. Overlapping per-glyph shadows with source-over, against blurring the whole string, differed by 1.5 of 255 on average where they differed at all, and 21 at most. They looked the same by eye. The outline did most of the work. This is not an engine frame.

## Build cost
Outline plus blur on synthetic letter masks, one thread, 2.1 GHz cloud Xeon. The second kernel only reorders loops over rows so the compiler can vectorize.

| Glyph | Mask | Direct loops | Row kernel (median) |
|---|---|---:|---:|
| 36 px (HUD, 1440p) | 49×55 | 0.43 ms | 0.07 ms |
| 54 px (HUD, 4K) | 72×80 | 1.5 ms | 0.21 ms |
| 120 px (title, 1440p) | 100×118 | 1.8 ms | 0.27 ms |
| 192 px (title, 4K) | 155×184 | 7.1 ms | 0.86 ms |

Forty new HUD glyphs at 4K take about 8.5 ms with the row kernel: half a 60 Hz frame. A faster kernel alone still hitches, and cost grows with content. Letter rasterization and atlas upload stay on the frame thread and are not measured here.

## Rivals
- **Whole-string GPU blur.** Offscreen mask, two blur passes, composite, cached per string. Needs a second glyphon atlas format or target, splits the UI pass at every shadow to keep painter order, and re-blurs on every value change. Better only for very wide blurs.
- **Per-glyph masks built on the GPU.** Same cache as the chosen shape, with the outline and blur in fragment passes. Feasible on every backend: `R8Unorm` is a core render target (not a core storage format, so fragment rather than compute), needs no optional feature, and `bloom.rs` is a blur precedent.
  - Gains: shadows land on the frame the text does, so no budget, worker or streaming. Rough texture-rate arithmetic puts forty 4K glyphs well under 1 ms of GPU time. Not measured.
  - Costs: glyphon's atlas is private and not a render target, so the engine needs its own atlas, allocator, eviction and draw path. Letters still rasterize on the CPU. The settled frame gains a draw per text span, and unless uploads are change-gated, a write as well; glyphon's retained vertices cost neither.
  - Worth revisiting for wide blurs, many large titles, CJK-heavy screens, or animated shadow shapes.
- **Offset copies of the text.** No masks, gives an outline or hard shadow only. Overlaps show under translucent colors.
- **SDF font.** Cheap shadows at any size, but replaces glyphon's shaping-to-atlas path.
- **Pre-warm only.** Hides the known set and still hitches on player names, resizes and unforeseen characters.
- **Per-frame build budget, no thread.** Streams too, with no lost-worker case or late results. At 1 ms a frame, ten digits land in one frame at 1440p and about three at 4K; forty new 4K glyphs take about nine. The dev menus sit on fills, so that last case is rare today. A worker can replace it later without touching the surface.

## Surface
```typescript
// A: chosen. One object, one theme category.
Text({ content, textShadow: { color, outline: 1, blur: 4 } });

// B: outline and shadow as separate props. Clearer names, two categories to keep in step.
Text({ content, textOutline: { color, width: 1 }, textShadow: { color, blur: 4 } });

// C: CSS-style list. Most flexible, one mask per entry, and the outline becomes a trick.
Text({ content, textShadow: [{ color, blur: 0, spread: 1 }, { color, blur: 4 }] });
```
A bakes both parts into one mask and lets a variant strengthen both with one token.

## Existing behavior
- `Text` has no shadow field; every run enters through `UiDrawData::push_text`.
- A container's fill draws from `container_backdrop`. Buttons and slider labels are `NodeContext::Text` leaves with no fill of their own.
- `Border.texture` is parsed and never bound: panels draw the white texel. `ui_quad.wgsl` also maps margins as a fraction of the rect, which stretches corners.
