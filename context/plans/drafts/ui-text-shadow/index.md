# ui-text-shadow

Brief · compact · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/rendering_pipeline.md` §1, §4, §12 · `context/lib/testing_guide.md` §3 (Resource bounds) · read at 7ff16f83

## Problem
The owner requests a capability: UI text that stays legible with no panel behind it. Bare text (damage numbers, the open-seats line, floating prompts) disappears against bright or busy scenes, and `Text` has no shadow or outline to separate it. When this is done, bare text carries a dark outline and a soft shadow without the author asking, and a theme or a single `Text` can restyle or remove it. The default matters most to agents, who author HUDs without seeing them. A shadow always arrives with its text.

## Decisions

**Look and default**
- **One effect, two parts.** A crisp outline hugs the letters; a blurred shadow surrounds them. One color tints both. `offset` moves only the blur, so the outline stays even on every side.
- **Bare text gets the theme's `default` shadow.** Text is bare when no container above it in its own tree has a fill with alpha above zero. A tree's `background` image is not a fill. The rule covers `Text`, button and slider labels, `Glyph` labels, and presentation templates. This changes the look of existing mods and of `core/ui/hud.json`.
- **`Text`, `Button`, `Slider` and `Glyph` take `textShadow`: a token, a literal, or `"none"`.** A token or literal draws even over a fill. The other three need the prop because their labels take the default. On a `Glyph` it applies only when the glyph draws as a text label.
- **Shadows never affect layout.** Sizes are logical px and scale with the UI. A scroll viewport clips them.
- **Shadows sit under neighboring text.** Within one run of consecutive text, every shadow draws beneath every letter. Across panels and layers, painter order holds (`ui.md` §5).
- **Long passages belong on a fill.** A tinted container gives them structure as well as contrast, and turns the default off. The docs say so. The engine does not refuse shadows on long text.
- **A fading text's shadow fades faster than the text.** Otherwise the dark shape shows through the letters.

**Theme**
- **`textShadow` is a fifth theme category, and `default` joins the required set.** A player-selected variant (`ui.md` §2) can then strengthen every shadow at once. An unknown token resolves to `default` and warns once per tree build.
- **`color` is required in a shadow; omitted numbers mean none.** `outline`, `blur` and `offset` default to 0 and `strength` to 1. `blur` follows the CSS radius. `strength` multiplies the blur's darkness, since a blurred thin stroke is faint.
- **Limits:** `outline` 0–8, `blur` 0–32, `offset` −32–32 per axis, `strength` 0–4. The SDK throws outside them. Raw data skips a bad theme token with a warning, and rejects the tree or template that carries a bad widget value, as `fontWeight` does.

**Rendering and cost**
- **Shadows are cached per glyph, not per string.** Every string in the same face, size and blur radius reuses one mask. A changing number builds nothing once its digits are known, and a long passage costs only its distinct characters.
- **A mask stores distance to the letter's edge and the blur, apart.** The outline is drawn from the distance, so a wide outline costs no more to build than a thin one. Color, `strength`, `offset`, opacity, and an outline width within the mask's margin are draw settings and rebuild nothing. A second color for the blur then needs one optional field and no new storage.
- **The GPU builds masks into an atlas the engine owns.** Fragment passes need no optional device feature. Rejected: CPU masks in glyphon's atlas (`research.md` §Rivals).
- **Every mask a frame needs builds on that frame, before the UI pass, with no limit.** This diverges from "a late surface beats a hitch" (`rendering_pipeline.md` §4): players accept pop-in from a world, but text whose look changes after it appears reads as a bug. Promotion records the exception in `ui.md` §5.
- **Cost per glyph stays bounded as blur and outline widen.** One rule picks a mask's resolution from its size and blur, so samples per texel are capped.
- **A settled UI does no shadow work beyond drawing.** No mask passes and no shadow uploads, matching the gate on text (`ui.md` §5). Shadow draws join the one UI encode.
- **A shadow tracks its letter's subpixel position.** One mask serves every position by filtered sampling, so an outline stays even while text drifts.
- **The shadow atlas has a fixed size and never competes with letters.** When it fills, it resets and rebuilds the masks live text uses, on the same frame. If live masks alone exceed it, the letters that do not fit draw without shadows, with one warning.
- **Placement.** Style is descriptor and theme data resolved at tree build. Masks and caching are renderer policy that no mod sees. glyphon keeps drawing every letter. Undo cost: the prop and theme category are authored formats.

**Non-goals**
- A second color for the blur: the storage allows it, and no content asks yet.
- Shadows on images, bars, rings and panels. Binding or tweening a shadow. A general UI blur. SDF fonts.
- `border.texture`, which the renderer ignores today: a separate defect.
- The high-contrast shadow and player text scale: `E23--accessibility` U2. Its high-contrast set does not list shadows today, so promotion adds the token there. Whichever lands second makes shadows scale with text scale.

### Scripting surface
```typescript
const theme = defineTheme({
  textShadow: {
    default: { color: [0, 0, 0, 0.9], outline: 1, blur: 4, strength: 1.6 }, // the engine's values
    hud: {
      alert: { color: [0.2, 0, 0, 1], outline: 2, blur: 6, offset: [0, 2] }, // groups nest
    },
  },
});
const { textShadow } = getDesignTokens(theme);

Text({ content: "OPEN SEATS 2" });                                // bare: `default`
VStack({ fill: color.panel }, [Text({ content: "AMMO" })]);       // on a fill: none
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

An object with a `color` key is a shadow; one without is a group. A top-level token named `none` is refused. A theme shadow's `color` is a literal; a widget literal's `color` also takes a color token. No FGD surface.

## Acceptance

### Automated
**Authoring**
- [ ] A fixture mod runs the Scripting surface example in TypeScript and Luau. Both produce the same theme and descriptors.
- [ ] A theme and trees that use neither new name produce the same data as before.
- [ ] A token of another category, a raw string other than `"none"`, a shadow with no `color`, and a theme token named `none` are refused in both runtimes. Each limit accepts its end values and refuses the next step past them, NaN included.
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
- [ ] Halfway through a fade, letter color over a white background matches the same fade without a shadow to within a stated tolerance.
- [ ] Through a fade in sixteen even steps the shadow lightens at every step, and no step removes more than a quarter of its full darkness (O8).
- [ ] A 1 px outline meets the drift row's evenness bound at blur 32 as at blur 4.
- [ ] A text run whose letters fail to prepare draws no shadow either, and both return on the same frame (O4).

**Building and caching**
- [ ] New text draws with its shadow on its first frame, including text shown on the first UI frame after boot, a font reload, a theme reload and a resize.
- [ ] After every digit has been seen, a changing number builds no mask, across a letter-atlas reclaim included. A new character, size, face or blur radius builds one per new glyph. A color, opacity, `strength` or `offset` change builds none, nor does an outline change within the mask's margin.
- [ ] Two texts that differ only in outline, 1 and 8, both draw whole outlines in either order, then settle (O5).
- [ ] Text drifting by fractions of a pixel on either axis, its glyphs already seen, builds no mask and never loses its shadow. At every sixteenth-pixel step a 1 px outline keeps left and right darkness within 1.5 to 1, and its top and bottom darkness do not change as the text moves vertically (O6).
- [ ] A settled UI with shadows builds no masks, uploads no shadow data and prepares no text spans.
- [ ] A long passage in one style builds one mask per distinct glyph. The same glyph needed by two texts on one frame builds once.
- [ ] A menu that closes and reopens with the same text matches a fresh pass on its return frame, whether or not the shadow atlas reset while it was away. Without a reset it builds no mask (O3).
- [ ] Spaces and empty text build no mask. Blur 0 with an offset draws a hard-edged shadow, outline 0 draws no rim, and `strength` 0 leaves only the outline. None of these, nor a color-bitmap glyph, fails device validation or disturbs neighboring shadows (O7).

**Bounds**
- [ ] Text that cycles through more masks than the atlas holds never grows it. On every frame, the reset frame included, the pixels match a fresh pass's render of the same screen to within rounding, an unchanged label beside the cycling text included (O2).
- [ ] With more live masks than the atlas holds, every letter still draws, the excess draws without shadows, and one warning is logged. While that live set holds, no frame resets the atlas or builds a mask, even as other text moves, and the same letters stay shadowed. Shadows return on the frame the live set fits (O1).
- [ ] On a device whose texture limit is below the atlas size, the atlas takes the limit. The existing text-gate tests pass unchanged, and the overflow rows run on such a device.
- [ ] Across every allowed blur and outline, at 720p, 1440p and 4K scale, the resolution rule keeps samples per texel at or under one named cap, and the shader's loops cannot exceed it.
- [ ] A shadow at every limit at once, on the largest dev title size at 4K, draws or falls back as above and never fails device validation.
- [ ] Shadow textures and buffers appear in the memory ledger under UI, a buffer that grew during play included.
- [ ] The authoring docs for `textShadow` tell authors to put long passages on a filled container (grep gate).

### Manual
- [ ] Visual, owner: the dev HUD and damage numbers over bright, dark and busy scenes, still, moving and fading. The default values are tuned here.
- [ ] Visual: a 1 px outline looks even at 1280×720 on moving text, and wide outlines have clean corners.
- [ ] Measure and report: steady combat with damage numbers, before and after: UI stage time and text spans prepared per frame. Record the machine.
- [ ] Measure and report, on both the Mac and the Windows box, against the same screen with `"none"`: CPU and GPU time of the first frame of a 4K screen with 40 new glyphs; of a 1,000-letter mission tracker; and of 300 distinct new glyphs at the widest blur and outline. Report settled UI cost and atlas memory.

## Path
Non-binding.
- Chosen: per-glyph GPU masks in an engine-owned two-channel atlas. Strongest rival: CPU masks in glyphon's atlas, which reuse its packing and draw path but need streaming or a time budget, and let shadows crowd out letters.
- Build in `UiPass::encode`'s prepare phase: rasterize new letters through `SwashCache`, upload once, then one pass per axis that builds distance and blur together, all in the caller's encoder before the UI pass opens. `bloom.rs` is the blur precedent; `Rg8Unorm` and `R8Unorm` are core render targets but not core storage formats.
- Draw one shadow batch ahead of each `UiDrawCommand::Text` span. That puts every shadow in a run beneath every letter without new pass splits. One quad per glyph samples both channels; two quads would double-darken their overlap. Per-text clips cut the quads, as `text_bounds` does for letters.
- Existing quad and ring batches re-upload every frame. Shadow instances need the span gate instead: retain them beside `TextSlot` under `SpanKey`. `same_text` and `push_translated_text` destructure `UiText`, so a new field fails to compile until both handle it.
- A shaped glyph's cosmic-text `CacheKey`, with its subpixel bins zeroed, is the face-and-size part of the mask key. `FontSystem::generation` moves on font reload.
- Bare-text resolution belongs in the tree build walk (`build_node`), which passes scope down but not fill. `fontWeight` is the precedent from descriptor to theme to `resolve_font_weight`; it differs in that a shadow leaf is an object, which `flattenThemeGroup` would read as a group.
- glyphon already pulls in `etagere` for packing; a direct dependency adds no crate.
- First slice: a hard-coded shadow on bare HUD text, built on the GPU and gated, before any surface exists. **Stop for the owner** if, on either machine, 40 new glyphs at 4K add more than 1 ms of CPU or 1 ms of GPU time to their first frame. It falsifies the cost estimate and the look on moving text.
- If letter rasterization is the CPU cost that misses, moving it to a worker keeps the look only when the new text itself waits and appears with its shadow. That is an owner decision, not a fallback.
- `text.rs`, `draw.rs`, `ui_tree.rs`, `descriptor/widgets.rs` and `sdk/lib/ui/widgets.*` are near or past 800 lines. Put the mask atlas in its own module; split what the change grows.

## Open questions
- Atlas size, starting from 2048² (8 MiB) — **delegated**
- The rule that picks mask resolution, judged by eye against full resolution — **delegated**
