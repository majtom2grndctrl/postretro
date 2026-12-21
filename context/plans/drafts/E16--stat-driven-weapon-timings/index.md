# E16--stat-driven-weapon-timings

Brief · resumable · Epic 16 · reads: `context/lib/scripting.md` §5, §11 (Adopters) · `context/lib/networking.md` §What gates, and what replicates instead, §Combat authority (Switches keep the client's order, Remote equip follows client ticks), §Version gates · `context/lib/entity_model.md` §Components (Weapon vocabulary) · read at 3a70974e2

**Sequence:** first stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). It may build beside `viewmodel-motion-layer`, which edits the same weapon descriptor and SDK types and sets the defaults of `lowerMs` and `raiseMs`; whichever lands second rebases. It lands before `E21--weapon-clips-and-hands`. `research.md` holds the verified facts, the derivation and the pinned orderings (P1–P17) that Acceptance rows cite.

## Problem
Requested capability (owner, 2026-12-20): gear and leveling should change how fast a player switches weapons and reloads, as they already change shields. `lowerMs`, `raiseMs` and `reloadMs` are plain numbers today, the same for every wielder. In co-op a client predicts its own switch while the host mirrors it from the host's copy of those numbers, so a duration that differs per player, or changes mid-session, would let the peers disagree about when a switch ends. When this is done, each of those fields takes a number or an expression over slots. The host evaluates it for whoever holds the weapon, so a player's gear and level, or an NPC's own state, set how long that wielder's next switch or reload takes. Both peers end every switch on the same client tick whatever changed in between, and a stat change never cancels or retimes anything in flight.

## Decisions
- **Layer placement.** An engine mechanism with authored policy, the pattern defense layers adopted (`scripting.md` §11, Adopters): a timing changes by derivation, never by a write verb, so gear and leveling raise a slot the expression reads and persistence and co-op stay single-source. Only the host evaluates, single player included (owner, 2026-12-20). A connected client evaluates nothing and receives no expression, so a fault warns only on the host (session).
- **Wielder scope.** An expression reads global store slots, the wielder's own `@state.*` and, for a player, that seat's per-owner values, host-local ones included (owner, 2026-12-20). It resolves against whoever holds the weapon, not the weapon's descriptor, so any weapon may name a per-owner slot (session). A layer parameter instead admits a per-owner read by its declaring descriptor, which a weapon cannot do: any weapon may reach a player or an NPC. A wielder with no seat reads the slot's declared default (session; Open questions).
- **Validation** (session, following layer parameters). A Boolean root, an engine `player.*` slot, a layer read, `byPlayer`, any other `@` name and an unknown slot each fail load before the mod commits, on first load and on reload, naming the descriptor and the authored key path. A literal outside its range fails load.
- **Results and faults.** A result rounds to the nearest whole millisecond, then clamps into the field's range (session). A fault, a non-finite result included, keeps that wielder's last good value and warns once per descriptor and field (owner, 2026-12-20). A hot reload rebinds and re-arms the warning (session). A plain number is never evaluated (owner, 2026-12-20).
- **When a value is current** (session). A host-started action reads the value as evaluated at the start of its tick, beside the layer step; a write after that shows at the next tick start. A weapon also evaluates at once, against the store as it stands, when it gains a wielder, when its wielder's seat binds and when a join seed writes a slot. A weapon nobody holds is never evaluated.
- **The timing belongs to the wielder** (owner, 2026-12-20). A dropped weapon takes the stats of whoever picks it up. It returns to its base when it changes hands, so it never carries the last wielder's value, a fault on the new wielder's first evaluation included (session). The base is the literal, or for an expression the field's default (session; Open questions).
- **One accessor** (owner, 2026-12-20). Every lower, raise and reload a peer starts reads its duration through the accessor reload reads today, where augments will also compose (roadmap, augments): the local player, NPCs, and a connected client's own switch. The recovery floor a raise sets reads the same value (session).
- **The start rule** (owner, 2026-12-20). The peer that starts an action latches its duration and sends it with the start. A switch latches, at the press, the lower it begins and the incoming weapon's raise; the raise that follows uses the latched number, never a fresh read. This holds for the host player and NPCs as for a client. A refusal, a drop that ends the switch, and teardown discard the latched raise with the switch. Reloads and NPC actions start on the host, so nothing new crosses the wire for them.
- **The host follows the declaration** (owner, 2026-12-20). For a remote player's switch the host times the repoint and the raise gate from the declared numbers and never from its own. It clamps each into the field's range and does not compare it with its own value: that would refuse an honest switch made as a stat changed. The client already owns its switch and declares its hits, and anti-cheat is a non-goal (`index.md` §4). This replaces "the outgoing weapon's lower duration fixes the repoint tick" in `networking.md` §Remote equip follows client ticks, and closes the `lowerMs` hot-reload mistiming `coop--host-switch-timing` left as a non-goal.
- **What each declaration carries** (session, from the rule above). A switch carries the latched duration of the lower running on the client at the press, and the target's raise latched at that press. A re-target mid-lower therefore repeats the running lower and carries its own raise (owner, 2026-12-20); the host reads that lower only when it must begin a fresh one. A resync starts no lower and no raise, carries zero for both, and the host reads neither.
- **Zero.** A declared or evaluated 0 behaves as the same authored number does today, for the lower, the raise or both.
- **Next action, never one in flight** (owner, 2026-12-20). A stat change moves nothing that has begun. Each shell of a per-shell reload is its own action, a re-target latches a new raise, and a switch pressed mid-raise begins a new lower. The owner sees a new value about one trip late; until then both peers use the old one.
- **Delivery to the owner.** The host sends each owner the evaluated lower and raise of every weapon it carries, to that owner only and outside the weapon's tuning row (owner, 2026-12-20). They ride the pawn's tuning payload in a block the pawn-tuning compare ignores (session): they arrive with the row that composes each weapon, so join, level change and pickup leave no moment where a client holds a weapon without its timings, and they drop with the payload at demotion and level unload. A change installs as an environment change does: it rebuilds no weapon and cancels no charge or burst. The row itself carries base numbers and never changes with a stat (session). No reload duration is sent: the client predicts no reload (session).
- **Docs.** `docs/scripting-reference.md` §`components.weapon` documents the timing fields as number or expression, with the scope, ranges, rounding and the fault rule.
- **Not doing.**
  - Client-predicted reloads, and server rewind.
  - Fire rate (owner, 2026-12-20) and `modeSwitchMs` (session, not separately ruled). The host judges each predicted shot's cadence, so fire rate is the harder case; the start rule can carry it later.
  - Melee attack speed: `E16--melee` adds it with the same start rule.
  - Stats beyond weapon timings (damage, spread): augments own the wider modifier system.
  - Timings for observers (session): a teammate sees the swap at the repoint, as now. `E21--weapon-clips-and-hands` owns what a remote pawn's weapon actions replicate.
  - A store slot or HUD read of an evaluated timing (session): nothing reads one.

### Scripting surface
```ts
import { defineEntity, defineMod, defineStore, read, state } from "postretro";

export const skills = defineStore({
  quickHands: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
  quickReload: { type: "number", default: 0, range: [0, 1], perOwner: true, persist: true, network: "ownerPrivate" },
});

// 0 to 1: a player's gear and level, plus the wielder's own haste.
const speed = read(skills.quickHands).plus(state("haste")).clamp(0, 1);

export const rifle = defineEntity({
  canonicalName: "rifle",
  components: {
    weapon: {
      /* … */
      lowerMs: 120,                               // a number, as before
      raiseMs: speed.times(-80).plus(160),        // 160 ms down to 80
      resource: {
        kind: "ammo", type: "bullets", magazine: 30, reserve: 90,
        reloadMs: read(skills.quickReload).times(-600).plus(1500),
      },
    },
  },
});

export default defineMod({ /* … */ stores: [skills], entities: [rifle] });
```

| Field | Accepts | Range, whole ms | Omitted |
|---|---|---|---|
| `lowerMs`, `raiseMs` | number or Number expression | [0, 60000] (session; Open questions) | the field's default |
| `resource.reloadMs` | number or Number expression | [1, 4294967295] | 1000 |

## Acceptance
Co-op rows run on the host/client harness `coop--host-switch-timing` built, under its conditioned-link profile unless a row says otherwise. "Stat" means a slot or `@state` value a fixture weapon's expression reads.

### Automated
Expression surface
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror, both resolve to the same weapon, and on a host the rifle's raise follows `quickHands` and `haste` and its reload follows `quickReload`.
- [ ] Both parsers accept a number and an expression in each timing field, and reject each case Validation lists with the descriptor and key path, on first load and on reload.
- [ ] A result past either end of its range clamps, and a fractional result rounds to the nearest millisecond.
- [ ] A fault keeps the wielder's last good value and warns once per descriptor and field; a hot reload re-arms the warning and moves no transition in flight. (P15)
- [ ] A connected client whose own copy of an expression would fault warns nothing and switches by the host's numbers.
- [ ] An all-literal weapon, and an expression weapon lying in the world, are evaluated on no tick. Regression guard: the all-literal weapon's switch and reload ticks are today's.

Host-started actions (single player, the host player, NPCs)
- [ ] A stat write that lands before a tick's evaluation changes a switch and a reload begun on that tick; one that lands later in the tick changes the next. (P1)
- [ ] A change mid-lower, mid-raise and mid-reload leaves that action's end tick where it was; the next action uses the new value.
- [ ] A change during a lower does not alter the raise that follows it. (P2)
- [ ] With a stat that shortens the raise, fire is admitted on the tick that raise ends, not when the base raise would have ended.
- [ ] A re-target mid-lower keeps the running lower's end and raises the new target by the value latched at the re-target; a switch pressed mid-raise lowers by the value at that press. (P3, P4)
- [ ] A switch refused at its begin, and one ended by dropping the outgoing weapon, leave no latched raise behind: the next switch raises by its own. (P17)
- [ ] A change between shells of a per-shell reload leaves the running shell's end and retimes the next. (P5)
- [ ] An NPC whose `@state` sets the stat lowers and raises at its value, changes speed on its next switch, and keeps the raise latched at the begin when a clip `swap` event ends the lower early.
- [ ] An NPC holding a weapon whose expression reads a per-owner slot takes that slot's declared default for the read.
- [ ] Zero behaves as an authored zero, for a lower, a raise and both, and when a change crosses between zero and non-zero from one switch to the next. (P9)

Co-op agreement
- [ ] With a stat change landing on each tick around a switch (before the press, during the lower, during the raise, after it), on a delayed and on a lossy link: both peers repoint and end the raise on the same client tick, the first shot after the raise is admitted, and a reload stamped on the raise's expiry tick starts nothing while one on the next tick starts. (P6, P16)
- [ ] A declaration whose numbers differ from the host's current values is accepted and timed by the declaration. (P7)
- [ ] An expression over a host-local per-owner slot sets a remote client's switch speed; the client never receives the slot.
- [ ] A timing change that reaches a client mid-charge, mid-burst, mid-lower and mid-raise cancels nothing, rebuilds no weapon and moves no end tick. (P14)
- [ ] A re-target mid-lower to a weapon with a different raise: the host repoints on the original tick, and its raise gate ends by the re-target's declared raise. (P3)
- [ ] A re-target that reaches the host after a forced repoint begins a fresh lower timed by its declared lower; both peers end on the re-target. (P8)
- [ ] A declared value past the range is clamped and the switch is still decided on its other merits. (P10)
- [ ] A resync repoints at once with no lower and no raise gate, whatever its duration fields hold. (P11)
- [ ] A remote player's reload runs for the host's evaluated value, a change mid-reload leaves its end, and the client's meter follows the host's samples.
- [ ] Both declaration kinds round-trip through the wire codec with their durations, and the wire version advances. The tuning epoch advances. A weapon row carries numbers only, never an expression, and is byte-equal before and after a stat change. A teammate's client receives none of the owner's timings.

Wielder and lifecycle
- [ ] A weapon dropped by a player with one stat and picked up by a player with another, and by an NPC, switches and reloads by the new wielder's value from its first action. When the new wielder's first evaluation faults, the weapon uses its base. (P12)
- [ ] After a join with a seed that sets the stat, after a level change that carries it, and after a respawn, the first switch runs at the stat's value on both peers. (P13)
- [ ] A weapon picked up mid-session reaches its owner's client with its timings in the payload that composes it, and the first switch to it uses them.
- [ ] After demotion and after level unload a client holds no timings from the earlier participation.

Measured
- [ ] Control bytes per second while a stat changes every tick, and the tick-start step's time with many NPCs carrying an expression weapon: measure and report.

### Manual
- [ ] Co-op playtest at realistic latency with a switch-speed and a reload-speed pickup: each takes effect on the next action, nothing hitches or cancels when it lands, and an allied NPC given the same stat shows it.
- [ ] `docs/scripting-reference.md` §`components.weapon` covers the timing fields as Decisions list, and every command and path in it works from an SDK bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Shape chosen:** evaluated values stored on the weapon instance, written by the host's evaluator and, on a connected client, by the payload install, so `effective()` keeps projecting them with no wielder argument. **Strongest rival:** timings as own-pawn snapshot record metadata, the assist pair table's channel. Rejected: a client can hold a weapon before its timings arrive, and it moves the snapshot version.
- **First slice:** declared durations alone, with literal weapons. Add the declaration fields, make the host mirror time from them, and run the `coop--host-switch-timing` harness with the host's own `lowerMs` and `raiseMs` forced to differ from the client's. That falsifies the riskiest assumption: that the host can drop its own numbers at every site without disturbing an ordering that brief pinned.
- **Seams, by symbol.** Raw reads to route through the accessor: `begin_wieldable_lower`, `begin_raising`, the cooldown clamp in `begin_wieldable_raise`, the `lower_ms == 0` test after `complete_reload_before_lower`. Host mirror: `apply` and `repoint` in netcode host_switch_timing.rs; `PendingLower` can hold the declared raise, and a re-target that keeps the parked repoint tick takes the new declaration's raise. The mirror's own `begin_wieldable_lower` should latch the declared lower too, so the host's `Lowering` state reports the client's duration.
- **The latched raise** has no home today: the raise is read at the repoint. `Inventory` beside `switch_target` is one place; the NPC equipment switch record is its twin. A re-target overwrites it.
- **Evaluation.** `DefenseParameters` is the precedent to investigate, not a mandate (`research.md` §What fits from defense layers). Hook beside `recharge_defense_layers`; on-demand sites are `acquire_wieldable`, inventory composition, the registry's seat-bind hook and `apply_host_join_seed`. NPC weapons live in the AI weapon controller, not the registry, so they need their own visit. An expression that reads only global slots can share one result per descriptor per tick, as a layer parameter does.
- **Payload.** `tuning_payload_for_pawn` builds rows from the weapon component, so the evaluated value must sit in fields the row does not read. `same_pawn_tuning` and `replace_client_tuning` are the precedent for a change that holds the tuning generation. Seat bind already precedes the participation-entry send.
- **Descriptor type.** `NumberOrIr` is `f32`; the timing fields are `u32`. `AmmoResource` is both the descriptor type and the row's `resource`, so splitting them may be needed to keep expressions off the wire.
- **Sibling fallout.** `viewmodel-motion-layer` research suggests pacing a client's reload dip from the row's `reload_ms`. That is the base once this lands; pace it from the host's progress samples.
- **Typedef fallout.** `primitives/mod.rs` field types, both SDK type files and the typedef fixtures.
- **Not verified:** that a join seed always writes before the seat binds; that `state(name)` composes with `NumberRef` methods in both runtimes as the example writes it.
- **Large files** this touches: `crates/postretro/src/main.rs`, `crates/netcode/src/lib.rs`, foundation `combat.rs`, sim `net_descriptor.rs`. Put the evaluator and the timings block in their own modules.
- **At promotion.** `scripting.md` §11 Adopters gains weapon timings and the wielder scope. `networking.md` gains the start rule and the timings block, and §Remote equip follows client ticks names the declaration as the source of both durations. `entity_model.md` Weapon vocabulary notes that timings follow the wielder.

## Open questions
Decisions and the field table carry each owner recommendation below until the owner rules.
- Range of `lowerMs` and `raiseMs`. Both accept any `u32` today, so "the field's range" bounds nothing, and a declared value large enough to wrap the client-tick range would order wrongly. Recommend [0, 60000], the cap `modeSwitchMs` and every activation duration use, for literals, results and declared values alike. It rejects a literal above 60000 that loads today. — owner — **blocks build**
- A per-owner read when the wielder has no seat: an NPC, or a pawn before its seat binds. Recommend the slot's declared default, so an NPC plays like a fresh player plus its own `@state`. The layer rule (keep the value in force) would pin an NPC to the base whatever the expression says. — owner — **blocks build**
- The base of an expression field. Recommend the field's default, as a layer parameter uses. It shows only when a wielder's first evaluation faults, and it is not a number the author wrote. — owner — **blocks build**
- Whether resends of a timing-only payload change need a rate cap. A stale value is safe under the start rule. — **delegated**: decide from the measured bytes.
- Which NPCs the tick-start evaluation may skip, such as a dormant one that can begin nothing, provided each evaluates before its next begin. — **delegated**
- Whether a literal weapon gets an entry in the timings block. — **delegated**

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| lower, raise | `lower_ms`, `raise_ms` | descriptor serde `"lowerMs"`, `"raiseMs"`: number or IR node. Tuning row `lower_ms`, `raise_ms`: number only | `lowerMs`, `raiseMs` | same | n/a |
| reload | `reload_ms` on the ammo resource | descriptor serde `"reloadMs"`: number or IR node. Tuning row: number only | `resource.reloadMs` | same | n/a |
| field type | `NumberOrIr`, or a whole-millisecond sibling | untagged number or IR node | `NumberValue` | `NumberValue` | n/a |
| declared durations | new fields on `ClientSwitchDeclaration` | bitcode, appended last | n/a | n/a | n/a |
| owner timings | new field on `TuningPayload` | `"wielder_timings"` | n/a | n/a | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example.

## Wire format
- **Switch declaration.** Bitcode owns the byte layout (`networking.md` §Wire/codec invariants); no manual layout. `ClientSwitchDeclaration` gains the lower and the raise as unsigned whole milliseconds, appended after `kind`. A field added to a shipped message advances `WIRE_VERSION` by one (48 at read). It is no new variant, so the application protocol and `SNAPSHOT_VERSION` stay.
- **Owner timings.** JSON inside the opaque tuning payload, as the rest of it. `wielder_timings` is an array parallel to `wieldables`, one entry per slot: `null` where the row's own numbers apply or the slot is empty, else the evaluated `lower_ms` and `raise_ms` as unsigned whole milliseconds. The pawn-tuning compare ignores it; the whole-payload resend compare does not. The tuning epoch advances by one (20 at read), so a stale peer is refused by epoch rather than by a missing key.
