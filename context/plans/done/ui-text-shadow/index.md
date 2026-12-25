# ui-text-shadow

Brief · resumable · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/rendering_pipeline.md` §1, §4, §12 · `context/lib/testing_guide.md` §3 (Resource bounds) · read at 7ff16f83

## Problem
The owner requests a capability: UI text that stays legible with no panel behind it. Bare text (damage numbers, the open-seats line, floating prompts) disappears against bright or busy scenes, and `Text` has no shadow or outline to separate it. When this is done, bare text carries a dark outline and a soft shadow without the author asking, and a theme or a single widget can restyle or remove it. The default matters most to agents, who author HUDs without seeing them. A shadow always arrives with its text.

## Decisions

**Look and default**
- **One effect, two parts.** A crisp outline hugs the letters; a blurred shadow surrounds them. One color tints both. `offset` moves only the blur, so the outline stays even on every side.
- **Bare text gets the theme's `default` shadow.** Text is bare when no container above it in its own tree has a fill with alpha above zero. A tree's `background` image is not a fill. The rule covers `Text`, button and slider labels, `Glyph` labels, and presentation templates. This changes the look of existing mods and of the engine's HUD, on-screen keyboard, fallback main menu and fallback pause menu, which have no fills.
- **`Text`, `Button`, `Slider` and `Glyph` take `textShadow`: a token, a literal, or `"none"`.** A token or literal draws even over a fill. The other three need the prop because their labels take the default. On a `Glyph` it applies only when the glyph draws as a text label.
- **Shadows never affect layout.** Sizes are logical px and scale with the UI. A scroll viewport clips them.
- **Shadows sit under neighboring text.** Within one run of consecutive text, every shadow draws beneath every letter. Across panels and layers, painter order holds (`ui.md` §5).
- **Long passages belong on a fill.** A tinted container gives them structure as well as contrast, and turns the default off. The docs say so. The engine does not refuse shadows on long text.
- **A fading text never shows its shadow through its letters.** Its shadow fades with it and never pops off.

**Theme**
- **`textShadow` is a theme category, and `default` joins the required set.** A player-selected variant (`ui.md` §2) can then strengthen every shadow at once. An unknown token resolves to `default` and warns once per tree build.
- **`color` is required in a shadow; omitted numbers mean none.** `outline`, `blur` and `offset` default to 0 and `strength` to 1. `blur` follows the CSS radius. `strength` multiplies the blur's darkness, since a blurred thin stroke is faint.
- **Limits:** `outline` 0–8, `blur` 0–32, `offset` −32–32 per axis, `strength` 0–4. The SDK throws outside them. Raw data skips a bad theme token with a warning, and rejects the tree or template that carries a bad widget value, as `fontWeight` does.

**Rendering and cost**
- **Shadows are cached per glyph, not per string.** A changing number builds nothing once its digits are known, and a long passage costs only its distinct characters.
- **A change of color, `strength`, `offset` or opacity rebuilds nothing.** A fade costs no builds.
- **Only text with a wide outline pays for one.** The default stays cheap, and outline widths that need different masks may each build their own.
- **The GPU builds masks into an atlas the engine owns.** Forty new glyphs on the CPU take half a 60 Hz frame at 4K (`research.md` §CPU build cost), and sharing glyphon's atlas would let shadows crowd out letters. Building needs no optional device feature.
- **Every mask a frame needs builds on that frame, before the UI pass, with no per-frame limit.** This diverges from "a late surface beats a hitch" (`rendering_pipeline.md` §4): players accept pop-in from a world, but text whose look changes after it appears reads as a bug. `ui.md` §5 records the exception.
- **Samples per texel are capped, however wide the blur or outline.** The outline stays crisp beside a wide blur.
- **A settled UI does no shadow work beyond drawing.** No mask passes and no shadow uploads, matching the gate on text (`ui.md` §5).
- **An outline stays even while text drifts, and drifting builds nothing.** Damage numbers move for their whole life.
- **The shadow atlas has a fixed size and never competes with letters.** When it fills, every live text keeps its shadow on that frame. If live masks alone exceed it, the letters that do not fit draw without shadows, with one warning.
- **The letter atlas starts big enough for ordinary 4K UI text.** glyphon starts it at 256² and redraws every cached letter each time it doubles, a hitch that can land mid-fight, with or without shadows. It costs a constant 4 MB. Added by the owner during the build, 2026-12-23.
- **The first slice is a checkpoint.** It puts a hard-coded shadow on bare HUD text before any surface exists. The build stops for the owner if, on either the Mac or the Windows box, 40 new glyphs at 4K add more than 1 ms of CPU or 1 ms of GPU time to their first frame. The limit comes before any measured run, unlike a ceiling (`testing_guide.md` §Resource bounds), because it decides whether same-frame building is affordable at all. Holding new text back until its shadow is ready is one way out, and only the owner may take it.
- **Placement.** Style is descriptor and theme data resolved at tree build. Masks and caching are renderer policy that no mod sees. Undo cost: the prop and theme category are authored formats.

**Non-goals**
- A second color for the blur: no content asks yet, and one optional field adds it later.
- Shadows on images, `Glyph` art included, and on bars, rings and panels: art can carry its own outline. Binding or tweening a shadow: no content asks yet. A general UI blur. SDF fonts: glyphon keeps drawing every letter.
- `border.texture`, which the renderer ignores today: a separate defect.
- The high-contrast shadow and player text scale: `E23--accessibility` U2. Whichever lands second adds the default shadow to the high-contrast set and makes shadows scale with text scale.

### Scripting surface
```typescript
const theme = defineTheme({
  color: { panel: { default: [0.02, 0.03, 0.04, 0.92] } },
  textShadow: {
    default: { color: [0, 0, 0, 0.9], outline: 1, blur: 4, strength: 1.6 }, // the engine's values
    hud: {
      alert: { color: [0.2, 0, 0, 1], outline: 2, blur: 6, offset: [0, 2] }, // groups nest
    },
  },
});
const { color, textShadow } = getDesignTokens(theme);

Text({ content: "OPEN SEATS 2" });                                // bare: `default`
VStack({ fill: color.panel.default }, [Text({ content: "AMMO" })]); // on a fill: none
Text({ content: "LOW AMMO", textShadow: textShadow.hud.alert });  // a token, fill or not
Text({ content: "NEW", textShadow: { color: [0, 0, 0, 1], outline: 1 } }); // outline only
Text({ content: "watermark", textShadow: "none" });               // opt out
```

### Boundary inventory
| Name | Rust | Wire / serde | JS / TS | Luau |
|---|---|---|---|---|
| Theme category | theme map, name → shadow | `textShadows`, flat dotted keys; omitted when the theme declares none | `textShadow` | `textShadow` |
| Widget prop | `text_shadow` | `textShadow`: token name, object, or `"none"`; omitted when absent | `textShadow` | `textShadow` |
| Shadow fields | same names | `color`, `outline`, `blur`, `offset`, `strength` | same | same; `offset = { x, y }` as a two-item array |

An object with a `color` key is a shadow; one without is a group. So `color` is refused as a token or group name at any depth, and `none` as a top-level token name. A theme shadow's `color` is a literal; a widget literal's `color` also takes a color token. No FGD surface.

## Acceptance

### Automated
**Authoring**
- [ ] A fixture mod runs the Scripting surface example in TypeScript and Luau. Both produce the same theme and descriptors.
- [ ] A theme and trees that use neither new name produce the same data as before.
- [ ] A token of another category, a raw string other than `"none"`, a shadow with no `color`, a theme token named `none`, and a token or group named `color` are refused in both runtimes. Each limit accepts its end values and refuses the next step past them, NaN included.
- [ ] A bad raw theme shadow skips only itself. A bad widget shadow rejects its tree or template, naming the field.

**Which text gets one**
- [ ] The default draws on bare `Text`, button and slider labels, `Glyph` labels, and presentation text. It does not draw under a filled ancestor at any depth. It does draw under an ancestor whose fill has zero alpha, under one with a border and no fill, and in a tree whose only backing is a `background` image.
- [ ] `"none"` removes it from a bare `Text`, button label, slider label and `Glyph` label. A `Glyph` drawing art ignores the prop. A token and a literal each draw over a fill. An unknown token draws `default` and warns once per tree build.
- [ ] Layout is identical with and without shadows.
- [ ] The same tree laid out at 1280×720 and 2560×1440 gives outline, blur and offset twice as large in device pixels at the second size, for tree text and presentation text.

**Drawing**
- [ ] White bare text on a white background shows letters darker at their edges than the background; with `"none"` it does not.
- [ ] Two tightly stacked text rows with shadows keep the first row's letter color where the second row's shadow overlaps them. A panel painted over text still covers its shadow.
- [ ] `offset` moves the blur and leaves the outline symmetric. A scroll viewport cuts a shadow at its edge.
- [ ] Halfway through a fade, letter color over a white background matches the same fade without a shadow to within a stated tolerance, one that a shadow at the text's own opacity fails.
- [ ] Through a fade in sixteen even steps the shadow lightens at every step until it is too faint for the UI layer to store, never darkens, and no step removes more than a quarter of its full darkness (O8).
- [ ] A 1 px outline keeps its width and darkness, within a stated tolerance, and meets the drift row's evenness bound at blur 32 as at blur 4.
- [ ] A text run whose letters fail to prepare draws no shadow either, and both return on the same frame (O4).

**Building and caching**
- [ ] New text draws with its shadow on its first frame, including text shown on the first UI frame after boot, a font reload, a theme reload and a resize.
- [ ] After every digit has been seen, a changing number builds no mask, across a letter-atlas reclaim included. A new character, size, face or blur radius builds one per new glyph. An outline change builds at most one per glyph. A color, opacity, `strength` or `offset` change builds none.
- [ ] Two texts that differ only in outline, 1 and 8, both draw whole outlines in either order, then settle (O5). The narrow one never builds a larger mask than it builds alone.
- [ ] Text drifting by fractions of a pixel on either axis, its glyphs already seen, builds no mask and never loses its shadow. At every sixteenth-pixel step a 1 px outline keeps left and right darkness within 1.5 to 1, and its top and bottom darkness do not change as the text moves vertically (O6).
- [ ] A settled UI with shadows builds no masks, uploads no shadow data and prepares no text spans.
- [ ] A long passage in one style builds one mask per distinct glyph. The same glyph needed by two texts on one frame builds once.
- [ ] A menu that closes and reopens with the same text matches a fresh pass on its return frame, whether or not it lost its masks while away. If it lost none, it builds none (O3).
- [ ] Spaces and empty text build no mask. Blur 0 with an offset draws a hard-edged shadow, outline 0 draws no rim, and `strength` 0 leaves only the outline. None of these, nor a color-bitmap glyph, fails device validation or disturbs neighboring shadows (O7).

**Bounds**
- [ ] Text that cycles through more masks than the atlas holds never grows it. On every frame, the frame it fills included, the pixels match a fresh pass's render of the same screen to within rounding, an unchanged label beside the cycling text included (O2).
- [ ] With more live masks than the atlas holds, every letter still draws, the excess draws without shadows, and one warning is logged. While that live set holds, no frame builds a mask, even as other text moves, and the same letters stay shadowed. When one text changes and the set still does not fit, only its new letters may build, and no other letter gains or loses a shadow (O9). Shadows return on the frame the live set fits (O1).
- [ ] On a device whose texture limit is below the atlas size, the atlas takes the limit. The existing text-gate tests pass unchanged, and the overflow rows run on such a device.
- [ ] Across every allowed blur and outline, at 720p, 1440p and 4K scale, samples per texel stay at or under one named cap, and the shader's loops cannot exceed it. At blur 0, outline 1 takes fewer samples than outline 8 at every scale.
- [ ] A shadow at every limit at once, on the largest dev title size at 4K, draws or falls back as above and never fails device validation.
- [ ] Shadow textures and buffers appear in the memory ledger under UI, a buffer that grew during play included.
- [ ] The authoring docs for `textShadow` tell authors to put long passages on a filled container (grep gate).
- [ ] The 300 distinct new glyphs of the measured screen, at the default HUD size at 4K, draw without the letter atlas growing. Text that outgrows the starting size still draws every letter, and a device with a smaller texture limit starts at that limit.

### Manual
- [ ] Visual, owner: the dev HUD and damage numbers over bright, dark and busy scenes, still, moving and fading; the on-screen keyboard and both fallback menus. The default values are tuned here.
- [ ] Visual: a 1 px outline looks even at 1280×720 on moving text, and wide outlines have clean corners.
- [ ] Measure and report: steady combat with damage numbers, before and after: UI stage time and text spans prepared per frame. Record the machine.
- [ ] Runtime, both the Mac and the Windows box, on the first slice: 40 new glyphs at 4K, first-frame CPU and GPU time with the shadow on and off. GPU time covers the mask passes and the UI pass alone. Take the median of repeated first frames, each with glyphs not seen before, and record the GPU clock. Over the checkpoint's limit, the build stops for the owner.
- [ ] Measure and report, on both the Mac and the Windows box, against the same screen with `"none"`: first-frame CPU and GPU time at 4K of the finished 40-glyph screen, of a 1,000-letter mission tracker, and of 300 distinct new glyphs at the widest blur and outline. Report settled UI cost and atlas memory.

## Path
Non-binding.
- Chosen: per-glyph GPU masks in an engine-owned two-channel atlas. Strongest rival: CPU masks in glyphon's atlas (`research.md` §Rivals).
- One channel holds distance to the letter's edge, the other the blur. The outline is drawn from the distance, so it costs two axis passes and not a disk of samples (`research.md` §Outline).
- Build in `UiPass::encode`'s prepare phase: rasterize new letters through `SwashCache`, upload, then one pass per axis that builds both channels, all in the caller's encoder before the UI pass opens. Use fragment passes; `bloom.rs` is the precedent. Uploads all land before any pass in the submit, so two letters must not share a scratch region on one frame (O2).
- Mask key: face and size, blur radius, and the margin the outline needs. The first part is a shaped glyph's cosmic-text `CacheKey` with its subpixel bins zeroed. `FontSystem::generation` moves on font reload.
- One rule can pick a mask's resolution from its size, blur and outline to hold the sample cap.
- Sample one mask with a linear filter at the position the letter drew, not where its text is: letters snap to quarter pixels across and whole pixels down (O6).
- A full atlas can clear and rebuild its live masks when they fit. That avoids per-mask eviction, but moves masks under spans the gate skips (O2). When they do not fit, clearing again gains nothing and reshuffles shadows (O9).
- Scaling shadow opacity by a power of the text's opacity is one way to meet the fade rows.
- Draw one shadow batch ahead of each `UiDrawCommand::Text` span. That puts every shadow in a run beneath every letter without new pass splits. One quad per glyph samples both channels; two quads would double-darken their overlap. Per-text clips cut the quads, as `text_bounds` does for letters.
- Existing quad and ring batches re-upload every frame. Shadow instances need the span gate instead: retain them beside `TextSlot` under `SpanKey`. `same_text` and `push_translated_text` destructure `UiText`, so a new field fails to compile until both handle it.
- Bare-text resolution belongs in the tree build walk (`build_node`), which passes scope down but not fill. `fontWeight` is the precedent from descriptor to theme to `resolve_font_weight`; it differs in that a shadow leaf is an object, so its `readLeaf` must claim it before `flattenThemeGroup` walks it as a group.
- glyphon already pulls in `etagere` for packing; a direct dependency adds no crate.
- First slice: the checkpoint above. It tests the cost estimate and the look on moving text, on the real mask path and gate. It needs GPU timing added: the UI pass takes no timestamps today, and offscreen capture returns before the UI records. Where Metal reports timing unsupported, use an Instruments trace (`rendering_pipeline.md` §12).
- If the CPU limit is what misses, suspect letter rasterization: it is the largest mask work left there.
- `text.rs`, `draw.rs`, `ui_tree.rs`, `descriptor/widgets.rs` and `sdk/lib/ui/widgets.*` are near or past 800 lines. Put the mask atlas in its own module; split what the change grows.

## Open questions
- Atlas size, starting from 2048² (8 MiB) — **delegated**
- The rule that picks mask resolution, judged by eye against full resolution — **delegated**
