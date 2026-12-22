# ui-font-weight-and-style — plan of record

mode: compact
status: active
read at: f6faf9b2

No source under `crates/`, `sdk/`, `content/` or `docs/` changed between the brief's `read at` and this commit, so its grounded Decision reads stand.

## Corrections
- "Check the upstream Inter release for a variable file that keeps `♪` and `♫`" → `InterVariable.ttf` from release 4.1 maps the same 2852 codepoints as the static cut and has the same advances at 400. Embed that file (879,708 B) instead of the probed Google Fonts build.
- "One table … must sit beside the session-owned `FontSystem`" → `postretro_ui::text::FontSystem` becomes a wrapper that owns the cosmic-text system and the face table, so every seam that carries one carries both. `register_font`, `font_family_gained_face` and `Renderer::register_ui_font` go away: registration is CPU work, and the text prepare gate reads the wrapper's face generation.
- "Set normal width too" → each registered face also gets its own private family alias in the font database. The text stack then has one candidate for a request, so neither width class nor a file's own `wght` range can pick another face, and a host copy of the family cannot match.
- "Separate-file fixture family" → `content/dev/fonts/chakra-petch/` holds subset static cuts of Chakra Petch (OFL): regular, bold, italic and bold italic.

## AC-to-proof
Rows are numbered in the brief's order.

| AC | Proof | Status |
|---|---|---|
| 1 Fixture forms, both runtimes | fixture twin test beside `session_membership_sdk_tests` | achievable as stated |
| 2 No new props, same data | drain tests, SDK fixture test | achievable as stated |
| 3 Token category errors | `sdk/type-tests` + both-runtime throw tests | achievable as stated |
| 4 Weight and style validation | SDK throw tests, raw drain tests | achievable as stated |
| 5 Bad font keys | `drain_fonts_*` tests with log capture | achievable as stated |
| 6 `strong` covers more than `regular` | GPU readback over the fixture's own tree | achievable as stated |
| 7 Layout reserves what the renderer shapes | layout test + shared shaping test | achievable as stated |
| 8 Overriding `regular` / `strong` | tree build tests | achievable as stated |
| 9 Unknown weight token | tree build test with log capture | achievable as stated |
| 10 Presentation text, recycled storage | presentation layout test, `append_translated` test | achievable as stated |
| 11 Staged reload of weight or style (P1) | retained-layer and app commit tests | achievable as stated |
| 12 Staged reload with `fonts` (P2) | app commit test | achievable as stated |
| 13 Widths at 400 unchanged | recorded widths from the static cuts | achievable as stated |
| 14 Four combinations | face table tests with a host fallback face | achievable as stated |
| 15 Nearest weight, tie heavier | face table tests | achievable as stated |
| 16 Unsupplied weights stay in family | face table tests | achievable as stated |
| 17 Style first, slant | face table tests + raster coverage | achievable as stated |
| 18 Warning cadence and content (P3) | face table tests + renderer GPU test, log capture | achievable as stated |
| 19 Mislabelled files | face table tests | achievable as stated |
| 20 Missing or malformed files | family load tests, log capture | achievable as stated |
| 21 Source order over host Inter | face table tests | achievable as stated |
| 22 Unregistered host family | face table tests | achievable as stated |
| 23 Missing character falls back | face table tests | achievable as stated |
| 24 Dev mod look | owner, in-engine | manual |
| 25 Fixture mod look | owner, in-engine | manual |
| 26 Scripting reference | review of `docs/scripting-reference.md` | manual |
| 27 Binary size | release build before and after | measure and report |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: a static family asked for 700 with a host fallback bold loaded, measured by layout and drawn by the renderer | integrating executor | — | done: `text/tests.rs`; renderer test pending first run |
| 2 | Shared contract: weight, style and font-file types; theme weight map; `Text` fields | integrating executor | 1 | done |
| 3 | Authoring half: manifest drains, widget bridges, SDK twins, typedefs, type tests | delegated | 2 | |
| 4 | Engine half: tree build, family loading, variable engine fonts, warning reset on theme install | integrating executor | 2 | done |
| 5 | Fixture mod, dev mod `strong` text, fixture proofs | integrating executor | 3, 4 | |
| 6 | Docs, licences, binary size | integrating executor | 5 | |
