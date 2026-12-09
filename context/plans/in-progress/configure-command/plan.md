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

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 Scripting surface example lowers identically, authored order | `staged_manifest` parity snapshot on the example in TS and Luau | achievable as stated | pass — `staged_manifest_input_block_snapshot_matches_in_both_runtimes`; `input_block_scripting_surface_example_drains_in_authored_order_in_both_runtimes` |
| 2 Conflicting author defaults: later entry unbound | author-layer test on blocks drained from both runtimes | achievable as stated | pass — author-layer conflict test, both runtimes |
| 3 Equal `order` rows list in list order | controls-panel row order test on both runtimes' blocks | achievable as stated | pass — controls-panel row order test, both runtimes |
| 4 Listed twice: later settings apply, one info line, no warning | author-layer log-capture test, both runtimes | achievable as stated | pass — one info line, no warning, both runtimes |
| 5 Invalid `dash` then valid override: info for replaced, no warning | author-layer log-capture test, both runtimes | achievable as stated | pass — replaced copy logs at info, no warning |
| 6 Replaced copy with bad `order` and out-of-range `threshold`: info only | drain + author-layer log-capture test, both runtimes | achievable as stated | pass — drain and author layer log info only for the replaced copy |
| 7 Base-only conflict info, unbinds nothing; surviving conflict warns (P2) | author-layer log-capture test | achievable as stated | pass — base-only conflict traced at info and unbinds nothing; surviving conflict warns |
| 8 P4, P5, P7; no info line says unbound / engine default | author-layer log-capture tests | achievable as stated | pass — P4, P5, P7; no info line names a consequence |
| 9 Shared finding warns once; single-copy clamp warns once; replaced hold info | author-layer log-capture tests | achievable as stated | pass — shared finding warns once; clamp warns once; replaced hold traced at info |
| 10 `dash`/`crouch`/`jump` on `KeyC`, `dash` override; knock-on base finding info | author-layer log-capture test | achievable as stated | pass — `jump`–`crouch` warns; both conflicts with `dash` trace at info |
| 11 Override leaving a class unset matches listing only the override | author-layer test comparing two blocks | achievable as stated | pass — bindings and warnings equal listing only the override |
| 12 Three copies keep first slot (P1) | author-layer test | achievable as stated | pass — first slot kept, last copy applies |
| 13 Override beats an earlier-sorting third command; panel tie | author-layer + panel order test | achievable as stated | pass — layer order and panel tie |
| 14 Retired map form warns once, no author commands | drain test, both runtimes | achievable as stated | pass — one warning, no author commands, both runtimes |
| 15 Malformed entry warns naming position; neighbour applies | drain test, both runtimes | achievable as stated | pass — warning names entry N; neighbour applies |
| 16 Hole between entries: same text in both runtimes | drain test, both runtimes | achievable as stated | pass — identical text in both runtimes |
| 17 Leading hole positions match (P3) | drain test, both runtimes | achievable as stated | pass — positions match from 1 |
| 18 Trailing hole and trailing hole past the cap (P6) | drain test, both runtimes | achievable as stated | pass — QuickJS-only trailing-hole warning; at-cap Luau list applies |
| 19 Hole run one warning; cap refusal, at-cap applies, 2^31 length no panic | drain tests, both runtimes | achievable as stated | pass — one run warning; past-cap refused; 2^31 and 2^32-1 lengths refuse without panic |
| 20 Luau device list with a gap still falls back | author-layer test on Luau-drained block | achievable as stated | pass — gapped Luau device list falls back |
| 21 Empty list: no commands, no warning | drain test, both runtimes | achievable as stated | pass — empty block, no warning |
| 22 Visibility-only and bindings-only calls lower to exactly those settings | builder lowering test, both runtimes | achievable as stated | pass — `configure_command_lowers_exactly_the_settings_given_to_the_command_named_first` |
| 23 Settings carrying `command` lower to the first argument | builder lowering test, both runtimes | achievable as stated | pass — same test; first argument wins |
| 24 Unlisted call result configures nothing | builder lowering test, both runtimes | achievable as stated | pass — same test; unlisted result absent |
| 25 TS type tests | `sdk/type-tests/input-block.ts` under `tsc` | achievable as stated | pass — `tsc` clean on `input-block.ts`; the 4 `e10-typed-attacks.ts` errors predate the branch (same on `main`) |
| 26 Committed SDK types match; Luau first param is `CommandId` | `committed_sdk_types_match_current_registry` + assertion on `postretro.d.luau` | achievable as stated | pass — `committed_sdk_types_match_current_registry`, `configure_command_takes_the_closed_command_set_in_both_sdks` |
| 27 Dev mod migrated block resolves to the same layer | author-layer test: dev input block before (map) vs after (list) | achievable as stated | pass — `content/dev/start-script.ts` bundled; layer equals the pre-migration map form |
| M1 Dev mod controls panel rows, Shift tap/hold, left stick press | owner, in-engine | manual | outstanding — owner, in-engine |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | Resolver reads a list; Luau classifier reads gapped tables as lists with holes; list cap in both drains; parity snapshot on non-alphabetical order | integrating executor | — | done: `cargo test -p postretro-scripting-core --lib -- input_block configure_command luau_require luau_prelude` 36 passed |
| 2 | Author layer: last-wins replace-in-place, findings as values, first-copies trace at info | integrating executor | 1 | done: `author_layer_tests` 34 passed (both runtimes drained per scenario); `input::` + `controls_panel` 444 passed |
| 3 | SDK: `configureCommand` in TS and Luau, registry types, templates, regenerated types, type tests | integrating executor | 1 | done: sim `typedef` 62 passed; `tsc` on `sdk/type-tests` clean for `input-block.ts` (4 pre-existing `e10-typed-attacks.ts` errors, also on `main`) |
| 4 | Migrate dev content, docs, tests; context `input.md` touch-ups | integrating executor | 2, 3 | done: dev `input.ts`, `docs/scripting-reference.md`; context edits at landing |
| 5 | Preflight, review panel, fixes | integrating executor | 4 | done: two review rounds (see Review loop); preflight green (see Verification) |

## Review loop

Round 1: five lenses — drain tracer, author-layer tracer, contract verifier and adversarial tester (opus), hygiene and drift (sonnet).
- Fixed 🔴: `configureCommand` was missing from the build-time Luau export list (`light_membership.rs`).
- Fixed 🟡: aliased lists could multiply the per-list cap into gigabytes; each drained field now has a 65,536-value budget, warned once by name.
- Fixed 🟡: the Luau builder raised on non-table settings; it now ignores them and positional items, matching TypeScript's result.
- Fixed 🟢: Luau non-list key warning wording, device-list cap wording, doc drift (override placement, one info line per command, JS `null` holes, editor-only type errors), and code nits (`unreachable!`, numeric finding kinds, side effect in `filter`, helper honesty).
- Left: a losing command with two bindings on one input still warns twice (predates this branch; changing it changes warnings for blocks without overrides). The collision key ignores which party lost (roles swap only through an engine fallback; matches the brief's "same commands").

Round 2: one solo reviewer (tracer and contract lenses) on the fix commits.
- Fixed 🔴: Luau list holes allocated slots without spending the value budget; they are now charged before allocation, as QuickJS charges each slot it reads.
- Fixed 🟡: the budget is tested on `loading` and `loadingTree` naming, and the surviving copy's warning is pinned to read as if listed alone. A round-1 change that named that copy "(entry N)" was reverted for the brief's "warns as usual".
- Fixed 🟢: template doc sync, builder comment, changelog note that the value limit covers the other lenient fields.

## Verification

Final gate on `b6357ff9` (code unchanged since):
- `cargo fmt --check`: pass.
- `cargo clippy --workspace --all-targets -D warnings`, and the engine with `dev-tools`: pass.
- `cargo check --release`: pass (on `17e6595d`; later commits change no `cfg`-gated code).
- `crate-graph --check`, telemetry reducer (25), playback trace reducer (96): pass.
- `tsc` on `sdk/type-tests`: `input-block.ts` clean; 4 errors in `e10-typed-attacks.ts`, also on `main`.
- `cargo test --workspace --no-fail-fast`: 19,686 passed, 2 failed, 175 ignored. Both failures predate the branch:
  - `postretro-cli` `a_read_only_map_is_refused_and_left_as_it_was`: the container runs as root, which writes a mode-0444 file anyway. The branch does not touch `crates/tool`.
  - `postretro-level-compiler` `the_sh_base_prediction_covers_the_measured_peak_on_every_fixture`: fails alone, and fails at the base commit `c4232506`.
