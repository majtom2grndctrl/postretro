# E20--ui-previews research

Read at 161ca947. Spike run at a9d1396c.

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
**The project root, outside the mod (chosen).** `dist` copies only the mod tree, so exclusion needs no rule. `uiImages` and Luau `require` already refuse paths outside the mod. The command reads like the others: `--ui-preview previews/hud/status.ts`, as `--headless runs/spawn.json`.
- Luau fixtures can import the UI: `require` resolves against the mod root, not the requiring file, and `evaluate_luau` in `sky_module.rs` takes the entry and that root separately.
- Costs: a second `tsconfig.json`, longer TypeScript imports, and a new `require` root for Luau fixtures that share modules.

**`previews/` at the mod root.** One `tsconfig.json` and short imports. The mod root is what ships, so it needs a skip and a sweep rule in `dist`, and an import rule in each Luau `require`. A `uiImages` path into the folder works in development and is missing from the payload.

**`hud.preview.ts` beside the UI.** The familiar story-file layout, but the owner wants fixtures apart from UI. Its strength is that a missing fixture is visible; the index's coverage list answers that here. A suffix covers no PNG or data file, and both resolvers mishandle a dotted stem: `resolve_with_extensions` replaces `.preview`, and `resolve_require_path` takes it for an extension.

## Dozens of fixtures
The owner expects one game to have dozens of UIs. By the spike's figures, 100 previews cost about 5 s of startup and under 10 s of drawing. What does not scale is the first sketch's shape: one flat folder, one report holding every element of every screen, and one bad file stopping the run. Hence subfolders, a report per image, an index, errors per file, and coverage.

Luau `require` runs a module again on each call. A shared setup and a fixture that both load `scripts/loot-tabs` would hold two copies, with different local-cell scopes, and a cell set through one would not reach the other's tree. TypeScript bundles each module once. Hence one load per fixture file in both.

## Exclusion today
`dist` copies the mod tree through `should_exclude`, which drops `.ts` and `.js` and keeps every `.luau` and image. TypeScript inlines imports, so a fixture imported by a shipped script would ship inside the bundle wherever it lives; only the bundler rule stops that. Level scripts are embedded in the `.prl`, outside `dist`'s view, so the rule sits in the bundler and not in `dist`.

## Where play and the defaults differ
- `publish_save_rows` marks each save slot the mod declares as present, with no session. The declared default is false. Following play would need a rule for one list, and its occupied rows come from the machine's saves.
- `build_ui_read_snapshot` drops every always-on tree while the frontend menu, the mod's or the engine's, is up. Always-on trees sort by scope tier, then name.
- Play lays out presentation templates in `PresentationTemplateLayout`, apart from `UiTree`, and draws them first.

## Second evaluation
- `defineStore`, `defineTheme`, `defineReaction`, `defineUiTree` and `getGameState` have no engine effect, so importing `hud.ts` a second time is safe. Level scripts already import modules that call `defineStore`.
- `createLocalState` numbers its scopes per context, in evaluation order. A tree from mod init and one from a fixture can share an id for different cells. The surface avoids mixing them: mod trees come by handle, and only engine trees by name.
- `LocalStateHandle.get()` carries no scope; `.set()` does, in its reaction's arguments.
- A state reference is `{ slot, kind }`. A list row is indexed directly: `session.players[0].name`.
- TypeScript module ids gate nothing: bare imports are stripped and every SDK name is a prelude global. Keeping `defineUiPreview` out of start scripts means leaving it out of their prelude. In Luau, the virtual module is registered only for fixtures.
- TypeScript declares every SDK module in one ambient `postretro.d.ts`, and importing any of them resolves them all. Tested with `tsc` 6.0.3: `postretro/preview` declared there resolves in a game script with no mapping; declared in its own file it does not. `script_types.rs` copies a fixed list of declaration files.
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

## Pins

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A preview shows a loading tree | Mod init holds back images that only loading screens name; play loads them with the screen | The preview loads them before it draws, so its picture and report match play |
| P2 | A preview boots on a machine that has played the game, or never has | Play's boot reads saved options, saves and OS accessibility preferences, and writes a settings file, a device id and a first save where none exist | A preview takes only mod init from that boot. It reads none of these and writes none |
| P3 | A release engine is built with `capture` | Script evaluation and its TypeScript bundling compile only in debug builds, whatever `capture` says | It refuses `--ui-preview` as any other release engine does |
| P4 | A fixture shows or sets `occupancy.tag(…)` for a tag only a level names | Its slots are created when that level installs, and a preview loads none | The slot is known: unset it reads its default, 0, and a fixture may set it |
| P5 | A preview shows a presentation template over a backdrop image | Play paints templates before the first tree, so a backdrop made as a bottom tree covers them | The backdrop sits beneath templates as well as trees |
| P6 | A fixture shows a tree or template the mod registers | Mod init and the fixture each evaluate their own copy, and local-cell scope ids can differ between them | Registered means the mod registers the same tree name or template id; an engine fallback of that name does not count. Coverage, problem or note, and always-on order use that, never content equality |

## Neighbouring commitments
- `ui.md` §4.2 fixes the accessibility snapshot's vocabulary; `ready/E23--accessibility` U4 builds it. Whichever lands first owns the walk.
- Epic 20's scripted-run player view reverses UI's exclusion from captures. It composes a live session's UI and shares this brief's drawing path, not its state.
- Earlier capture briefs left UI out for scope, not on principle.
