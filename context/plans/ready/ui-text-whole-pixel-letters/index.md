# ui-text-whole-pixel-letters

Brief · compact · reads: `context/lib/ui.md` §1, §5 · `context/lib/testing_guide.md` §3 · read at 61e1e2484 (`claude/kind-curie-ts7nei`, which lands `ui-text-shadow`) · evidence: `research.md`

**Sequence:** `ui-text-shadow` and `ui-text-shape-cache` are prerequisites. This builds after both land: shadows must follow the letters it moves, and layout and drawing already share shaped text by then.

## Problem
The owner, from the text shadow benchmarks: a screen of new text can cost a whole frame. At 4K without shadows, the first frame of 1,000 letters takes 17.7 ms of frame-thread time on the Mac and 7.4 ms on Windows. The cause is that glyphon stores a letter once for each quarter-pixel x position it lands on, so that screen's 94 different letters rasterize and upload 349 times. When this is done, large text in menus and the HUD draws each letter, face and size from one stored image, and boxes, centering and shadows match the letters as drawn.

The big win is anticipated, for mods with mission logs. The one on a real screen is smaller. The controls panel shows about 400 of its 950 letters at a time, and its first frame should drop from about 117 images to 71. That is an estimated 1 ms (Windows) and 2 ms (Mac) at 4K, once. A screen whose letters are all different gains nothing.

## Decisions
- **Text at 32 device pixels and up is snapped: its letters sit whole pixels apart.** The threshold is one named constant, and at 32 it covers all engine text at 4K, 16 logical px and up at 1440p, and headings at 1080p. Large letters cost the most and show uneven spacing the least; the owner judges the look, so the number can move.
- **One shared check decides whether text is snapped, from its font size in device pixels** (owner, 2026-12-25). Layout and drawing both call it. A flag stored on each text could fall out of step with its size, and boxes would stop matching their letters.
- **Smaller text does not change.** Rounding would move its letters by a visible share of their width.
- **The rule is the engine's, with no author or player switch.** It follows from the display, which an author cannot see.
- **Layout measures text as it will draw.** It shapes at device size under the same rule, adds up the letters' rounded advances, and converts back to logical pixels. Otherwise text overflows its box or sits off center.
- **Text widths may differ by up to about 3% between 1080p, 1440p and 4K** (owner, 2026-12-25). Long monospace lines move the most, and boxes sized to text follow (`research.md` §Width). This departs from the uniform scaling `done/M13--descriptor-tree-layout` accepted, and `ui.md` §1 records the new contract.
- **A change of UI scale measures every text again.** At one aspect ratio the logical canvas is the same at every resolution, so layout would otherwise reuse the old widths.
- **World-anchored text keeps its smooth sideways motion** (owner, 2026-12-25). Its position is the only one not already whole, so a drifting line still stores up to four images per letter, as it does today. Rounding the position would save those and make damage numbers step sideways.
- **The look is judged before layout is touched.** Snapping alone is a few lines and shows the final spacing. If the owner rejects it at every threshold, the brief ends there.
- **Non-goals:**
  - Rasterizing ahead of time, or spreading letters over frames: text never pops in (`ui.md` §5).
  - Text scale and wrapping: `E23--accessibility` owns them and will measure through this path.
  - Text shadow masks, which are already one per letter; settled text; forking glyphon or cosmic-text.

## Acceptance
### Automated
- [ ] At 4K, the benchmark's 1,000-letter screen stores one image per distinct letter. Two sizes of one letter store two.
- [ ] Text just below the threshold draws the same pixels as before the change, in a screen-anchored tree and in a world-anchored template at an x position that is not whole (W3). Text exactly at the threshold is snapped.
- [ ] For the engine's two families, upright and slanted, one logical size laid out at 1080p, 1440p and 4K, with the threshold between two of them: the width layout measures, times the UI scale, equals the sum of the drawn letters' advances, within float rounding. The row fails if either side reads the line width cosmic-text reports, or if layout shapes at the logical size.
- [ ] A tree resized through 1080p, 1440p and 4K, and back, lays out exactly as one built fresh at each size. So does a world-anchored template. Each holds a monospace line whose width differs by more than two logical pixels between any two of those sizes, and which is above the threshold at two of them (W1, W2).
- [ ] Centered snapped text in a box sized to its content sits within one logical pixel of center, in the monospace family at a length where the old measure would miss by more.
- [ ] A world-anchored line at the threshold drifts sideways on screen by a sixteenth of a pixel a frame. On every frame, all repeats of a letter in it draw from one image; over one whole pixel of drift, each letter draws from four. Its shadow keeps a fixed offset from its letters as drawn (W4).
- [ ] A frame whose text did not change still prepares nothing.
### Manual
- [ ] The owner compares before and after at 1080p, 1440p and 4K: the controls and accessibility panels, the dev HUD, a line of monospace, and damage numbers while turning. The owner accepts the look or names a new threshold.
- [ ] One release run of `text_shadow_scenarios` on each of the owner's machines reports the shadows-off first frame of 1,000 letters against the run `ui-text-shape-cache` made. Hypothesis: it falls by more than half on both. Reported, not gated.

## Path
Non-binding.
- Seams: `shape_span`, `measure_run`, `layout_leaf` and its callers, and the `last_viewport` gates in `UiTree` and `PresentationTemplateLayout`.
- `Buffer::set_hinting(Hinting::Enabled)` rounds each advance during layout. The line's reported width is computed before that and stays unrounded; each `LayoutGlyph::w` is rounded. `a_shaped_line_is_as_wide_as_the_layout_measured_it` compares reported widths on both sides, so it passes with the defect present.
- One shaping function in the UI crate, called by layout and drawing, would keep the rule in one place.
- taffy's cache key holds known and available sizes and no scale. Marking text nodes dirty when the scale changes follows `mark_image_nodes_dirty`.
- taffy also rounds boxes to whole logical pixels, so a box and its text can still differ by that much.
- Strongest rival: draw large letters as glyphon custom glyphs, each rounded where it lands. Layout would not change at all. Rejected for a second text path, ids that glyphon never says are free again, and gaps between equal letter pairs that vary by a pixel (`research.md` §Rivals).
- Leaving layout alone and accepting the drift is simpler still, but monospace lines miss by up to about 20 device px.
- `ui-text-shape-cache` tests that layout and drawing share a run across two sizes. Layout then measures at the drawn size, so that test must pick two sizes itself. This work updates it.
- First slice: snapping in `shape_span` alone with the stored-image row, then the owner's screenshots, before layout changes.

## Open questions
None.
