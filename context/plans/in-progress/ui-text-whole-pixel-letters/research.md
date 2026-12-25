# ui-text-whole-pixel-letters — research

Read at 61e1e2484. Library source: cosmic-text 0.19.0, glyphon 0.12.0 and taffy 0.14.0, the versions in `Cargo.lock`.

## Why one letter is stored several times
- `CacheKey` holds an x bin of a quarter pixel. `LayoutGlyph::physical` truncates y, so y has one bin.
- glyphon rasterizes and uploads one image per key, with one `write_texture` call each.
- `project_rect` rounds the origin of every tree text. `push_translated_text` adds an unrounded world anchor.
- `gather_span` calls `physical` on the same buffers and origins glyphon draws from, and places each shadow at the letter's own x bin, so shadows follow. `MaskKey` already ignores the bin.

## Cost per new letter
From the shadow branch's recorded runs, shadows off, 4K:

| | Windows | Mac |
|---|---|---|
| Rasterizing 40 letters, timed apart | 0.60 ms | 0.63 ms |
| glyphon's prepare for 40 letters | 0.85–0.91 ms | 3.0–3.6 ms |
| First frame, 1,000 letters | 7.4–7.7 ms | 17.7–18.8 ms |

On the Mac most of the cost is not rasterizing. The upload per letter is the likely cause, not confirmed. Either way it scales with stored images. Dividing the 1,000-letter frame by its 349 images, less about 1 ms of shaping, gives estimates of about 3 ms (Windows) and 6 ms (Mac) at 94 images.

## Stored images
Runs of an offline program on a Linux container, release profile, 4K sizes. The benchmark is in Inter; the panel uses both engine fonts, as it does in the engine:

| Screen | Letters | Images now | Snapped | Rasterizing, now / snapped |
|---|---|---|---|---|
| 1,000-letter benchmark | 978 | 349 | 94 | 3.70 / 1.08 ms |
| Controls panel, 16 rows in view | 394 | 117 | 71 | not timed |
| Controls panel, scrolled to the end | 949 | 170 | 83 | not timed |

The panel's rows use the engine's command names and default keyboard bindings. The number in view is an estimate from its 420-pixel scroll height; 10 rows give 101 images against 61. The saving in milliseconds is also an estimate: 46 fewer images at the per-image cost implied by the 40-letter and 1,000-letter frames, about 18 µs (Windows) and 43 µs (Mac). It is paid once per image for as long as glyphon keeps it. The recorded 300-different-letters screen would barely change.

The benchmark cycles through every printable ASCII character, so it is near the worst case for one face and size.

## Width
Same program: seven strings of 2 to 52 characters, logical sizes 11 to 30, scales 1, 1.5, 2 and 3. Largest differences between snapped and unsnapped width at 32 device px and up:

| Family | Device px | Share of width |
|---|---|---|
| Inter | 9 of 781 (40 digits, 33 px) | about 1.6% (3 digits) |
| JetBrains Mono | 21 of 1,685 (52 letters, 54 px) | about 1.9% (52 letters, 36 px) |

Monospace is the worst case: every advance rounds the same way, so the error adds up. cosmic-text reported the unsnapped width in every case.

Between two resolutions the errors can have opposite signs. JetBrains Mono advances 0.6 em, so this is arithmetic, not a run:

| Logical size | 1080p | 1440p | 4K | Spread | Over 52 letters |
|---|---|---|---|---|---|
| 17 | 10.20 | 10.00 | 10.33 | 3.3% | 17 logical px |
| 18 | 10.80 | 11.00 | 10.67 | 3.1% | 17 logical px |
| 24 | 14.67 | 14.50 | 14.33 | 2.3% | 17 logical px |

17 and 18 are the worst whole sizes from 11 to 30; 24 is the panel's title. Window sizes just either side of the threshold can differ by about 5%.

## World-anchored text
`CacheKey` has four x bins, so a letter can never have more than four images per face and size. A drifting line reaches that today, since each letter passes through every bin. With whole advances, all letters of a left-to-right line share the origin's bin, so a frame stores one image per letter and the drift still reaches four over time. Float rounding can split a letter over two images when the origin lands on a bin edge. That is rare and invisible, but a test must step clear of it; steps of a sixteenth do.

Rounding the origin too would hold it at one. For ten digits that saves 30 images, 0.5 ms (Windows) to 1.3 ms (Mac) in total at the per-image cost above, spread over many frames. The price is damage numbers that step sideways by whole pixels, and a rule for the template's bars, icons and small text, which take the unrounded anchor.

## Resize
`Cache::get` compares known dimensions, available space, parent size and axis. `logical_canvas_size` is 1280×720 at every 16:9 resolution. So a resize at one aspect calls `compute_layout_with_measure`, and clean nodes answer from the cache without measuring.

## Rivals
- **Snap in the renderer only.** One line, but boxes and centering drift by the amounts above.
- **Round each letter's position instead of its advance.** The error stays within half a pixel and never adds up, so layout, resize and centering need no change. cosmic-text exposes no way to edit a laid-out glyph, but `TextArea::custom_glyphs` takes positioned images, and `letter_atlas.rs` already uses it for a placeholder. It could also share a raster with the shadow mask, which would help a screen of all-different letters. Against it:
  - Ids are `u16`, and glyphon does not report an eviction, so an id cannot safely be reused. A resize drag makes new sizes every frame.
  - `InnerAtlas::grow` panics if the callback cannot redraw an id it still holds, so the engine would keep every such image itself.
  - Text would take a different path on each side of the threshold.
  - Equal letter pairs would get gaps that vary by a pixel. Rounded advances keep each pair constant, which shows most in digits and monospace.
- **Rasterize a screen's letters ahead of time.** Keeps the look. Needs every string, size and face before a screen opens, and glyphon may evict what no span draws.

## Pins
| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| W1 | Resize with text above the threshold at both sizes | 1440p, then 4K; the tree is otherwise clean | Every text is measured again; layout equals a fresh build at 4K |
| W2 | Resize across the threshold, both ways | 1080p, then 4K, then 1080p | Each layout equals a fresh build at that size; the second 1080p equals the first |
| W3 | A world-anchored template with small text, at an x position that is not whole | Drawn below the threshold | Same pixels as before the change |
| W4 | A world-anchored line of large text that repeats a letter | Drifts sideways one whole pixel, in steps of a sixteenth, on screen | Each frame uses one image per letter; the whole drift uses four |
