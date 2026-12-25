# ui-text-shape-cache

Brief · compact · reads: `context/lib/ui.md` §1, §5 · `context/lib/development_guide.md` §1.4 · `context/lib/testing_guide.md` §3 · read at 90ff03062, and dd80b3734 (`claude/kind-curie-ts7nei`) for the text shadow code · evidence: `research.md` · starts after `ui-text-shadow` lands

## Problem
The owner, from the text shadow benchmarks: UI text costs too much on frames where it moves, fades or first appears. One cause is repeated shaping. The renderer reshapes every text in a changed span, even when only a position or color changed, and it shapes again what layout shaped moments earlier. When this is done, a run shaped recently in a face is reused, whichever of layout and drawing asks, and no pixel changes.

The engine's controls panel gains most. It lays out and shapes every command it lists, about 950 letters, and does so again on each frame it scrolls. Offline, shaping it falls from 1.47 to 0.35 ms on a scrolling frame, and from 2.9 to 1.0 ms when it opens. Thirty moving damage numbers cost 0.40 ms a frame (Windows) and 0.50 ms (Mac) today, and should lose about 0.1 ms. The rest of a first frame belongs to `ui-text-whole-pixel-letters`.

## Decisions
- **Turn on cosmic-text's own shaped-run cache.** It is a feature of the locked version, not a patch, so the no-fork rule holds (`done/ui-text-prepare-churn`). Its key leaves out font size, so layout at logical size and drawing at device size share an entry.
- **A text's index leaves the metadata.** The key includes metadata, and drawing stamps the index there today, so almost every lookup would miss. Painter depth is found from the text being prepared instead.
- **Text holding right-to-left characters shares entries only with copies of itself.** The key leaves out direction, so a bracket or `>>` shaped in English would draw unmirrored in Hebrew (`research.md` §Direction). One line that uses the same symbols in both directions can still draw one of them wrong; no engine text does, and this brief accepts it.
- **No shaped buffers are kept per text, for now.** The cache alone helps first frames and takes most of the moving cost. Keeping buffers on top would save about 0.04 ms for damage numbers, and 0.35 ms on frames where the player scrolls the controls panel. It can be added later without rework (`research.md` §Rivals).
- **This replaces the per-node buffer cache** designed in `done/ui-render-path-robustness-text-shaping` and dropped by `done/ui-text-prepare-churn`. That design could not share between layout's logical size and drawing's device size; this one can.
- **The cache is bounded by the atlas reclaim.** cosmic-text never evicts on its own. Each reclaim drops entries nothing has used recently, so changing numbers cannot grow it for a whole session. Text that sat still long enough to lose its entry shapes once more when it next moves.
- **Registering a font family empties the cache.** A cached run names the font file it was shaped in, and a new family can change that choice.
- **Placement: the UI crate's font system owns the cache's upkeep.** Layout and drawing already share that one object. The renderer only says when a reclaim runs.
- **Non-goals:** settled text, which is already nearly free; text shadows; rasterizing, which `ui-text-whole-pixel-letters` covers; forking glyphon or cosmic-text.

## Acceptance
### Automated
- [ ] A screen of mixed sizes, faces, weights and slanted text, over two layers with panels between texts, draws the same pixels as before the change, on its first frame and after a move and a fade. The comparison is the same screen with the run cache emptied before each text shapes, not a second pass that shares runs the same way.
- [ ] Texts in one span at different depths each keep their own depth: a panel painted between two layers' texts hides only the lower one, including after a text is added or removed ahead of them.
- [ ] On the first frame that shows a text, drawing reuses the run layout shaped, though the two sizes differ.
- [ ] Texts that move or fade reuse their runs. In the same frame, a text whose content changes to a word never seen draws the new word.
- [ ] A font family registered after a text has drawn, with the theme install the engine pairs it with, changes that text on the next frame, both its measured width and its letters. Replacing a registered family does the same.
- [ ] A text in the engine's family with a Thai character that no loaded font has draws that character from a font family registered afterwards, on the next frame, though the text does not name the family.
- [ ] A text that shows a new number every frame, for several reclaims, leaves no entry for numbers last used before the retained window. A text that moved on every one of those frames was shaped once.
- [ ] A Hebrew text containing `>>` draws the same glyphs in the same order whether or not an English text containing `>>` was shaped first. So do two texts that both hold Hebrew, one starting in English and one in Hebrew, whichever is shaped first (C2).
- [ ] glyphon, cosmic-text and wgpu still come from the registry unpatched.
### Manual
- [ ] One release run of `text_shadow_scenarios` on each of the owner's machines reports the shadows-off frame-thread time of `damage numbers moving` against the runs `ui-text-shadow` recorded. Hypothesis: it falls, by about 0.1 ms. The shadows-on arm runs first and fills the cache, so this figure is drawing after layout, and the added shadow cost no longer compares with earlier runs. Reported, not gated.

## Path
Non-binding.
- Seams: the `cosmic-text` workspace dependency; `shape_span` and `prepare_pass` in the renderer's UI text module; `UiTextRenderer::trim`; `FontSystem::install_family`.
- glyphon asks for depth while it walks each `TextArea`, one area at a time. An area iterator that records the current text's depth in a `Cell` for the lookup to read needs no metadata. `gather_span` pairs texts with buffers by order and reads no metadata.
- `ShapeRunCache` exposes `get`, `insert` and `trim`, but no count. A test can insert a recognisable run under a key and see it drawn, which proves the lookup, and can use `get` to prove eviction.
- Each lookup allocates its key, hits included. That is still far cheaper than shaping, and is inside the measured figures.
- Reclaims are not a fixed clock: frames where no span can keep its vertices reclaim too, so a busy screen can reclaim each frame.
- Text with right-to-left letters or direction controls can take a metadata value hashed from its whole content, and all other text one constant. Layout and drawing must choose alike, so `FontSystem::attrs` or a helper beside it is the natural place.
- The cache works per word, so a changed number shapes only its own word.
- First slice: the feature, the index out of the metadata, and the layout-then-draw reuse row.

## Open questions
- Should the cache keep its own upkeep cadence instead of the atlas reclaim's? — **blocks build** (recommendation: yes, counted in UI frames whether or not text drew. The atlas reclaims only when drawn text changes. A damage number that is off screen is still laid out, so its changing values would pile up while the HUD holds still.)
- Is one painter depth per text span enough? — **blocks build** (recommendation: yes. Nothing is ever painted between two texts of one span, so per-text depth cannot change a pixel. The depth row would then check panels between spans, in one layer and across layers.)
- Does the deferral of kept buffers stand, now that a real screen scrolls about 950 letters? — **blocks build** (recommendation: yes. The cache takes three quarters of that cost, and the rest is paid only while scrolling.)
- How many reclaims an unused entry survives — **delegated** (recommendation: one, as a named constant).
