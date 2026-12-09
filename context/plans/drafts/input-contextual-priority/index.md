# input-contextual-priority

Brief · resumable · reads: `context/lib/input.md` §2, §7, `context/lib/player_options.md` §6, `context/lib/scripting.md` §5, `context/lib/networking.md` §What gates, and what replicates instead · builds on `drafts/configure-command` (lands first), `done/E18--player-revive-assist` · read at 1988677ee · evidence: `research.md`

## Problem
The owner asked for an author-declared priority on shared keys, so one button can carry a combat command and an interaction and context decides which a press performs. Today two short gameplay bindings on one input conflict and the later is unbound. The only legal share is the Steam rule's duration split, where hold time picks the command, so nothing in input chooses by context, and no engine or script state says whether a player is in combat. The owner's case: when a combat command and `use` share a button, a player in combat must get the combat command, never an opened treasure chest, because an interaction firing in its place risks the character's death without the player's intent. When done, a mod gives commands a priority in `configureCommand`, optionally changed while a condition holds. Commands with priorities share a key, and each press drives the highest-priority member that can act, committed until release. A combat command can always act, so whenever it outranks an interaction it wins. The HUD can show what a press will do, the controls panel shows the shared key, and a player separates the commands by rebinding.

## Decisions
- **Priority is two fields of `configureCommand`'s settings: `priority`, a number, and `priorityWhen`, `{ condition, priority, label? }`.** Priority is per command on both device classes, like `label` and `order`, so it needs no builder or block of its own. Its effective value is `priorityWhen.priority` while the condition reads true, else `priority`; `priorityWhen` alone implies a base of 0. Absent both, the command carries no priority.
- **Commands with priorities group; nothing else changes.** On one input in the gameplay context, bindings of commands that all carry a priority and share one activator, kind and threshold, form a group, not a conflict. Every other pairing keeps today's outcome. This diverges narrowly from the Steam rule (`input.md` §2 Shared keys): a key's short slot and its hold slot may each hold a group.
- **Eligible commands: digital gameplay commands, fly-cam excluded.** Analog, wheel-notch and UI commands refuse a priority with a warning, per the block's degrade-per-entry rule. Press-only commands may join a `press` group, which resolves at the press edge with no delay; they still never share with a `hold`.
- **Availability is engine-closed, by exhaustive match.** `use` can act when its pawn's life state permits use and the host's Use tests would find something: a use-activated trigger, a use-activated seam or a press-mode item it does not own (`trigger_system`, `touch::press_claims`, `seam_stage`). `assist` can act when `assist_candidate` finds a target. Every other command can always act, which is the guarantee the owner asked for: a combat command that outranks an interaction always wins.
- **Resolution.** The highest effective priority that can act wins. Ties go to manifest order (`configureCommand` list order), a listed command before an unlisted one. When no member can act, the lowest-priority member fires, as an empty Use press does today.
- **Commit at fire.** The member is chosen when the group's slot fires: the press edge, a release before a hold partner's min, or a hold's min. Only that member drives until release. Context or availability changing mid-hold never re-routes a key (`research.md` §Precedents, pattern 4); focus loss, a capturing tree, a pad switch and a table rebuild keep today's rules.
- **A condition is a boolean state ref, not an expression.** Engine or mod slot, read on the machine that resolves the press. A slot read needs no IR evaluator in input, and a mod composes a richer condition by writing a slot. A ref that is not a boolean slot warns, and that `priorityWhen` is dropped.
- **"In combat" is new engine state: `player.inCombat`.** No engine, AI or script state represents it today (`research.md` §In combat). It is a readonly owner-private per-player boolean the host computes, under the definition settled in Open questions. A mod may gate on it or on its own slot.
- **The machine with the key resolves; the host never re-resolves.** A connected client sends only the resolved command; no input-command field is added, and the host applies what arrives (`input.md` §2 Activators, revive's "the host never derives Use from a held `assist`"). A client reads `assist` availability from its predicted assist step (`client_assist`), `use` availability from the source settled in Open questions, and `player.inCombat` from owner-private replication.
- **Facts enter input once per frame.** The App computes availability and condition values after the tick loop and hands input one plain fact struct, as `RelevanceFacts` keeps registry types out. This diverges narrowly from `input.md` §7 No reverse dependency: input's output now depends on a previous-frame world fact, needed because the member a press drives depends on the world when the edge resolves. Nothing writes into input mid-frame.
- **Prompt equals resolution.** `input.resolves.<command>` is a readonly client-local boolean per eligible command: a fresh press of its first binding on the last-used device class would drive it now. It is written from the same fact struct the next frame's resolver reads, like `input.mode`, and shows a fresh press, not a held key's commitment.
- **Players rebind keys, never priorities.** Priority layers author → engine; the player layer stays keys only (`player_options.md` §6), so nothing persisted changes. A group forms only where author or engine defaults put both commands on that input: a capture onto another priority command's input conflicts as today, and moving either command off dissolves the group there. The panel marks grouped bindings and names the order, with `priorityWhen.label` for the condition.
- **Engine defaults: `assist` 20 and `use` 10, both `press` on `KeyE` and `west`.** This replaces revive's `hold` default beside Use's `press`, as `done/E18--player-revive-assist` committed, so Use fires on key-down again. While `assist` is irrelevant nothing binds it. No other command carries an engine priority.
- **Non-goals.** A player option to edit, flip or opt out of priority: rebinding separates commands. Groups formed by player capture. Mod-defined commands: their availability would need declaring (`input.md` §2). Conditions as expressions. UI-context groups. Facing or line-of-sight on `use` availability beyond the host's own tests.

### Scripting surface
```ts
// input.ts
import { configureCommand, getGameState } from "postretro";

const inCombat = getGameState().player.inCombat;

// Engine defaults put assist (20) and use (10) on E and west. Here west also reloads:
// in combat, assist if a teammate is down, else reload; out of combat, assist,
// then use if something is in reach, else reload. Keyboard keeps reload on R alone.
export const reload = configureCommand("reload", {
  keyboardMouse: [{ input: "KeyR" }],
  gamepad: [{ input: "west" }],
  priority: 0,
  priorityWhen: { condition: inCombat, priority: 15, label: "In combat" },
});
export const use = configureCommand("use", {
  keyboardMouse: [{ input: "KeyE" }],
  gamepad: [{ input: "west" }],
  priority: 10,
});

// hud.ts
import { getGameState } from "postretro";
import { Glyph, HStack, Text, stateEquals } from "postretro/ui";
export const usePrompt = HStack({ visibleWhen: stateEquals(getGameState().input.resolves.use, true) }, [
  Glyph({ command: "use" }),
  Text({ content: "OPEN" }),
]);
```
```lua
local Postretro = require("postretro")
local inCombat = getGameState().player.inCombat
local reload = Postretro.configureCommand("reload", {
  keyboardMouse = { { input = "KeyR" } },
  gamepad = { { input = "west" } },
  priority = 0,
  priorityWhen = { condition = inCombat, priority = 15, label = "In combat" },
})
local use = Postretro.configureCommand("use", {
  keyboardMouse = { { input = "KeyE" } },
  gamepad = { { input = "west" } },
  priority = 10,
})
```

## Acceptance
### Automated
**Authoring**
- [ ] The Scripting surface example, in TS and Luau, lowers to the same input block. With no player rows and `assist` relevant, `west` carries `assist`, `reload` and `use` with no conflict warning; `KeyE` carries `assist` and `use`, and `KeyR` `reload` alone.
- [ ] A priority on an analog, wheel-notch or UI command, a non-finite priority, and a `priorityWhen` whose condition is not a boolean slot each warn once naming the command and drop that setting, while the rest of the entry applies. Both runtimes.
- [ ] Two bindings on one input where one command carries no priority, or where the activators differ, conflict as today: the later list entry is unbound. A press-only command beside a `hold` conflicts even with priorities.
**Resolution**
- [ ] The owner's case, on one shared input with no assist candidate: in combat, inside a use trigger's reach, a press reloads and no Use-activated trigger fires. Out of combat in reach, the press fires the trigger and does not reload. Out of combat with nothing in reach, it reloads. Each also holds with a press-mode item and with a use-activated seam in reach.
- [ ] In combat, with a use trigger, a press-mode item and an assist candidate all in reach, a press drives `assist` (20) for the whole hold; with no candidate it reloads (15). No Use fires either way.
- [ ] Equal effective priorities resolve to the earlier list entry; a listed command beats an unlisted one. A group whose members cannot act fires its lowest-priority member, once.
- [ ] Commitment: a key held as `use` stays `use` when combat starts, and one held as `reload` stays `reload` when a chest comes into reach or combat ends, until release. The next press re-resolves.
- [ ] A context or availability change on the frame before a press, and on the frame of the press, resolves by the facts published after the previous frame's tick loop, and `input.resolves` drawn on that frame names the same command.
- [ ] Group shapes fire on time: a `press` group at the press edge, a `hold` group at its min by the facts then, a short group beside a `hold` partner at a release before the min (none past it), and a `reload` `tap` beside a `hold` group as the Steam rule says, including a release exactly at the min.
- [ ] Focus loss, a capturing tree, a pad switch or disconnect, and a table rebuild leave a committed or pending group firing nothing afterwards; a key held across a cancel acts on its next press, and across a rebuild its committed member stays down until release if its binding survives. Two grouped inputs pressed in one frame resolve independently.
**Defaults, player layer, panel**
- [ ] With no author block and `assist` relevant, a press of `KeyE` beside a downed teammate assists for the whole hold, and elsewhere fires Use on key-down. With `assist` irrelevant, those inputs carry `use` alone. A player row binding `assist` elsewhere keeps it.
- [ ] A player capture of `use` onto an input only `reload` holds, both with priorities, opens the conflict dialog as today. A player row moving `use` off `west` leaves `west` reloading in every context; a row keeping `west` keeps the group.
- [ ] The panel marks each grouped binding and shows the order note, with the condition's label, exactly when a group exists on the shown class; the panel fits the 1280×720 reference canvas with the note shown.
**In combat and co-op**
- [ ] `player.inCombat` turns true on the tick its definition first holds for a player, and false when it stops holding, for that player only, with two players of whom one is engaged.
- [ ] Two peers: a client's press resolves on the client and sends exactly one resolved command. Client in combat at a chest: the host reloads and fires no trigger. Client out of combat at a chest: the host fires the trigger. Client resolves `use` and the host finds nothing: nothing happens. Client resolves `reload` and the host would find a Use target: the host reloads. `player.inCombat` reaches its owner's machine and no other.
- [ ] The committed SDK type files match regenerated output, with `priority` and `priorityWhen` in both runtimes' settings types.
### Manual
- [ ] Two clients on the dev mod at 150 ms RTT (`POSTRETRO_NET_LAG`), gamepad, at a chest: a press during a fight reloads, a press after it opens the chest, a press away from it reloads, and a press beside a downed teammate revives. Each prompt matched what the press did. Lag settings and observations recorded in the PR.
- [ ] `docs/scripting-reference.md` documents `priority`, `priorityWhen`, availability, commit-at-press, `player.inCombat`, `input.resolves` and the `reload` `tap` + interaction `hold` recipe; every command shown runs from an SDK bundle.

## Path
- Seams: `binding_table::conflicts` is the one conflict predicate, reached by `collides`, `resolve_collisions`, `restore_guard`, `rebind::holders_of` and `author_layer::report_collisions`; the group exemption and the player-layer rule both land around it. `ActivatorResolver` (`input_down`, `input_up`, hold firing, `cancel_all`, `park_gamepad`, `rebind`) and `HeldInput` carry the commitment. `InputSystem::set_hold_timing_scale` is the setter precedent; `resolve_pending_edges` resolves inside `snapshot()`.
- Defaults: `Command::default_activator` returns `hold` for `Assist` today; `engine_default_inputs` holds `KeyE` and `West`.
- Availability: `assist_candidate` (`sim/src/sim/assist.rs`) on host and single player; the client's predicted step in `client_assist`. Use tests: the `TriggerActivation::Use` branch in `trigger_system`, `touch::press_claims`, the Use read in `seam_stage`.
- In combat: `NpcTier::Engaged` (`sim/src/npc_tiers.rs`) and `BrainFacts.target` hold the target per NPC. A per-player slot needs `PlayerSlot`, `player_slot_value` and the guard `every_catalog_per_player_slot_has_a_per_pawn_source_of_its_type`.
- Prompt slot: model on `input.mode` (`engine_state_catalog.rs`, `scripting/frame_systems/input_mode.rs`).
- Input block: `MAX_INPUT_CONTAINER_DEPTH` is 4; `priorityWhen.condition` fits only if the builder lowers the ref to its slot name.
- Panel: `controls_rows`, `row_cells` and the displaced note's show-when-any rule in `app/controls_panel.rs`.
- Shape chosen: author priorities over engine-closed availability, one boolean condition per command. Strongest rival: an engine class rule, where combat commands outrank interactions while `player.inCombat` holds, with no author field; rejected because the owner asked for an author parameter and which commands count as combat is each game's call.
- First slice: single player, `reload` and `use` sharing `west` with a mod store slot as the condition, resolved at the press edge with host Use tests as availability. It falsifies the table, resolver timing and availability seams before netcode or panel work.
- Files past ~800 lines: `app/controls_panel.rs`, `frame_loop/mod.rs`, `main.rs`, `engine_state_catalog.rs`, `sim/src/sim/touch.rs`. Extend with call-site edits, or split a cohesive block first in its own commit.

## Boundary inventory
| Name | Rust | Wire / replication | TS | Luau |
|---|---|---|---|---|
| Base priority | field on `ModInputCommand` | n/a | `priority` | `priority` |
| Contextual priority | field on `ModInputCommand`, condition as slot name | n/a | `priorityWhen: { condition, priority, label? }` | same keys |
| In-combat fact | new `PlayerSlot`, `"player.inCombat"` | owner-private per-player slot | `getGameState().player.inCombat` | same |
| Resolves prompt | catalog entries `"input.resolves.<command>"` | not replicated | `getGameState().input.resolves.<command>` | same |
| Use availability | fact field | per the Open question | n/a | n/a |

Both runtimes ship.

## Open questions
- The modder-facing surface: the `priority` and `priorityWhen` names and shape, higher-wins numbers, the optional `label`, the slot names `player.inCombat` and `input.resolves.<command>`, and the engine default numbers 20 and 10. Recommendation: as in Scripting surface; a single `priorityWhen` row, extended to a list later if a game needs two contexts. — owner — **blocks build**
- What "in combat" means. Recommendation: true while any NPC holds the pawn as its selected target, and for 3 s after the last such tick or the last hit the pawn took or dealt; the linger is an engine constant until a game asks to tune it (`research.md` §In combat). — owner — **blocks build**
- Where a connected client's `use` availability comes from. Recommendation: the host computes it per player with its own Use tests and sends it owner-private, keeping "only the host evaluates use overlap" (`networking.md`). Arrival lags about one round trip, so a press just inside reach out of combat performs the combat command: safe, never the reverse (`research.md` §Use availability). — owner — **blocks build**
- How the player sees a shared key. Recommendation: a shared mark on each grouped binding and one note per shared input naming the order, such as "West: Assist, then Reload in combat, then Use, then Reload"; no player priority option; no group formed by capture. — owner — **blocks build**
- Whether a member that can never fire, outranked in every context by a member that can always act, warns at load — **delegated**.
- Whether a condition slot that cannot reach its owner's machine in co-op, a host-local per-owner slot, warns at load — **delegated**.
- Replicated slot-schema and version bumps — **delegated**.
