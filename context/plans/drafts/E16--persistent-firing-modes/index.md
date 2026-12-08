# E16--persistent-firing-modes

Brief · resumable · draft, owner rulings of 2026-12-07 applied; owner API review pending · Epic 16 · reads: `context/lib/entity_model.md` §Components (Weapon activations, Weapon resources, Weapon vocabulary, Weapon mounts), §7c, `context/lib/scripting.md` §1, §2, §5, §11–12, `context/lib/input.md` §2, `context/lib/networking.md` §Combat authority, §Host input command queue, §Version gates · builds on `done/E16--player-events`, `done/E16--weapon-activations`, `done/E10--npc-weapon-mounts` · builds before `drafts/E10--npc-equipment-sets` · read at 822965ec9 · evidence: `research.md`

## Problem
A requested capability, anticipated by the owner for players; no modder has hit it yet. Activations describe single shots, bursts, held repetition and charge, but a weapon's primary and secondary are fixed. A player cannot switch a live weapon between authored configurations: semi, burst and auto, or a weapon mod that changes what alt-fire does. Designers want different blends: modes only, alt-fire only, later ADS only, or a mix. NPCs (enemies, friendlies, companions) meet the same limit: the limitator fires one rifle two ways and the arm-cannon mutant fires one cannon two ways, so each gun is two weapons with separate state, recovery and mount entries. Players must not fall behind NPCs, so both land together. When done:
- A designer declares attack modes once and attaches them to any weapon.
- A player changes the live weapon's mode by an authored input route, and each activation runs the selected mode's programs, on the host and in owner prediction alike.
- An NPC attack fires a named mode of its weapon. The limitator, the rifle squads and the arm-cannon mutant each carry one modal gun.

## Decisions
- **Mechanism, not policy.** The engine names no modes. Modes are authored descriptor data, validated at install in TypeScript and Luau; Rust runs the existing bounded activation language. No burst opcode, gameplay callback, state-store expression or runtime VM (`scripting.md` §1, `done/E16--weapon-activations`). Selection rules are engine policy on purpose: selection is predicted in-tick and ordered against starts, which deferred reactions cannot do (`scripting.md` §12).
- **A mode is a `defineAttackMode` handle, shared across weapons.** Named by its binding, as damage types and defense layers are (`scripting.md` §2); Luau passes the name. A weapon lists the modes it offers; a mode may serve any number of weapons, as a placement does (`defineWeaponPlacement`). Load learns modes from the weapons that list them, so a mode needs no `defineMod` registration. Two modes of one name fail load. Every reference takes the handle: a weapon's list and default, a `select` route, an NPC attack and a condition (`scripting.md` §1, Handles over strings).
- **A mode overrides primary, secondary, or both, and may scale reach.** An omitted lane falls back to the weapon's own action, so `primary` stays required and weapons without modes keep current behavior. A mode's `rangeScale` multiplies the weapon's `range` for that mode's shots; step shot scales compose on top. Every other combat base, the resource, reload, placement and bloom stay weapon-wide, and per-mode damage rides shot scales. Every mode spends the weapon's one resource and shares its one recovery (`entity_model.md` §Weapon resources).
- **Input is separate from what it does.** The engine adds one gameplay command, `attack_mode_cycle`, relevant when any weapon lists two or more modes. Independently, alt-fire routes per weapon or mode to a secondary activation, `attackMode.cycle()` or `attackMode.select(mode)`. Alt-fire stays relevant when any route uses it, amending `input.md` §2. The route set is closed and grows additively; ADS adds an `aim` route and its own command later.
- **One fresh press, one selection.** Holding never repeats. Cycle advances in list order and wraps. A target equal to the current mode is a no-op: no cue, no delay. A selector press consumes the same command's fresh primary and secondary starts, as secondary already wins simultaneous starts (`entity_model.md` §Weapon activations).
- **Applies only when idle; a busy press waits.** While charging, executing, reloading or in an equip transition, or on a fresh reload press's tick, a selector press sets the instance's one pending target. A cycle press advances from the pending target, so two presses step twice; `select` replaces it; a target equal to the current mode clears it. The pending target applies on the first idle tick, before that tick's start gate. This diverges on purpose from "blocked presses are consumed rather than queued" (`entity_model.md` §Weapon activations): a pending selection changes configuration and never fires a late shot. Recovery is not busy: selection during recovery, with an empty magazine or cell, or while overheated applies at once.
- **Pending is transient.** Switching away, drop, death, input suspension, disconnect, level change, despawn, hot replacement and restore discard a pending target and keep the applied mode. A cancel in the same command as a selector press wins and discards it.
- **Authored switch delay.** A weapon-wide flat stat `modeSwitchMs`, default 0, beside `raiseMs` and `lowerMs`. An applied change raises the shared recovery to at least that value; selection never clears or refunds recovery. As a flat stat it is a target for the future stat-modifier seam like any other.
- **Each activation captures its resolved action.** A start freezes the action it resolved, a per-weapon action identity built at install, not the mode, so modes sharing a lane's action never disagree. Charge release, later due shots, correction and delayed impacts use the captured action. A later selection or correction never retargets a live execution. Only a correction proving the owner started a different action cancels remaining predicted work; it never replays damage or resurrects a projectile.
- **Selection belongs to the weapon instance.** Not to the player, archetype or slot (`research/weapon-model.md` §2). Holster, drop, reacquire by any player and level carry keep the applied mode; despawn destroys it; a fresh spawn starts at the weapon's default. Death, suspension and disconnect cancel transient work and keep a retained instance's selection.
- **Restore and carry.** Serialization keeps the mode's name; restore validates it, rebuilds caches and never resumes a serialized execution. Hot replacement cancels execution and keeps a still-listed mode. A name the weapon no longer lists warns once and falls back to the default. The carried loadout gains each slot's mode name, amending "carried loadout keeps magazines only" (`entity_model.md` §Weapon resources).
- **Host-authoritative, owner-predicted, in-band.** A selection is a press: it rides the input command as a press-lane edge, as reload, use and drop do, observed before trim, delivered once, in client-tick order with activation starts and switches (`networking.md` §Host input command queue, §Combat authority). A press needs no declaration ids or rollback chain, which a switch-style declaration would add. Host and owner each hold the pending target and apply it on the same idle tick. The host's applied mode or refusal rides the reliable owner-outcome stream. Duplicate, stale or reordered requests cannot cycle twice, rewind a newer selection, or reach a replacement weapon or new owner. Modes reach the client only through host tuning; a HIT declaration cannot choose shot tuning.
- **Mode identity interns to a number.** The condition algebra is number and bool only, and a compared identity binds as an engine-interned number (`scripting.md` §11, decided there and built here). Each mode's name interns game-wide; the number is never authored, persisted or carried, follows host tuning in co-op, and an unlisted mode fails install, naming the condition.
- **The applied mode is an owner-private per-player value.** Per-player values are number or bool, so the value is the active weapon's interned mode. It joins `done/E16--player-events`' catalog through its one pawn-to-value lookup, repairs the owner on admission, resume and client re-materialization, and backs `attackMode.is(mode)` per player on the host and in `players().on`. The HUD reads local facts derived from the instance and installed tuning: the mode's name, label and icon, as `player.weaponResource` is local. The owner's HUD shows its prediction at once, a pending target included, and converges silently on correction.
- **One positioned cue per applied change.** It plays when the mode actually changes, not when a pending press is taken, at the pawn emitter, locally and to observers through a new observer weapon cue kind; acknowledgement never replays it. Refusal, no-op and a discarded pending target stay silent. Fire and impact cues keep their captured action's sounds.
- **NPC attacks fire a mode.** `defineAttack` gains `mode`, a mode its weapon lists; an attack naming none fires the weapon's default. An NPC keeps no selection: each start resolves its attack's mode and captures that action, so no mode carries from one attack to the next, no cue plays, and `modeSwitchMs` never applies. The NPC reach gate reads the weapon's `range` scaled by the attack's mode. A whiffed release cools down by its mode's primary recovery. Graph policy picks the attack (`entity_model.md` §7c).
- **One modal weapon is one identity.** One `mesh.mounts` entry (`done/E10--npc-weapon-mounts`), one `carries` guard and set entry under `drafts/E10--npc-equipment-sets`, one override under `drafts/descriptor-instance-overrides`.
- **First consumers migrate here.** The limitator and the rifle squads carry one modal rifle whose modes replace `enemy_rifle_burst` and `enemy_rifle_long`. The arm-cannon mutant carries one modal cannon whose modes replace `arm_cannon_burst` and `arm_cannon`. Every `content/` and test call site migrates in the same change (pre-stable, `index.md`). One recovery per gun changes their pacing; the manual check re-tunes it. A player fixture weapon proves the player route.
- **Bounds.** At most 16 modes per weapon. A Luau mode name is nonempty ASCII of at most 64 bytes in `[A-Za-z0-9_.:-]`. A default, a `select` target and an attack's mode must be listed by the weapon. Each mode's programs obey existing activation ceilings. Request retention is finite with a safe refusal policy; render-only frames advance no selection.
- **Retire the unused `FireMode` enum** in `combat.rs` and its test helpers.
- **Non-goals.**
  - An NPC choosing a mode on its own: its attack sets the mode, and graph policy picks the attack.
  - An NPC secondary lane: NPCs drive primary only (`AiWeaponControllers::advance_actor`), so an NPC attack reaches only its mode's `primary`.
  - Brain guards on an NPC's mode: no NPC keeps a selection to read.
  - ADS itself. This brief reserves the route; view, FOV and accuracy belong to the roadmap ADS item.
  - A stat-modifier or progression system: augments own modification and how it composes with modes.
  - Mode availability or unlocks. Additive later: cycle skips an unavailable mode, `select` refuses it.
  - Per-mode resources, reload, placement, damage bases or absolute range; per-mode commands or `select` on a dedicated binding; hold-to-cycle; more than one pending target.
  - A disk save-game. Component serde and carried loadouts are covered; general save/load stays an engine non-goal.
  - A reference weapon overhaul or a new HUD design.

### Scripting surface
Owner reviews this surface personally before promotion.
```ts
import { activation, attackMode, becomes, defineAttack, defineAttackMode, defineEntity, players } from "postretro";

const shot = activation.shot();
const wait = activation.wait;

// Shared across weapons, named by binding. Luau passes the name: defineAttackMode("burst", { … }).
export const semi = defineAttackMode({ label: "SEMI", icon: "ui/modes/semi.png" }); // the weapon's own lanes
export const burst = defineAttackMode({
  label: "BURST",
  primary: { trigger: "press", recoveryMs: 400, steps: [shot, wait(60), shot, wait(60), shot] },
});
export const auto = defineAttackMode({ label: "AUTO", primary: { trigger: "hold", recoveryMs: 90, steps: [shot] } });
export const launcher = defineAttackMode({
  label: "GL",
  secondary: { trigger: "press", recoveryMs: 900, steps: [shot] }, // alt-fire launches; `attack_mode_cycle` still leaves
});
export const longShot = defineAttackMode({ label: "LONG", rangeScale: 1.6, primary: { trigger: "hold", recoveryMs: 750, steps: [shot] } });

export const selectorRifle = defineEntity({
  canonicalName: "selector_rifle",
  components: {
    weapon: {
      // ...existing combat, resource and placement fields
      primary: { trigger: "press", recoveryMs: 120, steps: [shot] },
      secondary: attackMode.cycle(), // or attackMode.select(auto), or an activation
      modes: [semi, burst, auto, launcher],
      defaultMode: semi, // optional; the first listed mode otherwise
      modeSwitchMs: 250,
      sounds: { modeSelect: "weapons/selector_click" },
    },
  },
});

// An NPC attack fires a mode its weapon lists; omitted, the weapon's default.
const spray = defineAttack({ weapon: "npc_rifle", mode: burst /* positioning, draws, release… */ });

// Per player on the host, registered in defineMod({ playerEvents }): fires once for the changing player only.
export const onBurst = players().on(becomes(attackMode.is(burst)), [/* reactions */]);
```
Luau mirrors it with `Postretro.defineAttackMode("burst", { … })`, `Postretro.attackMode.*` and the same table shapes. HUD reads the active weapon's mode name, label and icon as local `player.weapon.*` facts.

## Acceptance
### Automated
**Authoring**
- [ ] The Scripting surface example installs as a TS fixture with an equivalent Luau fixture and lowers to the same descriptors. A missing default, `select` target or attack mode the weapon does not list, two modes of one name, more than 16 modes, an invalid mode program, an invalid `rangeScale` and an invalid `modeSwitchMs` each fail with a field path. Existing weapons and activation tests keep behavior unchanged.
- [ ] One mode listed by two weapons fires each weapon's own bases scaled by that mode; `attackMode.is(mode)` reads true for a player holding either weapon in it.

**Input composition**
- [ ] `attack_mode_cycle` is bound and listed only when a weapon lists two or more modes. Alt-fire is relevant when any route uses it and unbound when none does. Cycle on the command and on alt-fire wraps in order; `select` reaches its target. A held selector changes once; a no-op plays no cue and adds no delay. A selector press with a fresh primary on one tick selects once and fires nothing. A press and release between fixed ticks survive to the next real command.

**Gates, pending and delay**
- [ ] A press during charge, execution, reload, equip transition or a fresh-reload tick changes nothing until the first idle tick, then applies once, before that tick's start gate; the interrupted execution's remaining shots keep the old mode. Two cycle presses while busy step twice; `select` replaces the pending target; a target equal to the current mode clears it; a same-command cancel discards it. Switch-away, drop, death and suspension discard it with no change and no cue.
- [ ] Selection during recovery, depletion and lockout applies at once and preserves resources and bloom. With `modeSwitchMs` 0 the next start obeys only existing recovery. With a positive value, recovery becomes at least that value and is never shortened. Primary and secondary both obey it.

**Captured execution**
- [ ] Burst and charge started in one mode keep its program, scales and sounds through delayed outcomes after a selection change. A mode overriding only secondary leaves primary on the weapon's action. A mismatched authoritative mode cancels remaining prediction without replaying damage or resurrecting a projectile.

**Instance lifetime**
- [ ] Two instances of one weapon select independently. Holster, drop to another player, death, suspension and disconnect on retained instances (applied mode kept, pending discarded), a carried level transition, hot replacement and a component round-trip follow the stated policy. Despawn and reuse inherit nothing. A mode the weapon no longer lists defaults with one warning; serialized executions never resume.

**Co-op convergence**
- [ ] Host and client tests cover rapid select→fire, a press during a burst applied on the same idle tick on both, several changes before acknowledgement, refusal, duplicate, stale and reordered requests, admission and resume repair, client re-materialization after reacquire, differing local content, tick wrap and session replacement. Both sides agree on mode and host-authorized program; an old request never rewinds a newer selection.
- [ ] A selection press on an idle weapon followed by a primary start on the next client tick fires the new mode on the host and in owner prediction, under conditioned delay and while the host holds the start for cadence.

**Per-player value and presentation**
- [ ] On the host the applied mode reads per player. `players().on(becomes(attackMode.is(burst)))` fires once for the changing player only, on two weapons listing `burst` at different positions; a condition naming a mode no weapon lists fails install.
- [ ] HUD mode name, label and icon follow the active weapon on single player, host and connected owner, never another instance's, and show a pending target until it applies or is discarded.
- [ ] One applied change plays one positioned cue locally and to observers, at apply time; none plays on a pending press, acknowledgement, refusal or discard.

**NPC attacks**
- [ ] An NPC attack fires the mode it names. The reach gate passes a target inside the weapon's range scaled by that mode and refuses one past it, for a scale above 1 and below 1.
- [ ] Two attacks on one weapon in different modes, run in either order on one NPC, each fire their own mode and share the weapon's one resource and recovery. After an attack in another mode, an attack naming no mode fires the default, and a burst keeps its program to its last shot.
- [ ] An NPC start plays no selection cue and adds no `modeSwitchMs` delay. A whiffed release cools down by its mode's primary recovery.
- [ ] An attack naming a mode its weapon does not list, or a mode on a weapon without modes, rejects load in both runtimes, naming the attack.

**First consumers**
- [ ] The limitator and each rifle squad carry one modal rifle: `shoot` and `spray` fire three shots 120 ms apart and `longshot` one shot, each with today's damage, reach and projectile. The arm-cannon mutant's `shoot`, `spray` and `longshot` fire today's damage, reach, shot count and spacing from one modal cannon. Each modal gun has one `mesh.mounts` entry.
- [ ] No `content/` descriptor, test or doc names `enemy_rifle_burst`, `enemy_rifle_long` or `arm_cannon_burst`, and no code keeps the retired weapon fire-mode enum (a grep gate).

**Bounds and delivery**
- [ ] Boundary-size fixtures prove finite descriptor work and request retention. Render-only frames change no simulation state. SDK types, author docs and context contracts ship; author-doc commands run from an SDK bundle.

### Manual
- [ ] Conditioned-link co-op playtest at 150 ms RTT (`POSTRETRO_NET_LAG`): host and client switch semi, burst, auto and the launcher mode under load; selection feels immediate, firing matches the shown mode, and observers hear the cue.
- [ ] On a dev map, the limitator, a rifle squad and the arm-cannon mutant still sight and long-shoot a far target, and strafe, spray and aim-burst a near one. Their pacing under one shared recovery is re-tuned to read as before.

## Path
- Seams: `research.md` (re-read at 822965ec9).
  - Intake: `PressEdges` (`command_queue/press_edges.rs`) holds use and drop edges in hard-coded lanes; reload is a separate level lane on the same `PressGate`. `switch_gate` joins `order_gate`, so starts and presses after a retained switch wait for it.
  - Acknowledgement: `ActivationOutcome` on Input is the owner-outcome precedent; `PendingSwitchDeclaration` (`client_switch.rs`) is the precedent for several unacknowledged changes.
  - Capture: `ActivationCursor` stores a lane, not an action, and `advance_weapon_activation_with_shell_preemption` re-resolves `action_program` and `action_descriptor` from that lane every tick. Activation shot keys carry no action; host ordinal validation must use the captured action.
  - Recovery: `WEAPON_COOLDOWN_SLOT` and `reconcile_client_weapon_cooldown_from_slot_table` predict and correct cooldown.
  - Per-player value: `PlayerSlot` and `player_slot_value` (`scripting-core/src/player_slots.rs`), the catalog entry (`engine_state_catalog.rs`), `ReplicatedWireShape` (netcode `state_slots.rs`). `every_catalog_per_player_slot_has_a_per_pawn_source_of_its_type` rejects a non-number, non-bool slot. `PlayerSlot::ALL` is bounded at 32.
  - Interning: nothing in `foundation/src/ir/` interns identities today; `IrType` is number and bool.
  - Tuning and carry: `WieldableTuningPayload` carries primary and secondary descriptors (`TUNING_PAYLOAD_EPOCH` 19 at read); `CarriedState` and the exhaustive `carried_fields` in `seat.rs`.
  - Cues: `WeaponCueKind` is `Activate` and `Impact` only.
  - Relevance: `RelevanceFacts.secondary`, filled from `weapon.secondary.is_some()` in `app/bindings.rs` (`registry_facts`, `tuning_facts`).
  - NPC start: `advance_actor` starts only with no cursor, on `ActivationLane::Primary`, from a `WeaponAttackRequest` with no mode. Reach: `ResolvedProjectileAttack::range` reads the weapon's `range`; the gate is in `compute.rs`. Attack cooldown is keyed per attack name and set from the executed activation's recovery (`commit_attack_fire`); only the whiff path reads `cooldown_ms()`.
  - NPC mounts: `npc_muzzle_mount` and `validate_shared_attack_sockets` key on canonical weapon; each content pair already shares one model.
  - Authoring: `AttackParams.weapon` is a string; `validate_attacks` rejects `maxRange`, `damage`, `cooldownMs`, `queueRange` and `damageType` on a weapon attack. Binding-name insertion: `crates/script-compiler/src/lib.rs` (`defineDefenseLayer`, `defineAttackToken`).
- Shape chosen: modes as shared handles over per-weapon lanes, selection per instance through a press lane, capture at start. Strongest rival: modes as inline per-weapon objects with string ids; rejected for the type casts it forced and for strings shared across files.
- Rivals also rejected: secondary as an exclusive selector role (takes alt-fire from ADS, dual-wield and deployables); mode policy in script (reactions run at the frame-end drain without prediction); a switch-style declaration (ids and a rollback chain a press does not need).
- First slice: the descriptor plus a single-player cycle that captures the action at start, and one limitator attack firing a named mode. It falsifies the capture seam before any netcode.
- Files past ~800 lines this extends: `entities/src/components/weapon.rs`, `foundation/src/data_descriptors/types/combat.rs`, `netcode/src/client.rs`, `ai/src/brain_programs.rs`, `ai/src/compute.rs`. Split a cohesive block first where this adds one, behavior-preserving, own commit.

## Open questions
- `defineAttack`'s `weapon` is still a string, and `drafts/E10--npc-equipment-sets` retires it for a handle after this brief. Recommended: this brief retires it, since it touches the same call sites and a `mode` handle beside a string weapon reads inconsistently; equipment sets then finds it done. — owner — **blocks build**
- The modal rifle's and modal cannon's canonical names and default modes. — **delegated**
- Engine default bindings for `attack_mode_cycle`, keyboard and gamepad, conflict-free with existing defaults. — **delegated**
- Exact HUD fact names, observer cue kind spelling, and wire, snapshot, tuning and schema version bumps. — **delegated**

## Boundary inventory

| Name | Rust | Wire / tuning | TS | Luau |
|---|---|---|---|---|
| mode | descriptor mode, named | host tuning payload (epoch bump) | `defineAttackMode({…})`, binding name inserted at build; may be passed explicitly | `defineAttackMode("<name>", {…})` |
| weapon modes | mode list and default on the weapon descriptor | host tuning | `modes: [m…]`, `defaultMode: m` | same table |
| reach scale | per-mode scale on weapon `range` | host tuning | `rangeScale` | same |
| selector route | closed secondary variant | host tuning | `attackMode.cycle()`, `attackMode.select(m)` | `Postretro.attackMode.*` |
| cycle command | gameplay command | input command | `attack_mode_cycle` | same |
| switch delay | flat weapon stat | host tuning | `modeSwitchMs` | same |
| selection request | host-applied, client-tick ordered | input-command press edge; outcome on owner-outcome stream (wire bump) | n/a | n/a |
| applied mode | owner-private per-player value, interned number | owner-private state slot | read through `attackMode.is(m)` | same |
| mode condition | interned game-wide number; never persisted | follows host tuning | `attackMode.is(m)` → `BoolRef` | `Postretro.attackMode.is(m)` |
| mode name, label, icon | local derived facts | none | `player.weapon.*` | same |
| NPC attack mode | mode on attack params | n/a (host-only) | `defineAttack({ weapon, mode })` | same |
| select cue | observer weapon cue kind | reliable observer cue (wire bump) | `sounds.modeSelect` | same |
| carried mode | per-slot mode name in the carried loadout | none (host-local) | n/a | n/a |
