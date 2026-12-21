# E16--stat-driven-weapon-timings

Seed `/draft-session` handoff, not yet a brief. Co-op design settled beside `viewmodel-motion-layer` at the owner's request. First stride of Epic 21's weapon-animation sequence: drafts once the motion layer is promoted, may build beside it, and lands before `E21--weapon-clips-and-hands`.

## Handoff
```markdown
Problem: Requested capability (owner, 2026-12-20): player stats such as gear or leveling should change weapon switch and reload speed, and later melee attack speed. Weapon durations are plain numbers today, the same for every wielder. In co-op a client predicts its switch, so a duration that varies per player must not let the two peers disagree on when the switch ends.
Outcome: A weapon timing is a number or an expression over slots. It follows the wielder, the animation follows it, and client and host never disagree about a transition in flight.
Read at: main d5567dead.
Verified facts: (by symbol or doc section)
  - Precedent: a defense-layer parameter is a literal or a Number expression over global slots, the entity's own per-entity state and, on a player, its seat's per-owner values. Only the host evaluates. "Leveling and gear raise a store slot the expression reads, so persistence and co-op stay single-source" (scripting.md §11, Adopters). Dash fields also take expressions, over a movement-local scope with no slots (movement.md).
  - A per-owner slot may be host-local or owner-private (scripting.md §5), so a client cannot always evaluate an expression that reads one.
  - A transition latches its duration when it begins (`state_total_ms`, weapon_stage/state.rs). `effective()` projects `lowerMs`, `raiseMs` and `reloadMs`. Reload reads it; `begin_raising` and both `wieldable_equip_ticks` calls in host_switch_timing.rs read the raw fields.
  - The client owns its switch and the host mirrors it in client ticks, computing the repoint and raise gate from its own copy of the durations (networking.md, Remote equip follows client ticks; netcode host_switch_timing.rs). A `lowerMs` change between the two begins mistimes one lower (done/coop--host-switch-timing, Non-goals).
  - `ClientSwitchDeclaration` carries `declaration_id`, `slot`, `client_tick`, `kind`: no duration.
  - The host resends the whole tuning payload when any field changes (`host_resend_changed_tuning`), and a client installing a changed weapon row calls `cancel_activation` (`apply_net_wieldable_tuning`). A stat riding that row would cancel a charge or burst in progress.
  - Reload runs on the host; a client is told its progress and predicts none of it. HUD meters take their slope from host samples, never local tuning (networking.md, Timed weapon meters).
  - NPC switches and reloads run on the host.
Not verified:
  - Which owner-private channel should carry the evaluated timings.
  - Where the evaluated value lives: `effective()` takes no wielder, and a weapon can change hands.
  - What a melee swing start will carry; that brief is not drafted.
Decisions (owner, 2026-12-20):
  - Every begin of a lower or raise reads its duration through one accessor, as reload does: players, NPCs and the host's mirror of a remote player. The stat applies there.
  - Only the host evaluates, as for defense layers, so an expression may read any slot the shield scope can, host-local ones included. NPCs read their own entity state, so an allied NPC can have stats too.
  - The host sends the owner its evaluated timings as owner-private values, outside the tuning row.
  - One rule: the peer that starts an action latches its duration and sends it with the start. A switch declaration carries the lower it began and the incoming weapon's raise, both latched at the press; the host uses those numbers and never its own. A melee swing will carry its playback rate the same way. Reloads and NPC actions start on the host, so nothing new crosses the wire for them.
  - The host bounds a declared duration to the field's valid range. It does not check it against its own value: that would refuse an honest switch made as a stat changed. The client already owns its switch and declares its hits, and anti-cheat is a non-goal (index.md §4).
  - A stat change affects the next action, never one in flight. The owner sees a new value about one trip late; until then both peers use the old one. Each shell of a per-shell reload is its own action.
  - A re-target mid-lower keeps the running lower and carries its own raise.
  - The timing belongs to the wielder: a dropped weapon takes the stats of whoever picks it up.
  - A plain number stays valid and is never evaluated per tick. A fault keeps the last good value and warns once.
  - First consumers: `lowerMs`, `raiseMs`, `reloadMs`. Melee attack speed joins with melee.
Non-goals:
  - Predicting reloads on the client.
  - Fire rate (owner, 2026-12-20) and `modeSwitchMs` (session, not separately ruled). The host judges each predicted shot's cadence, so fire rate is the harder case. The start rule must be able to carry it later.
  - Stats beyond weapon timings (damage, spread); augments own the wider modifier system.
  - Server rewind.
Proof:
  Automated:
    - A stat change landing on every tick around a switch, before, during and after, on a delayed and lossy link: both peers repoint and end the raise on the same client tick, and the first shot after the raise is admitted.
    - A stat change mid-charge or mid-burst cancels nothing.
    - A change mid-lower, mid-raise or mid-reload leaves that action's end where it was; the next one uses the new value.
    - A re-target mid-lower to a weapon with a different raise.
    - An expression over a host-local slot works for a remote client.
    - A dropped weapon picked up by a player with other stats, and by an NPC.
    - A respawn, a level change and a join seed each apply the stat from the first switch.
    - A declared duration out of range is bounded; a faulting expression keeps its last good value.
    - An all-literal weapon behaves and costs as before.
  Manual: a co-op playtest at realistic latency with a switch-speed and a reload-speed pickup.
Open owner questions: none yet.
Route: brief (likely resumable)
Why this route: a modder-facing expression surface, a wire change and a prediction contract.
Next action: draft after `viewmodel-motion-layer` is promoted (a Fable agent writes the first draft).
```
