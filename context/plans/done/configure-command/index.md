# configure-command

Brief · compact · reads: `context/lib/input.md` §2, `context/lib/scripting.md` §1, `context/lib/player_options.md` §6 · read at 1988677ee

## Problem
The owner asked for an SDK call that configures one engine command: its default bindings for both device classes, and its label, category, order and visibility in the controls panel. Today a mod writes these as `input.commands`, a map keyed by command ID inside the `defineMod` config. Luau types those keys as plain strings, so a misspelled ID surfaces only at load. Luau tables keep no key order, so in Luau the conflict loser and the tie order of controls-panel rows follow command ID rather than authored order. Per-file maps can be spread into the manifest, but in TypeScript a repeated key then silently replaces the earlier one, and Luau has no spread, so merging needs hand-written code. When this is done, a mod calls `configureCommand` once per command, from any file. `input.commands` is a list of the results, and both runtimes keep authored order. Both SDK type files type the command argument as the closed command set.

## Decisions
- **`configureCommand(command, settings)`, a pure builder.** It returns one command entry and has no side effects, like `sentiment` (`sdk/lib/data_script.ts`). "Configure" says the command already exists and covers entries that set no bindings, which are most of `devInput` (`content/dev/scripts/input.ts`). `defineCommand` stays free for the reserved `<mod_id>.<name>` mod-defined commands (`input.md` §2). It returns a plain entry, not a `define*` handle (`scripting.md` §1 Handles over strings): the ID is a closed engine string typed by the command-ID union, and nothing refers back to the entry.
- **`input.commands` is a list of entries; the map form is retired.** Settings for one command can sit beside their content, and Luau gains authored order. A map form is refused as a non-list, with no alias (pre-stable: break, don't bridge). A raw entry object of the same type is valid without the builder, as a raw sentiment row is.
- **Each entry names its command in a `command` field typed by the command-ID union,** matching `Glyph({ command })`. The positional argument wins over a `command` key in `settings` in both runtimes, and the TS type also forbids the key.
- **Manifest order is list order in both runtimes.** It decides which of two conflicting author defaults is unbound (`resolve_collisions`, `binding_table.rs`) and breaks controls-panel ties on equal `order`. This replaces E23's by-ID Luau rule (`plans/done/E23--gamepad-input/plan.md`).
- **Degradation follows the block's existing rule: warn, degrade per entry, never reject the manifest** (`input.md` §2 Author validation). A non-list `commands`, including the retired map, warns and applies no author commands. An entry that isn't an object, or has a missing or non-string `command`, warns naming its list position and is skipped; its neighbours apply. A hole in the list is skipped the same way in both runtimes, and each run of consecutive holes warns once naming its range. Luau cannot see a trailing `nil`, so a trailing hole warns in JS only. A list past a fixed maximum length or index is refused as a non-list.
- **A command listed twice: the last entry wins, logged at info level, not warned.** Appending an entry to a shared list is a deliberate override; the info line is its trail. The result equals listing only the last copy, at the first copy's position, as a key reassigned in a spread JS object keeps its place. Overrides stay traceable to the base they replace: each replaced copy's per-entry findings, and the findings of the cross-entry checks run once more on the layer the first copies form, log at info level, naming the copy as replaced. A base finding is already warned when the final layer has one of the same kind on the same commands, device class and input, and it is not repeated. Every other base finding logs at info, naming a replaced copy where one is a party, a hold's owner included. The surviving copy's findings warn as usual. This diverges from `defineFluid` and `defineGhostStyle`, which keep the first repeated name. Those names are referenced from maps, so a repeat there is more likely a mistake.
- **`input.glyphs` stays an object.** Glyph art is per device family, not per command, so a builder would add a call that checks nothing new.
- **Load-time lowering, shared resolver.** Shape rules stay in the runtime-agnostic `resolve_commands`. The classifiers change only for lists: Luau reads a gapped integer-keyed table as a list with holes, and both runtimes enforce the list cap.
- **Non-goals.** Mod-defined commands. Layering, relevance, activators and the controls panel itself are unchanged. A Luau type-check harness is out of scope: none exists (`research.md`), and the Luau gain is the typed signature an author's editor reads. `E16--persistent-firing-modes`, a draft that uses the map form, converts when it lands. Priority fields in the settings: `input-contextual-priority` adds them after this lands. Per-player or per-class input configuration: the block is mod-wide and resolved at mod init.

### Scripting surface
```ts
// weapons/attack-modes.ts — beside the content that needs it
import { configureCommand } from "postretro";
export const altFireHidden = configureCommand("alt_fire", { show: false });

// input.ts
import { configureCommand } from "postretro";
export const dash = configureCommand("dash", {
  label: "Dash", category: "MOVEMENT", order: 31,
  keyboardMouse: [{ input: "ShiftLeft", activator: "tap", threshold: 0.2 }],
  gamepad: [{ input: "left_stick_press", activator: "tap", threshold: 0.2 }],
});
export const jump = configureCommand("jump", { label: "Jump", category: "MOVEMENT", order: 20 });

// start-script.ts
import { defineMod } from "postretro";
import { dash, jump } from "./input";
import { altFireHidden } from "./weapons/attack-modes";
export default defineMod({
  name: "Neon", id: "acme.neon", version: "1.0.0",
  input: {
    commands: [jump, dash, altFireHidden],
    glyphs: { keyboardMouse: "ui/glyphs/kbm", xbox: "ui/glyphs/xbox",
              playstation: "ui/glyphs/ps", nintendo: "ui/glyphs/nx" },
  },
});
```
```lua
local Postretro = require("postretro")
local altFireHidden = Postretro.configureCommand("alt_fire", { show = false })
local dash = Postretro.configureCommand("dash", {
  label = "Dash", category = "MOVEMENT", order = 31,
  keyboardMouse = { { input = "ShiftLeft", activator = "tap", threshold = 0.2 } },
  gamepad = { { input = "left_stick_press", activator = "tap", threshold = 0.2 } },
})
local jump = Postretro.configureCommand("jump", { label = "Jump", category = "MOVEMENT", order = 20 })

return Postretro.defineMod({
  name = "Neon", id = "acme.neon", version = "1.0.0",
  input = {
    commands = { jump, dash, altFireHidden },
    glyphs = { keyboardMouse = "ui/glyphs/kbm", xbox = "ui/glyphs/xbox",
               playstation = "ui/glyphs/ps", nintendo = "ui/glyphs/nx" },
  },
})
```

## Acceptance
### Automated
- [ ] The Scripting surface example, in TS and Luau, lowers to the same input block in both runtimes. Entries keep authored order where it differs from ID order (`jump` before `dash`), so a by-ID sort fails the row.
- [ ] Two conflicting valid author defaults: the later list entry is unbound in both runtimes. The pair is ordered so ID order would pick the other.
- [ ] Two controls-panel rows with equal `order` and category list in list order in both runtimes. The pair is ordered so ID order would list them the other way.
- [ ] A command listed twice: the later entry's settings apply, and settings only the earlier entry carried don't survive: its visibility, and its bindings on a device class the later entry leaves unset, which keeps the engine default there. With both entries valid, one info-level line names the command and no warning is logged. Both runtimes.
- [ ] A `dash` entry with an invalid keyboard binding, then a valid `dash` override: the override's bindings apply on both device classes. The earlier copy's problem logs at info level, naming it as replaced, and no warning is logged. Both runtimes.
- [ ] A replaced copy with a non-number `order` and an out-of-range `threshold`: both log at info level, naming it as replaced, and nothing warns. Both runtimes.
- [ ] A conflict in the layer the first copies form that the final layer lacks logs at info level, naming the replaced copy, and unbinds nothing. A conflict of the surviving copy warns and unbinds as usual (`research.md` P2). Both runtimes.
- [ ] A conflict only an override creates is not reported as a trace (`research.md` P4), and two base copies that never conflicted, both overridden onto the input one of them left, log no conflict at any level (P7); the overrides' own info lines still log. A conflict between two base copies that are both overridden apart logs at info (P5). No info line for a replaced copy says a binding is unbound or that the engine default applies. Both runtimes.
- [ ] A finding both layers share, such as a conflict between two commands never overridden, warns once with no info line. A command listed once with an out-of-range `threshold` warns once, and no line reports a repeat. A replaced copy whose hold would make another command's tap fail changes no binding and logs at info, naming the replaced copy. Both runtimes.
- [ ] `dash`, `crouch` and `jump` all on `KeyC`, then a `dash` override on `ShiftLeft`: the `jump`–`crouch` conflict warns, and the base conflicts with `dash` log at info, naming the replaced copy. A base finding with no replaced copy as a party, such as a fallback that then collides, logs at info too. Both runtimes.
- [ ] An override that leaves a device class unset, where that class's engine default collides with another command: the bindings and the warnings match listing only the override; the earlier copy's findings may log at info. Both runtimes.
- [ ] A command listed three times, with another command between the first two copies: the last copy's settings apply at the first copy's list position (`research.md` P1). Both runtimes.
- [ ] In a list of `dash`, a third command whose ID sorts before `dash`, then a `dash` override, where the override conflicts with the third command: the third command is unbound, and the override stays bound. On a controls-panel tie, `dash` lists before the third command. Both runtimes.
- [ ] The retired map form warns once and applies no author commands. Its commands keep engine defaults. Both runtimes.
- [ ] An entry that is not an object, such as a bare command ID string, or that has no command or a non-string command, warns once naming its list position and is skipped, while a valid entry beside it applies. Both runtimes.
- [ ] A hole between two valid entries, a JS `undefined` or a Luau `nil`, warns once naming its position and is skipped. Both neighbours apply in authored order, and the two runtimes log the same text.
- [ ] A list that opens with a hole names the same positions in both runtimes (`research.md` P3).
- [ ] A trailing hole: JS `[jump, undefined]` warns once naming position 2, Luau `{ jump, nil }` logs nothing, and `jump` applies in both. A JS list at the maximum plus one trailing `undefined` is refused, while its Luau mirror applies (`research.md` P6).
- [ ] A run of many consecutive holes logs one warning naming its range. A list past the maximum length or index warns once and applies no author commands, without allocating to that size. A list exactly at the maximum applies, and one entry more is refused. A JS array whose length is 2^31 or more is refused the same way, without a panic. Both runtimes.
- [ ] Regression guard: a Luau device binding list with a gap still falls back to the engine default on that device class, as before.
- [ ] An empty list applies no author commands and warns nothing: a JS `[]` and a Luau `{}`.
- [ ] A visibility-only call and a bindings-only call each lower to an entry carrying exactly those settings.
- [ ] A settings value that carries its own command key, a Luau table or a JS object passed past the type checker, lowers to the command named by the first argument.
- [ ] A call whose result is never listed configures nothing: the command keeps its engine defaults, label and position. Both runtimes.
- [ ] TS type tests: a valid command ID and a raw entry object are accepted. A mod-defined ID, a misspelled ID, the map form, and a command key inside the settings are rejected.
- [ ] The committed SDK type files match the regenerated output, and the Luau builder's first parameter is the command-ID union.
- [ ] Regression guard: the dev mod's migrated input block resolves to the same layer it did before migration: labels, categories, order, visibility and bindings per command.
### Manual
- [ ] Launch the dev mod: the controls panel shows the same rows, labels and order as before. Shift taps to dash and holds to sprint, and so does left stick press.

## Path
- Seams: `resolve_commands` in `data_descriptors/input_block.rs` (`into_items`, read `command`, path text by position); `authored_table_lua` in `lua/input_block.rs` (gapped integer keys become a list with holes, and the drain's sorted-by-key doc comment goes stale); the loading-screen and `saves` drains reuse these classifiers (`research.md` §Shape); `author_layer_from_block` (the keep-first guard and its map comment); `register_type("ModInputCommands")` in `sim/.../primitives/manifest.rs`; the hand-written builder templates `sdk_lib.d.ts`, `sdk_lib.luau` and `virtual_module.luau`; the builders in `sdk/lib/data_script.ts` and `.luau`, beside `sentiment`.
- Rival shape: a plain typed list of `{ command, …settings }` entries with no builder. It loses in Luau: a table literal in another file goes unchecked unless the author annotates it, while the call types its argument. The owner also asked for a one-command call.
- Duplicate seam: `author_layer_from_block` builds the layer from the surviving copies, each in its first copy's `manifest_order` slot. The trace builds the first-copies layer, the layer today's keep-first guard yields, as a separate value without re-logging per-entry findings, and runs the post-loop passes (tap-past-hold, guard, collisions) on it. Findings come back as values (`research.md` §Ordering consumers), and only those the final layer lacks log at info. Replaced copies' per-entry findings route to info too, including the shape warnings `resolve_commands` logs and the threshold clamp `validate_binding` logs itself. Collapsing silently in the resolver would lose the trace.
- List cap: the JS drain sizes its list from `array.len()` and the Luau one from the largest integer key, so the cap is checked before any allocation. `Array::len` panics past an int32 length (`research.md` §Shape), so the JS check reads `length` another way. The Luau drain classifies each value inside its `pairs` loop, so the check goes in that loop. Holes stay `Absent` items; the resolver merges a run into one warning. The cap lives beside `MAX_INPUT_CONTAINER_DEPTH`.
- First slice: the resolver reads a list, then the parity snapshot (`staged_manifest_input_block_snapshot_matches_in_both_runtimes`) on a non-alphabetical order. That proves the ordering claim before any SDK work.
- Migration inventory: `research.md` §Consumers.

## Boundary inventory
| Name | Rust | JS / TS | Luau |
|---|---|---|---|
| Builder | n/a | `configureCommand` | `Postretro.configureCommand` |
| Entry's command field | `ModInputCommand::id` | `command` | `command` |
| Entry list | `ModInputBlock::commands` | `input.commands` (array) | `input.commands` (sequence) |

Both runtimes ship.

## Open questions
- How a warning names a list position, such as an ordinal ("entry 2") or a 0-based index — **delegated**: one form, so both runtimes log the same text for the same authored list.
- Info lines for three or more copies: one per repeat, or one per command with a count — **delegated**.
- The list cap's value — **delegated**: far above any authored list, low enough that a list at the cap is cheap to classify.
