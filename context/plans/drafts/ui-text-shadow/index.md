# ui-text-shadow

Brief · compact · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/testing_guide.md` §3 (Resource bounds) · read at 7ff16f83

## Problem
The owner requests a capability: UI text that stays legible with no panel behind it. Bare text (damage numbers, the open-seats line, floating prompts) disappears against bright or busy scenes, and `Text` has no shadow or outline to separate it. When this is done, bare text carries a dark outline and a soft shadow without the author asking, and a theme or a single `Text` can restyle or remove it. The default matters most to agents, who author HUDs without seeing them. Shadows never delay text or stall a frame.

## Decisions

**Look and default**
- **One effect, two parts.** A crisp outline hugs the letters; a blurred shadow surrounds them. One color tints both. `offset` moves only the blur, so the outline stays even on every side.
- **Bare text gets the theme's `default` shadow.** Text is bare when no container above it in its own tree has a fill with alpha above zero. A tree's `background` image is not a fill. The rule covers `Text`, button and slider labels, `Glyph` labels, and presentation templates. This changes the look of existing mods and of `core/ui/hud.json`.
- **Dark text gets no default.** When the authored text color contrasts less than 3:1 with the `default` shadow's color, the default is skipped, because a dark shadow would smear it. The check runs at tree build against the authored color, so `styleRanges` never toggles a shadow.
- **`Text`, `Button` and `Slider` take `textShadow`: a token, a literal, or `"none"`.** A token or literal draws even over a fill. Buttons and sliders need the prop because their labels take the default.
- **Shadows never affect layout.** Sizes are logical px and scale with the UI. A scroll viewport clips them.
- **Shadows sit under neighboring text.** Within one run of consecutive text, every shadow draws beneath every letter. Across panels and layers, painter order holds (`ui.md` §5).
- **A fading text's shadow fades faster than the text.** Otherwise the dark shape shows through the letters.

**Theme**
- **`textShadow` is a fifth theme category, and `default` joins the required set.** A player-selected variant (`ui.md` §2) can then strengthen every shadow at once. An unknown token resolves to `default` and warns once per tree build.
- **`color` is required in a shadow; omitted numbers mean none.** `outline`, `blur` and `offset` default to 0 and `strength` to 1. `blur` follows the CSS radius. `strength` multiplies the blur's darkness, since a blurred thin stroke is faint.
- **Limits:** `outline` 0–8, `blur` 0–32, `offset` −32–32 per axis, `strength` 0–8. The SDK throws outside them. Raw data skips a bad theme token with a warning, and rejects the tree or template that carries a bad widget value, as `fontWeight` does.

**Rendering and cost**
- **Shadows are cached per glyph, not per string.** Each glyph's outline and blur bake into one mask, reused by every string in that face, size and shadow shape. A changing number builds nothing once its digits are known. Color and opacity are not in the mask.
- **Masks are built on the CPU and drawn from glyphon's atlas.** No new render pass, target or shader. Rejected: our own GPU blur (`research.md` §Rivals).
- **Masks stream in.** Text draws at once. A worker thread builds missing masks, and each glyph's shadow appears when its mask is ready. Per glyph, not per string, so one new digit never blinks a whole readout's shadow.
- **Shadows snap to whole pixels.** Text that drifts by fractions of a pixel then reuses one mask per glyph instead of up to 16. The cost is an outline off by up to half a pixel on moving text.
- **Shadows give way to text.** If the glyph atlas cannot hold both, text draws without shadows. A lost worker does the same and logs once.
- **Mask memory is capped.** Any authored content, CJK and large titles included, stays within a fixed budget.
- **Placement.** Style is descriptor and theme data resolved at tree build. Masks, streaming and caching are renderer policy that no mod sees. Undo cost: the prop and theme category are authored formats.

**Non-goals**
- Pre-warming: streaming already keeps the cost off the frame, and pre-warming would have to guess characters and sizes to save a frame or two of missing shadow. The queue can take it later.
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
- [ ] Bare text at exactly 3:1 against the default's color gets it; just under does not. A `styleRanges` color change crossing 3:1 changes nothing.
- [ ] `"none"` removes it from a bare `Text`, button label and slider label. A token and a literal each draw over a fill. An unknown token draws `default` and warns once per tree build.
- [ ] Layout is identical with and without shadows.

**Drawing**
- [ ] White bare text on a white background shows letters darker at their edges than the background; with `"none"` it does not.
- [ ] Two tightly stacked text rows with shadows keep the first row's letter color where the second row's shadow overlaps them. A panel painted over text still covers its shadow.
- [ ] `offset` moves the blur and leaves the outline symmetric. A scroll viewport cuts a shadow at its edge.
- [ ] Halfway through a fade, letter color over a white background matches the same fade without a shadow to within a stated tolerance.

**Streaming and caching**
- [ ] With the worker held, new text draws on its first frame without a shadow. On release the shadow appears without any change to the text.
- [ ] After every digit has been seen, a changing number requests no mask. A new character, size, face or shadow shape requests one per new glyph; a color or opacity change requests none.
- [ ] One unseen digit in a known readout leaves the other glyphs' shadows on screen.
- [ ] Once shadows have arrived, a settled UI prepares no text spans.
- [ ] Font reload, theme reload, resize, or text removal while masks are in flight: the late result never draws on the wrong glyph or size, and visible text ends with its new shadow.
- [ ] Text drifting by fractions of a pixel, its glyphs already seen, requests no mask and never loses its shadow.

**Bounds**
- [ ] Atlas growth with shadows live keeps every shadow and never panics. With the atlas pinned too small for both, all text draws.
- [ ] Text that cycles through more masks than the budget holds stays within it, and live text keeps its shadows.
- [ ] A worker that dies leaves text drawing and logs once.

### Manual
- [ ] Visual, owner: the dev HUD and damage numbers over bright, dark and busy scenes, still, moving and fading. The default values are tuned here.
- [ ] Visual: a 1 px outline looks even at 1280×720 on moving text.
- [ ] Measure and report: steady combat with damage numbers, before and after: UI stage time and text spans prepared per frame. Record the machine.
- [ ] Measure and report: frame-thread cost of first opening a 4K menu with 40 or more new glyphs, frames until its shadows land, settled UI cost before and after, and mask and atlas memory. Record the machine.

## Path
- Chosen: per-glyph CPU masks in glyphon's atlas. Strongest rival: offset copies of the text, which need no masks but give no soft shadow and show overlaps under translucent colors.
- glyphon's `CustomGlyph` through `TextRenderer::prepare_with_depth_and_custom` carries the masks. `UiTextRenderer::prepare_pass` is the call site. `research.md` §glyphon lists the constraints that bite: growth panics, 16-bit ids, one area's shadows over the previous area's text.
- `SpanKey` must also cover which masks have arrived, or a landed mask never shows. `same_text` and `push_translated_text` destructure `UiText`, so a new field fails to compile until both handle it.
- Bare-text resolution belongs in the tree build walk (`build_node`), which passes scope down but not fill. `fontWeight` is the precedent from descriptor to theme to `resolve_font_weight`; it differs in that a shadow leaf is an object, which `flattenThemeGroup` would read as a group.
- Worker precedent: `PlanWorker`, one thread and two channels. The font system stays on the frame thread, so that thread rasterizes the letter and the worker does the outline and blur.
- First slice: one hard-coded shadow on bare HUD text in the engine, built synchronously, over a bright scene. It falsifies the look on moving text and the draw order before any surface exists.
- `text.rs`, `draw.rs`, `ui_tree.rs`, `descriptor/widgets.rs` and `sdk/lib/ui/widgets.*` are near or past 800 lines. Put masks and the worker in their own module; split what the change grows.

## Open questions
- Is the `textShadow` shape above right, one color for outline and blur included? Rivals: `research.md` §Surface. — owner: Dan — **blocks build**
- Should dark bare text skip the default? Recommendation: drop that rule. — owner: Dan — **blocks build**
- Build masks on a worker thread, or on the frame thread under a small time budget? Recommendation: the budget. — owner: Dan — **blocks build**
- Mask memory budget, set from a measured run — **delegated**
