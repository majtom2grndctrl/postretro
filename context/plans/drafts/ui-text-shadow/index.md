# ui-text-shadow

Brief · compact · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/rendering_pipeline.md` §1, §12 · `context/lib/testing_guide.md` §3 (Resource bounds) · read at 7ff16f83

## Problem
The owner requests a capability: UI text that stays legible with no panel behind it. Bare text (damage numbers, the open-seats line, floating prompts) disappears against bright or busy scenes, and `Text` has no shadow or outline to separate it. When this is done, bare text carries a dark outline and a soft shadow without the author asking, and a theme or a single `Text` can restyle or remove it. The default matters most to agents, who author HUDs without seeing them. Shadows arrive with their text and never stall a frame.

## Decisions

**Look and default**
- **One effect, two parts.** A crisp outline hugs the letters; a blurred shadow surrounds them. One color tints both. `offset` moves only the blur, so the outline stays even on every side.
- **Bare text gets the theme's `default` shadow.** Text is bare when no container above it in its own tree has a fill with alpha above zero. A tree's `background` image is not a fill. The rule covers `Text`, button and slider labels, `Glyph` labels, and presentation templates. This changes the look of existing mods and of `core/ui/hud.json`.
- **`Text`, `Button` and `Slider` take `textShadow`: a token, a literal, or `"none"`.** A token or literal draws even over a fill. Buttons and sliders need the prop because their labels take the default.
- **Shadows never affect layout.** Sizes are logical px and scale with the UI. A scroll viewport clips them.
- **Shadows sit under neighboring text.** Within one run of consecutive text, every shadow draws beneath every letter. Across panels and layers, painter order holds (`ui.md` §5).
- **A fading text's shadow fades faster than the text.** Otherwise the dark shape shows through the letters.

**Theme**
- **`textShadow` is a fifth theme category, and `default` joins the required set.** A player-selected variant (`ui.md` §2) can then strengthen every shadow at once. An unknown token resolves to `default` and warns once per tree build.
- **`color` is required in a shadow; omitted numbers mean none.** `outline`, `blur` and `offset` default to 0 and `strength` to 1. `blur` follows the CSS radius. `strength` multiplies the blur's darkness, since a blurred thin stroke is faint.
- **Limits:** `outline` 0–8, `blur` 0–32, `offset` −32–32 per axis, `strength` 0–4. The SDK throws outside them. Raw data skips a bad theme token with a warning, and rejects the tree or template that carries a bad widget value, as `fontWeight` does.

**Rendering and cost**
- **Shadows are cached per glyph, not per string.** Every string in the same face, size, outline width and blur radius reuses one mask. A changing number builds nothing once its digits are known.
- **Outline and blur are stored apart and combined when drawn.** Color, `strength`, `offset` and opacity are draw settings and never rebuild a mask. A second color for the blur then needs one optional field and no new storage.
- **The GPU builds masks into an atlas the engine owns.** All of a frame's new masks build together, before the UI pass, so a shadow appears on the same frame as its text. Fragment passes need no optional device feature. Rejected: CPU masks in glyphon's atlas (`research.md` §Rivals).
- **Cost per glyph stays bounded as blur widens.** Wide blurs may build at reduced resolution.
- **A settled UI does no shadow work beyond drawing.** No mask passes and no shadow uploads, matching the gate on text (`ui.md` §5). Shadow draws join the one UI encode.
- **Shadows snap to whole pixels.** Drifting text then reuses one mask per glyph instead of up to 16. The cost is an outline off by up to half a pixel on moving text.
- **The shadow atlas has a fixed budget and never competes with letters.** Masks no live text uses are evicted first. Past the budget, the letters that do not fit draw without shadows, with one warning.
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
- [ ] The default draws on bare `Text`, button and slider labels, and presentation text. It does not draw under a filled ancestor at any depth, and does under one whose fill has zero alpha.
- [ ] `"none"` removes it from a bare `Text`, button label and slider label. A token and a literal each draw over a fill. An unknown token draws `default` and warns once per tree build.
- [ ] Layout is identical with and without shadows.

**Drawing**
- [ ] White bare text on a white background shows letters darker at their edges than the background; with `"none"` it does not.
- [ ] Two tightly stacked text rows with shadows keep the first row's letter color where the second row's shadow overlaps them. A panel painted over text still covers its shadow.
- [ ] `offset` moves the blur and leaves the outline symmetric. A scroll viewport cuts a shadow at its edge.
- [ ] Halfway through a fade, letter color over a white background matches the same fade without a shadow to within a stated tolerance.

**Building and caching**
- [ ] New text draws with its shadow on its first frame, including text shown on the first UI frame after boot, a font reload, a theme reload and a resize.
- [ ] After every digit has been seen, a changing number builds no mask. A new character, size, face, outline width or blur radius builds one per new glyph. A color, opacity, `strength` or `offset` change builds none.
- [ ] Text drifting by fractions of a pixel, its glyphs already seen, builds no mask and never loses its shadow.
- [ ] A settled UI with shadows builds no masks, uploads no shadow data and prepares no text spans.
- [ ] The same glyph needed by two texts on one frame builds once.

**Bounds**
- [ ] Atlas growth with shadows live keeps every shadow. Text that cycles through more masks than the budget holds stays within it, and live text keeps its shadows.
- [ ] With more live masks than the budget holds, every letter still draws, the excess draws without shadows, and one warning is logged.
- [ ] A shadow at every limit at once, on the largest dev title size at 4K, draws or falls back as above and never fails device validation.
- [ ] Shadow textures and buffers appear in the memory ledger under UI.

### Manual
- [ ] Visual, owner: the dev HUD and damage numbers over bright, dark and busy scenes, still, moving and fading. The default values are tuned here.
- [ ] Visual: a 1 px outline looks even at 1280×720 on moving text.
- [ ] Measure and report: steady combat with damage numbers, before and after: UI stage time and text spans prepared per frame. Record the machine.
- [ ] Measure and report: the first frame of a 4K screen with 40 new glyphs at the default shadow, and of a stress screen with 300 new glyphs at the widest blur: CPU and GPU time, against the same screen with `"none"`. Report settled UI cost before and after, and atlas memory. Record the machine; run both the Mac and the Windows box.

## Path
Non-binding.
- Chosen: per-glyph GPU masks in an engine-owned two-channel atlas. Strongest rival: CPU masks in glyphon's atlas, which reuse its packing and draw path but need streaming or a time budget, and let shadows crowd out letters.
- Build in `UiPass::encode`'s prepare phase: rasterize new letters through `SwashCache`, upload once, then one blur pass per axis and an outline pass into the atlas, all in the caller's encoder before the UI pass opens. `bloom.rs` is the blur precedent; `Rg8Unorm` and `R8Unorm` are core render targets but not core storage formats.
- Draw one shadow batch ahead of each `UiDrawCommand::Text` span. That puts every shadow in a run beneath every letter without new pass splits. One quad per glyph samples both channels; two quads would double-darken their overlap. Per-text clips cut the quads, as `text_bounds` does for letters.
- Existing quad and ring batches re-upload every frame. Shadow instances need the span gate instead: retain them beside `TextSlot` under `SpanKey`. `same_text` and `push_translated_text` destructure `UiText`, so a new field fails to compile until both handle it.
- A shaped glyph's cosmic-text `CacheKey`, with its subpixel bins zeroed, is the face-and-size part of the mask key. `FontSystem::generation` moves on font reload.
- Bare-text resolution belongs in the tree build walk (`build_node`), which passes scope down but not fill. `fontWeight` is the precedent from descriptor to theme to `resolve_font_weight`; it differs in that a shadow leaf is an object, which `flattenThemeGroup` would read as a group.
- glyphon already pulls in `etagere` for packing; a direct dependency adds no crate.
- First slice: a hard-coded shadow on bare HUD text, built on the GPU and gated, with its first-frame and settled cost measured on both machines. It falsifies the cost estimate and the look on moving text before any surface exists.
- `text.rs`, `draw.rs`, `ui_tree.rs`, `descriptor/widgets.rs` and `sdk/lib/ui/widgets.*` are near or past 800 lines. Put the mask atlas in its own module; split what the change grows.

## Open questions
- Atlas budget, set from a measured run — **delegated**
- The blur width where reduced resolution starts, judged by eye against full resolution — **delegated**
