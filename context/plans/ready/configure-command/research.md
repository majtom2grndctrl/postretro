# configure-command — research

Read at 1988677ee, 2026-12-08.

## Name
- The owner asked for a name that makes clear no command is being invented. Candidates were `registerCommand(s)`, `bindCommand` and `configureCommand`.
- `devInput` (`content/dev/scripts/input.ts`) sets bindings on `sprint` and `dash` only. Every other entry carries only label, category and order. The docs example (`docs/scripting-reference.md` §Input commands and the `input` block) has `alt_fire: { show: false }`. `bindCommand` misreads on every entry that binds nothing. The owner chose `configureCommand`.
- No SDK builder is named `register*`. `define*` creates a declaration, so `defineCommand` stays reserved for mod-defined commands.

## Shape
- Map vs list: no done plan argued for the map. E23 (`plans/done/E23--gamepad-input/index.md` §Scripting surface) only shows it in an example. E23 `plan.md` §Plan-time clarifications made Luau order by command ID because tables keep no key order.
- In Luau the map is typed `{ [string]: ModInputCommand }`, though Luau also has a `CommandId` union (used by `GlyphProps.command`). A `configureCommand(command: CommandId, …)` signature puts the union on the argument.
- The drains already classify generically. `authored_value_js` and `authored_value_lua` turn a dense sequence into `AuthoredValue::Array` in index order. The nesting is `input` → `commands` (list) → entry → device list → binding, the same depth as the map, so `MAX_INPUT_CONTAINER_DEPTH` (4) still fits.
- `resolve_commands` already returns `Vec<ModInputCommand>`, so the runtime model was always a list.
- The doc comment on `drain_input_block_lua` says commands come out sorted by key. That goes stale once commands are a list, and so does the `AuthoredValue::Other` comment ("sparse Luau table").
- The Luau classifier is shared with `uiImages`, `loading.tree`, the map catalog's `loadingTree` and `saves` (through `authored_field_lua`). Reading a gapped table as a list with holes changes no block's outcome. Two Luau warnings change to the text JS already logs: a gapped `loading.tree` warns that it must hold only tree names, and a gapped device list falls back through the engine's empty-input diagnosis. The drain test that pins the old Luau text for a sparse device list changes with it.
- Allocation: the JS drain iterates `0..array.len()` and the Luau drain collects every present key, so a huge length or index needs the cap before either allocates. Today a JS length of 2^31 or more panics in rquickjs `Array::len` (it asserts an int32), on every block that goes through `authored_value_js`.
- The cap sits in the shared classifier, so a `uiImages`, `loading.tree`, `loadingTree` or `saves` list past it is refused as a non-list too.
- `defineMod` passes `input` through unchanged in both SDKs: the TS one spreads the config, and the Luau one returns it unchanged when no handle lists are present.

## Duplicates
- Today `author_layer_from_block` warns "appears more than once; keeping the first" and skips the repeat. Its comment says a map can't repeat a key. A list makes the guard reachable.
- Precedent: `defineFluid` and `defineGhostStyle` drop a repeated name with a warning, and the first declaration stands.
- Keep-first costs the append override (`[...base, configureCommand("dash", …)]`): you'd have to filter the base list instead (`/validate-plan`, 2026-12-08). The owner chose last-wins, logged at info: an override is a design decision, and the log is its paper trail.
- The owner's reason for tracing replaced copies: a mod may declare a base configuration that a later layer (their example: a player class) overrides, and a bug in the base must stay traceable after the override hides it.
- Replace-in-place matches the map form's spread behavior. A JS object keeps a reassigned key in its original position, so a TS mod that spread a base map and replaced one key gets the same conflict loser and tie order after migration.

## Ordering consumers
- `resolve_collisions` (`binding_table.rs`) unbinds the later of two conflicting author entries in manifest order; `report_collisions` (`author_layer.rs`) only logs it.
- Cross-entry checks (tap-past-hold, the menu guard, collisions) run after the per-entry loop in `author_layer_from_block`, on the final layer only. The owner's trace ruling runs them once more on the first-copies layer, logging at info. Checking each replaced copy against the final layer instead would report conflicts only an override created (P4) and miss base conflicts that overrides moved apart (P5). `diagnose_tap_past_hold` and `diagnose_guard` mutate the layer and can strip another command's binding; only `report_collisions` is read-only. All three log at warn as they go, and each finding is a format string built where it is logged, so no finding has an identity to compare yet.
- In the controls panel, rows with equal `order` sort by block order (`docs/scripting-reference.md`, per-command fields).
- Rows with no authored `order` all tie, so list order alone sets their sequence, and a listed command sorts ahead of an unlisted one. A category sits where its first row does, so a tie can also move a category (`controls_panel.rs`, row sort).

## Ordering pins
| id | scenario | ordering | expected outcome |
|---|---|---|---|
| P1 | `dash` (hidden, keyboard bound), `crouch`, `dash` (gamepad bound), `dash` (label only) | each repeat replaces in place, so the chain keeps the first copy's slot | `dash` sits before `crouch` with only the label; visibility follows derivation and both device classes keep engine defaults |
| P2 | `dash` copy binding `KeyC`, `crouch` on `KeyC`, then a `dash` override on `ShiftLeft` | the first-copies layer is checked once, after the final layer | the `KeyC` conflict logs at info, naming the replaced copy; `crouch` stays bound on `KeyC`; no warning |
| P3 | JS `[undefined, 5, jump]`, Luau `{ nil, 5, jump }` (Luau `[2] = 5, [3] = jump`) | holes count from the first position, not the smallest present key | both runtimes name position 1 as a hole and position 2 as a non-object entry; `jump` applies |
| P4 | `dash` on `KeyC`, `crouch` on `KeyX`, then a `crouch` override on `KeyC` | the first-copies layer has no conflict; the final layer does | the final layer warns and unbinds as usual; no info trace |
| P5 | `dash` and `crouch` both on `KeyC`, then overrides moving `dash` to `ShiftLeft` and `crouch` to `KeyX` | the conflict exists only in the first-copies layer | the `KeyC` conflict logs at info, naming the replaced copies; nothing warns |
| P7 | `dash` on `KeyC`, `crouch` on `KeyX`, then overrides moving `dash` to `ShiftLeft` and `crouch` to `KeyC` | neither layer has a conflict; checking the replaced `dash` against the final layer would find one | no `KeyC` conflict logs at any level |
| P6 | JS `[jump, undefined]`, Luau `{ jump, nil }`; and a list one trailing hole past the cap | JS `length` counts a trailing hole; Luau's largest key does not | JS warns on position 2, Luau logs nothing; at the cap, the JS list is refused and its Luau mirror applies (owner accepted the difference) |

## Type checking
- `luau-analyze` is wired into nothing (`plans/done/E10--enemy-stances-and-telegraphs/plan.md`). The Luau gain is the typed signature in `postretro.d.luau`, which an author's editor reads.
- `tsc` isn't wired into xtask or CI either. `sdk/type-tests/` is run by hand. The drift test `committed_sdk_types_match_current_registry` guards the generated files.

## Consumers
Every site that uses the map form, found with `git grep` at the read commit:
- Content: `content/dev/scripts/input.ts`. No Luau content uses the `input` block.
- Docs: in `docs/scripting-reference.md`, the `assist` one-liner (`input: { commands: { assist`) and, in §Input commands and the `input` block, the TS and Luau examples, the key-typing sentence and the per-command ordering sentence. `docs/` must stay runnable from a bundle, so no `content/dev` path appears there.
- Types: `register_type("ModInputCommands")` in `crates/sim/src/scripting/primitives/manifest.rs`; `sdk/types/postretro.d.ts` and `.d.luau`; the expected fixtures `crates/sim/src/scripting/typedef/tests/fixtures/expected.d.ts` and `.d.luau`.
- Tests: `sdk/type-tests/input-block.ts`; `crates/scripting-core/src/data_descriptors/tests/input_block.rs`; the input-block tests in `crates/scripting-core/src/staged_manifest.rs` and `crates/scripting-core/src/runtime/mod_init_exec.rs`; `crates/postretro/src/input/author_layer_tests.rs`.
- Context: `context/lib/input.md` §2, the Author validation sentence on Luau order. `context/lib/player_options.md` §6 describes layering, not the block's shape. `context/lib/ui.md` §Glyphs is unchanged.
- Drafts (not converted here, a non-goal): `E16--persistent-firing-modes/index.md` (Scripting surface) uses the map form and converts when it lands; its `research.md` still names the call `bindCommand()`. `input-contextual-priority` is written against this brief: it adds `priority` and `priorityWhen` to the settings, ties on list order, and needs `priorityWhen.condition` lowered to a slot name to stay inside `MAX_INPUT_CONTAINER_DEPTH`.
