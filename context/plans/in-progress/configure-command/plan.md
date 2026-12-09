# configure-command — plan of record

mode: compact
status: active
read at: c4232506

## Corrections
- None. No source outside `context/` changed between the brief's `read at` (1988677ee) and the claim commit, so the brief's Decision reads stand.

## Delegated answers
- How a warning names a list position — 1-based, as "`input.commands` entry N", with a run of holes as "entries N-M". Luau indices are 1-based already, so both runtimes print the same number for the same authored slot without translating, and P3 counts from position 1.
- Info lines for three or more copies — one line per repeated command, naming every copy's position and the one that applies. A single line keeps the override trail readable, and the replaced copies' own findings already log one per copy.
- The list cap's value — 4096 entries or largest index, beside `MAX_INPUT_CONTAINER_DEPTH`. The command set is under 100, and `uiImages`, `loading.tree` and `saves` lists share the classifier; 4096 leaves those far headroom while a list at the cap classifies in microseconds.

## AC-to-proof

| AC | Proof | Status |
|---|---|---|
| 1 Scripting surface example lowers identically, authored order | `staged_manifest` parity snapshot on the example in TS and Luau | achievable as stated |
| 2 Conflicting author defaults: later entry unbound | author-layer test on blocks drained from both runtimes | achievable as stated |
| 3 Equal `order` rows list in list order | controls-panel row order test on both runtimes' blocks | achievable as stated |
| 4 Listed twice: later settings apply, one info line, no warning | author-layer log-capture test, both runtimes | achievable as stated |
| 5 Invalid `dash` then valid override: info for replaced, no warning | author-layer log-capture test, both runtimes | achievable as stated |
| 6 Replaced copy with bad `order` and out-of-range `threshold`: info only | drain + author-layer log-capture test, both runtimes | achievable as stated |
| 7 Base-only conflict info, unbinds nothing; surviving conflict warns (P2) | author-layer log-capture test | achievable as stated |
| 8 P4, P5, P7; no info line says unbound / engine default | author-layer log-capture tests | achievable as stated |
| 9 Shared finding warns once; single-copy clamp warns once; replaced hold info | author-layer log-capture tests | achievable as stated |
| 10 `dash`/`crouch`/`jump` on `KeyC`, `dash` override; knock-on base finding info | author-layer log-capture test | achievable as stated |
| 11 Override leaving a class unset matches listing only the override | author-layer test comparing two blocks | achievable as stated |
| 12 Three copies keep first slot (P1) | author-layer test | achievable as stated |
| 13 Override beats an earlier-sorting third command; panel tie | author-layer + panel order test | achievable as stated |
| 14 Retired map form warns once, no author commands | drain test, both runtimes | achievable as stated |
| 15 Malformed entry warns naming position; neighbour applies | drain test, both runtimes | achievable as stated |
| 16 Hole between entries: same text in both runtimes | drain test, both runtimes | achievable as stated |
| 17 Leading hole positions match (P3) | drain test, both runtimes | achievable as stated |
| 18 Trailing hole and trailing hole past the cap (P6) | drain test, both runtimes | achievable as stated |
| 19 Hole run one warning; cap refusal, at-cap applies, 2^31 length no panic | drain tests, both runtimes | achievable as stated |
| 20 Luau device list with a gap still falls back | author-layer test on Luau-drained block | achievable as stated |
| 21 Empty list: no commands, no warning | drain test, both runtimes | achievable as stated |
| 22 Visibility-only and bindings-only calls lower to exactly those settings | builder lowering test, both runtimes | achievable as stated |
| 23 Settings carrying `command` lower to the first argument | builder lowering test, both runtimes | achievable as stated |
| 24 Unlisted call result configures nothing | builder lowering test, both runtimes | achievable as stated |
| 25 TS type tests | `sdk/type-tests/input-block.ts` under `tsc` | achievable as stated |
| 26 Committed SDK types match; Luau first param is `CommandId` | `committed_sdk_types_match_current_registry` + assertion on `postretro.d.luau` | achievable as stated |
| 27 Dev mod migrated block resolves to the same layer | author-layer test: dev input block before (map) vs after (list) | achievable as stated |
| M1 Dev mod controls panel rows, Shift tap/hold, left stick press | owner, in-engine | manual |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Resolver reads a list; Luau classifier reads gapped tables as lists with holes; list cap in both drains; parity snapshot on non-alphabetical order | integrating executor | — | done: `cargo test -p postretro-scripting-core --lib -- input_block configure_command luau_require luau_prelude` 36 passed |
| 2 | Author layer: last-wins replace-in-place, findings as values, first-copies trace at info | integrating executor | 1 | done: `author_layer_tests` 34 passed (both runtimes drained per scenario); `input::` + `controls_panel` 444 passed |
| 3 | SDK: `configureCommand` in TS and Luau, registry types, templates, regenerated types, type tests | integrating executor | 1 | done: sim `typedef` 62 passed; `tsc` on `sdk/type-tests` clean for `input-block.ts` (4 pre-existing `e10-typed-attacks.ts` errors, also on `main`) |
| 4 | Migrate dev content, docs, tests; context `input.md` touch-ups | integrating executor | 2, 3 | done: dev `input.ts`, `docs/scripting-reference.md`; context edits at landing |
| 5 | Preflight, review panel, fixes | integrating executor | 4 | |
