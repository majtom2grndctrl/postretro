# ui-text-shape-cache

Brief · compact · reads: `context/lib/ui.md` §1, §5 · `context/lib/development_guide.md` §1.4 · `context/lib/testing_guide.md` §3 · read at 61e1e2484 (`claude/kind-curie-ts7nei`, which lands `ui-text-shadow`) · evidence: `research.md`

**Sequence:** `ui-text-shadow` is a prerequisite. This builds after it lands, on the text code it leaves. `ui-text-whole-pixel-letters` builds after this.

## Problem
The owner, from the text shadow benchmarks: UI text costs too much on frames where it moves, fades or first appears. One cause is repeated shaping. The renderer reshapes every text in a changed span, even when only a position or color changed, and it shapes again what layout shaped moments earlier. When this is done, a run shaped recently in a face is reused, whichever of layout and drawing asks, and no pixel changes.

The engine's controls panel gains most. It shapes every command it lists, about 950 letters, in view or not, and drawing shapes them all again on each frame it scrolls. Offline, shaping it falls from 1.47 to 0.35 ms on a scrolling frame, and from 2.9 to 1.0 ms when it opens. Thirty moving damage numbers cost 0.40 ms a frame (Windows) and 0.50 ms (Mac) today, and should lose about 0.1 ms. The rest of a first frame belongs to `ui-text-whole-pixel-letters`.

## Decisions
- **Turn on cosmic-text's own shaped-run cache.** It is a feature of the locked version, not a patch, so the no-fork rule holds (`done/ui-text-prepare-churn`). Its key leaves out font size, so layout at logical size and drawing at device size share an entry.
- **A text's index leaves the metadata, and each text span draws at one depth.** The key includes metadata, and drawing stamps the index there today to look up a depth per text, so almost every lookup would miss. Nothing is painted between two texts of one span, so a depth per text changes no pixel.
- **Text holding right-to-left characters shares entries only with copies of itself.** The key leaves out direction, so a bracket or `>>` shaped in English would draw unmirrored in Hebrew (`research.md` §Direction). One text that uses the same symbols in both directions can still draw one of them wrong; no engine text does, and this brief accepts it.
- **No shaped buffers are kept per text, for now.** The cache takes about three quarters of the shaping cost, on damage numbers and on the controls panel's scrolling frames alike. Keeping buffers too would save most of the rest, helps no first frame, and can be added later without rework (`research.md` §Rivals).
- **This replaces the per-node buffer cache** designed in `done/ui-render-path-robustness-text-shaping` and dropped by `done/ui-text-prepare-churn`. That design could not share between layout's logical size and drawing's device size; this one can.
- **The cache cleans itself up on its own cadence, counted in UI frames.** cosmic-text never evicts on its own, and the letter atlas's reclaim waits for drawn text to change, while an off-screen damage number is still laid out (`research.md` §Upkeep). Text that sat still long enough to lose its entry shapes once more when it next moves.
- **Registering a font family empties the cache.** A cached run names the font file it was shaped in, and a new family can change that choice.
- **Placement: the UI crate's font system owns the cache's upkeep.** Layout and drawing already share that one object. The renderer only tells it that a UI frame passed.
- **Non-goals:** settled text, which is already nearly free; text shadows, which read the letters this shapes; rasterizing, which `ui-text-whole-pixel-letters` covers; forking glyphon or cosmic-text.

## Acceptance
### Automated
- [ ] A screen of mixed sizes, faces, weights and slanted text, over two layers with panels between texts, draws the same pixels as before the change, on its first frame and after a move and a fade. The comparison is the same screen with the run cache emptied before each text shapes, not a second pass that shares runs the same way.
- [ ] A panel painted between two texts hides only the text beneath it, within one layer and across two, including after a text is added or removed ahead of them.
- [ ] On the first frame that shows a text, drawing reuses the run layout shaped, though the two sizes differ.
- [ ] Texts that move, scroll or fade reuse their runs. In the same frame, a text whose content changes to a word never seen draws the new word.
- [ ] A font family registered after a text has drawn, with the theme install the engine pairs it with, changes that text on the next frame, both its measured width and its letters. Replacing a registered family does the same.
- [ ] A text in the engine's family with a Thai character that no loaded font has draws that character from a font family registered afterwards, on the next frame, though the text does not name the family.
- [ ] A text that shows a new number every frame leaves no entry for numbers older than the retained window, both when it is drawn and when it is laid out off screen while nothing drawn changes (C1). A text that moved on every one of those frames was shaped once.
- [ ] A Hebrew text containing `>>` draws the same glyphs in the same order whether or not an English text containing `>>` was shaped first. So do two texts that both hold Hebrew, one starting in English and one in Hebrew, whichever is shaped first (C2).
- [ ] glyphon, cosmic-text and wgpu still come from the registry unpatched.
### Manual
- [ ] One release run of `text_shadow_scenarios` on each of the owner's machines reports the shadows-off frame-thread time of `damage numbers moving` against the runs `ui-text-shadow` recorded. Hypothesis: it falls, by about 0.1 ms. The shadows-on arm runs first and fills the cache, so this figure is drawing after layout, and the added shadow cost no longer compares with earlier runs. Reported, not gated.

## Path
Non-binding.
- Seams: the `cosmic-text` workspace dependency; `shape_span` and `prepare_pass` in the renderer's UI text module; `Renderer::record_ui_layer`, which runs once per frame with or without UI; `FontSystem::install_family`.
- glyphon looks depth up from a glyph's metadata. One depth per span makes that lookup a constant, taken from any text in the span. `gather_span` pairs texts with buffers by order and reads no metadata.
- `ShapeRunCache` exposes `get`, `insert` and `trim`, but no count. A test can insert a recognisable run under a key and see it drawn, which proves the lookup, and can use `get` to prove eviction.
- Each lookup allocates its key, hits included. That is still far cheaper than shaping, and is inside the measured figures.
- Text that can hold a right-to-left run, through its letters, a direction control or Arabic digits, can take a metadata value hashed from its whole content, and all other text one constant. Layout and drawing must choose alike, so `FontSystem::attrs` or a helper beside it is the natural place.
- The cache works per word, so a changed number shapes only its own word.
- First slice: the feature, the index out of the metadata, and the layout-then-draw reuse row.

## Open questions
- How often the cache cleans up, and how long an unused entry survives — **delegated** (recommendation: as often as the atlas's cadence, dropping what went unused since the last clean-up; named constants).
