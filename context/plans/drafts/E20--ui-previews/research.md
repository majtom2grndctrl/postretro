# E20--ui-previews research

Read at 7ff19787. Spike run at a9d1396c.

## Spike
A throwaway test bundled the dev mod, ran mod init, registered its trees, theme, fonts and images, and drew UI through `capture_world_less_frame` on llvmpipe (LLVM 20.1.2), in a container with no GPU.

- 29 PNGs in 8.5 s: HUD states, pause over HUD, frontend menus, keyboard, dialogs, loading screens. They looked right; glyphs were absent because the spike skipped `resolve_snapshot_glyphs`.
- Renderer startup took 4.5–5.3 s, mod init 234 ms, images and fonts 214 ms, the first screen about 430 ms and later ones 30–90 ms. Test profile, not the SDK's authoring engine.
- The renderer's UI GPU tests passed on the same driver: 144 passed, 4 ignored. A software driver is no obstacle.
- Setting `player.ammo` drew nothing until `player.weaponResource` was `"ammo"`. The report's hidden causes come from this.
- Mod init fails when a new state slot is missing from `identity.json`. The error names the fix, so an agent building new state meets it with or without previews.

## Fixture form
**Script (chosen).** Imports the UI, so it shows unregistered components and needs no second registry. `tsc` checks state.

**JSON beside runspecs.**
```json
{ "show": ["hud"], "state": { "player.health": 18 } }
```
Matches `--headless` and `--capture`. It names trees by string, so a component must be registered before it can be seen, and a typo surfaces only at run time.

**An option on frame capture.** A scene needs a `.prl` and a camera; most UI work has neither.

## State entries
**`[ref, value]` (chosen).** A mapped tuple type checks each pair on its own. Tested with `tsc` 6.0.3 against copies of `ComputedRef` and `LocalStateHandle`: it refused `[health, "x"]` and `[resource, "zzz"]` and accepted a local cell. A list pulled out into its own `const` loses the pairing, which is why sharing goes through `basedOn`.

**A helper.** Checks equally well, adds a name to learn:
```ts
state: [given(player.health, 18)]
```

**An object keyed by slot name.** Short, but strings where handles exist (`scripting.md` §1).

## Where fixtures live
**`previews/` at the mod root (drafted).** One `tsconfig.json` and short imports. The mod root is what ships, so exclusion is machinery: a skip and a sweep rule in `dist`, and an import rule in the bundler and each Luau `require`. A shipped manifest path into the folder, such as a `uiImages` entry, works in development and is missing from the payload unless something checks it.

**`previews/` at the project root, beside `postretro.toml` (direction review's recommendation).** `dist` copies only the mod tree, so nothing there can be copied into a payload. Luau `require` and `uiImages` already refuse paths outside the mod. The command reads like the others: `--ui-preview previews/hud.ts`, as `--headless runs/spawn.json`.
- Luau fixtures can import the UI: `require` resolves against the mod root, not the requiring file, and `evaluate_luau` in `sky_module.rs` takes the entry and that root separately.
- Still needed: the TypeScript bundler refuses a shipped script that imports a fixture, since it would inline it.
- Costs: a second `tsconfig.json`, longer TypeScript imports, and a second `require` root for Luau fixtures that share modules.

**`hud.preview.ts` beside the UI.** The familiar story-file layout, but the owner wants fixtures apart from UI. A suffix covers no PNG or data file, and both resolvers mishandle a dotted stem: `resolve_with_extensions` replaces `.preview`, and `resolve_require_path` takes it for an extension.

## Exclusion today
`should_exclude` drops `.ts` and `.js` and keeps every `.luau` and image. `is_sweep_forbidden` checks the result. TypeScript inlines imports, so a fixture imported by a shipped script would ship inside the bundle whatever the copy filter does; only the import rule stops that. Level scripts are embedded in the `.prl`, outside `dist`'s view.

## Second evaluation
- `defineStore`, `defineTheme`, `defineReaction`, `defineUiTree` and `getGameState` have no engine effect, so importing `hud.ts` a second time is safe. Level scripts already import modules that call `defineStore`.
- `createLocalState` numbers its scopes per context, in evaluation order. A tree from mod init and one from a fixture can share an id for different cells. The surface avoids mixing them: mod trees come by handle, and only engine trees by name.
- `LocalStateHandle.get()` carries no scope; `.set()` does, in its reaction's arguments.
- A state reference is `{ slot, kind }`. A list row is indexed directly: `session.players[0].name`.
- TypeScript module ids gate nothing: bare imports are stripped and every SDK name is a prelude global. Keeping `defineUiPreview` out of start scripts means leaving it out of their prelude. In Luau, the virtual module is registered only for fixtures.
- Fixture evaluation compiles TypeScript, which is debug-only in the engine today. The SDK's authoring engine is a debug build.

## Report sources

| Needed | Exists | Missing |
|---|---|---|
| Bounds | layout tree, private | export with kind and id |
| Drawn text | `NodeContext::Text`, private | export; masked text shows its mask |
| Hidden cause | `VisibilityState` holds source, operator, expected value | actual value; outermost ancestor; `hideBelow` cause |
| Slots read | bind and predicate visitor in `validate_widget_sources` | a collector |
| Slot schema | `SlotTable::get` | — |
| Focus | `FocusRectList`; movement rules in `UiFocusEngine` | a dry run of each direction |
| Button targets | reaction descriptors in the data registry; reserved `ui.*` actions | a walk through sequences and chains |
| Token and image faults | log lines | structured checks |
| Off screen, clipped | bounds and clip rects | the comparison |

## Neighbouring commitments
- `ui.md` §4.2 fixes the accessibility snapshot's vocabulary; `ready/E23--accessibility` U4 builds it. Whichever lands first owns the walk.
- Epic 20's scripted-run player view reverses UI's exclusion from captures. It composes a live session's UI and shares this brief's drawing path, not its state.
- Earlier capture briefs left UI out for scope, not on principle.
