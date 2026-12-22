# ui-variable-font-weight

Brief · compact · reads: `context/lib/ui.md` §1, §2, §5 · `context/lib/scripting.md` · read at f9d6d107

## Problem
The owner requests a capability: variable fonts in the UI layer. Today every UI string draws at weight 400. A mod can load a variable font file, but nothing lets it ask for another weight, and both engine fonts are static Regular cuts. When this is done, a theme font token names a family and a weight. Every string drawn with that token is measured and drawn at that weight. The engine's own families supply the whole weight range, so a mod gets a heavier heading or HUD value without shipping a font, and the text looks the same on every machine.

## Decisions
- **Weight is the only axis.** The pinned text stack shapes, measures, rasterizes and caches by weight, and by no other axis (`research.md` §Text stack). Width, optical size and custom axes are a non-goal: they need a fork of cosmic-text or an upstream change. Other axes in a font stay at their defaults.
- **Weight belongs to the theme's font token.** A font token's value is a family string, which means weight 400, or an object with `family` and an optional `weight`. A theme can then restyle weight everywhere at once, and a player-selected variant (`ui.md` §2) can carry heavier text. Everything that resolves a font token gets the weight, including button and slider labels through `primary`.
- **No weight prop on widgets.** Font props already accept tokens only (`docs/scripting-reference.md` §Factories). A literal weight on a widget would be out of reach of a theme or an accessibility variant.
- **`family` is reserved inside `font`.** Theme groups nest, so an object with a `family` key is a font value, never a group. An unknown key beside `family` and `weight` is an error. Undo cost: it is the authored theme format.
- **Weight is an integer from 1 to 1000.** `defineTheme` throws on anything else, naming the token. A raw manifest value that breaks the rule skips that token with a warning, as a bad token does today.
- **A family that cannot supply the weight warns and still draws.** A static font draws as it is, and a variable font clamps to its range. One warning per theme install names the token, the family, the requested weight and what the family supports. This follows the visible-degrade rule in `ui.md` §2.
- **The engine embeds variable Inter and JetBrains Mono in place of the static cuts.** Engine defaults stay at weight 400, so no layout moves. The binary grows by about 0.5 MB (`research.md` §Embedded fonts).
- **One source per family: mod, then engine, then host.** A registered family resolves only to the winning source's faces. Without this, a copy of Inter Bold installed on a player's machine replaces the engine's face at 700 (`research.md` §Host fonts). Host fonts still serve as fallback for characters a registered family lacks.
- **Weight is static per theme.** Binding or tweening weight is a non-goal: each new weight adds glyphs to the atlas and changes text width, so layout would shift. A theme change through staged reload does update weights without a restart.
- **Non-goals.** Italics. Several static files under one family: `fonts` maps a family to one file, and a variable file covers the weights. New required tokens.
- **The dev mod is the first consumer.** Its pause title and HUD values use heavier tokens.
- **Placement.** The token value is descriptor data. The UI crate resolves it once at tree build, beside the family. The renderer receives a concrete weight with each text run.

### Scripting surface
```typescript
const theme = defineTheme({
  font: {
    primary: "Inter",                                          // weight 400
    heading: { family: "Inter", weight: 700 },
    hud: { value: { family: "JetBrains Mono", weight: 600 } }, // groups still nest
  },
});
const { font } = getDesignTokens(theme);

Text({ content: "PAUSED", fontSize: 28, font: font.heading });
```

## Acceptance
### Automated
- [ ] The Scripting surface example runs in TypeScript and Luau. Both emit the same theme, `font.heading` and `font.hud.value` are usable tokens, and `font.heading.family` is not one.
- [ ] A theme with only string font values emits the same theme as before this change.
- [ ] A proportional string measures wider at 700 than at 400, and its container grows to match. The width layout reserves equals the width the renderer shapes, at both weights.
- [ ] The same string at the same size draws different glyph coverage at 400 and 700, with both on screen in one frame.
- [ ] A button label and a slider label follow the weight of an overridden `primary`.
- [ ] A presentation-template text draws at its token's weight. An instance that reuses a retired instance's storage draws at its own weight, never the old one.
- [ ] A staged reload that changes only a token's weight re-measures and redraws visible text without a restart.
- [ ] Weights 1 and 1000 are accepted. 0, 1001, 550.5, NaN and `"bold"` throw from `defineTheme` in both runtimes, naming the token. In a raw manifest each skips only its own token. `{ weight: 700 }` with no `family` and `{ family, wieght }` are errors.
- [ ] A static family at 700 and JetBrains Mono at 900 each draw in their own family and warn once per theme install. A supported weight, and any family at 400 that supplies it, warns nothing. A family from the mod's own `fonts` is checked after it loads.
- [ ] With static Regular, SemiBold and Bold faces named Inter already present as host fonts, Inter at 400, 600 and 700 draws from the engine's face. A mod file registered as Inter then wins over the engine's. A malformed one leaves the engine's in place.
- [ ] A character missing from the registered family still falls back to a host font that has it.
- [ ] Regression guard: at weight 400, text widths match the static fonts this change removes.

### Manual
- [ ] Dev mod: the pause title and HUD values read visibly heavier than the text around them, with clean edges at 720p and at native resolution. Nothing overlaps or shifts when values change.
- [ ] The release binary's size change is measured and reported.

## Path
- **Seams.** `resolve_font` returns family and weight together; its callers are the text, button and slider arms in `tree/build.rs`. Weight then follows `family` through `NodeContext::Text`, `measure_run`, `UiText` and the `Attrs` in the renderer's `shape_span`. `same_text` destructures `UiText`, so the prepare gate fails to compile until it covers weight. `push_translated_text` copies fields by hand and will not.
- **Theme path.** `ThemeDescriptor` and `UiTheme` in `scripting-core`, `ModThemeTokens` in `foundation`, `drain_theme_js` and `drain_theme_lua`, and the `FontFamilyMap` typedef. That typedef also types `ModManifest.fonts`, which keeps string values, so split it. In the SDK, both `flattenThemeGroup`s read a leaf before a group, so a wider font leaf fits without new traversal.
- **Dev theme.** `start-script.ts` installs `hudTheme` alone. `pause-menu.ts` authors against its own `pauseTheme`, so a new token must also be in `hudTheme` or it falls back to `primary`.
- **Font files.** The probed Google Fonts build of variable Inter lacks `♪` and `♫`, which captions (`ready/E23--accessibility`) may want. Check the upstream Inter release for a variable file that keeps them.
- **Range warning.** Tree build has no font system, and `install_mod_ui_theme_and_fonts` commits the theme before it loads fonts. Check after both.
- **Shape.** Weight inside the font token. Rival: a separate `fontWeight` token category, which composes freely but needs a prop on every text-bearing widget and does nothing for button labels.
- **First slice.** Variable Inter embedded, one 700 token on the dev pause title, drawn beside 400 text. It falsifies the riskiest assumption: that glyphon's atlas keeps two weights of one glyph apart. The probe covered cosmic-text only.
- **Split first.** `descriptor/widgets.rs` needs no change. `main.rs` and `primitives/mod.rs` are past ~800 lines; add only call-site lines there and put the range check in its own module.
- **Coordinate.** `ready/E23--accessibility` U2 adds theme variants over the same token maps.
- **Docs.** `docs/scripting-reference.md` §Factories and §Registering trees, theme, and fonts; `ui.md` §2 at promotion.

## Open questions
- Weight only, with the other axes as a non-goal? Recommended: yes. — owner — **blocks build**
- The Scripting surface above: weight in the font token, and no per-widget prop? — owner — **blocks build**
- Embed both variable fonts for about 0.5 MB? Recommended: yes. The rival keeps the static cuts, and mods bring their own variable fonts. — owner — **blocks build**

## Boundary inventory
Both runtimes ship every row.
| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| Font token value | family plus weight | in theme `fonts`: `"Inter"` or `{ "family": "Inter", "weight": 700 }`; `weight` omitted means 400; a string stays a string | `string \| { family: string; weight?: number }` | `string \| { family: string, weight: number? }` | n/a |
