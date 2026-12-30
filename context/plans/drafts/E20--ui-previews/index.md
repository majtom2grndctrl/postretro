# E20--ui-previews

Brief · compact · Epic 20 · reads: `context/lib/ui.md` §1–§5 · `context/lib/scripting.md` §1, §2 · `context/lib/development_guide.md` §6.4 · `context/lib/build_pipeline.md` §Distribution packaging, §Shipped scripts · `context/lib/rendering_pipeline.md` §7.8 · research: `research.md` · read at 7ff19787

## Problem
The owner asks for a way for agents to see the UI they are building. Today nothing shows it to them. Headless runs draw no UI, and frame capture and scripted-run captures leave it out. Most UI also depends on state that exists only in play, so an agent cannot reach the screen it is changing: the dev ammo readout stays hidden until `player.weaponResource` is `"ammo"`, and nothing says so. When this is done, an author writes fixtures for a UI: the trees to show and the state to show them in. One command draws each fixture to a PNG with no window, level or play session. A report beside it says where every element landed, what is hidden and why, and which state the UI reads. Fixtures never reach a player.

## Decisions
- **Fixtures are script, in the mod's `previews/` folder.** They import the UI, so they can show a component no mod manifest registers, and the type checker sees their state names and values. The folder sits at the mod root and holds everything only fixtures need, backdrop PNGs included. Rivals: `research.md` §Fixture form, §Where fixtures live.
- **The dependency runs one way: no script outside `previews/` may import from it.** The TypeScript bundler and each Luau `require` refuse it, naming both files. This covers the start script, level scripts and the sky module. The mistake therefore fails on the author's first launch or build, not at packaging (`scripting.md` §1, Mistakes reach the author early).
- **A payload carries nothing from `previews/`.** `dist` skips the mod root's `previews/`, and its final sweep refuses a payload that holds one. The skip is owed because a payload ships every `.luau` file and image in the mod (`build_pipeline.md` §Shipped scripts). A folder named `previews` deeper in the mod is ordinary content and ships.
- **Player engines cannot evaluate a fixture.** The mode builds behind `capture`, in the SDK's authoring engine only (`development_guide.md` §6.4). `defineUiPreview` exists only while a fixture is evaluated, in its own module, `postretro/preview`.
- **The mod boots as it does in play, then the fixture is evaluated alone.** Mod init supplies theme, fonts, images, stores and reactions. The fixture runs in a fresh script context with no engine primitives, as the sky module does, with the clock and random numbers pinned. No level loads.
- **Synthetic state enters what the UI reads, never the store.** Readonly engine slots can therefore be set, and nothing is saved, replicated or able to fire a reaction. `ui.md`'s rule that UI never writes state holds.
- **A value the game could never hold is an error.** An unknown slot, a wrong type, an undeclared enum value or a number outside its range fails the run before anything draws. Play clamps an out-of-range write; a preview refuses it, because a clamped fixture shows a state its author did not ask for.
- **Unset state reads as it does in play with no session.** A slot the fixture leaves alone keeps its store default, or has no value. Player options and controls take their defaults, whatever the machine has saved.
- **`show` names what is on screen, and the game's own rules compose it.** Nothing is added that the fixture does not list. Always-on trees draw beneath pushed ones, `hideBelow` hides, and a background fills the window. Drawing uses the retained build and passes that play uses, so a preview cannot drift from the game.
- **`show` takes handles.** A registered or unregistered tree, a bare widget (drawn centred) or a presentation template (its root, centred, without its rise and fade). `facts` supplies a template's facts. A string names an engine tree, which has no handle; a string naming a mod tree is an error that says to import the handle.
- **Animations draw settled by default.** The picture shows entry tweens at their targets. `atMs` draws that many milliseconds after the trees appear instead, and repeating pulses draw at that same time. Each image starts from fresh display state.
- **The report explains the picture.** It goes to stdout as one JSON document, as a headless run's does. Its vocabulary for names, roles, states and bounds is the planned accessibility snapshot's (`ui.md` §4.2), so `E23--accessibility` can adopt the same walk. It covers:
  - every element's kind, id, bounds and drawn text;
  - every hidden element's cause: the outermost failing condition with its expected and actual value, or the tree that hides it;
  - every slot, cell and fact read, with its type, allowed values, current value and whether the fixture set it;
  - where focus starts, where each direction leads, and what each button fires, including the trees it may open;
  - problems: unknown theme tokens, missing images, unregistered reactions, reads with no value, state the preview itself sets that nothing shown reads, and elements clipped or off screen.
- **Problems never fail a run; errors do.** A UI mid-build has problems, and the picture is still wanted. One run lists every error in every fixture it was given.
- **Quick looks need no fixture.** The same flag takes a registered tree's name, and `--ui-state` sets a slot on the command line. It also overrides a fixture's state, so one fixture can be tried at several values.
- **Fixtures ship with agent-facing docs.** `docs/` gains a UI preview page, and the project `AGENTS.md` template points at it. The dev mod carries fixtures for its HUD and menus, which are also this brief's tests.
- **Non-goals.**
  - UI over a live or scripted run: Epic 20's scripted-run player view owns it. A backdrop PNG from frame capture serves until then.
  - Clicking through menus, or state that changes over time. The report names where a button leads; the author adds that tree to `show`.
  - Setting state in a running game: the live channel is read-only (`networking.md`).
  - Image comparison against a stored baseline. The owner judges visuals by eye.
  - Watch mode.

### Scripting surface
```ts
// content/base/previews/hud.ts
import { getGameState } from "postretro";
import { defineUiPreview } from "postretro/preview";
import { ammoReadout, hud, playerListReadout } from "../scripts/hud";
import { lootTabs, selectedTab } from "../scripts/loot-tabs";
import { pauseMenu } from "../scripts/pause-menu";
import { reviveMarker } from "../scripts/revive-marker";

const { player, session } = getGameState();

const hurt = defineUiPreview({
  show: [hud, ammoReadout, playerListReadout],
  state: [
    [player.health, 18],
    [player.maxHealth, 100],
    [player.weaponResource, "ammo"],
    [player.ammo, 7],
    [session.players[0].present, true],
    [session.players[0].name, "Ana"],
  ],
  backdrop: "previews/corridor.png",       // or an RGBA colour; default mid-grey
});

// A variant: its parent's fields, with `state` merged slot by slot.
const pausedWhileHurt = defineUiPreview({
  basedOn: hurt,
  show: [hud, ammoReadout, pauseMenu],     // bottom to top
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
postretro run --ui-preview content/base/previews/hud.ts       # one file; a folder draws every fixture in it
postretro run --ui-preview pauseMenu --ui-state player.health=18
postretro run --ui-preview content/base/previews/hud.ts --ui-preview-out shots
```

Previews are named by binding, as damage types are; Luau passes the name first. Images land in `.postretro/ui-previews/<file>/<name>-<width>x<height>.png` unless `--ui-preview-out` names a folder.

## Boundary inventory

| Name | JS / TS | Luau | Elsewhere |
|---|---|---|---|
| Module | `postretro/preview` | `require("postretro/preview")` | fixture evaluation only |
| `defineUiPreview` | `defineUiPreview(props)`, name from the binding or passed first | `defineUiPreview(name, props)` | — |
| Props | `show`, `state`, `facts`, `focus`, `device`, `backdrop`, `sizes`, `atMs`, `basedOn` | same | — |
| `state` entry | `[ref, value]`; `ref` is a slot reference or a local cell handle | `{ ref, value }` | — |
| `device` | `"keyboardMouse"`, `"xbox"`, `"playstation"`, `"nintendo"` | same | — |
| Exports | `export default [ … ]` | `return { … }` | — |
| Flags | — | — | `--ui-preview <FILE\|FOLDER\|TREE>`, `--ui-state <SLOT=VALUE>` (repeatable), `--ui-preview-out <DIR>` |
| Report keys | — | — | `snake_case` JSON, with a `version` |

## Acceptance

### Automated
Pictures
- [ ] The Scripting surface example runs as a dev-mod fixture on a software driver, in both languages, and writes one PNG per preview and size at the documented paths. Its loot-tab import is authored with it.
- [ ] A preview of the dev pause menu over the HUD is pixel-identical to the game's own frame composed from the same trees and state.
- [ ] Two runs in fresh processes on one adapter write identical PNGs and identical reports, one of them beside saved player options that differ from the defaults.
- [ ] Several fixtures in one run draw what each draws alone, in either order.
- [ ] A tween with an authored start draws its target by default, its start at `atMs: 0`, and between them at half its duration.
- [ ] With no graphics adapter, the run fails and names the software-driver section of the docs.

Report
- [ ] With `player.weaponResource` left at its default, the ammo readout is hidden, and the report names the slot, the expected `"ammo"` and the actual `"none"`. Set to `"ammo"`, the readout is drawn, with bounds and text. A condition on a slot with no value reports that it has none.
- [ ] An element hidden inside a hidden parent reports the parent's condition. A tree under one with `hideBelow` reports that tree.
- [ ] A slot read only by a hidden element is still listed among the slots read.
- [ ] A button that opens a menu reports that menu, including through a sequence step. A close button reports a close, and a button naming no registered reaction is a problem.
- [ ] An element inside the canvas is no problem. One partly past its edge is reported clipped, and one fully past it off screen, at that size only.
- [ ] A misspelled colour token, a missing image and a missing font family, and a slot set that nothing shown reads, each appear as problems; an inherited one does not, and the run still exits 0 with its PNG written.
- [ ] A masked text element reports its mask, never its content.

Errors: each exits non-zero with no PNG written, naming the fixture, the preview and the fix
- [ ] An unknown slot, a wrong type, an undeclared enum value, a number outside its range, a slot set twice in one `state` list, an unknown fact, an unknown `focus` id, a string naming a mod tree or no tree, two previews of one name, an empty `show` and an empty default export.
- [ ] Two fixtures with one error each report both in one run.
- [ ] A number at the edge of its range is accepted, and a variant may set a slot its parent set: the variant's value draws.
- [ ] A fixture that calls an engine primitive fails and changes nothing.
- [ ] `tsc` refuses a wrong-typed value and an undeclared enum value in `state`, and accepts readonly, writable, player-list and local-cell references.

Production
- [ ] A start script, a module it imports, a level script and a sky module that import a fixture each fail in both languages, naming both files. For Luau, a computed `require` path fails too. A fixture importing the same UI modules, or another fixture, succeeds.
- [ ] `dist` on a mod with TypeScript and Luau fixtures, a backdrop and a fixture data file writes a payload with no `previews/` at the mod root. A `textures/previews/` folder ships whole.
- [ ] A payload with a mod-root `previews/` added after the copy fails the sweep, naming it.
- [ ] A release engine given `--ui-preview` exits with an error naming the authoring engine. `defineUiPreview` is undefined in a start script.
- [ ] `sdk-check` runs a fixture through the bundle's `postretro run` in its external project, and then its `dist` leaves the fixture out.
- [ ] Saving a fixture while the game runs triggers no hot reload.

### Manual
- [ ] The owner looks at the dev mod's HUD and menu previews and finds them the same as play.
- [ ] A fresh agent with only the SDK bundle builds a new HUD readout that depends on state, using previews and the docs alone. Hypothesis: the report's hidden causes and slot list are enough to find the state it needs, with no engine source. Record where it got stuck.
- [ ] Measure and report the wall time of a one-fixture run in the SDK's authoring engine, on the owner's machine and on a software driver.

## Path
- **First slice.** One TypeScript fixture showing the dev HUD with synthetic state, to a PNG. The riskiest assumption is that trees evaluated in the fixture's context work against the mod's theme, slots and local cells (`research.md` §Second evaluation).
- **Evaluation.** `evaluate_sky_module` is the precedent for a fresh context, bundling and Luau. Local cell ids are minted per context, so a cell handle and the tree that uses it must come from the same evaluation.
- **Drawing.** `Renderer::capture_world_less_frame` reads back UI through the real passes; `App::build_ui_read_snapshot`, `ModalStack` and `resolve_snapshot_glyphs` compose it. The spike in `research.md` §Spike joined them. Rival: a UI-only path beside the game's; it would be faster to start and free to drift.
- **Report.** `UiTree` keeps layout and visibility private. A new export in `postretro-ui`, walking descriptor and layout together as `export_focus_rects` does, is the likely shape. Theme and image faults are only logged today, so the report needs its own checks. `validate_widget_sources` is the closest model for collecting reads.
- **Import rule.** Luau `require` is resolved in three places: the engine, the script compiler's evaluators and `dist`'s module walk. The TypeScript bundler does not know the mod root today.
- **Validation.** `validate_slot_value` clamps ranges, so it cannot be used as is.
- **Split first.** `main.rs`, `ui_tree.rs`, `script-compiler`'s `lib.rs`, `luau_prelude.rs` and `dist/payload.rs` are past ~800 lines. Split only what this extends.
- **Neighbours.** `drafts/ui-tween-clock` reports that menus outside a level do not animate in play. Until it lands, `atMs` on such a menu shows motion the game does not. It and `drafts/ui-timed-reactions` edit the same tree files.

## Open questions
- Fixtures at the project root, beside `postretro.toml`, or in the mod as drafted? The root removes the `dist` and Luau rules above; recommended (`research.md` §Where fixtures live). — owner — **blocks build**
- Approve the scripting surface and flags above: `postretro/preview`, `defineUiPreview` and its props, `[ref, value]` state pairs, `basedOn`. — owner — **blocks build**
- Which engine trees make sense to name in `show`, and how the report refuses the rest. — **delegated**
- Whether the settled picture advances the clock past every entry tween or resolves targets directly. — **delegated**
- Report key names below the listed contents, documented on the docs page. — **delegated**
