# ui-text-shape-cache — research

Read at 61e1e2484. Library source: cosmic-text 0.19.0 and glyphon 0.12.0, checksums matched to `Cargo.lock`.

## What reads what
- `shape_span` clears a span's buffers and reshapes every text. `slot_state` marks a span changed for any difference in `SpanKey`, position and color included.
- Position, color and clip reach glyphon through `TextArea` at prepare. None affects shaping.
- `measure_run` shapes at logical size, `shape_span` at `font_size * scale`. Both use `FontSystem::attrs`, from the one font system a session owns.
- `ShapeRunKey` holds the run's text, its default attributes and its attribute spans. `AttrsOwned` includes metadata, and holds a size only when `metrics_opt` is set, which we never do. Cached glyphs are in em units.
- Lookups are per word: `ShapeWord` calls `Shaping::run` for its own range.
- `ShapeRunCache::trim(keep_ages)` drops entries last used more than `keep_ages` trims ago. Nothing in cosmic-text calls it.
- The only metadata reader is the depth closure in `prepare_pass`.
- `append_ordered_text_batch` extends a span only while the last command is text from the same layer. Text tests depth `LessEqual` and does not write it. So every depth within a span compares the same against every shape.
- `FontSystem::install_family` is the one place faces enter or leave, and it bumps the generation. Face aliases are never reused.

## Measured
One run of an offline program on a 4-core Linux container: release profile, engine Inter, no GPU, median of 200 passes, cache emptied before each pass. "Layout" shapes at a third of the size "drawing" does.

| ms | Cache off: layout / drawing | Cache on, metadata per text | Cache on, one metadata |
|---|---|---|---|
| 1,000-letter screen | 0.99 / 1.00 | 0.97 / 1.05 | 1.33 / 0.28 |
| 30 damage numbers | 0.15 / 0.15 | 0.12 / 0.15 | 0.12 / 0.04 |

- Filling the cache costs time, so text never shaped before gains less: 2.0 to 1.6 ms for the 1,000 letters, both shapings together.
- With an index in the metadata, drawing gains nothing.
- A noisy row: with the cache off, a second pass of the damage numbers read 0.22 ms.
- A later run of the same kind used the controls panel's own text in both engine fonts: 39 commands that are always listed, their default keyboard bindings, two slots and RESET each, 949 letters in 161 texts. Layout / first draw / a later scrolling frame: 1.47 / 1.48 / 1.47 ms with the cache off, 0.59 / 0.37 / 0.35 ms on. Words such as RESET, NAV and SELECT repeat, so even layout gains. Up to 56 commands can be listed.
- `ui_tree` scrolls without a relayout, and rows outside the scroll view are still pushed and shaped. glyphon skips rasterizing them.
- Not measured: Windows, Mac, the cache's memory.

## Upkeep
- `UiTextRenderer` reclaims the atlas only on a frame where a drawn span changed, and skips frames that draw no text.
- `layout_presentation_inputs` lays out every presentation and draws only the visible ones. A changing value in one that is off screen shapes a new run each time.
- So with the atlas's reclaim, those runs would pile up while the drawn text holds still. Dropping runs forces no prepare, so the cache needs none of the atlas's conditions.
- 120 frames is the atlas's own cadence, and at 60 fps an unused run lasts 2 to 4 seconds. Dropping one too early costs one reshape.
- `ShapeRunCache::trim(0)` keeps what was used since the last trim and drops the rest.

## Direction
`shape_run_cached` receives the run's direction and leaves it out of `ShapeRunKey`. Reproduced offline with engine Inter: a Hebrew line containing `>>`, shaped after `a >> b`, came back with the unmirrored glyph and in the opposite order. Without the feature, and with a fresh cache, it was right. `?!` was unaffected.
- One shared metadata value for all such text is not enough: a line that starts in English and one that starts in Hebrew would still share `>>`. A value from the whole content leaves only one text that uses both directions.
- No library doc, plan, engine screen or engine font covers right-to-left text. Such letters come from host or mod fonts.

## Rivals
**Keep each text's shaped buffer, alone.** Reuse it while content, size, face, font generation and viewport hold. It removes the 0.04 ms a cache hit leaves, and does nothing for the double shaping of a first frame.

**Both: the cache, plus the same buffer when the text at the same index is unchanged.** Once the index leaves the metadata, a buffer no longer depends on its place, so a plain comparison by index is enough and an index shift falls back to cache hits. The case for it is a long scrolling screen, where indexes hold still. The controls panel would save up to a further 0.35 ms on each scrolling frame. Deferred because the cache already takes three quarters of that cost, and only while the player scrolls. The cache comes first either way.

## Pins
| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| C1 | An off-screen damage number changes every frame while the HUD holds still, or draws no text | layout shapes, nothing is drawn, clean-up falls due | Numbers unused since the previous clean-up are gone |
| C2 | A text whose `>>` runs right-to-left because of its letters, an override character, or Arabic digits on both sides, then an English `>>` | the right-to-left text shapes first | The English text draws unmirrored, as it does alone |
