# ui-font-weight-and-style — research

Read at f9d6d107. cosmic-text 0.19.0 and glyphon 0.12.0 are the pinned versions, and cosmic-text 0.19.0 is the latest release on crates.io (2026-12-22). "Probe" is a throwaway program outside the repo that ran cosmic-text 0.19.0 with an isolated font database, "Hamburg" at 40 px unless noted. It did not run glyphon or the engine.

## Text stack
- Source: `Font::new`, `swash_image` and `FontMatchKey` read the `wght` axis and no other. `CacheKey` carries `font_weight`, and no other axis value.
- Probe: variable Inter at 100, 400, 550, 700 and 900 gives widths 167.23, 174.30, 177.29, 180.31 and 185.39. Glyph coverage rises at each step.
- Probe: variable JetBrains Mono at 900 draws exactly as at 800, the top of its range. Its width never changes, because it is monospaced.

## Unsupported weights
- Source: cosmic-text considers the requested family only when a face matches the weight exactly or its `wght` range holds it. Otherwise it tries the platform fallback list first (`FontFallbackIter`, `common_fallback`): Noto Sans then DejaVu Sans on Linux, Segoe UI on Windows.
- Probe: with a bold face named DejaVu Sans loaded, static JetBrains Mono at 700 draws in DejaVu Sans. With that face at class 900, variable JetBrains Mono at 900 does too, and at 800 it draws in its own family.
- With no fallback-list family loaded, the same requests draw in their own family. A test without such a face passes falsely.
- By the same rule a mod's static display face of weight class 900 is exposed today, because every string asks for 400. That case was not run.
- Probe: static Regular and Bold faces sharing one family name resolve correctly at 400 and 700, and 600 picks Bold.

## Files that mislabel themselves
- Source: `register_font` accepts a file only when the family name inside it matches the manifest key, and weight comes from the file.
- Probe: a file registered through `push_face_info` under a new family and weight draws as declared, though its own metadata named another family at weight 400. A variable file declared at 400 draws at 400. A host bold fallback face was loaded and never chosen.
- Source: `FaceInfo` also carries the file's width class (`stretch`), and `fontdb`'s query and `FontMatchKey` both compare it before style. When a family's upright and italic files declare different width classes, a request can draw the wrong side with no warning. Not run.

## Italics
- Source: `override_fake_italic` in cosmic-text's `shape.rs` sets the slant flag when italic is asked for and the chosen face is upright. The flag is part of `CacheKey`, and glyphon keys its atlas by `CacheKey`.
- Probe, with upright and italic faces at 400 and 700 declared under one family: each combination draws from its own face. Upright 174.30 and 180.31 wide, italic 176.45 and 182.36.
- Probe: with no italic face, italic text draws the upright face slanted. Layout width stays 174.30, and the glyph boxes widen from 145 to 176 px in total, so the last letter overhangs its measured width.
- Probe: with upright faces at 400 and 700 and an italic face at 400, a request for italic 700 picks the italic face. That face was a variable file, so its own `wght` range admitted 700; a static italic was not run, and by source it would lose to the upright 700.
- Google Fonts ships each family's variable italic as a second file: Inter 906,596 B, JetBrains Mono 191,556 B.

## Embedded fonts
| File | Static, today | Variable | Axes |
|---|---|---|---|
| Inter | 411,640 B | 876,576 B | `wght` 100–900, `opsz` 14–32 (default 14) |
| JetBrains Mono | 114,904 B | 187,208 B | `wght` 100–800 |

- Together the variable files add 537,240 B.
- Files probed: `ofl/inter/Inter[opsz,wght].ttf` and `ofl/jetbrainsmono/JetBrainsMono[wght].ttf` from `google/fonts`. Version strings match the embedded cuts (4.001 and 2.211). Both families use the OFL texts already in `core/licenses/`.
- Probe: at weight 400 the widths match the static cuts exactly, over Latin, Cyrillic, Greek, kerning and ligature strings at 12–40 px.
- Probe: coverage at 400 differs by about 1% for Inter (397,515 against 393,591), so pixel-exact text goldens may move.
- Variable Inter maps 3 fewer codepoints than the static cut (2849 against 2852). The three are `♪` U+266A, `♫` U+266B and the som sign U+20C0. JetBrains Mono loses none.

## Host fonts
- Source: `build_font_system` starts from `FontSystem::new()`, which scans host fonts, then adds the embedded faces.
- Probe: with a static Inter of weight class 700 loaded first, Inter at 700 draws from that static face. A 600 face captures 600 the same way.
- Probe: a host Inter Regular already wins over the embedded one at 400 today. The first loaded face wins a tie. By the same rule the engine's face would win over a mod's file of the same family; that case follows from the tie rule and was not run.

## Token shape
- Every theme token today holds one value: a color, a family or a length. A combined `{ family, weight }` font token would be the exception. `getDesignTokens` also treats nested objects as groups, so that shape needs a reserved `family` key.
- Buttons and sliders have no font prop. Their labels resolve through `primary` (`resolve_font(&None, …)`), so a required default weight reaches them the same way.
- The cost of separate tokens: a theme cannot promise that a family supplies a weight. The check moves from theme install to first use.

## Pin table
| id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | Staged reload while a non-frontend modal is open | pause menu pushed → a weight token and that menu's own `fontStyle` change → commit | The open menu redraws at the new token weight and keeps its old style (`ui.md` §1.1, staged replacement). Closed and reopened, it draws the new style. Always-on trees and the open frontend menu take both changes at once |
| P2 | Staged reload that changes `fonts` too | boot with a 400 file alone → the author adds a 700 file and a new family, and sets text to 700 → commit → restart | After the commit, 700 text draws from the 400 file with the substitution warning, and the new family counts as unregistered. After the restart both new files draw |
| P3 | One substitution across layout, drawing and theme installs | layout measures → the renderer shapes the same text → more frames → theme install → layout and drawing again | One warning for the first install's frames, one more after the second install |
