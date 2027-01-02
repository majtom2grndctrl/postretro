# E20--ui-previews

Brief · compact · Epic 20 · reads: `context/lib/ui.md` §1–§5 · `context/lib/scripting.md` §1, §2 · `context/lib/development_guide.md` §6.4 · `context/lib/build_pipeline.md` §Distribution packaging, §Shipped scripts, §SDK bundle · `context/lib/rendering_pipeline.md` §7.8 · research: `research.md` · read at 161ca947

## Problem
The owner asks for a way for agents to see the UI they are building. Today nothing shows it to them. Headless runs draw no UI, and frame capture and scripted-run captures leave it out. Most UI also depends on state that exists only in play, so an agent cannot reach the screen it is changing: the dev ammo readout's counts stay hidden until `player.weaponResource` is `"ammo"`, and nothing says so. When this is done, an author writes fixtures for a UI: the trees to show and the state to show them in. One command draws one fixture, or a game's dozens, to PNGs with no window, level or play session. A report beside each says where every element landed, what is hidden and why, and which state the UI reads. Fixtures never reach a player.

## Decisions
- **Fixtures are script.** They import the UI, so they can show a component no mod manifest registers, and the type checker sees their state names and values. Rival: `research.md` §Fixture form.
- **Fixtures live at the project root, outside the mod.** `dist` copies the mod, so a fixture and its backdrops cannot reach a payload, and no `dist` rule is owed. `previews/`, with subfolders that mirror the mod's scripts, is the documented layout; the engine reserves no name. A fixture inside a mod folder is an error in both languages, because `dist` ships Luau scripts and images from there. Rivals: `research.md` §Where fixtures live.
- **The dependency runs one way.** The TypeScript bundler refuses `postretro/preview` in any module a start, level or sky script reaches, naming the file, since it would otherwise inline the fixture. Luau `require` already refuses paths outside the mod. A data file with no preview in it is ordinary code: a TypeScript game script may import it from `previews/`, and it then ships.
- **Fixtures share setups.** `basedOn` takes a preview from any file, and a preview kept only as a parent may omit `show`. A Luau fixture reaches other project files through `require("@project/…")`, which exists only in fixtures; every other path still resolves from the mod root. A module loads once per fixture file, in both languages, so a tree and a cell handle that reach a fixture by two routes stay the same objects.
- **Player engines cannot evaluate a fixture.** The mode builds behind `capture`, in the SDK's authoring engine only (`development_guide.md` §6.4). `defineUiPreview` exists only while a fixture is evaluated, in its own module, `postretro/preview`. Its TypeScript declarations ship as their own file, which only the fixtures' `tsconfig.json` maps, so an editor flags it in a game script. Luau cannot map per folder, so there the mistake shows only when the script runs.
- **The mod initializes as it does in play, then the fixture is evaluated alone.** Mod init runs once per command and supplies theme, fonts, images, stores and reactions. Each fixture file runs in its own fresh script context with no engine primitives, as the sky module does, with the clock and random numbers pinned. No level loads.
- **Synthetic state enters what the UI reads, never the store.** Readonly engine slots can therefore be set, and nothing is saved, replicated or able to fire a reaction. `ui.md`'s rule that UI never writes state holds.
- **A value the game could never hold is an error.** An unknown slot, a wrong type, an undeclared enum value or a number outside its range is refused before its fixture file draws. Play clamps an out-of-range write; a preview refuses it, because a clamped fixture shows a state its author did not ask for.
- **Unset state takes its declared default.** A slot the fixture leaves alone keeps its store default, or has no value. Player options, controls and accessibility preferences take theirs too, so a picture never depends on what the machine has saved or the OS asks for. Slots play fills with no session, such as save rows, are the fixture's to set.
- **`show` names what is on screen, and the game's own rules compose it.** Nothing is added that the fixture does not list. Pushed trees and bare widgets stack in `show` order. Always-on trees draw beneath them in the game's own order, with one the mod does not register above the rest, as a level's own tree draws. They hide while the frontend menu, the mod's or the engine's, is shown. Presentation templates draw beneath every tree. `hideBelow` hides, and a background fills the window. Each kind draws through the build and passes play uses for it, so a preview cannot drift from the game.
- **`show` takes handles.** A registered or unregistered tree, a bare widget (drawn centred) or a presentation template (its root, centred, without its rise and fade). `facts` supplies a template's facts. A string names an engine tree, which has no handle; a string naming a mod tree is an error that says to import the handle.
- **Animations draw settled by default.** The picture shows entry tweens at their targets, and pulses and flashes at full strength, so timing never hides an element. `atMs` draws that many milliseconds after the trees appear instead, with each where it is at that moment. Each image starts from fresh display state.
- **Each image has a report that explains it.** The JSON file sits beside the PNG under the same name, so an agent opens only the screens it is working on. Its vocabulary for names, roles, states and bounds is the planned accessibility snapshot's (`ui.md` §4.2), so `E23--accessibility` can adopt the same walk. It covers:
  - every element's kind, id, bounds and drawn text;
  - every hidden element's cause: the outermost failing condition with its expected and actual value, or the tree that hides it;
  - every slot, cell and fact read, with its type, allowed values, current value and whether the fixture set it;
  - where focus starts, where each direction leads, and what each button fires, including the trees it may open;
  - problems: unknown theme tokens, missing images, a registered tree naming a reaction the mod does not register, reads with no value, state the preview itself sets that nothing shown reads, and elements clipped or off screen;
  - notes: the same reaction fault in anything else shown, since a level script may define it; each tree or template a fixture shows by handle that the mod does not register, since players may never see it; and each pulse or flash that fades an element out, with whether it comes back.
- **Stdout is an index.** One JSON document lists each fixture file, its previews, their image and report paths, their problems and every error. It carries no element data, so it stays readable at dozens of fixtures.
- **A folder draws every fixture under it.** A fixture file is one whose default export is a list. An entry `defineUiPreview` did not make is an error naming both fixes, wrapping it or giving shared data a named export (a named field in Luau), because skipping the file would hide a screen its author believes was drawn. A folder run skips any other script and names it in the index; naming such a file directly is an error, and so is a folder run that finds no fixture.
- **A folder run reports coverage.** The index lists the trees and presentation templates the mod registers that no fixture in the run shows. Trees only a level script registers are out of its sight, and the docs page says so.
- **Problems never fail a run; errors do, one file at a time.** A UI mid-build has problems, and the picture is still wanted. A file with an error draws nothing, the other files still draw, and the run exits non-zero listing every error.
- **No stale pictures.** After a run, every image and report for the fixtures or tree it covers is from that run. Earlier ones go even when the mod or the graphics adapter fails to start, and a folder run also removes those of fixtures since renamed or deleted. Nothing else is removed, and never a file no preview run wrote. `--ui-preview-out` naming a folder inside a mod is an error, because `dist` would ship the pictures.
- **Quick looks need no fixture.** `--ui-preview` also takes a registered tree's name, and `--ui-state` sets its slots on the command line. With a fixture, `--ui-state` is an error: the picture would show state its fixture does not hold.
- **Fixtures ship with agent-facing docs.** `docs/` gains a UI preview page, and the project `AGENTS.md` template points at it. The bundle's starter project gains `previews/` with its `tsconfig.json` and one example. The checkout carries fixtures for the dev mod's HUD and menus, which are also this brief's tests.
- **Non-goals.**
  - UI over a live or scripted run: Epic 20's scripted-run player view owns it. A backdrop PNG from frame capture serves until then.
  - Clicking through menus, or state that changes over time. The report names where a button leads; the author adds that tree to `show`.
  - Setting state in a running game: the live channel is read-only (`networking.md`).
  - A browsable gallery page. The images and index are files; one could be built on them later.
  - Image comparison against a stored baseline. The owner judges visuals by eye.
  - Watch mode: an agent reruns the command after an edit.

### Scripting surface
```ts
// previews/shared/party.ts: a setup to build on. No default export, so a folder run skips it.
import { getGameState } from "postretro";
import { defineUiPreview } from "postretro/preview";

const { session } = getGameState();

export const partyOfTwo = defineUiPreview({
  state: [
    [session.players[0].present, true],
    [session.players[0].name, "Ana"],
    [session.players[0].status, "inPlay"],
    [session.players[1].present, true],
    [session.players[1].name, "Bo"],
    [session.players[1].status, "down"],
  ],
});
```
```ts
// previews/hud/status.ts
import { getGameState } from "postretro";
import { defineUiPreview } from "postretro/preview";
import { ammoReadout, hud, playerListReadout } from "../../content/base/scripts/hud";
import { lootTabs, selectedTab } from "../../content/base/scripts/loot-tabs";
import { pauseMenu } from "../../content/base/scripts/pause-menu";
import { reviveMarker } from "../../content/base/scripts/revive-marker";
import { partyOfTwo } from "../shared/party";

const { player } = getGameState();

const hurt = defineUiPreview({
  basedOn: partyOfTwo,                     // its fields, with `state` merged slot by slot
  show: [hud, ammoReadout, playerListReadout],
  state: [
    [player.health, 18],
    [player.maxHealth, 100],
    [player.weaponResource, "ammo"],
    [player.ammo, 7],
  ],
  backdrop: "previews/shared/corridor.png", // from the project root, or an RGBA colour; default mid-grey
});

const pausedWhileHurt = defineUiPreview({
  basedOn: hurt,
  show: [hud, ammoReadout, pauseMenu],     // menus stack in this order, above the HUD
  focus: "pauseResume",                    // draws the focus ring; default none
  device: "playstation",                   // button glyphs; default "keyboardMouse"
  sizes: [[1280, 720], [2560, 1080]],      // default [[1280, 720]]
});

// An unregistered widget, with a local cell set.
const lootAmmoTab = defineUiPreview({ show: [lootTabs], state: [[selectedTab, "ammo"]] });

const downed = defineUiPreview({ show: [reviveMarker], facts: { inRange: true }, atMs: 0 });

export default [hurt, pausedWhileHurt, lootAmmoTab, downed];
```

```bash
postretro run --ui-preview previews                       # every fixture; also a subfolder or one file
postretro run --ui-preview hud.ammo --ui-state player.weaponResource=ammo --ui-state player.ammo=7
postretro run --ui-preview previews/hud/status.ts --ui-preview-out shots
```

```lua
-- previews/menus/lobby.luau
local partyOfTwo = require("@project/previews/shared/party_of_two") -- another fixture-side file
local lobby = require("scripts/lobby")                              -- the mod's UI, from the mod root
```

Previews are named by binding, as damage types are; Luau passes the name first. `previews/hud/status.ts` writes `.postretro/ui-previews/previews/hud/status/<name>-<width>x<height>.png`, with its report beside it as `.json`. A quick look writes `.postretro/ui-previews/<tree>-<width>x<height>.png`. `--ui-preview-out` replaces `.postretro/ui-previews`.

## Boundary inventory

| Name | JS / TS | Luau | Elsewhere |
|---|---|---|---|
| Module | `postretro/preview` | `require("postretro/preview")` | fixture evaluation only |
| Project files | relative import | `require("@project/<path from the project root>")` | fixture evaluation only |
| `defineUiPreview` | `defineUiPreview(props)`, name from the binding or passed first | `defineUiPreview(name, props)` | — |
| Props | `show`, `state`, `facts`, `focus`, `device`, `backdrop`, `sizes`, `atMs`, `basedOn` | same | — |
| `state` entry | `[ref, value]`; `ref` is a slot reference or a local cell handle | `{ ref, value }` | — |
| `device` | `"keyboardMouse"`, `"xbox"`, `"playstation"`, `"nintendo"` | same | — |
| Exports | `export default [ … ]` | `return { … }` | — |
| Flags | — | — | `--ui-preview <FILE\|FOLDER\|TREE>`, `--ui-state <SLOT=VALUE>` (repeatable, with a tree only), `--ui-preview-out <DIR>` |
| Report and index keys | — | — | `snake_case` JSON, each with a `version` |

## Acceptance

### Automated
Pictures
- [ ] The Scripting surface example runs on a software driver against the dev mod, its import paths adjusted to that mod, in TypeScript and as a Luau twin, and writes one PNG and one report per preview and size at the documented paths. The pictures show what each prop asks for: a ring around `pauseResume`, the backdrop behind the trees at both sizes, the ammo tab's panel centred, and the marker centred with its prompt line. A dev damage number draws centred and at full strength, by default and at `atMs: 600`. Its loot-tab import, and the Luau UI modules the twin requires, are authored with it.
- [ ] A fixture showing a `Glyph` draws PlayStation art under `device: "playstation"` and the keyboard's by default.
- [ ] The Scripting surface's quick look draws the readout with "Ammo 7" and writes its picture and report at the documented path. `--ui-state` sets number, boolean, enum and string slots. An unknown slot, or a value the slot could not hold, fails and names the flag, and so does the flag beside a fixture. An argument that is no file, folder or registered tree fails and lists the registered names.
- [ ] Two always-on trees that overlap draw in play's order, whichever `show` lists first, and one the mod does not register draws above both. A template listed after them draws beneath them all, and above a backdrop image (P5).
- [ ] A preview that shows only the dev pause menu draws none of the mod's always-on trees, and its report lists no element from them.
- [ ] The characters menu draws no rows at defaults and the report names `saves.characters.0.present`, the form `--ui-state` takes. A fixture that sets it draws the row.
- [ ] A preview of the dev pause menu over the dev mod's always-on trees, with `focus: "pauseResume"`, is pixel-identical to a world-less frame of the running app: the same values written to the state store, the menu opened by `nav.menu`, every tween finished, the same background colour. The reference uses no preview code.
- [ ] Two runs in fresh processes on one adapter write identical PNGs, reports and indexes. One runs beside saved player options, a saved world and a saved character that all differ from the defaults, with the OS asking for reduced motion. The folder shows what each of these would change, including a tween with an authored start at `atMs: 0`, and holds a fixture that calls the clock and random functions (P2).
- [ ] Every preview at every size draws and reports what it does in a file of its own at that size alone, whatever the run drew before it: another file, one with the same missing image or token, the same tree with other slots or another local cell, or a scrolled or focused one. Holds at `atMs: 0`.
- [ ] A preview of a dev loading screen draws its screenshot, and the report lists no missing image (P1).
- [ ] A tween with an authored start draws its target by default, its start at `atMs: 0`, and between them at half its duration. A pulse draws bright at `atMs: 0` and at its dimmest at half its period. A flash draws bright at `atMs: 0` and gone past its duration, even one whose band a tween reached partway. By default both draw at full strength, and the report notes that the pulse returns and the flash does not.

Report
- [ ] With `player.weaponResource` left at its default, the ammo readout's counts are hidden inside its panel, and the report names the slot, the expected `"ammo"` and the actual `"none"`. Set to `"ammo"`, the counts are drawn, with bounds and text. A condition on a slot with no value reports that it has none.
- [ ] An element hidden inside a hidden parent reports the parent's condition. A pushed tree under one with `hideBelow` reports that tree; an always-on tree under it still draws. An always-on tree shown with the frontend menu, the mod's or the engine's, is hidden, as in play, and reports that menu.
- [ ] A slot read only by a hidden element is still listed among the slots read.
- [ ] A button that opens a menu reports that menu, including through a sequence step. A close button reports a close, and a registered tree's button naming a reaction the mod does not register is a problem. In an unregistered tree it is a note.
- [ ] The report notes a shown tree and a shown template that the mod does not register, and stops once it registers them. A handle that only shares an engine tree's name, such as an unregistered `pauseMenu`, still gets the note. A bare widget and an engine tree named by string get none.
- [ ] The dev pause menu's report names its first focus and, for every stop, where each direction leads: the stop the same press reaches in play, wrap included.
- [ ] Each slot, cell and fact read lists its type, allowed values or range, current value, and whether the preview set it, through a parent or `--ui-state` included. An occupancy count for a tag only a level names reads 0, and a fixture may set it (P4).
- [ ] An element inside the canvas is no problem. One partly past its edge is reported clipped, and one fully past it off screen, at that size only.
- [ ] A misspelled colour token, a missing image, a missing font family, a text bound to a slot with no value and a slot set that nothing shown reads each appear as problems, and the run still exits 0 with its PNG written. A slot inherited from a parent and read by nothing is no problem.
- [ ] A masked text element reports its mask, never its content.

Many fixtures
- [ ] A run over a folder with nested subfolders draws every fixture in it. A file that exports shared data by name beside its list still draws, in Luau as `return { hurt, words = … }`. A script without a list as its default export is named as skipped, and naming it directly fails. A folder with no fixture in it fails and names what it skipped.
- [ ] In a run over three files, the middle one broken, the other two draw, the index lists the error, and the run exits non-zero. Images an earlier run wrote for the broken file are gone. An author's own file in that same image folder is untouched, even one named as an image is (`before-1280x720.png`), and so are the images of a fixture in a subfolder of the same name (`previews/hud.ts` beside `previews/hud/status.ts`). A run of `previews/hud` leaves the images of `previews/hud.ts` alone.
- [ ] A preview removed from a file leaves no image after the next run of that file. A fixture file renamed, deleted or stripped of its default export leaves none after the next run of its folder. This holds when runs of a subfolder or a tree came between, when the run that wrote the images was killed partway, and when the folder has no fixture left, so the run fails.
- [ ] `--ui-preview-out shots` writes the same paths under `shots`, and a later run there clears earlier pictures by the same rules as in the default folder. Neither run touches the default folder. A folder inside a mod is refused, and nothing is written.
- [ ] The index names a registered tree and a registered template that no fixture shows, and stops naming each once one does, even when a local cell gives the fixture's copy a different scope id (P6).
- [ ] A parent in another file supplies its state in both languages, and a parent changed there changes every variant.
- [ ] A Luau fixture whose shared module and own `require` both reach one UI module can set that module's local cell, and the shown tree reads it.
- [ ] A generated project of 100 fixture files completes a folder run. Measure and report its wall time and peak memory; the index holds no element data.
- [ ] All of stdout parses as one JSON document, on a run with errors too. Logs and script prints go to stderr.

Errors: a refused fixture file draws nothing, and the run exits non-zero, naming the file, the preview and the fix
- [ ] An unknown slot, a wrong type, an undeclared enum value, a number outside its range, a slot set twice in one `state` list, an unknown fact, an unknown `focus` id, a string naming a mod tree or no tree, two previews of one name, a name that cannot be a file name on every platform, output paths that differ only by case, a default-exported list with an entry `defineUiPreview` did not make, a preview in the default-exported list with no `show`, its parents' included, an empty default-exported list, a size of zero or past the capture limit, an empty `sizes`, one size listed twice, a negative or non-finite `atMs`, an unknown `device` or prop name, a missing or unreadable `backdrop`, and a TypeScript and a Luau fixture that would write to one path.
- [ ] Two errors in one file and one in another are all reported in one run.
- [ ] A fixture inside a mod folder or outside the project is refused, whichever way it is named.
- [ ] When the mod's own start script fails, the run reports that error, draws nothing and leaves no earlier image of the fixtures or tree it covers. With no graphics adapter it does the same, and names the software-driver section of the docs.
- [ ] A number at the edge of its range is accepted, and a variant may set a slot its parent set: the variant's value draws.
- [ ] A fixture that calls an engine primitive fails and changes nothing.
- [ ] `tsc` refuses a wrong-typed value and an undeclared enum value in `state`, and accepts readonly, writable, player-list and local-cell references.

Production
- [ ] A start script, a module it imports, a level script and a sky module that reach a fixture each fail in both languages, naming the file. For Luau, a computed `require` path fails too, `@project/` included. A shipped script that imports a data file with no preview in it still builds.
- [ ] `dist` on a project with TypeScript and Luau fixtures, a backdrop and a data file writes the same file list and the same entry script as with those files absent.
- [ ] A run that sets persisted slots, options and readonly engine slots leaves the game's settings and save files byte-identical, and creates none where none existed. No reaction watching those slots fires (P2).
- [ ] A release engine, built with `capture` or without, given `--ui-preview` exits with an error naming the authoring engine (P3). `defineUiPreview` is undefined in a start script.
- [ ] `sdk-check` runs the starter's example fixture through the bundle's `postretro run`, and one in its external project. `tsc` accepts `postretro/preview` in a fixture and refuses it in a game script that also imports `postretro`.

### Manual
- [ ] The owner looks at the dev mod's HUD and menu previews and finds them the same as play.
- [ ] A fresh agent with only the SDK bundle, in a project that already has dozens of fixtures, builds a new HUD readout that depends on state, using previews and the docs alone. Hypothesis: the report's hidden causes and slot list are enough to find the state it needs, with no engine source. Record where it got stuck.
- [ ] Measure and report the wall time of a one-fixture run in the SDK's authoring engine, on the owner's machine and on a software driver.

## Path
- **First slice.** One TypeScript fixture showing the dev HUD with synthetic state, to a PNG. The riskiest assumption is that trees evaluated in the fixture's context work against the mod's theme, slots and local cells (`research.md` §Second evaluation).
- **Evaluation.** `evaluate_sky_module` is the precedent for a fresh context, bundling and Luau. Its Luau encoder drops the list entries of a table that also has named fields, and turning a result into JSON loses any mark `defineUiPreview` put on it, so check the exports first.
- **Drawing.** `Renderer::capture_world_less_frame` reads back UI through the real passes; `App::build_ui_read_snapshot`, `ModalStack` and `resolve_snapshot_glyphs` compose it. The spike in `research.md` §Spike joined them. Rival: a UI-only path beside the game's, faster to start and free to drift.
- **Report.** `UiTree` keeps layout and visibility private. A new export in `postretro-ui`, walking descriptor and layout together as `export_focus_rects` does, is the likely shape. Theme and image faults are only logged today, so the report needs its own checks. `validate_widget_sources` is the closest model for collecting reads.
- **Import rule.** `TsLoader` sees each module's imports with its path, and already validates SDK imports there. Bundling needs to know it is building a fixture.
- **`@project/`.** The engine's working directory is the project root under `postretro run`. Module caching belongs to fixture evaluation only: start and level scripts rely on `require` running a module again.
- **Validation.** `validate_slot_value` clamps ranges, so it cannot be used as is.
- **Split first.** `main.rs`, `ui_tree.rs`, `script-compiler`'s `lib.rs` and `luau_prelude.rs` are past ~800 lines. Split only what this extends.
- **Neighbours.** `drafts/ui-tween-clock` reports that menus outside a level do not animate in play. Until it lands, `atMs` on such a menu shows motion the game does not. It and `drafts/ui-timed-reactions` edit the same tree files.

## Open questions
- Which engine trees make sense to name in `show`, and how the error for the rest reads. — **delegated**
- Whether the settled picture advances the clock past every entry tween or resolves targets directly. — **delegated**
- Report and index key names, and the coverage list's shape. The docs page records them. — **delegated**
