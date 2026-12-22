# ui-variable-font-weight

Brief · compact · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/scripting.md` · read at f9d6d107

## Problem
The owner requests a capability: font weight and italics in the UI layer, from variable or separate font files. Today every UI string draws upright at weight 400. A mod can load a variable font file, but nothing lets it ask for another weight, and both engine fonts are static Regular cuts. When this is done, a theme names font weights as tokens and a `Text` picks one beside its font, and can be italic. Every string is measured and drawn at its weight and style. The engine's own families supply the whole weight range, so a mod gets a heavier heading or HUD value without shipping a font. A mod with its own typeface gets the same from variable files or from one file per weight, upright and italic; the first game built on the engine is adopting its own serif. Text looks the same on every machine.

## Decisions
- **Weight is the only axis.** The pinned text stack shapes, measures, rasterizes and caches by weight, and by no other axis (`research.md` §Text stack). Width, optical size and custom axes are a non-goal: they need a fork of cosmic-text or an upstream change. Other axes in a font stay at their defaults.
- **`fontWeight` is its own theme category.** Each token holds one number, as each `font` token holds one family. The two combine freely on a widget, and a player-selected variant (`ui.md` §2) can make one weight token heavier for every family at once. `font` keeps its format. Undo cost: it is the authored theme format.
- **`Text` takes `fontWeight`: a weight token or a number.** This matches spacing, and `ui.md` §2's literal escape hatch. A theme or variant cannot restyle a literal; the docs say so and recommend tokens.
- **`regular` (400) and `strong` (700) join the required token set.** Text that names no weight uses `regular`, including button and slider labels, just as text that names no font uses `primary`. A theme can then change all default text in one place. An unknown weight token resolves to `regular` with the usual warning.
- **Weight is an integer from 1 to 1000.** The SDK throws on anything else, naming the token or the widget. A raw manifest theme skips only the bad token with a warning, and a raw widget descriptor is rejected as other bad widget fields are.
- **A family that cannot supply the weight warns and still draws, in that family.** The engine picks the nearest weight the family supplies before the text stack sees the request: a static font draws as it is, and a variable font clamps to its range. Left alone, the stack swaps in a host font (`research.md` §Unsupported weights). Family and weight meet only on a widget, so the check runs when text first uses the pair. It warns once per pair per theme install, naming the family, the weight and what the family supports.
- **`Text` takes `fontStyle`: `"normal"` or `"italic"`.** Absent means normal. It is a plain value, not a theme category, because it has two fixed values and nothing to restyle.
- **A family maps to one file, or to one file per weight.** Its files are a path, as today, or a map from weight to path, so every static file has a stated weight. A file under a key draws only at that weight, a variable file included. Between keys the nearest wins, and a tie goes to the heavier.
- **Italic files sit under `italic`, beside `normal`.** Each side takes either form above, since a variable family usually ships its italic as a second file. A family with no italics keeps the short form. `normal` is required when `italic` is present.
- **Style is chosen before weight.** Italic text uses the family's italic files, at the nearest weight they supply. A family with no italic file draws its upright file slanted, which the text stack does by itself (`research.md` §Italics), and warns by the same once-per-pair rule.
- **The manifest names the font, not the file's metadata.** The family, style and weight keys win over what the file says about itself, since separate files often mislabel all three. Today a file whose own family name differs from the key is skipped; that check goes. A file that holds no usable face is still skipped with a warning, and the family's other weights still load.
- **The engine embeds variable Inter and JetBrains Mono in place of the static cuts.** Default text stays at weight 400, so no layout moves. The binary grows by about 0.5 MB (`research.md` §Embedded fonts). Their italics are not embedded: that would add about 1.1 MB, and a slanted sans or mono is close to its real italic. A mod that wants the real ones ships them.
- **One source per family: mod, then engine, then host.** A registered family resolves only to the winning source's faces. Without this, a copy of Inter Bold installed on a player's machine replaces the engine's face at 700 (`research.md` §Host fonts). Host fonts still serve as fallback for characters a registered family lacks.
- **Weight does not animate.** Binding or tweening weight is a non-goal: each new weight adds glyphs to the atlas and changes text width, so layout would shift. A theme change through staged reload does update weights without a restart.
- **Non-goals.** Italic through a `slnt` or `ital` axis, which the text stack does not set. Mixed styles inside one `Text`. Text styles that bundle family, weight and size: they can be added later over these tokens. Weight and style props on `Button` and `Slider`, which have no font props either.
- **A bold title proves it.** A committed fixture mod draws a `strong` title over a `regular` line, in the engine's family and in a family with one file per weight. It also draws an italic line in each. The dev mod's pause title and HUD values use `strong` too. The engine's own `core/ui` screens do not change. `strong` is required so mods share a name for emphasis, though no engine screen resolves it yet; this widens what `ui.md` §2 says required tokens are for.
- **Placement.** Weight is descriptor data. The UI crate resolves it once at tree build, beside the family. The renderer receives a concrete weight and style with each text run.

### Scripting surface
```typescript
const theme = defineTheme({
  font: { primary: "Inter", mono: "JetBrains Mono" },
  fontWeight: { regular: 400, strong: 700, hud: { value: 600 } }, // groups nest, as in other categories
});
const { font, fontWeight } = getDesignTokens(theme);

Text({ content: "PAUSED", fontSize: 28, font: font.primary, fontWeight: fontWeight.strong });
Text({ content: "87", font: font.mono, fontWeight: fontWeight.hud.value });
Text({ content: "NEW", fontWeight: 650 }); // a one-off number; themes cannot restyle it
Text({ content: "Ammo" });                 // `primary` at `regular`
Text({ content: "The gate is shut.", fontStyle: "italic" });

defineMod({
  // …
  fonts: {
    Grotesk: "fonts/grotesk-variable.ttf",                                  // one file
    Pixel: { 400: "fonts/pixel.ttf", 700: "fonts/pixel-bold.ttf" },         // one file per weight
    Chronicle: {                                                            // with italics
      normal: { 400: "fonts/chronicle.ttf", 700: "fonts/chronicle-bold.ttf" },
      italic: { 400: "fonts/chronicle-italic.ttf" },
    },
  },
});
```
In Luau the weight keys are numbers: `Pixel = { [400] = "…", [700] = "…" }`.

## Acceptance
### Automated
- [ ] The bold-title fixture carries the Scripting surface example. It runs in TypeScript and Luau, and both emit the same theme, fonts and widget descriptors.
- [ ] Rendered, the fixture's title draws more glyph coverage than the same words at `regular`, in the engine's family and in the family with one file per weight. Its 700 title draws from the file under 700 and its body from the file under 400.
- [ ] In a family with 400 and 700 files on both sides, each of the four combinations draws from its own file, and layout measures the same file. Adding `fontStyle: "italic"` to visible text through a staged reload redraws it.
- [ ] With `normal` at 400 and 700 and `italic` at 400 only, italic text at 700 draws from the italic 400 file and warns once. With no italic file, italic text draws the upright file slanted, at the upright width, and warns once.
- [ ] `italic` without `normal`, a style key other than those two, and style keys mixed with weight keys each skip that family with a warning naming it. `fontStyle: "oblique"` throws from the SDK in both runtimes and is rejected in a raw descriptor.
- [ ] A file whose own family name and weight both disagree with its keys draws under the keys. A variable file under `400` draws at 400.
- [ ] With files under 400 and 700, 500 draws from 400, and 550 and 600 draw from 700. With the 700 file missing or malformed, 400 still loads and 700 draws from it with the warnings above.
- [ ] A weight key of 0, 1001 or `"bold"` is skipped with a warning that names the family and key, and an empty map registers nothing and warns. A `fonts` map of plain paths loads as before.
- [ ] A theme with no `fontWeight` and a `Text` with neither `fontWeight` nor `fontStyle` emit the same descriptors as before this change.
- [ ] Passing a font or spacing token as `fontWeight`, a weight token as `font`, or a raw string as `fontWeight` is a type error in TypeScript and throws in both runtimes.
- [ ] A proportional string measures wider at 700 than at 400, and its container grows to match. The width layout reserves equals the width the renderer shapes, at both weights.
- [ ] The same string at the same size draws different glyph coverage at 400 and 700, with both on screen in one frame.
- [ ] Overriding only `regular` changes unweighted text, button labels and slider labels, and leaves text at `strong` and at a literal weight alone. Overriding only `strong` changes `strong` text in both families.
- [ ] An unknown weight token draws at the theme's `regular` and warns once per tree build.
- [ ] A presentation-template text draws at its own weight. An instance that reuses a retired instance's storage draws at its own weight and style, never the old ones.
- [ ] A staged reload that changes only a weight token re-measures and redraws visible text without a restart.
- [ ] Weights 1 and 1000 are accepted, as a token and as a literal. 0, 1001, 550.5, NaN and `true` throw from the SDK in both runtimes. In a raw manifest theme each skips only its own token, and in a raw widget descriptor each is rejected, naming the field.
- [ ] With a host font present that the platform falls back to and that supplies the requested weight, a static 400 family at 700, a static 900 family at 400 and JetBrains Mono at 900 each draw in their own family, and layout measures the same face. Each pair warns once however many widgets use it and however many frames draw, and once more after the next theme install. A pair the family supports warns nothing.
- [ ] With static Regular, SemiBold and Bold faces named Inter already present as host fonts, Inter at 400, 600 and 700 draws from the engine's face. A mod file registered as Inter then wins over the engine's. A malformed one leaves the engine's in place.
- [ ] A character missing from the registered family still falls back to a host font that has it, and the characters around it stay in the registered family.
- [ ] Regression guard: at weight 400, text widths match the static fonts this change removes.

### Manual
- [ ] Dev mod: the pause title and HUD values read visibly heavier than the text around them, with clean edges at 720p and at native resolution. Nothing overlaps or shifts when values change. Italic text is not cut off at its last letter, scroll containers included.
- [ ] The release binary's size change is measured and reported.

## Path
- **Seams.** `resolve_font`'s callers are the text, button and slider arms in `tree/build.rs`; a weight resolver sits beside it. Weight then follows `family` through `NodeContext::Text`, `measure_run`, `UiText` and the `Attrs` in the renderer's `shape_span`. `same_text` destructures `UiText`, so the prepare gate fails to compile until it covers weight. `push_translated_text` copies fields by hand and will not.
- **Precedent.** Spacing is the closest sibling end to end: `SpacingValue`, `resolve_spacing`, `requireSpacing` and its Luau twin, `f32_map_from_js` and `f32_map_from_lua`. Weight differs in its range check and in falling back to `regular`, not zero.
- **Theme path.** A fourth map on `ThemeDescriptor`, `UiTheme` and `ModThemeTokens`, both theme drains, the typedefs (`FontFamilyMap` types both the theme's `fonts` and `ModManifest.fonts`, so split it), and the category unions in `sdk/lib/ui/theme.{ts,luau}`. `defineTheme` rejects flat plural keys, so `fontWeights` joins that list.
- **Range warning.** Tree build has no font system; `measure_node` does. A retained tree does not re-measure settled text, so record warned pairs per theme install, not per tree.
- **Font files.** The probed Google Fonts build of variable Inter lacks `♪` and `♫`, which captions (`ready/E23--accessibility`) may want. Check the upstream Inter release for a variable file that keeps them.
- **Registering under the manifest's names.** `fontdb`'s `push_face_info` takes an edited `FaceInfo`; the probe drew correctly through it (`research.md` §Files that mislabel themselves). `font_family_gained_face` and its diagnostic assume the file's own name.
- **Fixture.** Follow the TS and Luau twins in `content/dev/scripts/*-fixture.*` and their tests in `crates/postretro/src/app/`. The pixel readback precedent is `multi_layer_text_golden_test`. Its two static files can be small subsets cut from an OFL font, with the licence beside them.
- **Face table.** One engine-owned table, from each registered family to its faces, styles and weight ranges, can serve the nearest-weight pick, the warning and the source precedence. `measure_run` and `shape_span` must take the same resolved weight and style. The stack slants by itself when it is asked for italic and gets an upright face, so pass the requested style, not the face's.
- **Shape.** Separate family and weight tokens. Rival: one font token holding both, which lets a theme promise a valid pair but breaks the one-value-per-token rule and reserves a key inside `font` groups.
- **First slice.** Variable Inter embedded, and one 700 string drawn beside the same string at 400. It falsifies the riskiest assumption: that glyphon's atlas keeps two weights of one glyph apart. The probe covered cosmic-text only.
- **Split first.** `descriptor/widgets.rs`, `sdk/lib/ui/widgets.{ts,luau}` and `primitives/mod.rs` are past ~800 lines. `drafts/ui-tween-clock` names some of the same files; whichever builds first splits them.
- **Coordinate.** `ready/E23--accessibility` U2 adds theme variants over the same token maps.
- **Docs.** `docs/scripting-reference.md` §Factories and §Registering trees, theme, and fonts; `ui.md` §2 at promotion.

## Open questions
- The italic surface: `fontStyle` on `Text`, and `normal` and `italic` inside a family? Recommended: yes. — owner — **blocks build**
- May the manifest's keys win over the file's own metadata, replacing today's name-mismatch check? Recommended: yes. — owner — **blocks build**

## Boundary inventory
Both runtimes ship every row.
| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Theme weight tokens | fourth map on the theme types | theme `"fontWeights": { "strong": 700, "hud.value": 600 }`, optional | `fontWeight?` group in `defineTheme`; `FontWeightToken` leaves | `fontWeight` group; `FontWeightToken` | n/a |
| Text weight | `font_weight`, optional, on `TextWidget` | `"fontWeight": "strong"` or `650` on `text`, omitted when absent | `fontWeight?: FontWeightToken \| number` | `fontWeight: (FontWeightToken \| number)?` | n/a |
| Text style | `font_style`, optional, on `TextWidget` | `"fontStyle": "italic"` on `text`, omitted when absent | `fontStyle?: "normal" \| "italic"` | `fontStyle: ("normal" \| "italic")?` | n/a |
| Font files | per-family files by style and weight | manifest `"fonts"` value: `"path"`, `{ "400": "path" }`, or `{ "normal": …, "italic": … }` with either form inside; a string stays a string | `FontFiles = string \| { [weight: number]: string }`; value `FontFiles \| { normal: FontFiles; italic?: FontFiles }` | same, with `[number]` keys | n/a |
