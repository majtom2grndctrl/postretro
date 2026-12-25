# ui-text-whole-pixel-letters

Brief · compact · reads: `context/lib/ui.md` §1, §5 · `context/lib/testing_guide.md` §3 · read at 90ff03062, and dd80b3734 (`claude/kind-curie-ts7nei`) for the text shadow code · evidence: `research.md` · starts after `ui-text-shadow` and `ui-text-shape-cache` land

## Problem
The owner, from the text shadow benchmarks: a screen of new text can cost a whole frame. At 4K without shadows, the first frame of 1,000 letters takes 17.7 ms of frame-thread time on the Mac and 7.4 ms on Windows. The cause is that glyphon stores a letter once for each quarter-pixel x position it lands on, so that screen's 94 different letters rasterize and upload 349 times. When this is done, large text draws each letter, face and size from one stored image, and boxes, centering and shadows match the letters as drawn.

The big win is anticipated, for mods with mission logs. The one on a real screen is smaller. The controls panel lists about 950 letters but shows about 400, and its first frame drops from 117 images to 71: an estimated 1 ms (Windows) and 2 ms (Mac) at 4K, once. A screen whose letters are all different gains nothing.

## Decisions
- **Text at 32 device pixels and up puts every letter on a whole pixel.** One named constant, compared with the font size in device pixels. That covers all engine text at 4K, 16 logical px and up at 1440p, and headings at 1080p. Large letters cost the most and show uneven spacing the least. The owner judges the look, so the number can move after the comparison below.
- **Smaller text does not change.** Rounding would move its letters by a visible share of their width.
- **The rule is the engine's, with no author or player switch.** It follows from the display, which an author cannot see.
- **Layout measures text as it will draw.** It shapes at device size under the same rule, adds up the letters' rounded advances, and converts back to logical pixels. Text can then differ in width by up to about 3% between 1080p, 1440p and 4K, and long monospace lines move the most (`research.md` §Width). The alternative is text that overflows its box or sits off center.
- **Layout stops being identical at every resolution of one aspect ratio.** `done/M13--descriptor-tree-layout` accepted uniform scaling, and `ui.md` §1 exempts glyphs from pixel snapping. This departs from both for large text, and `ui.md` §1 changes at promotion. A box a mod sizes to its text differs with it.
- **A change of UI scale measures every text again.** At one aspect ratio the logical canvas is the same at every resolution, so layout would otherwise reuse the old widths.
- **A world-anchored template holding large text rounds its x position as a whole.** It is the only text whose origin is not already whole, and it already moves by whole pixels vertically. Rounding only the large text would make it wobble against the template's bars, icons and small text. Small text in such a template therefore moves by whole pixels too, the one exception to the rule above.
- **The look is judged before layout is touched.** Snapping alone is a few lines and shows the final spacing. If the owner rejects it at every threshold, the brief ends there.
- **Non-goals:**
  - Rasterizing ahead of time, or spreading letters over frames: text never pops in (`ui.md` §5).
  - Text scale and wrapping: `E23--accessibility` owns them and will measure through this path.
  - Text shadow masks, which are already one per letter; settled text; forking glyphon or cosmic-text.

## Acceptance
### Automated
- [ ] At 4K, the benchmark's 1,000-letter screen stores one image per distinct letter. Two sizes of one letter store two.
- [ ] In a screen-anchored tree, text just below the threshold draws the same pixels as before the change; text exactly at it is snapped.
- [ ] For the engine's two families, upright and slanted, one logical size laid out at 1080p, 1440p and 4K, with the threshold between two of them: the width layout measures, times the UI scale, equals the sum of the drawn letters' advances, within float rounding. The row fails if either side reads the line width cosmic-text reports, or if layout shapes at the logical size.
- [ ] A tree resized through 1080p, 1440p and 4K, and back, lays out exactly as one built fresh at each size. So does a world-anchored template. Each holds a monospace line whose width differs by more than two logical pixels between any two of those sizes, and which is above the threshold at two of them (W1, W2).
- [ ] Centered snapped text in a box sized to its content sits within one logical pixel of center, in the monospace family at a length where the old measure would miss by more.
- [ ] A world-anchored text at the threshold that drifts sideways in sub-pixel steps stores no new letter image after its first frame, and its shadow keeps a fixed offset from its letters. Its panel, icon and a smaller text in the same template keep their horizontal spacing from it as it moves.
- [ ] A world-anchored template whose texts are all below the threshold draws the same pixels as before the change, at an x position that is not whole (W3).
- [ ] A frame whose text did not change still prepares nothing.
### Manual
- [ ] The owner compares before and after at 1080p, 1440p and 4K: the controls and accessibility panels, the dev HUD, a line of monospace, and damage numbers while turning. The owner accepts the look or names a new threshold.
- [ ] One release run of `text_shadow_scenarios` on each of the owner's machines reports the shadows-off first frame of 1,000 letters against the run `ui-text-shape-cache` made. Hypothesis: it falls by more than half on both. Reported, not gated.

## Path
Non-binding.
- Seams: `shape_span`, `measure_run`, `layout_leaf` and its callers, `push_translated_text`, and the `last_viewport` gates in `UiTree` and `PresentationTemplateLayout`.
- `Buffer::set_hinting(Hinting::Enabled)` rounds each advance during layout. The line's reported width is computed before that and stays unrounded; each `LayoutGlyph::w` is rounded. `a_shaped_line_is_as_wide_as_the_layout_measured_it` compares reported widths on both sides, so it passes with the defect present.
- One shaping function in the UI crate, called by layout and drawing, would keep the rule in one place.
- taffy's cache key holds known and available sizes and no scale. Marking text nodes dirty when the scale changes follows `mark_image_nodes_dirty`.
- taffy also rounds boxes to whole logical pixels, so a box and its text can still differ by that much.
- Strongest rival: draw large letters as glyphon custom glyphs, each rounded where it lands. Layout would not change at all. Rejected for a second text path, ids that glyphon never says are free again, and gaps between equal letter pairs that vary by a pixel (`research.md` §Rivals).
- Leaving layout alone and accepting the drift is simpler still, but monospace lines miss by up to about 20 device px.
- `ui-text-shape-cache` tests that layout and drawing share a run across two sizes. Layout then measures at the drawn size, so that test must pick two sizes itself. This work updates it.
- First slice: snapping in `shape_span` alone with the stored-image row, then the owner's screenshots, before layout changes.

## Open questions
- Is a width difference of up to about 3% between resolutions acceptable, against text that overflows its box? — **blocks build** (recommendation: yes. It takes a line of about 50 monospace letters to reach 17 logical px; short labels move by one or two).
- Does world-anchored text need its position rounded? — **blocks build** (recommendation: no. Drop that decision and its row. Rounded advances already hold a drifting line to at most four images per letter, about 1 ms in total for ten digits, spread over many frames. Rounding would buy that with damage numbers that step sideways by whole pixels).
- Whether the threshold is checked in one shared helper or carried as a flag on each text record — **delegated**.
