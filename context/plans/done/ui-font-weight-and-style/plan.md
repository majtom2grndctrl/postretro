# ui-font-weight-and-style — plan of record

mode: compact
status: done (landed 2026-12-22)
read at: f6faf9b2

No source under `crates/`, `sdk/`, `content/` or `docs/` changed between the brief's `read at` and this commit, so its grounded Decision reads stand.

## Corrections
- "Check the upstream Inter release for a variable file that keeps `♪` and `♫`" → `InterVariable.ttf` from release 4.1 maps the same 2852 codepoints as the static cut and has the same advances at 400. Embed that file (879,708 B) instead of the probed Google Fonts build.
- "One table … must sit beside the session-owned `FontSystem`" → `postretro_ui::text::FontSystem` becomes a wrapper that owns the cosmic-text system and the face table, so every seam that carries one carries both. `register_font`, `font_family_gained_face` and `Renderer::register_ui_font` go away: registration is CPU work, and the text prepare gate reads the wrapper's face generation.
- "Set normal width too" → each registered face also gets its own private family alias in the font database. The text stack then has one candidate for a request, so neither width class nor a file's own `wght` range can pick another face, and a host copy of the family cannot match.
- "Separate-file fixture family" → `content/dev/fonts/chakra-petch/` holds subset static cuts of Chakra Petch (OFL): regular, bold, italic and bold italic.

## AC-to-proof
Rows are numbered in the brief's order.

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 Fixture forms, both runtimes | fixture twin test beside `session_membership_sdk_tests` | achievable as stated | pass: `fixture_declares_the_same_theme_fonts_and_tree_in_both_runtimes` |
| 2 No new props, same data | drain tests, SDK fixture test | achievable as stated | pass |
| 3 Token category errors | `sdk/type-tests` + both-runtime throw tests | achievable as stated | pass: throws in both runtimes; type errors by `tsc` over `sdk/type-tests`, run by hand |
| 4 Weight and style validation | SDK throw tests, raw drain tests | achievable as stated | pass |
| 5 Bad font keys | `drain_fonts_*` tests with log capture | achievable as stated | pass |
| 6 `strong` covers more than `regular` | GPU readback over the fixture's own tree | achievable as stated | pass on a software GPU |
| 7 Layout reserves what the renderer shapes | layout test + shared shaping test | achievable as stated | pass: container growth in layout; `a_shaped_line_is_as_wide_as_the_layout_measured_it` in the renderer |
| 8 Overriding `regular` / `strong` | tree build tests | achievable as stated | pass |
| 9 Unknown weight token | tree build test with log capture | achievable as stated | pass, reading the row as the other token categories do: each text that names the token warns when its tree is built, never per frame |
| 10 Presentation text, recycled storage | presentation layout test, `append_translated` test | achievable as stated | pass |
| 11 Staged reload of weight or style (P1) | retained-layer and app commit tests | achievable as stated | pass on a software GPU with a lowered storage limit (Trial conditions) |
| 12 Staged reload with `fonts` (P2) | app commit test | achievable as stated | pass |
| 13 Widths at 400 unchanged | recorded widths from the static cuts | achievable as stated | pass |
| 14 Four combinations | face table tests with a host fallback face | achievable as stated | pass |
| 15 Nearest weight, tie heavier | face table tests | achievable as stated | pass |
| 16 Unsupplied weights stay in family | face table tests | achievable as stated | pass |
| 17 Style first, slant | face table tests + raster coverage | achievable as stated | pass |
| 18 Warning cadence and content (P3) | face table tests + renderer GPU test, log capture | achievable as stated | pass; the reload half on a software GPU with a lowered storage limit |
| 19 Mislabelled files | face table tests | achievable as stated | pass |
| 20 Missing or malformed files | family load tests, log capture | achievable as stated | pass, after review: a file damaged past its name tables used to register silently |
| 21 Source order over host Inter | face table tests | achievable as stated | pass |
| 22 Unregistered host family | face table tests | achievable as stated | pass |
| 23 Missing character falls back | face table tests | achievable as stated | pass |
| 24 Dev mod look | owner, in-engine | manual | pass: owner playtest, 2026-12-22 ("played well") |
| 25 Fixture mod look | owner, in-engine | manual | covered by the owner's playtest report, which did not name the fixture; a rendered still looks right in both families |
| 26 Scripting reference | review of `docs/scripting-reference.md` | manual | written and reviewed against the code; owner approved landing |
| 27 Binary size | release build before and after | measure and report | 51,234,680 B before, 51,827,256 B after: +592,576 B (1.2%), against the estimated 0.5 MB. Linux x86-64, stripped |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: a static family asked for 700 with a host fallback bold loaded, measured by layout and drawn by the renderer | integrating executor | — | done: `text/tests.rs`; `a_missing_weight_draws_the_family_and_warns_once_across_frames` |
| 2 | Shared contract: weight, style and font-file types; theme weight map; `Text` fields | integrating executor | 1 | done |
| 3 | Authoring half: manifest drains, widget bridges, SDK twins, typedefs, type tests | delegated | 2 | done |
| 4 | Engine half: tree build, family loading, variable engine fonts, warning reset on theme install | integrating executor | 2 | done |
| 5 | Fixture mod, dev mod `strong` text, fixture proofs | integrating executor | 3, 4 | done |
| 6 | Docs, licences, binary size | integrating executor | 5 | done |

## Trial conditions
- The build container has only a software GPU, whose storage-buffer limit is below the engine's floor. Tests that need the full renderer ran on a local build with that floor lowered; the change was never committed.
- Full suite at the real floor: 21,087 passed, 323 failed. 322 stop at the floor. With it lowered, 320 of them pass; two water tests and the one other failure, a streaming cost test, fail the same way at f6faf9b2.
- Clippy, fmt, the crate graph and both reducer tests pass. `cargo check --release` passes.
- After merging `main` at landing: 21,469 passed, 324 failed. 322 stop at the floor. With it lowered, the same two water tests and the streaming cost test fail as before. `a_growth_behind_a_retired_generation_creates_nothing_until_its_drop`, new from `main`, failed once in the full run, then passed alone six times and in the lowered run. Every other gate passes.

## Review
Four lenses: one tracer, one contract verifier, one adversarial tester, one hygiene pass. No must-fix findings.
- Fixed: a font file damaged past its name tables registered with no warning, and its test never reached the check. Tests that would pass with P3's re-arm or per-weight warnings broken. Missing cover for an open modal and for a family a reload adds. Reference text that promised an SDK `strong` a theme had not declared. A missing changelog entry. Stale theme category counts in `ui.md`.
- Owner ruling after review: TypeScript rejects a family with `italic` but no `normal`, or with style and weight keys mixed, through a named `FontFamily` type. Boundary inventory updated; negative cases in `sdk/type-tests/font-weight.ts`.
- Luau declares `FontFamily` without the stricter rule. `luau-analyze`'s old solver accepts both mistakes. A type that rejects them there makes its new solver reject valid families too. The drain's warning covers Luau.
