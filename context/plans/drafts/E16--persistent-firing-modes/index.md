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
- **A selection applies on its press.** Idle or busy (charging, executing, recovering, reloading, raising or lowering, depleted or overheated), a selector press changes the mode of the weapon that tick's fire input reaches, on that tick. Capture keeps a burst or charge in flight on the action it started with, so the next start uses the new mode. Nothing queues, and "blocked presses are consumed rather than queued" (`entity_model.md` §Weapon activations) holds unchanged.
- **Authored switch delay.** A weapon-wide flat stat `modeSwitchMs`, default 0, beside `raiseMs` and `lowerMs`. An applied change holds every new start on the weapon for at least that long after the press, on top of recovery: a live execution's later shots set recovery as today and never shorten the hold, and selection never clears or refunds recovery. As a flat stat it is a target for the future stat-modifier seam like any other.
- **Each activation captures its resolved action.** A start freezes the action it resolved, a per-weapon action identity built at install, not the mode, so modes sharing a lane's action never disagree. Charge release, later due shots, correction and delayed impacts use the captured action. A later selection or correction never retargets a live execution. Only a correction proving the owner started a different action cancels remaining predicted work; it never replays damage or resurrects a projectile.
- **Selection belongs to the weapon instance.** Not to the player, archetype or slot (`research/weapon-model.md` §2). Holster, drop, reacquire by any player and level carry keep the applied mode; despawn destroys it; a fresh spawn starts at the weapon's default. Death, suspension and disconnect cancel transient work and keep a retained instance's selection.
- **Restore and carry.** Serialization keeps the mode's name; restore rebuilds caches and never resumes a serialized execution, and hot replacement cancels execution and keeps a still-listed mode. The carried loadout gains each slot's mode name, so the mode rides the join seed, level starts, checkpoints, the final character and character saves (`networking.md` §Session-state ledger, `scripting.md` §5), amending "carried loadout keeps magazines only" (`entity_model.md` §Weapon resources). Wherever a name arrives, one the weapon does not list, or none, falls back to the default with one warning.
- **The owner selects; the host converges.** Selection follows weapon switches: the client owns it and the host converges to it, never the reverse (`networking.md` §Combat authority). The owner applies a press at once, and the host applies it to the instance the owner wielded at that client tick, refusing nothing; a mode that instance no longer lists is ignored. The owner keeps its prediction until the host has processed its latest selection press, so no earlier host value rewinds it. Modes reach the client only through host tuning; a HIT declaration cannot choose shot tuning.
- **A selection is an in-band press.** It rides the input command as a press-lane edge carrying the owner's resulting mode, as reload, use and drop ride, observed before trim, delivered once, in client-tick order with activation starts and switches (`networking.md` §Host input command queue). Carrying the result, not the step, lets the host converge to the owner's choice even where its own current mode differs.
- **Mode identity interns to a number.** The condition algebra is number and bool only, and a compared identity binds as an engine-interned number (`scripting.md` §11, decided there and built here). Each mode's name interns game-wide; the number is never authored, persisted or stored in the carried loadout, follows host tuning in co-op, and an unlisted mode fails install, naming the condition.
- **The applied mode is an owner-private per-player value.** Per-player values are number or bool, so the value is the active weapon's interned mode. It joins `done/E16--player-events`' catalog through its one pawn-to-value lookup, repairs the owner on admission, resume and client re-materialization, and backs `attackMode.is(mode)` per player on the host and in `players().on`. The HUD reads local facts derived from the instance and installed tuning: the mode's name, label and icon, as `player.weaponResource` is local. The owner's HUD shows its prediction at once and converges silently on correction.
- **One positioned cue per applied change**, at the pawn emitter. The owner hears it at the press; observers hear it when the host applies the change, through a new observer weapon cue kind. Acknowledgement never replays it; a no-op plays none, and the host plays none for a press it ignores. Fire and impact cues keep their captured action's sounds.
- **NPC attacks fire a mode.** `defineAttack` gains `mode`, a mode its weapon lists; an attack naming none fires the weapon's default. An NPC keeps no selection: each start resolves its attack's mode and captures that action, so no mode carries from one attack to the next, no cue plays, and `modeSwitchMs` never applies. The NPC reach gate reads the weapon's `range` scaled by the attack's mode. A whiffed release cools down by its mode's primary recovery.
- **One modal weapon is one identity.** One `mesh.mounts` entry (`done/E10--npc-weapon-mounts`), one `carries` guard and set entry under `drafts/E10--npc-equipment-sets`, one override under `drafts/descriptor-instance-overrides`.
- **First consumers migrate here.** The limitator and the rifle squads carry one modal rifle whose modes replace `enemy_rifle_burst` and `enemy_rifle_long`. The arm-cannon mutant carries one modal cannon whose modes replace `arm_cannon_burst` and `arm_cannon`. Every `content/` and test call site migrates in the same change (pre-stable, `index.md`). One recovery per gun changes their pacing; the manual check re-tunes it. A player fixture weapon proves the player route.
- **Bounds.** At most 16 modes per weapon. A Luau mode name is nonempty ASCII of at most 64 bytes in `[A-Za-z0-9_.:-]`. A default, a `select` target and an attack's mode must be listed by the weapon. Each mode's programs obey existing activation ceilings. Selection presses stay within the press lane's retention bound; render-only frames advance no selection.
- **Retire the unused `FireMode` enum** in `combat.rs` and its test helpers.
- **Non-goals.**
  - An NPC choosing a mode on its own: its attack sets the mode, and graph policy picks the attack (`entity_model.md` §7c).
  - An NPC secondary lane: NPCs drive primary only (`AiWeaponControllers::advance_actor`), so an NPC attack reaches only its mode's `primary`.
  - Brain guards on an NPC's mode: no NPC keeps a selection to read.
  - ADS itself. The closed route set grows an `aim` route later; view, FOV and accuracy belong to the roadmap ADS item.
  - A stat-modifier or progression system: augments own modification and how it composes with modes.
  - Mode availability or unlocks. Additive later: cycle skips an unavailable mode, `select` refuses it.
  - Per-mode resources, reload, placement, damage bases or absolute range; per-mode commands or `select` on a dedicated binding, since the engine names no modes and its one command cycles; hold-to-cycle.
  - Saving a mode outside the carried loadout: general entity save/load stays an engine non-goal (`entity_model.md`).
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
- [ ] The Scripting surface example installs as a TS fixture with an equivalent Luau fixture and lowers to the same descriptors. A missing default, `select` target or attack mode the weapon does not list, two modes of one name, more than 16 modes, a Luau mode name that is empty, over 64 bytes or outside the allowed characters, an invalid mode program, an invalid `rangeScale` and an invalid `modeSwitchMs` each fail with a field path. Existing weapons and activation tests keep behavior unchanged.
- [ ] One mode listed by two weapons fires each weapon's own bases scaled by that mode; `attackMode.is(mode)` reads true for a player holding either weapon in it. A step's range scale composes with the mode's reach scale on the shot's flight range.

**Input composition**
- [ ] `attack_mode_cycle` is bound and listed only when a weapon lists two or more modes. Alt-fire is relevant when any route uses it and unbound when none does. Cycle on the command and on alt-fire wraps in order; `select` reaches its target. A held selector changes once; a no-op plays no cue and adds no delay. A selector press with a fresh primary on one tick selects once and fires nothing. A press and release between fixed ticks survive to the next real command.

**Apply on press and delay**
- [ ] A press while idle, charging, executing, recovering, reloading, raising, lowering, depleted or overheated changes the mode on that tick, and the next start fires the new mode. Presses on consecutive ticks step twice. A selection leaves resources, bloom, reload progress and recovery unchanged, and a press on the same tick as a fresh reload or a cancel still applies.
- [ ] With the trigger held, a selection applies before that tick's start decision on host and owner: into a hold mode it starts that mode on the first tick its gates allow, on the same tick on both; into a press mode it fires nothing until a fresh press (research O3).
- [ ] A selection pressed on a switch's tick, with a zero and a positive lower time, and one pressed while lowering change the same instance on host and owner, and the other weapon keeps its mode (research O4).
- [ ] With `modeSwitchMs` 0 the next start obeys only existing recovery. With a positive value, no start in either lane comes sooner than that long after the press, including when a burst in flight sets recovery after the press; recovery is never shortened.

**Captured execution**
- [ ] Burst and charge started in one mode keep its program, scales and sounds through delayed outcomes after a selection change. A mode overriding only secondary leaves primary on the weapon's action. A host correction proving the owner started a different action cancels remaining prediction without replaying damage or resurrecting a projectile.

**Instance lifetime**
- [ ] Two instances of one weapon select independently. Holster, drop to another player, death, suspension and disconnect on retained instances keep the applied mode; hot replacement and a component round-trip follow the stated policy. Despawn and reuse inherit nothing; serialized executions never resume.
- [ ] A selection and a drop pressed on one tick leave the dropped weapon in the selected mode for whoever picks it up, on host and owner alike (research O5).
- [ ] A carried mode survives a level transition, a checkpoint, a join seed and a character save round-trip. In each of these and in restore, a mode name the weapon does not list, or a missing one, falls back to the default with one warning.
- [ ] A selection the host has not applied when a level transition, checkpoint or session end carries the loadout leaves host and owner on the carried mode in the next level, with no pending owner prediction; one applied on the exit tick is carried (research O6).

**Co-op convergence**
- [ ] Host and client tests cover rapid select→fire, a press during a burst, a press during a charge followed by its release (research O7), several selections before the host processes them, a press the host still holds behind a live execution or an older start after its client tick has resolved, a duplicated press, a press the host ignores because the instance no longer lists its mode, admission and resume repair, client re-materialization after reacquire, differing local content, tick wrap and session replacement. The host converges to the owner's selection and program; a host value from before the host processed the owner's latest press never rewinds the owner's prediction. After a press the host ignores, host and owner settle on the host's mode and observers hear no cue.
- [ ] A selection pressed during a burst the host started late, so the host applies it several ticks after resolving its tick, never returns the owner's mode, HUD or next start to the earlier value in between (research O1).
- [ ] Over a delayed link, switching between two weapons in different modes never gives the incoming weapon the outgoing weapon's mode on the owner, in its HUD or its next start (research O2).
- [ ] A selection press followed by a primary start on the next client tick fires the new mode on the host and in owner prediction, under conditioned delay and while the host holds the start for cadence.

**Per-player value and presentation**
- [ ] On the host the applied mode reads per player. `players().on(becomes(attackMode.is(burst)))` fires once for the changing player only, on two weapons listing `burst` at different positions; a condition naming a mode no weapon lists fails install.
- [ ] Switching to a weapon in burst fires the burst condition once at the host's repoint, switching between two weapons both in burst fires nothing, and an empty hand or a weapon without modes reads false for every mode (research O9).
- [ ] HUD mode name, label and icon follow the active weapon on single player, host and connected owner, never another instance's, and show the owner's selection from the press.
- [ ] One applied change plays one positioned cue: for the owner at the press, for observers when the host applies it. None plays on a no-op or on acknowledgement, and none reaches observers for a press the host ignores.

**NPC attacks**
- [ ] An NPC attack fires the mode it names. The reach gate passes a target inside the weapon's range scaled by that mode and refuses one past it, for a scale above 1 and below 1.
- [ ] Two attacks on one weapon in different modes, run in either order on one NPC, each fire their own mode and share the weapon's one resource and recovery. After an attack in another mode, an attack naming no mode fires the default, and a burst keeps its program to its last shot.
- [ ] An attack requested in one mode while its weapon runs another attack's burst starts nothing until that burst ends, the burst's shots count for the attack that started it, and the waiting attack then fires its own mode after the shared recovery (research O8).
- [ ] An NPC attack naming a mode whose primary is charged releases at that mode's full charge, not at the weapon's own primary's, including on a weapon whose own primary is uncharged.
- [ ] An NPC start plays no selection cue and adds no `modeSwitchMs` delay. A whiffed release cools down by its mode's primary recovery.
- [ ] An attack naming a mode its weapon does not list, or a mode on a weapon without modes, rejects load in both runtimes, naming the attack.

**First consumers**
- [ ] The limitator and each rifle squad carry one modal rifle: `shoot` and `spray` fire three shots 120 ms apart and `longshot` one shot, each with today's damage, reach and projectile. The arm-cannon mutant's `shoot`, `spray` and `longshot` fire today's damage, reach, shot count and spacing from one modal cannon. Each modal gun has one `mesh.mounts` entry.
- [ ] No `content/` descriptor, test or doc names `enemy_rifle_burst`, `enemy_rifle_long` or `arm_cannon_burst`, no attack names the single-shot cannon unless it is the modal cannon, and no code keeps the retired weapon fire-mode enum (a grep gate).

**Bounds and delivery**
- [ ] Selection presses past the retention bound leave host and owner on one mode within a round trip, play no observer cue for a dropped press, and the next press converges the host (research O10).
- [ ] Boundary-size fixtures prove finite descriptor work and selection-press retention. Render-only frames change no simulation state. SDK types, author docs and context contracts ship; author-doc commands run from an SDK bundle.

### Manual
- [ ] Conditioned-link co-op playtest at 150 ms RTT (`POSTRETRO_NET_LAG`): host and client switch semi, burst, auto and the launcher mode under load; selection feels immediate, firing matches the shown mode, and observers hear the cue.
- [ ] On a dev map, the limitator, a rifle squad and the arm-cannon mutant still sight and long-shoot a far target, and strafe, spray and aim-burst a near one. Their pacing under one shared recovery is re-tuned to read as before.

## Path
- Seams: `research.md` (re-read at 822965ec9).
  - Intake: `PressEdges` (`command_queue/press_edges.rs`) holds use and drop edges in hard-coded lanes; reload is a separate level lane on the same `PressGate`. `switch_gate` joins `order_gate`, so starts and presses after a retained switch wait for it.
  - Owner convergence: `last_processed_client_tick` (`net/src/replication.rs`) is the resolved-command cursor, not proof a press applied: presses wait behind older starts, a live execution and retained switches (`activation_admission.rs`), and `press_stamped_mid_burst_waits_until_the_late_bursts_clock_reaches_it` delivers one resolutions after its tick. The owner needs a per-press acknowledgement or a host value stamped with the last applied selection, and a value that names the instance it describes, as the owner-private weapon projection carries its slot (`state_slots/owner_source.rs`). `PendingSwitchDeclaration` (`client_switch.rs`) is the precedent for several unacknowledged changes.
  - Carry: `CarriedState`, the exhaustive `carried_fields` in `seat.rs`, `CarriedLoadoutWire` and the join-seed check against the host's mod (`networking.md` §Session-state ledger) gain the mode name; the character save holds the same loadout.
  - Capture: `ActivationCursor` stores a lane, not an action, and `advance_weapon_activation_with_shell_preemption` re-resolves `action_program` and `action_descriptor` from that lane every tick. Activation shot keys carry no action; host ordinal validation must use the captured action. A second reader sits outside that function: the NPC controller times an explicit charge release from the weapon's own primary program (`AiWeaponControllers::advance_actor`).
  - Recovery: `WEAPON_COOLDOWN_SLOT` and `reconcile_client_weapon_cooldown_from_slot_table` predict and correct cooldown.
  - Per-player value: `PlayerSlot` and `player_slot_value` (`scripting-core/src/player_slots.rs`), the catalog entry (`engine_state_catalog.rs`), `ReplicatedWireShape` (netcode `state_slots.rs`). `every_catalog_per_player_slot_has_a_per_pawn_source_of_its_type` rejects a non-number, non-bool slot. `PlayerSlot::ALL` is bounded at 32.
  - Interning: nothing in `foundation/src/ir/` interns identities today; `IrType` is number and bool.
  - Tuning: `WieldableTuningPayload` carries primary and secondary descriptors (`TUNING_PAYLOAD_EPOCH` 19 at read).
  - Cues: `WeaponCueKind` is `Activate` and `Impact` only.
  - Relevance: `RelevanceFacts.secondary`, filled from `weapon.secondary.is_some()` in `app/bindings.rs` (`registry_facts`, `tuning_facts`).
  - NPC start: `advance_actor` starts only with no cursor, on `ActivationLane::Primary`, from a `WeaponAttackRequest` with no mode. Reach: `ResolvedProjectileAttack::range` reads the weapon's `range`; the gate is in `compute.rs`. Attack cooldown is keyed per attack name and set from the executed activation's recovery (`commit_attack_fire`); only the whiff path reads `cooldown_ms()`.
  - NPC mounts: `npc_muzzle_mount` and `validate_shared_attack_sockets` key on canonical weapon; each content pair already shares one model.
  - Authoring: `AttackParams.weapon` is a string; `validate_attacks` rejects `maxRange`, `damage`, `cooldownMs`, `queueRange` and `damageType` on a weapon attack. Binding-name insertion: `crates/script-compiler/src/lib.rs` (`defineDefenseLayer`, `defineAttackToken`).
- Shape chosen: modes as shared handles over per-weapon lanes, selection per instance through a press lane, applied on the press, capture at start. Strongest rival: each mode a sibling weapon and selection a weapon switch over the switch lane; rejected because siblings split the resource, recovery, mount and instance the Problem keeps on one gun.
- Rivals also rejected: secondary as an exclusive selector role (takes alt-fire from ADS, dual-wield and deployables); mode policy in script (reactions run at the frame-end drain without prediction); a switch-style declaration (ids and a rollback chain a press does not need).
- First slice: the descriptor plus a single-player cycle that captures the action at start, and one limitator attack firing a named mode. It falsifies the capture seam before any netcode.
- Files past ~800 lines this extends: `entities/src/components/weapon.rs`, `foundation/src/data_descriptors/types/combat.rs`, `netcode/src/client.rs`, `ai/src/brain_programs.rs`, `ai/src/compute.rs`. Split a cohesive block first where this adds one, behavior-preserving, own commit.

## Open questions
- `defineAttack`'s `weapon` is still a string, and `drafts/E10--npc-equipment-sets` retires it for a handle after this brief. Recommended: this brief retires it, since it touches the same call sites and a `mode` handle beside a string weapon reads inconsistently; equipment sets then finds it done. — owner — **blocks build**
- The modal rifle's and modal cannon's canonical names and default modes. — **delegated**
- Engine default bindings for `attack_mode_cycle`, keyboard and gamepad, conflict-free with existing defaults. — **delegated**
- Exact HUD fact names, observer cue kind spelling, and wire, snapshot, tuning, schema and ledger-document version bumps. — **delegated**

## Boundary inventory

| Name | Rust | Wire / tuning | TS | Luau |
|---|---|---|---|---|
| mode | descriptor mode, named | host tuning payload (epoch bump) | `defineAttackMode({…})`, binding name inserted at build; may be passed explicitly | `defineAttackMode("<name>", {…})` |
| weapon modes | mode list and default on the weapon descriptor | host tuning | `modes: [m…]`, `defaultMode: m` | same table |
| reach scale | per-mode scale on weapon `range` | host tuning | `rangeScale` | same |
| selector route | closed secondary variant | host tuning | `attackMode.cycle()`, `attackMode.select(m)` | `Postretro.attackMode.*` |
| cycle command | gameplay command | input command | `attack_mode_cycle` | same |
| switch delay | flat weapon stat | host tuning | `modeSwitchMs` | same |
| selection press | owner-applied, host converges, client-tick ordered | input-command press edge carrying the resulting mode's interned number (wire bump) | n/a | n/a |
| applied mode | owner-private per-player value, interned number | owner-private state slot | read through `attackMode.is(m)` | same |
| mode condition | interned game-wide number; never persisted | follows host tuning | `attackMode.is(m)` → `BoolRef` | `Postretro.attackMode.is(m)` |
| mode name, label, icon | local derived facts | none | `player.weapon.*` | same |
| NPC attack mode | mode on attack params | n/a (host-only) | `defineAttack({ weapon, mode })` | same |
| select cue | observer weapon cue kind | reliable observer cue (wire bump) | `sounds.modeSelect` | same |
| carried mode | per-slot mode name in the carried loadout | `CarriedLoadoutWire` per-slot name (wire bump); character save | n/a | n/a |
