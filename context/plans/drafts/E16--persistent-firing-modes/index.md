# E16--persistent-firing-modes

Brief · resumable · draft, owner rulings of 2026-12-07 and 2026-12-08 applied, example moved to `configureCommand`; `/validate-plan` Direction sound at c13caa11; detail review round 3 run, owner items open · Epic 16 · reads: `context/lib/entity_model.md` §Components (Weapon activations, Weapon resources, Weapon vocabulary, Weapon mounts), §7c, `context/lib/scripting.md` §1, §2, §5, §11–12, `context/lib/input.md` §2, `context/lib/networking.md` §Combat authority, §Host input command queue, §Version gates · builds on `done/E16--player-events`, `done/E16--weapon-activations`, `done/E10--npc-weapon-mounts`, `done/configure-command` · builds before `drafts/E10--npc-equipment-sets` · read at 56d149ae · evidence: `research.md`

## Problem
A requested capability, anticipated by the owner for players; no modder has hit it yet. Activations describe single shots, bursts, held repetition and charge, but a weapon's primary and secondary are fixed. A player cannot switch a live weapon between authored configurations: semi, burst and auto; shock and corrosive; or a configuration that changes what alt-fire does. Augments, which modify the gun rather than offer a choice among configurations, stay roadmap work. Designers want different blends: modes only, alt-fire only, later ADS only, or a mix, and either a cycle or a binding per mode, as an elemental gun puts each element on its own D-pad direction. The damage-triangle playtest's shock and corrosive guns are two weapons for that reason. NPCs (enemies, friendlies, companions) meet the same limit: the limitator fires one rifle two ways and the arm-cannon mutant fires one cannon two ways, so each gun is two weapons with separate state, recovery and mount entries. Players must not fall behind NPCs, so both land together. When done:
- A designer declares attack modes once and attaches them to any weapon.
- A player changes the live weapon's mode by cycling, by a command per list position, or by an authored alt-fire route, and each activation runs the selected mode's programs, damage type and projectile, on the host and in owner prediction alike.
- An NPC attack fires a named mode of its weapon. The limitator, the rifle squads and the arm-cannon mutant each carry one modal gun.

## Decisions
- **Mechanism, not policy.** The engine names no modes. Modes are authored descriptor data, validated at install in TypeScript and Luau; Rust runs the existing bounded activation language. No burst opcode, gameplay callback, state-store expression or runtime VM (`scripting.md` §1, `done/E16--weapon-activations`). Selection rules are engine policy on purpose: selection is predicted in-tick and ordered against starts, which deferred reactions cannot do (`scripting.md` §12).
- **A mode is a `defineAttackMode` handle, shared across weapons.** Named by its binding, as damage types and defense layers are (`scripting.md` §2); Luau passes the name. A weapon lists the modes it offers; a mode may serve any number of weapons, as a placement does (`defineWeaponPlacement`). Load learns modes from the weapons that list them, so a mode needs no `defineMod` registration. Two declarations of one name are one mode when their contents are equal and fail load when they differ. A mode's identity is its handle; its index is its position in a weapon's list, counted from 1 as the index commands count, so a shared mode may sit at different indices on different weapons. Every reference by identity takes the handle: a weapon's list and default, a `select` route, an NPC attack and a condition (`scripting.md` §1, Handles over strings).
- **A mode overrides primary, secondary, or both, and may set reach, damage type and projectile.** An omitted lane falls back to the weapon's own action, so `primary` stays required and weapons without modes keep current behavior. A mode's `rangeScale` multiplies the weapon's `range` for that mode's shots; step shot scales compose on top. A mode's `damageType`, a type the mod lists, replaces the weapon's on every hit its shots deal, hitscan, projectile and splash, so the statuses that impact policies apply by type follow the mode (`entity_model.md` §Components, Defense layers and damage types, Status effects). A mode's `projectile`, with optional `splash`, makes every shot of that mode a projectile, on a hitscan weapon or in place of a projectile weapon's own, under the weapon-level rules: one pellet, and splash only on projectiles. Every other combat base, the resource, reload, placement and bloom stay weapon-wide, and per-mode damage rides shot scales. Every mode spends the weapon's one resource and shares its one recovery (`entity_model.md` §Weapon resources).
- **A mode resolves through the `effective()` seam.** Fire logic reads effective stats, never the raw descriptor (`research/weapon-model.md` §2, Stats resolve through a seam). `effective()` resolves a mode over the weapon's base: a player's instance its applied mode, an NPC start its attack's. A start captures what that resolution yields. Rolls and augments, when built, compose on the mode-resolved stats, so an augment applies in every mode without editing a reader again. The NPC reach gate, which reads the raw `range` today, reads the same resolution.
- **Input is separate from what it does.** The engine adds gameplay commands shaped like the wieldable ones (`input.md` §2): `cycle_attack_mode_next`, `cycle_attack_mode_previous`, and `select_attack_mode_1` through `select_attack_mode_10` by index. The cycle commands are relevant when any weapon lists two or more modes, and `select_attack_mode_N` when any lists N or more; authors set their default bindings with `configureCommand` entries in the manifest's `input.commands` list (`done/configure-command`), and players rebind them. The cycle commands are digital presses with no wheel default: the wheel stays with weapon switching, and a player may still bind a notch to one as a press. Independently, alt-fire routes per weapon or mode to a secondary activation, `attackMode.cycle()` or `attackMode.select(mode)`. Alt-fire stays relevant when any route uses it, amending `input.md` §2. The route set is closed and grows additively.
- **One fresh press, one selection.** Holding never repeats, and a held selector input stays inert after its selection until released, so a next mode that routes it to a hold activation does not fire. Cycle advances in list order, previous reverses it, and both wrap. A target equal to the current mode, an index the active weapon lacks, or any selector on a weapon without modes is a no-op and fully inert: no cue, no delay, no consumed fire. A press that changes the mode consumes the same command's fresh primary and secondary starts, as secondary already wins simultaneous starts (`entity_model.md` §Weapon activations). Selecting needs a life state that permits `Fire`, judged by the owner at the press, since selecting operates the weapon in hand; a transient fire block such as a vault does not stop it (`scripting.md` §12).
- **A selection applies on its press.** Idle or busy (charging, executing, recovering, reloading, raising or lowering, depleted or overheated), a selector press changes the mode of the weapon that tick's fire input reaches, on that tick. Capture keeps a burst or charge in flight on what it started with, so the next start uses the new mode. Nothing queues, and "blocked presses are consumed rather than queued" (`entity_model.md` §Weapon activations) holds unchanged.
- **Authored switch delay.** A weapon-wide flat stat `modeSwitchMs`, default 0, beside `raiseMs` and `lowerMs`, since whether a selector is instant or a thumb on a switch is each game's call. An applied change holds every new start on the weapon for at least that long after the press's client tick, on host and owner alike, on top of recovery: a live execution's later shots set recovery as today and never shorten the hold, and selection never clears or refunds recovery. A hold ends when its weapon leaves the holder's inventory, so a new holder is bound only by recovery.
- **Each activation captures what its mode contributes.** A start freezes the action it resolved, with its mode's reach scale, damage type, projectile and splash, never the mode itself. Charge release, later due shots, correction and delayed impacts use what was captured. A later selection or correction never retargets a live execution. Only a correction proving the owner started a different action cancels remaining predicted work; it never replays damage or resurrects a projectile.
- **Selection belongs to the weapon instance.** Not to the player, archetype or slot (`research/weapon-model.md` §2). Holster, drop, reacquire by any player and level carry keep the applied mode; despawn destroys it; a fresh spawn starts at the weapon's default. Death and suspension cancel transient work and keep the selection. Disconnect despawns the instance, and its mode rides the seat's carried loadout.
- **Restore and carry.** Serialization keeps the mode's name; restore rebuilds caches and never resumes a serialized execution, and hot replacement cancels execution and keeps a still-listed mode. The carried loadout gains each slot's mode name, so the mode rides the join seed, level starts, checkpoints, the disconnect harvest to a held-seat rejoin, the final character and character saves (`networking.md` §Session-state ledger, `scripting.md` §5), amending "carried loadout keeps magazines only" (`entity_model.md` §Weapon resources). Wherever a name arrives, one the weapon does not list, or none, falls back to the default with one warning.
- **The owner selects; the host converges.** Selection follows weapon switches: the client owns it and the host converges to it, never the reverse (`networking.md` §Combat authority). The owner applies a press at once, and the host applies it to the instance the owner wielded at that client tick, refusing nothing, whatever the pawn's life state by then; a mode that instance no longer lists is ignored. The owner keeps its prediction until the host has processed its latest selection press, so no earlier host value rewinds it. Per-slot host data names the host's instance beside its applied mode, and a connected client adopts that mode only when the named instance changes, as on a pickup or a join, never for an instance it already holds. So the first start after switching to a weapon picked up in another mode predicts it, and a tuning resend never undoes a pending selection. Modes reach the client only through host data; a HIT declaration cannot choose shot tuning.
- **A selection is an in-band press.** It rides the input command as a press-lane edge carrying the owner's resulting mode, as reload, use and drop ride, observed before trim, delivered once, in client-tick order with activation starts and switches (`networking.md` §Host input command queue). Carrying the result, not the step, lets the host converge to the owner's choice even where its own current mode differs.
- **Mode identity interns to a number.** The condition algebra is number and bool only, and a compared identity binds as an engine-interned number (`scripting.md` §11, decided there and built here). Each mode's name interns game-wide; the number is never authored, persisted or stored in the carried loadout, follows host tuning in co-op, and an unlisted mode fails install, naming the condition. Within a session interning only appends: a mode a hot reload removes keeps its number, so an in-flight press or a condition never names a different mode.
- **The applied mode is an owner-private per-player value.** Per-player values are number or bool, so the value is the active weapon's interned mode. It joins `done/E16--player-events`' catalog through its one pawn-to-value lookup, repairs the owner on admission and resume, and backs `attackMode.is(mode)` per player on the host and in `players().on`. The HUD reads local facts derived from the instance and installed tuning: the mode's name, index, label and icon, as `player.weaponResource` is local. The owner's HUD shows its prediction at once and converges silently on correction. The dev HUD shows the active weapon's mode label, the facts' first reader.
- **One positioned cue per applied change, for the owner only**, at the pawn emitter, at the press. Observers hear none, as for weapon switches today. Acknowledgement never replays it, and a no-op plays none. Fire and impact cues keep their captured action's sounds.
- **NPC attacks fire a mode.** `defineAttack` gains `mode`, a mode its weapon lists; an attack naming none fires the weapon's default. Its `weapon` takes the weapon's `defineEntity` value and the string form retires, since both fields name identities on the same call sites (`scripting.md` §1); `drafts/E10--npc-equipment-sets` finds it done. An NPC keeps no selection: each start resolves its attack's mode and captures that action, so no mode carries from one attack to the next, no cue plays, and `modeSwitchMs` never applies. The NPC reach gate reads the weapon's `range` scaled by the attack's mode. A whiffed release cools down by its mode's primary recovery.
- **One modal weapon is one identity.** One `mesh.mounts` entry (`done/E10--npc-weapon-mounts`), one `carries` guard and set entry under `drafts/E10--npc-equipment-sets`, one override under `drafts/descriptor-instance-overrides`. That draft's motivating pair, `enemy_rifle_burst` and `enemy_rifle_long`, retires here, so its Problem shrinks to one override of the modal rifle and is re-grounded when it resumes.
- **First consumers migrate here.** The limitator and the rifle squads carry one modal rifle whose modes replace `enemy_rifle_burst` and `enemy_rifle_long`. The arm-cannon mutant carries one modal cannon whose modes replace `arm_cannon_burst` and `arm_cannon`. The damage-triangle playtest's `arc_rifle` and `acid_rifle` become one elemental rifle with shock and corrosive modes, the player route's first consumer. A dev selector rifle with semi, burst, auto and a projectile mode, cycled on alt-fire, is the playtest's selector consumer. Every `content/` and test call site migrates in the same change (pre-stable, `index.md`). One recovery per gun changes the NPCs' pacing; the manual check re-tunes it.
- **Bounds.** At most 10 modes per weapon, so each has an index command. A Luau mode name is nonempty ASCII of at most 64 bytes in `[A-Za-z0-9_.:-]`. A default, a `select` target and an attack's mode must be listed by the weapon. Each mode's programs obey existing activation ceilings. Selection presses stay within the press lane's retention bound; render-only frames advance no selection.
- **Retire the unused `FireMode` enum** in `combat.rs` and its test helpers.
- **Non-goals.**
  - An NPC choosing a mode on its own: its attack sets the mode, and graph policy picks the attack (`entity_model.md` §7c).
  - An NPC secondary lane: NPCs drive primary only (`AiWeaponControllers::advance_actor`), so an NPC attack reaches only its mode's `primary`.
  - Brain guards on an NPC's mode: no NPC keeps a selection to read.
  - ADS itself. The closed route set grows an `aim` route later; view, FOV and accuracy belong to the roadmap ADS item.
  - A stat-modifier or progression system: augments own modification. This brief fixes only that they compose after the mode.
  - Mode availability or unlocks, additive later.
  - Per-mode hitscan presentation, such as an element's tracer or impact effect, and a hitscan mode on a projectile weapon: additive later.
  - Arcing or bouncing projectiles: projectiles fly straight today, and a mode's projectile takes whatever shapes the weapon-level one gains.
  - Commands that name a mode: the engine names no modes, index commands address list positions, and mod-defined commands are not built (`input.md` §2).
  - Saving a mode outside the carried loadout: general entity save/load stays an engine non-goal (`entity_model.md`).
  - A reference weapon overhaul or a new HUD design.

### Scripting surface
Owner reviews this surface personally before promotion.
```ts
import { activation, attackMode, becomes, defineAttack, defineAttackMode, defineEntity, defineMod, players } from "postretro";
import { corrosive, shock } from "./damage-types"; // defineDamageType handles the mod lists

const shot = activation.shot();
const wait = activation.wait;

// Shared across weapons, named by binding. Luau passes the name: defineAttackMode("burst", { … }).
// Identity is the handle; index is the position in a weapon's `modes`.
export const shockMode = defineAttackMode({ label: "SHOCK", icon: "ui/modes/shock.png", damageType: shock });
export const corrosiveMode = defineAttackMode({ label: "CORROSIVE", icon: "ui/modes/corrosive.png", damageType: corrosive });

// A weapon lists the modes it offers and names no keys or verbs. The engine's mode commands,
// `cycle_attack_mode_next`, `cycle_attack_mode_previous` and `select_attack_mode_1` … `_10`,
// act on whatever weapon is in hand; `configureCommand` entries set their default bindings (below).
export const elementalRifle = defineEntity({
  canonicalName: "elemental_rifle",
  components: {
    weapon: {
      // ...existing combat, resource and placement fields; damageType is the default for modes that set none
      primary: { trigger: "hold", recoveryMs: 110, steps: [shot] },
      modes: [shockMode, corrosiveMode], // select_attack_mode_1 reaches shockMode, select_attack_mode_2 corrosiveMode
      // No `secondary`: alt-fire does nothing on this gun, and the bound commands alone select its modes.
    },
  },
});

export const semi = defineAttackMode({ label: "SEMI", icon: "ui/modes/semi.png" }); // the weapon's own lanes
export const burst = defineAttackMode({
  label: "BURST",
  primary: { trigger: "press", recoveryMs: 400, steps: [shot, wait(60), shot, wait(60), shot] },
});
export const auto = defineAttackMode({ label: "AUTO", primary: { trigger: "hold", recoveryMs: 90, steps: [shot] } });
export const bolt = defineAttackMode({
  label: "BOLT",
  projectile: plasmaBolt, // a weapon `projectile` value; this mode's shots fly instead of hitting at once
  splash: plasmaSplash, // optional, a weapon `splash` value; splash needs a projectile
  primary: { trigger: "press", recoveryMs: 500, steps: [shot] },
});
export const longShot = defineAttackMode({ label: "LONG", rangeScale: 1.6, primary: { trigger: "hold", recoveryMs: 750, steps: [shot] } });

export const selectorRifle = defineEntity({
  canonicalName: "selector_rifle",
  components: {
    weapon: {
      // ...existing combat, resource and placement fields
      primary: { trigger: "press", recoveryMs: 120, steps: [shot] },
      // Optional, per weapon: here alt-fire cycles modes too. An activation makes alt-fire shoot instead,
      // and omitting it leaves alt-fire unused, as on the elemental rifle. The bound commands work in every case.
      secondary: attackMode.cycle(), // or attackMode.select(auto), or an activation
      modes: [semi, burst, auto, bolt],
      defaultMode: semi, // optional; the first listed mode otherwise
      modeSwitchMs: 250, // optional; 0 by default
      sounds: { modeSelect: "weapons/selector_click" },
    },
  },
});

// An NPC attack fires a mode its weapon lists; omitted, the weapon's default. `weapon` takes the handle.
const spray = defineAttack({ weapon: modalRifle, mode: burst /* positioning, draws, release… */ });

// Scripts read the mode but never select it: selection is predicted within the tick, and reactions run after it.
// Per player on the host, registered in defineMod({ playerEvents }): fires once for the changing player only.
export const onBurst = players().on(becomes(attackMode.is(burst)), [/* reactions */]);
```
```ts
// weapons/attack-modes.ts: the mode commands are engine verbs, configured like any other command, beside the
// weapons that use them. Each entry sets this game's defaults for a device class it names; players rebind
// every command, keyboard and mouse or gamepad, in the controls panel.
import { configureCommand } from "postretro";
export const cycleModeKey = configureCommand("cycle_attack_mode_next", { keyboardMouse: [{ input: "KeyT" }] }); // gamepad keeps the engine default
export const freeDpadLeft = configureCommand("cycle_wieldable_previous", { gamepad: [] }); // dpad_right still cycles weapons
export const selectMode1 = configureCommand("select_attack_mode_1", { keyboardMouse: [{ input: "KeyV" }], gamepad: [{ input: "dpad_left" }] });
export const selectMode2 = configureCommand("select_attack_mode_2", { keyboardMouse: [{ input: "KeyB" }], gamepad: [{ input: "dpad_down" }] });
```
```ts
// start-script.ts
export default defineMod({
  name: "Acme Elements", id: "acme.elements", version: "1.0.0",
  damageTypes: [shock, corrosive],
  input: { commands: [cycleModeKey, freeDpadLeft, selectMode1, selectMode2] },
  playerEvents: [onBurst],
});
```
Luau mirrors it with `Postretro.defineAttackMode("burst", { … })`, `Postretro.attackMode.*`, `Postretro.configureCommand` and the same table shapes. HUD reads the active weapon's mode name, index, label and icon as local `player.weapon.*` facts. `modalRifle` stands for an NPC weapon's `defineEntity` value; `plasmaBolt` and `plasmaSplash` for values shaped as a weapon's `projectile` and `splash`.

## Acceptance
### Automated
**Authoring**
- [ ] The Scripting surface example installs as a TS fixture with an equivalent Luau fixture and lowers to the same descriptors. A missing default, `select` target or attack mode the weapon does not list, two declarations of one name with different contents, more than 10 modes, a Luau mode name that is empty, over 64 bytes or outside the allowed characters, an invalid mode program, an invalid `rangeScale`, a `damageType` the mod does not list, an invalid mode `projectile` or `splash`, a mode `splash` whose shots are not projectiles, a mode `projectile` on a weapon firing more than one pellet and an invalid `modeSwitchMs` each fail with a field path; two declarations of one name with equal contents install as one mode. A `defineAttack` `weapon` given as a string fails in both runtimes. Existing weapons and activation tests keep behavior unchanged.
- [ ] One mode listed by two weapons, at different indices, fires each weapon's own bases scaled by that mode; `attackMode.is(mode)` reads true for a player holding either weapon in it. A step's range scale composes with the mode's reach scale on the shot's flight range.
- [ ] A mode's damage type reaches hitscan, projectile and splash hits, and an impact policy keyed on that type applies its status; a mode setting none deals the weapon's type. An NPC attack naming a mode with a damage type deals that type.
- [ ] A mode with its own projectile fires that projectile, with its splash, from a hitscan weapon, while the weapon's other modes stay hitscan; on a projectile weapon it replaces the weapon's projectile. An NPC attack naming such a mode fires its projectile.

**Input composition**
- [ ] The cycle commands are bound and listed only when a weapon lists two or more modes, with no wheel default, and `select_attack_mode_N` only when a weapon lists N or more. Alt-fire is relevant when any route uses it and unbound when none does. Next and previous wrap in order on the commands, and cycle on alt-fire wraps forward; `select` and an index command reach their target, and an index the active weapon lacks, or a weapon without modes, does nothing. A `configureCommand` entry binds an index command to a key and a gamepad button in TS and Luau, and a player rebinds it. A held selector changes once; a no-op plays no cue and adds no delay. A selector press with a fresh primary on one tick selects once and fires nothing. A press and release between fixed ticks survive to the next real command.
- [ ] A selector press that changes nothing, on the tick of a fresh primary press, fires the shot on host and owner, for the current index, a missing index, a weapon without modes, and next, previous and alt-fire's cycle on a weapon listing one mode.
- [ ] With alt-fire held through a cycle into a mode whose secondary is a hold activation, nothing fires until alt-fire is released and pressed again, on host and owner.
- [ ] A selection in a life state that refuses `Fire` is consumed without applying, on host and owner, with no cue; one in a life state that permits `Fire` but refuses weapon switching applies, and so does one during a fire-blocking vault.
- [ ] A selection pressed while the pawn may fire, which the host applies after downing the pawn behind a burst, applies, and host and owner settle on that mode (research O22).
- [ ] An alt-fire selector pressed during a fire-blocking vault and held past its end selects once, and the vault's opening neither selects again nor starts the new mode's alt-fire, on host and owner (research O14).
- [ ] Alt-fire held after making a selection stays inert through a switch to a weapon whose secondary is a hold activation, until released and pressed again (research O21).
- [ ] Several selector inputs on one fixed tick, including next and previous, an index command with a cycle, and alt-fire's route with a command, leave host and owner on one mode, with one cue and one hold when it differs from the tick's starting mode and none when it does not (research O15).
- [ ] On a connected client, the cycle and index commands and alt-fire follow the installed host tuning's mode counts and routes, including when local content lists fewer modes than the host's; alt-fire is relevant from a route only a mode sets, on a weapon with no secondary of its own, in single player and through host tuning.
- [ ] Installed in TS and Luau, the Scripting surface example's `configureCommand` entries bind as its comments state: KeyT cycles modes on keyboard and mouse while the gamepad keeps the engine default, `dpad_left` and `dpad_down` select modes 1 and 2 with no conflict, `cycle_wieldable_previous` is unbound on gamepad, and `dpad_right` still cycles weapons.

**Apply on press and delay**
- [ ] A press while idle, charging, executing, recovering, reloading, raising, lowering, depleted or overheated changes the mode on that tick, and the next start fires the new mode. Presses on consecutive ticks step twice. A selection leaves resources, bloom, reload progress and recovery unchanged, and a press on the same tick as a fresh reload or a cancel still applies.
- [ ] With the trigger held, a selection applies before that tick's start decision on host and owner: into a hold mode it starts that mode on the first tick its gates allow, on the same tick on both; into a press mode it fires nothing until a fresh press (research O3).
- [ ] A selection pressed on a switch's tick, with a zero and a positive lower time, and one pressed while lowering change the same instance on host and owner, and the other weapon keeps its mode (research O4).
- [ ] With `modeSwitchMs` 0 the next start obeys only existing recovery. With a positive value, no start in either lane comes sooner than that long after the press, including when a burst in flight sets recovery after the press; recovery is never shortened. The first start lands on the first tick at least that long after the press when no other gate holds it.
- [ ] A delay shorter than one tick holds the press's tick and admits a start on the next (research O11). A second applied selection during a hold holds starts until that long after the second press (research O12).
- [ ] A press the host applies after its tick resolved, behind a burst, holds starts to the same tick on host and owner, counted from the press's client tick (research O13).
- [ ] A selection with a positive switch delay and a drop on one tick leave the weapon with no hold: another player who picks it up and fires inside the delay fires on the first tick recovery allows, on the host and in their prediction (research O18).

**Captured execution**
- [ ] Burst and charge started in one mode keep its program, scales, damage type and sounds through delayed outcomes after a selection change; a projectile in flight keeps its mode's projectile, splash and damage type through its impact. A mode overriding only secondary leaves primary on the weapon's action. A host correction proving the owner started a different action cancels remaining prediction without replaying damage or resurrecting a projectile.
- [ ] A player shot in a mode with a reach scale flies exactly the weapon's range times that scale times its step's scale, each applied once, on host and owner, and an NPC shot in that mode flies the same range. A burst shot due after a selection into a mode with another reach scale, projectile or damage type fires with the started mode's, on host and owner (research O23).

**Instance lifetime**
- [ ] Two instances of one weapon select independently. Holster, drop to another player, death and suspension keep the applied mode, and a disconnect and rejoin into the held seat restores it; hot replacement and a component round-trip follow the stated policy. Despawn and reuse inherit nothing; serialized executions never resume.
- [ ] A selection and a drop pressed on one tick leave the dropped weapon in the selected mode for whoever picks it up, on host and owner alike (research O5).
- [ ] A weapon left in a non-default mode and picked up by a connected client into a holstered slot fires that mode on the client's first start after switching to it, with no correction.
- [ ] A connected client that drops a weapon and, on one tick, picks up another instance of the same weapon in another mode into the slot it left fires the picked-up instance's mode on its first start after switching to it, with no correction (research O16).
- [ ] A join seed, level transition and checkpoint that carry a holstered weapon in a non-default mode leave a connected client firing that mode on its first start after switching to it, with no correction.
- [ ] A carried mode survives a level transition, a checkpoint, a join seed, a disconnect and rejoin, and a character save round-trip. In each of these and in restore, a mode name the weapon does not list, or a missing one, falls back to the default with one warning. A character save written before a content change adds a mode ahead of the saved one restores the saved mode.
- [ ] A selection the host has not applied when a level transition, checkpoint, disconnect harvest or session end carries the loadout leaves host and owner on the carried mode in the next level, with no pending owner prediction; one applied on the exit tick is carried (research O6, O20).
- [ ] A trap whose weapon lists modes fires the weapon's default mode, including a default that overrides primary, with that mode's reach, damage type and projectile.

**Co-op convergence**
- [ ] Host and client tests cover rapid select→fire, a press during a burst, a press during a charge followed by its release (research O7), several selections before the host processes them, a press the host still holds behind a live execution or an older start after its client tick has resolved, a duplicated press, a press the host ignores because the instance no longer lists its mode, admission and resume repair, client re-materialization after reacquire, differing local content, tick wrap and session replacement. The host converges to the owner's selection and program; a host value from before the host processed the owner's latest press never rewinds the owner's prediction. After a press the host ignores, host and owner settle on the host's mode.
- [ ] A selection pressed during a burst the host started late, so the host applies it several ticks after resolving its tick, never returns the owner's mode, HUD or next start to the earlier value in between (research O1).
- [ ] Over a delayed link, switching between two weapons in different modes never gives the incoming weapon the outgoing weapon's mode on the owner, in its HUD or its next start (research O2).
- [ ] Two selections on consecutive ticks, and a selection followed by a host gravity change, each resend tuning before the host processes the owner's latest press; the owner keeps its predicted mode, HUD and live execution through each resend (research O17).
- [ ] Observers on the host and a connected client see a projectile fired in a mode with its own projectile in that mode's body, flight and impact, never the weapon's or another mode's, including after its shooter selects again while it flies.
- [ ] On a weapon with no switch delay, a selection press followed by a primary start on the next client tick fires the new mode on the host and in owner prediction, under conditioned delay and while the host holds the start for cadence.

**Per-player value and presentation**
- [ ] On the host the applied mode reads per player. `players().on(becomes(attackMode.is(burst)))` fires once for the changing player only, on two weapons listing `burst` at different positions; a condition naming a mode no weapon lists fails install.
- [ ] Switching to a weapon in burst fires the burst condition once at the host's repoint, switching between two weapons both in burst fires nothing, and an empty hand or a weapon without modes reads false for every mode (research O9).
- [ ] A host hot reload that removes one mode and adds another leaves every remaining mode's number unchanged; a condition or in-flight press naming the removed mode matches no other mode. A client that joins after such a reload selects each listed mode by index and cycle commands, and the host applies the mode it chose (research O19).
- [ ] HUD mode name, index, label and icon follow the active weapon on single player, host and connected owner, never another instance's, and show the owner's selection from the press. The dev HUD shows the label.
- [ ] One applied change plays one positioned cue for the owner at the press and none for observers. None plays on a no-op or on acknowledgement.

**NPC attacks**
- [ ] An NPC attack fires the mode it names. The reach gate passes a target inside the weapon's range scaled by that mode and refuses one past it, for a scale above 1 and below 1.
- [ ] An NPC attack in a mode with a reach scale above 1 hits a target the reach gate admits just inside the scaled range, and its shot flies that scaled range, not the weapon's own; the modal rifle's `longshot` reaches today's 20 m.
- [ ] Two attacks on one weapon in different modes, run in either order on one NPC, each fire their own mode and share the weapon's one resource and recovery. After an attack in another mode, an attack naming no mode fires the default, and a burst keeps its program to its last shot.
- [ ] An attack requested in one mode while its weapon runs another attack's burst starts nothing until that burst ends, the burst's shots count for the attack that started it, and the waiting attack then fires its own mode after the shared recovery (research O8).
- [ ] An NPC attack naming a mode whose primary is charged releases at that mode's full charge, not at the weapon's own primary's, including on a weapon whose own primary is uncharged.
- [ ] An NPC start plays no selection cue and adds no `modeSwitchMs` delay. A whiffed release cools down by its mode's primary recovery.
- [ ] An attack naming a mode its weapon does not list, or a mode on a weapon without modes, rejects load in both runtimes, naming the attack.

**First consumers**
- [ ] The limitator and each rifle squad carry one modal rifle: `shoot` and `spray` fire three shots 120 ms apart and `longshot` one shot, each with today's damage, reach and projectile. The arm-cannon mutant's `shoot`, `spray` and `longshot` fire today's damage, reach, shot count and spacing from one modal cannon. Each modal gun has one `mesh.mounts` entry.
- [ ] The elemental rifle's shock and corrosive modes deal today's `arc_rifle` and `acid_rifle` damage and types against the damage-triangle enemies, in TS content and the Luau fixture mod.
- [ ] The dev selector rifle cycles semi, burst, auto and its projectile mode on alt-fire, and each mode fires as authored.
- [ ] No `content/` descriptor, test, `docs/` page or `context/lib/` file names `enemy_rifle_burst`, `enemy_rifle_long`, `arm_cannon_burst`, `arc_rifle` or `acid_rifle`, no attack names the single-shot cannon unless it is the modal cannon, and no code keeps the retired weapon fire-mode enum (a grep gate; plans are exempt).

**Bounds and delivery**
- [ ] Selection presses past the retention bound leave host and owner on one mode within a round trip, and the next press converges the host (research O10).
- [ ] Boundary-size fixtures prove finite descriptor work and selection-press retention. Render-only frames change no simulation state. SDK types, author docs and context contracts ship; author-doc commands run from an SDK bundle.

### Manual
- [ ] Conditioned-link co-op playtest at 150 ms RTT (`POSTRETRO_NET_LAG`): host and client switch the dev selector rifle through semi, burst, auto and its projectile mode under load, and the elemental rifle's modes from D-pad index bindings; selection feels immediate, the owner hears the cue, and firing and damage type match the shown mode.
- [ ] On a dev map, the limitator, a rifle squad and the arm-cannon mutant still sight and long-shoot a far target, and strafe, spray and aim-burst a near one. Their pacing under one shared recovery is re-tuned to read as before.

## Path
- Seams: `research.md` (re-read at 822965ec9 and 56d149ae).
  - Intake: `PressEdges` (`command_queue/press_edges.rs`) holds use and drop edges in hard-coded lanes; reload is a separate level lane on the same `PressGate`. `switch_gate` joins `order_gate`, so starts and presses after a retained switch wait for it.
  - Owner convergence: `last_processed_client_tick` (`net/src/replication.rs`) is the resolved-command cursor, not proof a press applied: presses wait behind older starts, a live execution and retained switches (`activation_admission.rs`), and `press_stamped_mid_burst_waits_until_the_late_bursts_clock_reaches_it` delivers one resolutions after its tick. The owner needs a per-press acknowledgement or a host value stamped with the last applied selection, and a value that names the instance it describes, as the owner-private weapon projection carries its slot (`state_slots/owner_source.rs`). `PendingSwitchDeclaration` (`client_switch.rs`) is the precedent for several unacknowledged changes.
  - Carry: `CarriedState`, the exhaustive `carried_fields` in `seat.rs`, `harvest_pawn`, `CarriedLoadoutWire` and the join-seed check against the host's mod (`networking.md` §Session-state ledger) gain the mode name; the character save holds the same loadout.
  - Acquire: a connected client composes its first inventory from the first payload's slot names, then spawns a fresh local instance only when a slot's canonical name changes, and keeps and retunes a same-canonical instance, magazine and live timers included (`materialize_net_local_wieldable_inventory_from_tuning`, `net_descriptor.rs`). The host resends the whole tuning payload on any change (`netcode/src/lib.rs`), and a retune cancels the live activation, so a per-slot mode compared on every payload would cancel the owner's burst on each host selection.
  - Damage type: `WeaponDescriptor.damage_type` (`combat.rs`) types hitscan, projectile and splash hits today; each reader takes the captured type instead. `dev_weapons_name_their_damage_types` requires every dev weapon to name its own type, so the elemental rifle keeps a weapon-level one.
  - Projectile: `resolution`, `projectile` and `splash` sit on `WeaponDescriptor` and validate together (`weapon_validation.rs`: one pellet for a projectile, splash only on projectiles); the shot path (`sim/src/weapon/shot.rs`), the NPC path (`ai/src/brain_programs.rs`) and the tuning payload read them per weapon, and each must read them through the mode-resolved `effective()` and the capture instead. Remote projectile presentation resolves its descriptor from the class `projectile:<weapon canonical name>` (`descriptor_class.rs`, `projectile_presentation.rs`), so a mode's projectile needs the class to name the mode.
  - Commands: `Command::SelectWieldable1`…`10`, `CycleWieldableNext` and `CycleWieldablePrevious` (`postretro/src/input/commands.rs`) are the precedent for the index and cycle commands and their manifest IDs. Each new ID joins `COMMAND_IDS` (`sim/src/scripting/primitives/manifest.rs`), the `CommandId` union `configureCommand` types, under the drift guard beside the `Command` table. The wieldable cycle commands are `CommandKind::WheelNotch`; the mode cycle commands are digital, and a wheel notch bound to a digital command always presses (`player_activator`, `binding_table.rs`).
  - Vault: the vault gate hides and replays a fresh press held over it (`weapon/pawn_gate.rs`, `secondary_press_held_over_gate`), so a selector press must not replay.
  - Interning in co-op: host tuning carries descriptors, not an interning table, so a client joining after a host hot reload needs the host's numbers.
  - Capture: `ActivationCursor` stores a lane, not an action, and `advance_weapon_activation_with_shell_preemption` re-resolves `action_program` and `action_descriptor` from that lane every tick. Activation shot keys carry no action; host ordinal validation must use the captured action. A second reader sits outside that function: the NPC controller times an explicit charge release from the weapon's own primary program (`AiWeaponControllers::advance_actor`).
  - Recovery: `WEAPON_COOLDOWN_SLOT` and `reconcile_client_weapon_cooldown_from_slot_table` predict and correct cooldown.
  - Per-player value: `PlayerSlot` and `player_slot_value` (`scripting-core/src/player_slots.rs`), the catalog entry (`engine_state_catalog.rs`), `ReplicatedWireShape` (netcode `state_slots.rs`). `every_catalog_per_player_slot_has_a_per_pawn_source_of_its_type` rejects a non-number, non-bool slot. `PlayerSlot::ALL` is bounded at 32.
  - Interning: nothing in `foundation/src/ir/` interns identities today; `IrType` is number and bool.
  - Tuning: `WieldableTuningPayload` carries primary and secondary descriptors (`TUNING_PAYLOAD_EPOCH` 19 at read).
  - Relevance: `RelevanceFacts.secondary`, filled from `weapon.secondary.is_some()` in `app/bindings.rs` (`registry_facts`, `tuning_facts`); the cycle and index commands need the largest mode count beside it.
  - NPC start: `advance_actor` starts only with no cursor, on `ActivationLane::Primary`, from a `WeaponAttackRequest` with no mode. `resolve_projectile_attacks` (`brain_programs.rs`) disables an attack whose weapon is hitscan, so it must judge the attack's mode for an attack naming a hitscan weapon's projectile mode to resolve. Reach: `ResolvedProjectileAttack::range` reads the weapon's `range`; the gate is in `compute.rs`. Attack cooldown is keyed per attack name and set from the executed activation's recovery (`commit_attack_fire`); only the whiff path reads `cooldown_ms()`.
  - NPC mounts: `npc_muzzle_mount` and `validate_shared_attack_sockets` key on canonical weapon; each content pair already shares one model.
  - Authoring: `AttackParams.weapon` is a string the SDK passes through (`sdk/lib/data_script/attacks.ts`, `.luau`); `lowerMountReferences` (`sdk/lib/data_script.ts`) is the closest handle-lowering precedent. `validate_attacks` rejects `maxRange`, `damage`, `cooldownMs`, `queueRange` and `damageType` on a weapon attack. Binding-name insertion: `crates/script-compiler/src/lib.rs` (`defineDefenseLayer`, `defineAttackToken`).
- Shape chosen: modes as shared handles over per-weapon lanes, selection per instance through a press lane, applied on the press, capture at start. Strongest rival: each mode a sibling weapon and selection a weapon switch over the switch lane; rejected because siblings split the resource, recovery, mount and instance the Problem keeps on one gun.
- Rivals also rejected: each reader resolving the mode itself (an augment would edit every reader again; the `effective()` seam exists to prevent that); the NPC half carried by `drafts/descriptor-instance-overrides`, one identity per variant (the 2026-12-07 ruling lands players and NPCs together on one gun); secondary as an exclusive selector role (takes alt-fire from ADS, dual-wield and deployables); mode policy in script (reactions run at the frame-end drain without prediction); a switch-style declaration (ids and a rollback chain a press does not need).
- First slice: the descriptor plus a single-player cycle that captures the action at start, and one limitator attack firing a named mode. It falsifies the capture seam before any netcode.
- Files past ~800 lines this extends: `entities/src/components/weapon.rs`, `foundation/src/data_descriptors/types/combat.rs`, `netcode/src/client.rs`, `ai/src/brain_programs.rs`, `ai/src/compute.rs`. Split a cohesive block first where this adds one, behavior-preserving, own commit.

## Open questions
- The modal rifle's, modal cannon's, elemental rifle's and dev selector rifle's canonical names and default modes, and the selector rifle's projectile tuning. — **delegated**
- Engine default bindings for the cycle and index commands, keyboard and gamepad, conflict-free with existing defaults; an index command may ship unbound by default. — **delegated**
- Exact HUD fact names and wire, snapshot, tuning, schema and ledger-document version bumps. — **delegated**

## Boundary inventory

| Name | Rust | Wire / tuning | TS | Luau |
|---|---|---|---|---|
| mode | descriptor mode, named | host tuning payload (epoch bump) | `defineAttackMode({…})`, binding name inserted at build; may be passed explicitly | `defineAttackMode("<name>", {…})` |
| weapon modes | mode list and default on the weapon descriptor | host tuning | `modes: [m…]`, `defaultMode: m` | same table |
| reach scale | per-mode scale on weapon `range` | host tuning | `rangeScale` | same |
| mode damage type | per-mode damage type handle, overriding the weapon's | host tuning | `damageType: t` | `damageType = DamageTypes.t` |
| mode projectile | per-mode projectile and splash, overriding the weapon's resolution for that mode's shots | host tuning | `projectile`, `splash`, shaped as the weapon's | same |
| projectile class | replicated class naming the weapon and, for a mode's projectile, the mode | replicated descriptor class (wire bump) | n/a | n/a |
| selector route | closed secondary variant | host tuning | `attackMode.cycle()`, `attackMode.select(m)` | `Postretro.attackMode.*` |
| cycle commands | gameplay commands | input command | `cycle_attack_mode_next`, `cycle_attack_mode_previous`, `CommandId` members `configureCommand` takes | same, through `Postretro.configureCommand` |
| index commands | gameplay commands, index 1–10 | input command | `select_attack_mode_1` … `select_attack_mode_10` | same |
| switch delay | flat weapon stat | host tuning | `modeSwitchMs` | same |
| selection press | owner-applied, host converges, client-tick ordered | input-command press edge carrying the resulting mode's interned number (wire bump) | n/a | n/a |
| applied mode | owner-private per-player value, interned number | owner-private state slot | read through `attackMode.is(m)` | same |
| mode condition | interned game-wide number; never persisted | follows host tuning | `attackMode.is(m)` → `BoolRef` | `Postretro.attackMode.is(m)` |
| mode name, index, label, icon | local derived facts | none | `player.weapon.*` | same |
| NPC attack mode | mode on attack params | n/a (host-only) | `defineAttack({ weapon, mode })` | same |
| attack weapon | canonical name | n/a (host-only) | weapon `defineEntity` value; a string fails | same |
| acquired mode | host's instance and its applied mode, per slot | beside the slot's wieldable data; the client adopts the mode only when the instance changes (epoch bump) | n/a | n/a |
| select cue | owner-local positioned cue | none | `sounds.modeSelect` | same |
| carried mode | per-slot mode name in the carried loadout | `CarriedLoadoutWire` per-slot name (wire bump); character save | n/a | n/a |
