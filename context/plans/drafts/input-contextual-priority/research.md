# input-contextual-priority — research

Read at 1988677ee, 2026-12-08. Derivation for `index.md`; decisions live there.

## Owner intent
From the owner's review of `configure-command`: assume this brief lands after it, and give it a prioritization parameter. Their case: an action button used in combat must not open a treasure chest while the player is in combat, because opening treasure instead of the combat action risks the character's death without intentional control.

What that overturns in the earlier spec draft (`git log` on this folder):
- It rejected author-declared ranks or groups (its open question 1) and listed them out of scope.
- Its I3 grouped only engine-ranked interaction commands and left a combat command's binding to the player's input alone. The owner's case is exactly a combat command and an interaction on one button, decided by context.

## Grounding
Opened at 1988677ee.

- **Conflicts.** `binding_table::conflicts` is the single predicate: one input, two commands, a shared live context, then same-context bindings conflict unless exactly one is `hold` and neither command is press-only (`press_only`). `collides` adds a lower layer's `hold` landing on a player's short binding. Today two short gameplay bindings on one input always conflict.
- **Commands.** `Command` is engine-closed; every property is an exhaustive match. `Command::Assist` exists. `Command::default_activator` gives `Assist` `hold`, every other command `press`. `relevance.rs` derives `assist` from `facts.assistable`.
- **Revive's shared key, as landed.** `input.md` §2 Shared keys: while `assist` is relevant its engine default is `hold` on `KeyE` and `west` beside `use`'s `press`, so Use fires at key-up on those inputs; the host never derives one command from the other. `done/E18--player-revive-assist/index.md` says this brief replaces that default with a grouped one and calls `assist_candidate` for availability.
- **Assist availability.** `assist_candidate` (`sim/src/sim/assist.rs`) on host and single player; the connected client runs it in its predicted step (`client_assist.rs`, `client_assist/markers.rs`).
- **Use consumers.** Three host readers of `use_pressed`: the `TriggerActivation::Use` branch of `trigger_system` (capsule overlaps the trigger AABB, `permits_use`), `touch::press_claims` (press-mode items the pawn does not own, nearest wins) and `seam_stage` (use-activated seams). `networking.md` §What gates: trigger armed state never crosses the wire, only the host evaluates touch and use overlap, and seams stay host-only.
- **Input plumbing.** Edges buffer and resolve inside `snapshot()` (`InputSystem::resolve_pending_edges`). `set_hold_timing_scale` is the precedent for an App-pushed value; `RelevanceFacts` for a plain fact struct that keeps registry types out of input.
- **Author block.** `ModInputCommand` carries `id`, `label`, `category`, `order`, `show` and per-class binding lists; no priority. `MAX_INPUT_CONTAINER_DEPTH` is 4 (block 0 → commands → command → device list → binding).
- **State.** Mod per-owner slots may use owner-private replication (`scripting.md` §5), so a mod's own per-player condition reaches its owner's client. A plain read of a per-player ref outside a player-event condition means the local player. `input.mode` is the precedent for an App-written, client-local, readonly slot.
- **Sizes.** `input/system.rs` and `input/activator.rs` are now under 800 lines; `app/controls_panel.rs`, `frame_loop/mod.rs` and `sim/src/sim/touch.rs` are over.

## In combat
No engine, AI or script state says a player is in combat. A grep of `crates/` and `context/lib/` finds no such slot or fact; `PlayerSlot` holds health, weapon resources, swim, life-state time and assist progress.

What the engine does hold, host-side:
- Each NPC's selected target: `BrainFacts.target`, and `NpcTier::Engaged` ("has a target, perceived or not").
- Each NPC's time since it took damage (`damage_perception.rs`). Nothing records when a player pawn last took or dealt a hit for this purpose.

A mod cannot derive engagement today: scripts read no NPC's target per player, and per-owner writes need an owner-addressed impact write or `addSlot` reaction.

| Option | For | Against |
|---|---|---|
| Engine fact `player.inCombat` | Reads NPC targets scripts cannot; one meaning across mods; HUD, music and regen can reuse it | The engine defines a policy |
| Mod-declared slot only | No engine policy | Cannot express "an enemy is on me" today |
| Both (chosen) | Engine fact as the default, any boolean slot accepted | Two paths to document |

Recommended definition: true while any NPC holds the pawn as its selected target, and for a linger after the last such tick or the last hit the pawn took or dealt. The linger stops a broken line of sight or a reload behind cover flipping the key mid-fight. 3 s matches the short post-fight beat in which players reload; the number is a guess for playtest.

## Use availability
The old draft treated `use` as always available. Under author priorities that breaks the owner's case out of combat: with `use` above `reload` and always able to act, the shared key would never reload outside a fight.

| Source on a connected client | Exact | Lag | Contract change |
|---|---|---|---|
| Host computes per player, owner-private (recommended) | Host's own tests: armed, enabled, ownership, life state | About one round trip entering or leaving reach | None to trigger or seam rules |
| Client overlap, host replicates trigger and seam armed state | Yes, at the predicted pose | None | Armed state crosses the wire; client evaluates use overlap |
| Client overlap, armed state ignored | No: a spent chest stays available | None | Client evaluates use overlap |

The host bit fails safe. In combat the combat command wins whatever `use` reads. Out of combat a stale "not in reach" performs the combat command, never an unintended interaction. A stale "in reach" just after leaving reach lasts about one round trip. The third row makes a spent chest eat every reload beside it, on clients only.

## Shape
- **Higher wins, numbers.** Reads as "priority"; ties fall back to the list order `configureCommand` already makes meaningful in both runtimes.
- **One `priorityWhen` row.** Covers the owner's case and fits the input block's depth cap once the builder lowers the ref to its slot name (command 2 → `priorityWhen` 3 → leaf). A list of rows adds two levels and a cap change; it can come later additively.
- **Field names.** Luau reserves `while`, `then`, `and`, `or`, `not`, `in`, `end`, so `{ while = … }` and `{ then = … }` cannot be written there. `priorityWhen`, `condition`, `priority` and `label` are legal in both.
- **Boolean ref, not an expression.** A resolving client would need an IR evaluator in input to run an expression. A slot read is what every machine can already do, and a mod writes a slot for anything richer.
- **Rival: an engine class rule.** Combat commands outrank interactions while `player.inCombat` holds, with no author field. Rejected: the owner asked for a parameter, and a game decides which of its commands count as combat.
- **Rival: interactions yield.** A `yieldWhile: condition` on `use` alone. Equivalent for the owner's case, but leaves no way to order two interactions or two combat commands.

## Player layer
- Rows store keys only (`player_options.md` §6), so a priority cannot be a player override without a new saved field.
- A group forming on capture would let a player's own key gain a contextual partner they never saw; today's conflict dialog keeps that choice explicit. Only groups the defaults made survive a player row, and a row that keeps a grouped input keeps its group, since rows cannot tell a kept default from a re-captured one.
- Apex offers a priority flip; that is a later option, not needed while rebinding separates the commands.

## Earlier draft, disposition
| Commitment | Now |
|---|---|
| `assist` over `use` on Use's key, replacing revive's duration split | Kept as engine default priorities, both `press`; honours `done/E18--player-revive-assist` |
| Engine-closed rank (`assist` 0, `use` 1) | Dropped: author priority, engine defaults only for the two |
| Only interaction commands group; combat commands never do (I3) | Reversed: any digital gameplay command; combat commands always able to act |
| Availability facts pushed once per frame after the tick loop | Kept; `use` now needs a target in reach |
| Commit at fire; Steam rule's two slots may each hold a group | Kept |
| Client resolves, no input-wire field, host never re-resolves (I4) | Kept |
| `input.md` §7 narrow divergence | Kept |
| `input.interaction` enum slot | Changed to per-command `input.resolves.<command>` |
| Panel shared mark and order note | Kept; the note names the condition |
| A capture onto a partner forms a group without a dialog | Dropped: players cannot form groups |
| No player flip or opt-out | Kept as a non-goal |
| "Assist beats a door in reach" question | Dropped: authors order commands |
| `reload` `tap` + interaction `hold` docs recipe | Kept |

## Ordering pins
"Facts" means those the App published after the previous frame's tick loop.

| id | scenario | expected |
|---|---|---|
| P1 | `press` group pressed and released between two snapshots | one member, resolved once; a level member is down for that frame only |
| P2 | held as `use`; combat starts | stays `use` until release |
| P3 | held as `reload`; a chest comes into reach, or combat ends | stays `reload`; no Use on hold or release |
| P4 | condition flips the frame before the press, and on the press's frame | resolves by the previous frame's facts; the prompt drawn then matches |
| P5 | client resolves `use`; host finds no Use target | nothing; no combat command |
| P6 | client resolves `reload`; host would find a Use target | host reloads; no trigger |
| P7 | two inputs carrying a group pressed in one frame | each resolves alone, counted once per input |
| P8 | focus loss, capturing tree or pad switch while committed | lifts with no pulse; no fallback; inert until seen up |
| P9 | rebuild mid-hold | committed member stays down until release if its binding survives; next press uses the new table |
| P10 | `hold` group; facts flip before its min | resolves by the facts at the snapshot where the min passes |
| P11 | `reload` `tap` beside a `hold` group, release exactly at the min | reload fires; the group does not |

## Vantages
| Vantage | `assist` | `use` | condition | resolver |
|---|---|---|---|---|
| Single player, listen host's own pawn | `assist_candidate` | host Use tests | local store | local |
| Connected client, own pawn | predicted step | per the Open question | owner-private replication | local |
| Host, remote pawn | none | none | none | none: applies what arrived |

## Precedents
How co-op shooters share a button between actions.

| Game | Shared button | Resolves by | Lesson |
|---|---|---|---|
| Halo 3 | RB reload; hold RB pick up | duration | combat on the tap, pickup behind a hold |
| PUBG (Xbox) | X: hold reload, tap interact | duration | either way round, duration decides |
| Apex Legends (controller) | reload and interact | availability, interact first; later a tap/hold split and a priority flip | the reference failure: revives, finishers and doors stealing reloads |
| Destiny 2 | reload / interact | short press reloads, interactions are holds | combat on the short press |
| Back 4 Blood | reload / interact | revive needs a hold | revive is a deliberate hold |
| Left 4 Dead 2 | `+use` | availability; revive is a hold | revive and use share a key |
| Darktide / Vermintide 2 | E | availability, prompted | prompt shows what is live |
| Helldivers 2 | E interact, R reload | separate keys; player picks interact mode | keyboards have room |
| Enshrouded | interact | pickup live everywhere | owner's report: pickup fired mid-combat |
| Path of Exile (controller) | X | enemies near make X cast instead | the inverse steal |
| Steam Input | action sets, layers | explicit context on state changes | context, not per-frame opportunism |

Patterns:
1. Duration split: the player's input decides. PostRetro has it as the Steam rule.
2. Availability priority between interactions works when a prompt shows the live one.
3. Availability priority between a combat action and an interaction fails when the interaction wins whenever it can (Apex). The owner's fix is context: in combat the combat command outranks the interaction and always can act.
4. Commit, don't re-resolve: no working precedent switches a held press mid-hold.
5. Show the current meaning: an ambiguous key is safe only when its meaning is visible.
6. Scope opportunistic actions to a mode (Enshrouded threads, Steam Input sets). `priorityWhen` is that scope.

Sources, as gathered for the earlier draft:
- Halo 3: [Halopedia](https://halopedia.org/H3:Control_schemes), [Prima eGuide](https://primagames.com/eguides/halo-3-eguide/essentials)
- PUBG: [Xbox Wire](https://news.xbox.com/en-us/2017/12/10/xbox-control-scheme-playerunknowns-battlegrounds/)
- Apex: [Charlie Intel](https://charlieintel.com/apex-legends-dev-reload-revive-controller-restriction/145646), [EA forums, interactive objects](https://forums.ea.com/discussions/apex-legends-feedback-en/reloading-while-near-interactive-objects/8472434), [EA forums, reload over revive](https://forums.ea.com/discussions/apex-legends-feedback-en/issue-reloading-prioritised-over-reviving-on-controller/8687033), [mein-mmo](https://mein-mmo.de/en/a-control-element-of-apex-legends-annoys-players-on-xbox-one-and-ps4-severely,340139), [Automaton](https://automaton-media.com/articles/newsjp/20211105-181386/)
- Destiny 2: [gamepressure](https://www.gamepressure.com/destiny-2/xbox-one-controls/z2e4c6)
- Back 4 Blood: [Shacknews](https://www.shacknews.com/article/126052/back-4-blood-controls-and-keybindings), [Sportskeeda](https://www.sportskeeda.com/esports/how-revive-teammates-back-4-blood)
- Left 4 Dead 2: [Steam discussion](https://steamcommunity.com/app/550/discussions/0/1746720717334727574)
- Darktide: [Fatshark, reviving](https://forums.fatsharkgames.com/t/gripes-about-reviving/76361), [Fatshark, hold E](https://forums.fatsharkgames.com/t/hold-e-failure/67986)
- Helldivers 2: [wiki](https://helldivers.wiki.gg/wiki/Combat), [Steam discussion](https://steamcommunity.com/app/553850/discussions/0/4206994023682263092)
- Enshrouded: [Steam](https://steamcommunity.com/app/1203620/discussions/0/7599331177369738987), [Steam](https://steamcommunity.com/app/1203620/discussions/0/4339851480048153809)
- Path of Exile: [forum](https://www.pathofexile.com/forum/view-thread/3602014)
- Steam Input: [action set layers](https://partner.steamgames.com/doc/features/steam_controller/action_set_layers), [concepts](https://partner.steamgames.com/doc/features/steam_controller/concepts)

## Lifecycle
One press of a shared input on a connected client.

```mermaid
sequenceDiagram
    participant FrameN as Frame N (client)
    participant Facts as App facts
    participant Slot as input.resolves
    participant Input as Input stage, frame N+1
    participant Host as Host
    FrameN->>Facts: after tick loop: assist prediction, use availability, condition slots
    Facts->>Input: fact struct
    Facts->>Slot: write per-command booleans
    Note over Input: key-down buffered
    Input->>Input: snapshot(): effective priorities, pick, commit on the held input
    Input->>Host: one resolved command (use edge, reload level or assist level)
    Host->>Host: applies it; never re-resolves
    Note over Input: key-up: committed member lifts
```

## configure-command interactions
- This brief adds two fields to `configureCommand`'s settings and its TS and Luau types; a repeated command's replaced copy loses its priority with the rest of its settings.
- Ties and the "listed before unlisted" rule depend on list order being manifest order in both runtimes, which `configure-command` delivers.
- `configure-command/research.md` §Consumers and its Non-goals describe this draft with map-form examples, a `use`/`assist` boundary row and "later entry" rows. All are gone in this rewrite.
