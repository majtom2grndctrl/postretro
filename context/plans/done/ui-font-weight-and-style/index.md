# ui-font-weight-and-style

Brief · compact · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/testing_guide.md` §3 · read at f9d6d107

## Problem
The owner requests a capability: font weight and italics in the UI layer, from variable or separate font files. Today every UI string draws upright at weight 400. A mod can load a variable font file but cannot ask for another weight, and both engine fonts are static Regular cuts. When this is done, a `Text` picks a weight and a style beside its font, and a theme names the weights as tokens. The engine's own families supply a full weight range, so a mod gets a heavier heading without shipping a font. A mod with its own typeface gets the same from variable files or from one file per weight; the first game built on the engine is adopting its own serif. Text in a registered family looks the same on every machine.

## Decisions

**Choosing a face in a widget**
- **`fontWeight` is its own theme category.** Each token holds one number, as each `font` token holds one family, so the two combine freely. A player-selected variant (`ui.md` §2) can make one weight token heavier for every family at once. `font` keeps its format.
- **`Text` takes `fontWeight`: a weight token or a number.** This matches spacing and the literal escape hatch in `ui.md` §2. A theme cannot restyle a literal; the docs say so and recommend tokens.
- **`Text` takes `fontStyle`: `"normal"` or `"italic"`.** Absent means normal. It is a plain value, not a theme category: fixed values leave a theme nothing to tune.
- **`regular` (400) and `strong` (700) join the required token set.** Text that names no weight uses `regular`, button and slider labels included, as text that names no font uses `primary`. An unknown weight token resolves to `regular` with the usual warning. No engine screen uses `strong` yet; it is required so mods share a name for emphasis, which widens what `ui.md` §2 says required tokens are for.
- **A weight is a whole number from 1 to 1000.** The SDK throws on anything else, naming the token or widget. In raw data a bad theme token is skipped with a warning, and a bad widget field rejects its tree or template, as bad fields do today.

**Supplying faces from a mod**
- **A family's files are one path, or a map from weight to path.** A file under a weight key draws only at that weight, a variable file included. A plain path to a variable file supplies its whole range; a plain path to a static file supplies the one weight that file declares.
- **Italic files sit under `italic`, beside `normal`.** Each side takes either form above. A family without italics keeps the short form. `normal` is required, and a family none of whose `normal` files load is not registered.
- **The manifest names the font, not the file's metadata.** The family, style and weight keys win over what the file says about itself, since separate files often mislabel all three. This replaces today's skip of a file whose own family name differs from its key, so a wrong path to a valid font now loads silently.
- **One source per family: mod, then engine, then host.** A registered family resolves only to the winning source's faces. Today a host-installed copy wins (`research.md` §Host fonts). Host fonts still supply characters a registered family lacks. A theme font that names an unregistered family resolves from the host as today, with none of the rules below.

**Resolving a request to a face**
- **Style first, then the nearest weight.** A tie goes to the heavier. A variable range clamps to its ends. A registered family is never swapped for a host font over weight or style, which is what the text stack does with an unsupplied weight (`research.md` §Unsupported weights).
- **No italic file: the upright file draws slanted.** It keeps the upright width (`research.md` §Italics).
- **Every substitution warns and still draws.** The warning names the family, the weight and style asked for, and what drew instead. It fires once per combination per theme install, when text first uses it.

**Engine fonts and scope**
- **The engine embeds upright variable Inter and JetBrains Mono in place of the static cuts.** The default weight stays 400 and widths there are identical, so no layout moves. The binary grows by about 0.5 MB. Their italics would add about 1.1 MB (`research.md` §Embedded fonts) and are left out: a slanted sans or mono is close to its real italic, and a mod can ship the files.
- **Weight is the only axis.** The text stack handles no other (`research.md` §Text stack), so width, optical size, and italic through a `slnt` or `ital` axis are non-goals. Other axes stay at their defaults.
- **Other non-goals.** Binding or tweening weight, since each step adds glyphs to the atlas and shifts layout. Mixed weights or styles inside one `Text`. Text styles that bundle family, weight and size, which can come later over these tokens. Weight and style props on `Button` and `Slider`, which have no font prop either.
- **Scroll containers still clip at their edges.** Italic letters overhang their measured width, so the last one can be cut in a container with no padding. Authors add padding, and the docs say so.
- **A bold title proves it.** A committed fixture mod draws a `strong` title and an italic line over `regular` text, in the engine's family and in a family with separate files. The dev mod's pause title and HUD values use `strong`. The engine's `core/ui` screens do not change.
- **Placement.** Weight and style are descriptor data, resolved from theme and widget at tree build beside the family. Which face supplies them is the engine's to decide, in one place that layout and drawing both use. Undo cost: `fontWeight`, `fontStyle` and the `fonts` forms are authored formats.

### Scripting surface
```typescript
const theme = defineTheme({
  font: { primary: "Inter", mono: "JetBrains Mono", story: "Chronicle" },
  fontWeight: { regular: 400, strong: 700, hud: { value: 600 } }, // groups nest, as in other categories
});
const { font, fontWeight } = getDesignTokens(theme);

Text({ content: "PAUSED", fontSize: 28, fontWeight: fontWeight.strong });
Text({ content: "87", font: font.mono, fontWeight: fontWeight.hud.value });
Text({ content: "The gate is shut.", font: font.story, fontStyle: "italic" });
Text({ content: "NEW", fontWeight: 650 }); // a one-off number; themes cannot restyle it
Text({ content: "Ammo" });                 // `primary` at `regular`, upright

export default defineMod({
  // …
  theme,
  fonts: {
    Grotesk: "fonts/grotesk-variable.ttf",                         // one file
    Pixel: { 400: "fonts/pixel.ttf", 700: "fonts/pixel-bold.ttf" }, // one file per weight
    Chronicle: {                                                   // with italics
      normal: { 400: "fonts/chronicle.ttf", 700: "fonts/chronicle-bold.ttf" },
      italic: { 400: "fonts/chronicle-italic.ttf" },
    },
  },
});
```
In Luau the weight keys are numbers: `Pixel = { [400] = "…", [700] = "…" }`.

## Acceptance
### Automated
**Authoring**
- [ ] The fixture mod uses every form in the Scripting surface example, in TypeScript and Luau. Both produce the same theme, fonts and widget descriptors.
- [ ] A theme with no `fontWeight`, a `Text` with neither new prop, and a `fonts` map of plain paths produce the same data as before this change.
- [ ] A font token as `fontWeight`, a weight token as `font`, a raw string as `fontWeight`, and `fontStyle: "oblique"` are type errors in TypeScript and throw in both runtimes.
- [ ] Weights 1 and 1000 are accepted, as a token and as a literal. 0, 1001, 550.5, NaN and `true` throw from the SDK in both runtimes. In raw data each skips only its own theme token, and each rejects the tree or presentation template that carries it, naming the field. An unknown `fontStyle` rejects the same way.
- [ ] Inside a family, a key that is neither a style nor a valid weight (`0`, `1001`, `bold`) is skipped with a warning naming the family and key. A map with no usable key, `italic` without `normal`, and style keys mixed with weight keys each skip the family with a warning.

**Drawing**
- [ ] In the fixture, a title at `strong` draws more glyph coverage than the same words at `regular`, with both on screen in one frame. This holds in the engine's family and in the family with separate files.
- [ ] A proportional string measures wider at 700 than at 400, and its container grows to match. For every weight and style combination, layout reserves the width the renderer shapes.
- [ ] Overriding only `regular` changes unweighted text, button labels and slider labels, and leaves `strong` and literal weights alone. Overriding only `strong` changes `strong` text in both engine families.
- [ ] An unknown weight token draws at the theme's `regular` and warns once per tree build.
- [ ] A presentation-template text draws at its own weight and style. An instance that reuses a retired instance's storage draws at its own, never the old ones.
- [ ] A staged reload that changes only a weight token re-measures and redraws all visible text without a restart. One that changes only a `Text`'s `fontStyle` does the same in always-on trees and the open frontend menu; any other open modal takes it when reopened, as for any tree edit (P1).
- [ ] A staged reload that also changes `fonts` keeps the faces loaded at boot. Text at a newly added weight draws from the nearest loaded face with the substitution warning, never from a host font, and the new files draw after a restart (P2).
- [ ] Regression guard: at weight 400, text widths match the static engine fonts this change removes.

**Picking a face.** Every row runs with a host font loaded that the platform falls back to and that supplies the requested weight. Without one these rows pass falsely (`research.md` §Unsupported weights).
- [ ] With 400 and 700 files on both sides, each of the four combinations draws from its own file and warns nothing.
- [ ] With files under 400 and 700, 500 draws from 400, and 550 and 600 draw from 700.
- [ ] A static family at 700, a plain-path static file of weight 900 at 400, and JetBrains Mono at 1 and at 900 each draw in their own family. The last two draw exactly as at 100 and at 800.
- [ ] With upright files at 400 and 700 and an italic file at 400 only, italic 700 draws from the italic 400 file. With no italic file, italic text draws the upright file slanted, at the upright width.
- [ ] Each substitution above warns once however many widgets use it and however many frames draw, and once more after the next theme install (P3). The warning names the family, the weight and style asked for, and what drew. Two weights missing from one family warn separately. A weight inside a variable family's range warns nothing, and neither does a token no text uses.
- [ ] A file whose own family, style and weight all disagree with its keys draws under its keys. So do upright and italic files that declare different width classes. A family whose only file is a variable file under `400` draws 700 text at 400, with the substitution warning.
- [ ] A missing or malformed 700 file warns; 400 still loads and serves 700. When every `normal` file fails, the family is not registered, even if its italic loads.
- [ ] With Inter Regular, SemiBold, Bold and Italic present as host fonts, Inter at 400, 600 and 700 draws from the engine's face, and italic Inter draws that same face slanted. A mod family named Inter with one upright 400 file then replaces the engine's: 400, 700 and italic all draw from the mod's file. If its files are malformed, the engine's stays.
- [ ] A theme font naming a host family that neither a mod nor the engine registered draws from that host font at the weight and style asked for, and logs no substitution warning.
- [ ] At 400 and at 650, a character missing from the registered family falls back to a host font that has it, and the characters around it stay in the family.

### Manual
- [ ] Dev mod: the pause title and HUD values read visibly heavier than the text around them, with clean edges at 720p and at native resolution. Nothing overlaps or shifts when values change.
- [ ] Fixture mod: the bold and italic lines look right in the engine's family and in the one with separate files, and italic text is not cut off at its last letter, inside a scroll container with padding included.
- [ ] The scripting reference shows every `fonts` form and both `Text` props, says a theme cannot restyle a literal weight, and recommends tokens. Its scrolling section tells authors to pad a scroll container that holds italic text.
- [ ] The release binary's size change is measured and reported.

## Path
- **Widget seams.** `resolve_font`'s callers are the text, button and slider arms in `tree/build.rs`. Weight and style follow `family` through `NodeContext::Text`, `measure_run`, `UiText` and the `Attrs` in the renderer's `shape_span`. `same_text` destructures `UiText`, so the prepare gate fails to compile until it covers them. `push_translated_text` copies fields by hand and will not.
- **Weight's precedent is spacing, end to end:** `SpacingValue`, `resolve_spacing`, `requireSpacing` and its Luau twin, `f32_map_from_js` and `f32_map_from_lua`. Weight differs in its range check and its fallback. `validate_presentation_widget` checks template text separately.
- **Theme path.** A weight map on `ThemeDescriptor`, `UiTheme` and `ModThemeTokens`, both theme drains, and the category unions in `sdk/lib/ui/theme.{ts,luau}`. `defineTheme` rejects flat plural keys, so `fontWeights` joins that list. `FontFamilyMap` types both the theme's `fonts` and `ModManifest.fonts`; split it.
- **Face table.** One table, from each registered family to its faces, styles and weight ranges, can serve the pick, the warning and the source order. Pick before the text stack sees the request. It must sit beside the session-owned `FontSystem`, which `measure_node` and `shape_span` both receive. Tree build has neither. Settled text is not re-measured, so a warning set kept per tree misses or repeats. `font_family_is_registered` also answers true for host families, so it cannot mean "registered" here.
- **Registering under the manifest's names.** `fontdb`'s `push_face_info` takes an edited `FaceInfo`; the probe drew correctly through it. Set normal width too, because the stack matches width class before style (`research.md` §Files that mislabel themselves). `font_family_gained_face` and its diagnostic assume the file's own name. Pass the requested style to the stack, not the chosen face's, or it will not slant.
- **Font files.** The probed Google Fonts build of variable Inter lacks `♪` and `♫`, which captions (`ready/E23--accessibility`) may want. Check the upstream Inter release for a variable file that keeps them. Inter's coverage at 400 shifts by about 1%, so expect pixel goldens to move.
- **Fixture.** `content/dev/scripts/frontend-level-select-fixture.{ts,luau}` is the precedent for a whole-mod twin, and `multi_layer_text_golden_test` for pixel readback. Its static files can be small subsets cut from an OFL font, with the licence beside them.
- **Shape.** Separate family, weight and style. Rival: one font token holding family and weight, which lets a theme promise a valid pair but breaks the one-value-per-token rule.
- **First slice.** A static family asked for 700 with a host fallback bold loaded, measured by layout and drawn by the renderer. It falsifies the riskiest assumption: that one pick can hold through both. Two weights of one glyph already stay apart in glyphon's atlas, which keys by `CacheKey`.
- **Split first.** `descriptor/widgets.rs`, `sdk/lib/ui/widgets.{ts,luau}`, `main.rs` and `primitives/{mod,manifest}.rs` are past ~800 lines. Split only the ones this change extends by more than a call site. `drafts/ui-tween-clock` names some of the same files.
- **Coordinate.** `ready/E23--accessibility` U2 adds theme variants over the same token maps.
- **Docs.** `docs/scripting-reference.md` §Factories and §Registering trees, theme, and fonts. At promotion, `ui.md` §2: the weight category, the required tokens, and the source order.

## Open questions
- None.

## Boundary inventory
Both runtimes ship every row.
| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Theme weight tokens | fourth map on the theme types | theme `"fontWeights": { "strong": 700, "hud.value": 600 }`, optional | `fontWeight?` group in `defineTheme`; `FontWeightToken` leaves | `fontWeight` group; `FontWeightToken` | n/a |
| Text weight | `font_weight`, optional, on `TextWidget` | `"fontWeight": "strong"` or `650` on `text`, omitted when absent | `fontWeight?: FontWeightToken \| number` | `fontWeight: (FontWeightToken \| number)?` | n/a |
| Text style | `font_style`, optional, on `TextWidget` | `"fontStyle": "normal"` or `"italic"` on `text`, omitted when absent | `fontStyle?: "normal" \| "italic"` | `fontStyle: ("normal" \| "italic")?` | n/a |
| Font files | per-family files by style and weight | manifest `"fonts"` value: `"path"`, `{ "400": "path" }`, or `{ "normal": …, "italic": … }` with either form inside | `FontFiles = string \| { [weight: number]: string }`; value `FontFamily = FontFiles \| { normal: FontFiles; italic?: FontFiles }`, where `italic` alone and style keys beside weight keys are type errors | same names, with `[number]` keys; the engine's warning catches both mistakes | n/a |
