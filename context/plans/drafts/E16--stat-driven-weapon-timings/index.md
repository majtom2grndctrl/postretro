# E16--stat-driven-weapon-timings

Brief · resumable · Epic 16 · reads: `context/lib/scripting.md` §5, §11 (Adopters) · `context/lib/networking.md` §What gates, and what replicates instead, §Combat authority (Switches keep the client's order, Remote equip follows client ticks), §Version gates · `context/lib/entity_model.md` §Components · read at 3a70974e2

**Sequence:** first stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). It may build beside `viewmodel-motion-layer`, which sets the defaults of `lowerMs` and `raiseMs`; this brief adds only an upper bound to them. It lands before `E21--weapon-clips-and-hands`. `research.md` holds the verified facts, the derivation and the pinned orderings (P rows) that Acceptance cites.

## Problem
Requested capability (owner, 2026-12-20): gear and leveling should change how fast a player switches weapons and reloads, as they already change shields. Each weapon authors its `lowerMs`, `raiseMs` and `reloadMs`, and every wielder gets exactly those. In co-op the host mirrors a client's predicted switch from the host's copy of those numbers, so a duration that differs per player, or changes mid-session, would let the peers disagree about when a switch ends. When this is done, a player or NPC descriptor carries speed multipliers, each a number or an expression over slots, and every weapon that wielder carries takes its baseline divided by them. Whatever the stats do, both peers end a switch on the same client tick, and nothing in flight is cancelled or retimed. The one exception is today's: a re-target that reaches the host after a forced repoint ends later there, then converges.

## Decisions
- **Baseline on the weapon, multiplier on the wielder** (owner, 2026-12-20). `lowerMs`, `raiseMs` and `reloadMs` stay plain numbers. A wielder's descriptor carries a `weaponSpeed` block beside `health` and `movement`, with a `switch` and a `reload` entry, each a number or a Number expression; `switch` scales the lower and the raise alike (an NPC lower that a clip times excepted, Not doing), and an omitted block or entry is 1 (shape and names: session; Open questions). A weapon that changes hands takes the new wielder's speed and keeps nothing of the last.
- **Composition** (session; Open questions). A duration is the weapon's baseline divided by the wielder's speed, rounded to the nearest whole millisecond: 1 is today's timing, and 1.25 turns 1500 ms into 1200. Speed is held to [0.1, 10]. A 0 ms baseline stays 0. Any other composes to at least 1 ms and at most the field's upper bound, so a slow wielder never declares a lower or raise the host would clamp. Every lower, raise and reload composes this way, as does the minimum fire cooldown a raise sets on the incoming weapon. The baseline is the authored number after any per-weapon modifier: augments will change it there, and the wielder's speed divides outside, where `done/E16--ammo-resource` expected progression to act inside. Several bonuses on one wielder combine however the author's expression says.
- **Layer placement.** An engine mechanism with authored policy, as defense layers are (`scripting.md` §11, Adopters): a speed changes by derivation, never by a write verb. Only the host evaluates, single player included (owner, 2026-12-20). The expression never reaches a client, though movement's do: its inputs may be host-local slots (session).
- **Scope, validation and faults follow layer parameters** (session, except as tagged). The block's subject is its own entity, so the read scope, the load refusals and their messages apply unchanged: a player descriptor may read its seat's per-owner values, host-local ones included, and an NPC descriptor that does fails load. A literal outside the speed range fails load; a result outside it clamps. A fault keeps the wielder's last good speed and warns once per descriptor and entry (owner, 2026-12-20); before any good value that is 1. A plain number is never evaluated (owner, 2026-12-20). A hot reload rebinds and evaluates again.
- **Entries nothing uses** (session; Open questions). NPCs switch but never reload, so an NPC's `reload` entry warns once at load and does nothing. A block on a descriptor that is neither a player nor an NPC, such as a weapon, fails load.
- **When a speed is current** (session). The host evaluates each wielder's speeds at the start of its tick, beside the layer step, and at once on spawn, respawn, seat bind and a join seed write. A slot write later in a tick shows at the next tick start. Until a pawn's seat binds, an entry that reads a per-owner slot is 1.
- **The start rule** (owner, 2026-12-20). The peer that starts an action latches its duration and sends it with the start. A switch latches, at the press, the lower it begins and the incoming weapon's raise; the raise that follows uses the latched number. This holds for the host player and NPCs as for a client. A refusal of that switch, a drop that ends it, and teardown discard its latched raise. Reloads and NPC switches start on the host, so nothing new crosses the wire for them.
- **What a declaration carries** (session, from the start rule). The whole duration of the client's lower, whether this press began it or a re-target found it running, and the target's raise latched at this press. The host reads a re-target's lower only when it must begin a fresh one. A resync carries zero for both and the host reads neither.
- **The host follows the declaration** (owner, 2026-12-20). The host times a remote player's repoint and raise gate from the declared numbers, clamped into range, and never compares them with its own: that would refuse an honest switch made as a stat changed. A declared 0 behaves as an authored 0 does today. The client already owns its switch and declares its hits, and anti-cheat is a non-goal (`context/lib/index.md` §4). This replaces "the outgoing weapon's lower duration fixes the repoint tick" in `networking.md` §Remote equip follows client ticks, and closes the `lowerMs` hot-reload mistiming `coop--host-switch-timing` left as a non-goal.
- **Next action, never one in flight** (owner, 2026-12-20). A speed change moves nothing that has begun. Each shell of a per-shell reload is its own action, and a switch pressed mid-raise begins a new lower. The owning client learns a new speed about one trip late; until then its switches use the old one, and the host follows.
- **Delivery to the owning client.** The host sends each client its own pawn's evaluated switch speed, to that client only and outside the weapon tuning rows (owner, 2026-12-20). It is one pawn-level number in the pawn's tuning payload (session), so it arrives with the rows that compose the inventory and drops with them at demotion and level unload. A change to it rebuilds and cancels nothing. The client composes its lower and raise from it. No reload speed is sent: the client predicts no reload (session).
- **Docs.** `docs/scripting-reference.md` gains `components.weaponSpeed`: entries, composition, ranges, scope and the fault rule. §`components.weapon` calls its timings baselines.
- **Not doing.**
  - NPC reload and NPC pickup: neither exists (`E10--npc-equipment-sets`, Non-goals).
  - A faster clip for an NPC's lower (session). When a `wield` activity's clip times the hand swap, the swap waits for the clip's event (`done/E10--npc-equipment-sets`, owner, 2026-12-11), whatever the speed. The lower's timer still composes, and ends the lower when the NPC leaves that activity first. `E21--weapon-clips-and-hands` owns fitting the clip to the speed.
  - A speed for one weapon or weapon class (session): it waits for augments or a later filter on this block.
  - Fire rate (owner, 2026-12-20): the host judges each predicted shot's cadence, so it is the harder case.
  - `modeSwitchMs` (session, not separately ruled): `switch` covers changing weapons, not attack modes. A mode switch holds the next start, so it belongs with fire rate. The docs entry says so.
  - Melee attack speed: `E16--melee` adds an `attack` entry.
  - Client-predicted reloads, and server rewind.
  - Timings for observers (session): `E21--weapon-clips-and-hands` owns what a remote pawn's weapon actions replicate.
  - A store slot or HUD read of an evaluated speed (session): nothing reads one.

### Scripting surface
```ts
import { defineEntity, defineMod, defineStore, read } from "postretro";

export const skills = defineStore({
  quickHands: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
  quickReload: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    /* movement, health, … */
    weaponSpeed: {
      switch: read(skills.quickHands).plus(1),   // 1 to 2: up to twice as fast
      reload: read(skills.quickReload).plus(1),
    },
  },
});

// A number; reload omitted is 1.
export const veteran = defineEntity({
  canonicalName: "veteran",
  components: { /* behavior, equipment, … */ weaponSpeed: { switch: 1.25 } },
});

export default defineMod({ /* … */ stores: [skills], entities: [player, veteran] });
```

| Value | Accepts | Range | Omitted |
|---|---|---|---|
| `weaponSpeed.switch`, `weaponSpeed.reload` | number or Number expression | [0.1, 10] | 1 |
| composed or declared lower, raise | whole ms | [0, 60000]; also the range of an authored `lowerMs`, `raiseMs` | n/a |

## Acceptance
Co-op rows run on the host/client harness `coop--host-switch-timing` built, under its conditioned-link profile. "Stat" means a slot or `@state` value a fixture wielder's `weaponSpeed` reads.

### Automated
Surface
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror to the same descriptors. On a host the player's switch follows `quickHands` and its reload `quickReload`; the veteran switches at 1.25 and is evaluated on no tick.
- [ ] Both parsers accept a number and an expression in each entry. Each layer-parameter refusal (an NPC's per-owner read among them), a literal outside the speed range, a block on a weapon descriptor, and an authored `lowerMs` or `raiseMs` of 60001 fail load, on first load and on reload, with a message that locates the entry by descriptor and key path; 60000 loads. An NPC's `reload` entry loads with one warning.
- [ ] A result past either end of the speed range clamps. A fault keeps the last good speed, or 1 before any, and warns once per descriptor and entry. A hot reload evaluates again and moves no transition in flight.
- [ ] Regression guard: with both speeds at 1, omitted or authored, every switch and reload tick is today's, in single player and co-op.

Composition
- [ ] At a speed below and above 1, every weapon a wielder carries composes its lower and raise by `switch` and its reload by `reload`, each from its own baseline. A fractional quotient rounds to the nearest millisecond, a 0 ms lower or raise stays 0, a non-zero baseline never composes below 1 ms, and a quotient past the field's upper bound composes to that bound. (P8)
- [ ] With a speed that shortens the raise, fire is admitted on the tick that raise ends. The same holds after an earlier, slower raise of that weapon was cut short by a switch or a drop, for the same wielder or the next one; recovery the weapon still owes from its own shot holds. (P15)

Host-started actions (single player, the host player, NPCs)
- [ ] A stat write that lands before a tick's evaluation changes a switch and a reload begun on that tick; one that lands later changes the next. (P1)
- [ ] A change mid-lower, mid-raise, mid-reload and mid-shell leaves that action's end tick. The raise that follows a running lower keeps its latched duration; the next shell takes the new speed. (P2, P5)
- [ ] A re-target mid-lower keeps the running lower's end and raises the new target by the speed at the re-target; selecting the running target or the weapon in hand again changes neither the lower nor the latched raise; a switch pressed mid-raise lowers by the speed at that press. (P3, P4)
- [ ] A switch refused at its begin, and one ended by dropping the outgoing weapon, leave no latched raise behind. (P14)
- [ ] An NPC whose `switch` reads its own `@state`, seeded at spawn and later written by an impact policy, switches at the seeded speed, changes on its next switch, and keeps its latched raise when a clip `swap` event ends the lower. That event ends the lower on today's tick whatever the speed; when the NPC leaves the activity first, the lower ends on its composed timer.

Co-op agreement
- [ ] With a stat change landing on each tick around a switch, on a delayed and on a lossy link: both peers repoint and end the raise on the same client tick, the first shot after the raise is admitted, and a reload stamped on the raise's expiry tick starts nothing while one on the next tick starts. (P6, P13)
- [ ] The host times a switch from the declared pair: when it differs from the host's own composition; when the lower, the raise or both are 0, as an authored 0; and when either is past the range, clamped, with the switch still decided on its other merits. (P6, P8, P9)
- [ ] A `switch` expression over a host-local per-owner slot sets a remote client's switch speed; the client receives neither the slot nor the expression.
- [ ] A switch-speed change that reaches a client mid-charge, mid-burst, mid-lower and mid-raise cancels nothing, rebuilds no weapon and moves no end tick. (P12)
- [ ] A re-target mid-lower to a weapon with a different baseline raise: the host repoints on the original tick and its raise gate ends by the re-target's declared raise. The lower outlasts the round trip, so the superseded declaration's refusal lands before the repoint, and the client still raises by the re-target's latch. (P3, P18)
- [ ] A re-target that reaches the host after a forced repoint begins a fresh lower timed by its declared lower, and its raise gate ends by its declared raise. (P7)
- [ ] A resync repoints at once with no lower and no raise gate, whatever its duration fields hold. (P10)
- [ ] The declaration the shipped client sends, not one a fixture builds, carries the latched pair: for an ordinary switch, for a lower that ends on the press tick, and for a re-target. The shipped resync carries zero for both.
- [ ] A hot reload that changes a weapon's `lowerMs` and `raiseMs` mid-lower, for the host player, a client and an NPC: that lower and the raise after it keep the milliseconds latched at the press, and in co-op both peers end the raise on the same client tick. The next switch uses the new baselines. (P16)
- [ ] A remote player's reload runs for the host's composed value, and the client's meter follows the host's samples.
- [ ] Both declaration kinds round-trip through the wire codec with their durations; the wire version and the tuning epoch advance. A weapon row is byte-equal before and after a stat change. A teammate's client receives none of the owner's speed, and no client a reload speed.

Wielder and lifecycle
- [ ] A weapon dropped by a player with one stat and picked up by a player with another switches and reloads by the new wielder's speed from its first action, on both peers.
- [ ] After a join with a seed that sets the stat, after a level change that carries it, and after a respawn, the first switch runs at the stat's speed on both peers, whichever of the payload and the pawn's baseline lands first. After demotion and after level unload a client holds no switch speed from the earlier participation. (P11, P17)

Measured
- [ ] Control bytes per second while a stat changes every tick, and the tick-start step's time with many NPCs whose block holds an expression: measure and report.

### Manual
- [ ] Co-op playtest at realistic latency with a switch-speed and a reload-speed pickup: each takes effect on the next action across every carried weapon, nothing hitches or cancels when it lands, and an allied NPC whose `switch` reads a global slot the pickup also raises shows it.
- [ ] `docs/scripting-reference.md` covers `components.weaponSpeed` as Decisions list, and every command and path in it works from an SDK bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Strongest rival:** a general table of wielder modifiers keyed by stat, with switch and reload as its first entries. Rejected for now: its value is one ordering rule across fire rate, spread and damage, which nothing reads yet and which waits on open questions (`context/research/weapon-model.md` §9). `weaponSpeed` can grow entries without it.
- **First slice:** declared durations alone, with no `weaponSpeed` anywhere. Add the declaration fields, make the host mirror time from them, and run the `coop--host-switch-timing` harness with the host's `lowerMs` and `raiseMs` forced to differ from the client's. That falsifies the riskiest assumption: that the host can drop its own numbers at every site without disturbing an ordering that brief pinned.
- **Where the speeds live.** A component on the wielder entity beside its layers; a pawn and an NPC are both registry entities. On a connected client the pawn's switch speed comes from the payload, which can land before the pawn is armed. `DefenseParameters` is the precedent to investigate, not a mandate; hook beside `recharge_defense_layers` and at its on-demand sites.
- **Seams, by symbol.** Take every baseline from `effective()`, as reload does today, so a later augment reaches the lower and raise too. Begins that read raw fields and hold no wielder: `begin_wieldable_lower`, `begin_raising`, the cooldown clamp in `begin_wieldable_raise`, the `lower_ms == 0` test after `complete_reload_before_lower`. Passing the composed duration in from the caller is one way: local.rs holds the pawn, the AI weapon controller its NPC. Host mirror: `apply` and `repoint` in netcode host_switch_timing.rs; `PendingLower` can hold the declared raise, and the mirror's own `begin_wieldable_lower` should latch the declared lower. A raise's cooldown is a `max` on the weapon's one recovery timer, so a raise that is cut short needs its own share told apart (P15). The latched raise has no home today, since the raise is read at the repoint: `Inventory` beside `switch_target` is one place, the NPC equipment switch record its twin.
- **Payload.** `same_pawn_tuning` and `replace_client_tuning` are the precedent for a change that rebuilds nothing. Seat bind already precedes the participation-entry send. Sharing one composition function between peers is tidy, not required.
- **Not verified:** that a join seed always writes before the seat binds (the seed-write evaluation covers the other order); that `state(name)` composes with `NumberRef` methods in both runtimes, which the NPC `@state` fixture needs.
- **Large files** this touches: `crates/postretro/src/main.rs`, `crates/netcode/src/lib.rs`. Put the evaluator and the composition in their own modules.
- **At promotion.** `scripting.md` §11 Adopters gains weapon speed. `networking.md` gains the start rule as it applies to switches, and the switch-speed field, and §Remote equip follows client ticks names the declaration as the source of both durations. `entity_model.md` §Components gains the block.

## Open questions
Decisions and the table carry each recommendation until the owner rules.
- The block's name, entries and place: `components.weaponSpeed` with `switch` and `reload`, beside `health` and `movement`. Recommend as written: the block belongs to the wielder, and one `switch` entry keeps a lower and its raise in proportion. — owner — **blocks build**
- Direction and range of the number. Recommend a speed that divides the baseline: bigger is better, and 1.25 reads "25% faster", though it shortens a duration by a fifth. The alternative is a duration multiplier, where 0.8 does the same. Recommend [0.1, 10] for the range, wider than gear needs and safe to divide by. A weapon's own modifiers and the wielder's speed multiply (Composition); changing that later would rebalance mods. — owner — **blocks build**
- Range of `lowerMs` and `raiseMs`. Both accept any `u32` today, and a declared value large enough to wrap the client-tick range would order wrongly. Recommend [0, 60000], the cap `modeSwitchMs` and activation durations use, for authored, composed and declared values alike. It rejects a literal above 60000 that loads today. — owner — **blocks build**
- Entries nothing uses. Recommend a warning for an NPC's `reload`: one block value can then serve a player and an NPC, and the entry starts working if NPC reload is built. Recommend failing load for a block on a weapon or other descriptor, where it is a mistake. — owner — **blocks build**
- Whether resends of a speed-only payload change need a rate cap. — **delegated**: decide from the measured bytes.
- Which NPCs the tick-start evaluation may skip, such as a dormant one, provided each evaluates before its next begin. — **delegated**

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| speed block | new `Option` field on `EntityTypeDescriptor`, `weapon_speed` | descriptor serde `"weaponSpeed"` | `components.weaponSpeed` | same | n/a |
| entries | `switch`, `reload`: `NumberOrIr` | `"switch"`, `"reload"`: number or IR node | `NumberValue` | `NumberValue` | n/a |
| declared durations | new fields on `ClientSwitchDeclaration` | bitcode, appended last | n/a | n/a | n/a |
| owner switch speed | new field on `TuningPayload` | `"weapon_switch_speed"` | n/a | n/a | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example.

## Wire format
- **Switch declaration.** Bitcode owns the byte layout (`networking.md` §Wire/codec invariants); no manual layout. `ClientSwitchDeclaration` gains the lower and the raise as unsigned whole milliseconds, appended after `kind`. A field added to a shipped message advances `WIRE_VERSION` by one (48 at read). It is no new variant, so the application protocol and `SNAPSHOT_VERSION` stay.
- **Owner switch speed.** JSON inside the opaque tuning payload, as the rest of it: `weapon_switch_speed`, one number at pawn level, always present. The pawn-tuning compare ignores it; the whole-payload resend compare does not. The tuning epoch advances by one (20 at read), so a stale peer is refused by epoch rather than by a missing key.
