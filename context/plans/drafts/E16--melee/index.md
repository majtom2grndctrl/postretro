# E16--melee

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §Components (Weapon vocabulary, Weapon state, Weapon activations, Weapon speed, Weapon clips, Knockback, Allegiance, Equipment sets), §7 (Radial entity overlap), §7c (Stances and attacks, Clip-timed attacks, Leap, Equipment and switching) · `context/lib/networking.md` §Combat authority, §World-LOS-only validation, §What gates, and what replicates instead, §Version gates · `context/lib/scripting.md` §2, §11 · `context/lib/input.md` §2 · read at 0e9f834af · unmerged, by ref: `origin/claude/confident-lovelace-7xhq5e` @ 06ad1829f, `origin/integration/viewmodel-motion-body-spacing` @ d7dac9fa3

**Sequence:** third stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). It builds after `E16--stat-driven-weapon-timings`, `ready/E21--weapon-clips-and-hands` and the body spacing contract land, and their Decisions are contracts here. Claims that rest on them are tagged **[timings]**, **[clips]** and **[spacing]**. `research.md` holds the facts by symbol, the derivation, each rival as code, and the pinned orderings (P rows) that Acceptance cites.

## Problem
Requested capability (owner, 2026-12-15): one melee vocabulary for every wielder. Today a player has no melee at all. An NPC's contact attack is a separate system: one distance check on its chosen target, on the ground plane, with no knockback, and nothing a player's weapon shares. When this is done, any wielder swings a melee weapon. A swing hits everyone within its reach and arc during its hit window, once each, whom friendly-fire rows allow. Weapons chain strikes into combos. A player has a quick melee on its own button with any weapon in hand. NPC contact attacks are gone, replaced by melee weapons. Knockback takes an authored direction, and attack speed is a stat of the wielder. In co-op a client's hit lands as soon as a gunshot's would, and peers agree on every swing's ticks.

## Decisions
- **One vocabulary** (owner, 2026-12-15). `resolution` gains `melee`. A melee weapon's actions hold strikes in place of shots, and run on the weapon machine every wielder already shares. The engine owns the mechanism: the sweep, the window, the chain, admission and validation. The author owns every number. A weapon is melee on both actions and in every mode.
- **A strike is one execution** (session). It is live from its start until its chain opens, or to the end of its swing where no chain follows. While it is live that pawn starts nothing else, so no start ever cuts into an execution, as `entity_model.md` §Components (Weapon activations) requires. A strike spends, emits and plays its `fire` sound as a shot does, and takes `charge` as any action does.
- **The sweep** (owner, 2026-12-20: reach and arc place a hit, never the drawn blade; the shape is session). On each tick its window is open, after that tick's movement, a strike hits every body with a point of its volume within `reach` of the wielder's eye, in three dimensions, and inside a wedge of `arc` degrees about the wielder's yaw. Static geometry and movers block it; bodies do not. It hits what a shot hits, a corpse by its `shots` rule, through the allegiance check and the damage chokepoint, nearest first, each victim once per strike, at most 32 per strike. The hit's zone is the one a ray along the aim strikes on that victim, or none.
- **Window ticks** (session). A window is open on every tick whose span touches it, the first and last included. One that falls between ticks, or is shorter than a tick, sweeps once, on the tick holding its start.
- **What times a swing** (owner, 2026-12-22). A player's strike takes its length and window from its view clip when that clip resolves and carries a `hit` span; otherwise from `swingMs` and `window`, and a clip without the span stretches to `swingMs`. The body clip always stretches to match. An NPC's swing starts at its clip moment, as a weapon attack's activation does today; a `hit` span on that body clip is its window, and without one the strike's own `window` runs from the start. A strike with neither sweeps on its start tick, so a weapon works before it has art.
- **Conflict 1, a clip sets a gameplay duration.** This diverges from the clips brief, which keeps art out of balance and `clips` out of the tuning payload **[clips]**; the owner's two rulings on swing timing make the strike the one exception. The host resolves each strike's length and window from its own clips at level install and on hot reload, and sends them as numbers in the weapon's payload row. A client never reads its own clip for timing: it stretches the clip to the host's numbers. That closes the gap `done/E10--clip-timed-attacks` names without a digest, and clip names still never cross.
- **Attack speed** (owner, 2026-12-15; the entry is **[timings]**). `weaponSpeed` gains `attack`, valid on a player and an NPC. It divides a melee strike's swing, window and chain, and its action's `recoveryMs`, by the composition rule that block already has. Other weapons ignore it: fire rate stays out, as that brief rules. Each strike latches its speed at its start, and a change moves nothing in flight.
- **Conflict 2, who fixes a swing's duration.** A start declares the speed its client latched, and the host times that swing by it, as the start rule asks **[timings]**. It diverges in one respect: the host holds the declared speed to the fastest it evaluated for that pawn in the last second. A switch's duration changes only its own player's lockout; a swing's sets damage per second, which cadence admission exists to bound. A rise costs a client one trip of slower swings, and a fall is followed while it travels. Past the second the swing still runs, at the held speed.
- **Combos** (session). Every strike but the last authors `chain`. A start that begins inside the previous strike's chain is the next strike; any other start is the first, gated by `recoveryMs` from the last strike's start. Both ends of the chain are inclusive. A press up to a fixed buffer before the pawn is free is kept and starts on the first open tick; an earlier one is consumed. Host and client each derive the strike from the client ticks of admitted starts, and a refused start ends the chain on both.
- **Conflict 3, a window outlives a tick.** A strike mints one shot that stays open for its window. The client sweeps the bodies it draws and, on each tick that finds new victims, declares them at once, stamped with that tick. This diverges from "one authorized fire accepts at most one declaration" (`networking.md` §`shot_id`), for melee shots only. The shot retires once the host resolves the window's last tick, with one verdict, and a cut swing refuses later ticks.
- **What the host compares** (session). A record waits until the host resolves its tick, then is judged from the pawn resolved for that tick; one that arrives later is judged from the live pawn. It lands when the shot is open and its tick is in the window, the victim is live and not yet struck by this strike, the row lands, the static world gives sight from the eye to the point, the point is within reach times `HIT_RANGE_TOLERANCE` and inside the arc, and the victim's body now lies no farther from the point than it could have moved in 250 ms at the larger of its current and top speed, plus a fixed slack. The engine keeps no position history and gains none.
- **Immediate hits** (session). The owning client predicts the swing and its contacts: impact sound, burst and hitmarker play on the contact tick, as for hitscan. Health and knockback stay the host's. A host player's and an NPC's swing sweep on the host with no declaration.
- **Quick melee** (owner, 2026-12-22; the gates are session). A player's `inventory.quickMelee` names a melee weapon held in a slot outside the ten and outside the switch cycle; omitted, it is the SDK's `fists`, and `null` is none. The `quick_melee` command starts its primary action on a third activation lane, which wins a tick it shares with a primary or secondary press. It works with no weapon in hand. It is gated as fire is: life state, a fire-blocking vault, a lower and a raise refuse it, and the raise's last tick admits it.
- **What quick melee interrupts** (owner, 2026-12-22). A charge cancels with no shot, unless its action sets `charge.interruptedBy.quickMelee` to `false`, which consumes the press. A reload ends as a switch would end it: a magazine reload loses its progress, a shell reload keeps its shells, and a weapon whose reload blocks a switch consumes the press. A live burst or swing consumes it. The slot is never holstered: its recovery, heat and cell always run, and a quick swing freezes nothing on the weapon in hand.
- **Knockback direction** (owner, 2026-12-15; the frame is session). A `knockback` block may author `direction` in the attacker's yaw frame at the hit: right, world up, and level forward. `upwardBias` then blends as today. Omitted, a gun keeps its travel direction and a strike pushes from the wielder's centre toward the victim's. A strike's own `knockback` replaces the weapon's whole. The host computes it from the pawn it judged; a client's point never steers a melee push.
- **Contact attacks are removed** (owner, 2026-12-15 and 2026-12-22), in the change that converts every consumer, with no alias. `damage`, `damageType`, `maxRange` and `cooldownMs` on an attack fail load, naming the attack and the fix. An attack names a weapon; a melee one hits everyone its sweep reaches, not only its target.
- **When a converted attack swings** (owner, 2026-12-22: close to today's timing and range, and everyone in reach is hit). With no clip moment, a swing starts on the first tick that clears today's gates: turn, cooldown, live target, sight, the 15 degree facing check and reach, measured as the sweep measures, so height counts. At a clip moment only turn and cooldown gate it: the NPC is seen to swing, so the sweep runs wherever its target has gone and hits whoever stands in it. Today that release does nothing when its target has stepped away. An NPC's wedge follows its body yaw.
- **Fields a converted attack reads** (session). Reach is the first strike's, in the attack's mode. `queueRange` becomes legal on an attack whose weapon is melee, at least that reach, and defaults to it; other weapon attacks still queue at any distance. `engagementRadius` and `standoffDistance` default from that reach, and a standoff is never held below the spacing floor to its target **[spacing]**. Cooldown stays the recovery of the action the mode runs, divided by attack speed. `leap` reads the same standoff.
- **Swings in the graph** (session). A swing's start begins the attack's cooldown and counts as its strike, so a release that started none still whiffs into its cooldown as today. Each pass of a repeating release starts a swing at its moment, and the weapon's recovery gates no later pass. An impact flinch closes an open window: victims already struck stay struck. A window sweeps on the ticks its NPC acts, and a dormant run resolves it once.
- **An NPC's body as a weapon** (session). A melee weapon with no `mesh.mounts` entry on an NPC is part of its body: carried under every equipment set, never wielded or holstered, always ready, and exempt from the missing-entry warning. One with an entry follows the equipment rules. `E10--npc-equipment-sets` made built-in mean a `muzzleSocket` entry, which a weapon with no muzzle cannot author.
- **NPC attack speed** (session) **[clips]**. An activity whose attack names a melee weapon plays its release and recover states at their rate times the NPC's `attack` speed, latched on entry, through the rate scale the clips brief adds for `wield`. A tell's hold is never scaled.
- **A reach that can never land fails load** (session) **[spacing]**. For each wielder that names a melee weapon, a strike whose reach plus a default player's radius is under `min_body_distance` for that wielder and a default player fails load, naming the strike and the least reach that works.
- **Presentation** (session) **[clips]**. A strike is a fitted action: `clips.view.strikes.<name>` and `clips.body.strikes.<name>` take the entry shapes that brief defines, and the action record names the running strike so observers and late joiners see it. A strike with no resolved view entry fires the drawn weapon's `fireKick`. A quick swing draws the quick weapon's viewmodel in place of the weapon in hand, or kicks the weapon in hand where it has none.
- **Lifecycle.** A switch, drop, death, fire-blocking vault, descriptor replacement or level change cancels a swing as it cancels any execution: the window closes, struck victims stay struck, and the chain resets. A hot reload that changes a strike resends the payload and cancels the client's work in flight, as any tuning change does.
- **Shape errors** (session) fail load in both parsers, naming descriptor and key path: a strike on a weapon that is not melee, or a shot on one that is; `pelletCount` above 1, a spread or bloom field, `projectile`, `splash` or `muzzleOffset` on a melee weapon; a window outside its swing; a chain that opens before its window closes; a missing chain before a later strike, or one on the last; a duplicate strike name in one action; `quickMelee` naming a weapon that is not melee or has an `ammo` resource; a mod entity named `fists`.
- **Asset errors** (session) never fail load. A `hit` span that ends after its strike's chain opens raises the chain to the span's end, with one warning per level install.
- **Docs.** `docs/scripting-reference.md` gains melee weapons, strikes, `inventory.quickMelee`, `knockback.direction` and `weaponSpeed.attack`, and loses contact attacks. `docs/character-animation.md` gains the `hit` span.
- **Not doing.**
  - Lunge (its own roadmap item), executions, hitstop, blocking and parries.
  - A weapon that shoots on one action and strikes on another: quick melee covers a gun's melee.
  - Rewind or position history (`context/lib/index.md` §4).
  - NPC combos by chain: a graph already chains attacks. An NPC attack runs its mode's first strike.
  - Hitscan NPC attacks, and melee on a projectile trap.
  - A swept blade or per-bone hit volumes: reach and arc place a hit.
  - A broad phase for the sweep: measured first.
  - Quick melee for NPCs; a quick slot a pickup or drop can change.

### Scripting surface
```ts
import { activation, defineAttack, defineAttackMode, defineEntity, defineMod, defineStore, fists, read } from "postretro";

const slash = { arc: 100, swingMs: 400, window: { startMs: 120, endMs: 200 }, chain: { startMs: 260, endMs: 650 } };

// A three-strike combo. The numbers time it until its clips carry a `hit` span.
export const blade = defineEntity({
  canonicalName: "blade",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      range: 2.2, // reach, from the wielder's eye
      knockback: { speed: 3 }, // no direction: away from the wielder
      primary: {
        trigger: "press",
        recoveryMs: 700, // before a fresh combo
        steps: [
          activation.strike("slash", slash),
          activation.strike("backhand", slash),
          activation.strike("overhead", {
            arc: 50, reach: 2.6, damage: 55, swingMs: 600,
            window: { startMs: 250, endMs: 330 },
            knockback: { speed: 9, direction: { forward: 1, up: 0.6 } },
          }),
        ],
      },
      viewmodel: "models/blade/view.gltf",
      clips: {
        view: { strikes: { slash: { clip: "slash" }, backhand: { clip: "backhand" }, overhead: { clip: "overhead" } } },
        body: { strikes: { slash: { state: "blade_slash" }, overhead: { state: "blade_overhead" } } },
      },
    },
  },
});

export const skills = defineStore({
  fury: { type: "number", default: 0, range: [0, 1], perOwner: true, network: "ownerPrivate" },
});

export const player = defineEntity({
  canonicalName: "player",
  components: {
    /* movement, health, … */
    inventory: { loadout: [blade], quickMelee: fists }, // the default; null for none
    weaponSpeed: { attack: read(skills.fury).plus(1) }, // 1 to 2
  },
});

// An NPC's fists: one weapon, a mode per strike. A bare strike sweeps once, on its start.
const jab = defineAttackMode({ label: "JAB" }); // the weapon as written
const slam = defineAttackMode({
  primary: { trigger: "press", recoveryMs: 1800, steps: [activation.strike("slam", { arc: 140, reach: 3, damage: 14 })] },
});
export const bruteFists = defineEntity({
  canonicalName: "brute_fists",
  components: {
    weapon: {
      resolution: "melee", damage: 8, range: 2,
      primary: { trigger: "press", recoveryMs: 800, steps: [activation.strike("jab", { arc: 90 })] },
      modes: [jab, slam],
    },
  },
});

// Was: defineAttack({ damage: 8, maxRange: 2, cooldownMs: 800, … }).
const jabAttack = defineAttack({ weapon: bruteFists, mode: jab, beginningStance: cock, release: { animation: "punch_strike" } });
const leap = defineAttack({
  weapon: bruteFists, mode: slam, queueRange: 50, standoffDistance: 1.5,
  beginningStance: crouch, release: { animation: "leap_strike", motion: "leap", speed: 14 },
});

export default defineMod({ /* … */ stores: [skills], entities: [blade, player, bruteFists /* , brute */] });
```

| Field | Accepts | Omitted |
|---|---|---|
| `activation.strike(name, options)` | name: non-empty identifier, unique in its action; at most 16 strikes an action | required |
| strike `arc` | degrees in (0, 360] | required |
| strike `reach`, `damage` | metres above 0; 0 or more | the weapon's `range`, `damage` |
| strike `swingMs` | whole ms in [0, 60000] | `window.endMs` |
| strike `window` | `{ startMs, endMs }`, 0 ≤ start ≤ end ≤ `swingMs` | `{ 0, 0 }`: the start tick |
| strike `chain` | `{ startMs, endMs }`, start ≥ `window.endMs`, end ≥ start | required on every strike but the last, refused there |
| strike `knockback`, `scale` | a `knockback` block; a shot's `damage`, `range`, `knockbackSpeed`, `resourceCost` | the weapon's; 1 |
| `knockback.direction` | `{ right?, up?, forward? }`, finite, not all 0 | travel direction; for a strike, away from the wielder |
| `inventory.quickMelee` | a melee weapon entity, or `null` | `fists` |
| `weaponSpeed.attack` | number or Number expression, [0.1, 10] | 1 |
| `charge.interruptedBy.quickMelee` | boolean | `true` |
| attack `queueRange`, with a melee weapon | metres, at least the reach | the reach |
| `clips.view.strikes.<name>`, `clips.body.strikes.<name>` | a view or body entry **[clips]** | no clip for that strike |

Asset contract: a clip a strike names may carry one span event named `hit`, in the event format the clips brief defines.

## Acceptance
Co-op rows run on the host/client harness `coop--host-switch-timing` built, under its conditioned-link profile and again at 250 ms of injected delay. Automated rows use weapons timed in milliseconds and small models the tests build, so none waits on art.

### Automated
Surface
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror to the same descriptors. On a host the blade's three presses run `slash`, `backhand`, `overhead`; the player's quick button swings `fists`; the brute's `jabAttack` strikes with 8 damage at 2 m and its `leap` queues from 50 m.
- [ ] Both parsers accept each field in the table alone and refuse each shape error Decisions lists, on first load and on reload, naming descriptor and key path. A melee weapon with every optional field omitted loads.
- [ ] An attack that authors `damage`, `maxRange`, `cooldownMs` or `damageType` fails load with a message that names the attack and tells the author to name a melee weapon. No contact attack remains in `content/dev`, the SDK, its type tests or `docs/`.
- [ ] A strike whose reach cannot land on a default player at the spacing floor fails load, naming the least reach that works; one a centimetre past it loads. **[spacing]**

Sweep
- [ ] A body ahead within reach is hit; one behind the wielder at the same distance, one past reach, and one whose volume lies wholly outside the arc are not. A body in reach on the ground plane but a floor above, past reach in three dimensions, is not hit; one on a low step inside reach is.
- [ ] A wall between wielder and victim blocks the hit, a closed mover does, and a body standing between does not.
- [ ] Under default rows a same-faction body takes no damage, knockback, policy or event; under a row that lands it, it is hit. A corpse whose state passes shots is passed; one whose state stops them is hit.
- [ ] Window ticks at 30, 60 and 240 Hz, and a window between ticks. (P1, P2)
- [ ] A victim that enters, leaves, or stays through the window; two victims on one tick; one victim across many ticks. (P3, P4, P5)
- [ ] With 40 bodies in reach, a strike hits the nearest 32 and no other.
- [ ] A swing aimed at a head zone applies that zone's multiplier; the same victim caught off the aim ray takes the unzoned amount.

Timing and speed
- [ ] A strike whose view clip carries a `hit` span takes its length and window from the clip; one whose clip lacks the span, or does not resolve, takes `swingMs` and `window`. The body clip reaches its last frame on the swing's last tick in both cases. **[clips]**
- [ ] At attack speeds below and above 1, swing, window, chain and recovery each compose from their own baseline, and a hitscan weapon's cadence is unchanged. A stat change mid-combo moves nothing in flight. (P8)
- [ ] A reload of a strike's clip mid-swing, and peers holding different clips. (P30, P31)
- [ ] A `hit` span that ends after its strike's chain opens loads, raises the chain's start to the span's end and warns once per level install; a span that ends before it changes nothing and logs nothing. **[clips]**
- [ ] The payload row a shipped host sends carries each strike's resolved numbers and no clip name; the tuning epoch advances; a teammate's client receives none of the owner's attack speed.

Combos
- [ ] A press at each chain boundary, and after the last strike. (P6, P7)
- [ ] A hold trigger on a melee action runs the combo through and restarts it after recovery.
- [ ] In co-op, a start the host refuses mid-combo ends the chain on both peers: the client's next press runs the first strike on both.

Co-op hits
- [ ] Each check the host makes has a record it refuses and one it permits: a closed shot, a tick outside the window, a dead victim, a row that reduces the hit to nothing, a point behind a wall, a point past reach times the tolerance, a point outside the arc. A refused record applies no damage, knockback, policy or event.
- [ ] A declaration ahead of its tick and one behind it. (P12, P13)
- [ ] A victim that has moved, one too far, and one that has just stopped. (P14, P15)
- [ ] One hit per victim per strike across records and declarations. (P16)
- [ ] The declarations the shipped client sends, not ones a fixture builds: one per tick that found a new victim, each stamped with that tick, none for a tick that found none.
- [ ] On the owning client the impact sound, burst and hitmarker play on the contact tick, before any verdict. The victim's health changes on the host tick the record lands, and knockback follows the judged pawn's yaw whatever point the record names.
- [ ] A swing cut short, and declarations after the window. (P17, P18)
- [ ] A client's speed that lags a rise, lags a fall, and one the host never held. Over any window, starts admitted stay within the cadence bound at the fastest speed the host evaluated. (P9, P10, P11)
- [ ] A quick start and a primary start on one client tick carry distinct shot ids, and the host admits the quick one.
- [ ] Wire: the quick button, the third lane, the declared speed and the declaration tick round-trip the codec; a lane tag past the third is refused at intake; the wire and snapshot versions advance.

Quick melee
- [ ] With a rifle in hand, with a blade in hand and with no weapon, the quick button swings the slot's weapon. The switch cycle and the number row never select it, and a drop never drops it.
- [ ] Over a reload, a blocking reload, a charge, a switch, the gun's trigger, and a primary press on the same tick. (P19, P20, P21, P22, P23, P24)
- [ ] A shell reload cut by a quick swing keeps the shells it loaded. A weapon holstered through a quick swing keeps its recovery frozen, and the weapon in hand does not.
- [ ] `quickMelee` omitted swings `fists`; `null` makes the button do nothing, with no warning.

Knockback
- [ ] A strike with `direction` forward and up pushes along the attacker's yaw whatever its pitch; one with right pushes to the attacker's right; one with none pushes from the wielder's centre toward the victim's. A hitscan weapon with no `direction` pushes as today, bit-equal.

NPCs
- [ ] An NPC swing's victims, and a target that steps away before the clip moment. (P25, P26)
- [ ] A converted attack with no `hit` event strikes on its entry tick; one with a point `hit` strikes on the moment's tick; one with a span sweeps through it. The dev brute's jab, slam, lunge, charge, combo and leap start on the ticks their contact forms did, for a still target at each attack's reach.
- [ ] An NPC under a catwalk whose target is in reach on the ground plane but not in three dimensions starts no swing without a clip moment, and misses that target at one.
- [ ] `queueRange` on a melee attack queues from that distance and omitted from the reach; below the reach it fails load. A melee attack with no `standoffDistance` stands off at its reach, and never inside the spacing floor. **[spacing]**
- [ ] A flinch mid-window, and a repeating release. (P27, P28)
- [ ] An NPC with equipment sets and a melee weapon that has no mount entry strikes with it whichever weapon it wields, mid-switch included, and logs no missing-entry warning. The same weapon given an `attachments` entry is ready only while wielded.
- [ ] Speed on an NPC swing; a client draws the release at the same rate. (P29) **[clips]**

Lifecycle and presentation
- [ ] A swing's `fire` sound and Activate cue come once per strike, and an Impact cue once per victim's tick, on host and observers.
- [ ] An observer, and a client that joins mid-swing, see a remote pawn's strike on its body from the tick the record names. **[clips]**
- [ ] A strike with no view entry fires `fireKick` once; one with a resolved entry fires none.

Measured
- [ ] Payload bytes for a melee row and the quick slot; declaration bytes for a 32-victim swing; host tick time with 100 NPCs swinging multi-tick windows among 200 bodies; the share of honest records refused at 100 and 250 ms of delay against walking and running victims: measure and report.

### Manual
- [ ] Two-machine co-op playtest with injected latency, early in the co-op phase: a client's hits read as immediate, a turning sweep catches what it passes, combos chain without dropped presses, and a partner's swing reads right from outside.
- [ ] Quick melee with each dev weapon in hand: the interrupt of a reload and a charge reads as intended, and the return to the gun has no hitch.
- [ ] The dev brute and shadow hunter after conversion: each attack looks and paces as before, and a jab whose target has stepped away still hits a teammate standing in it.
- [ ] A player pressed against an NPC at the spacing floor lands and takes hits. **[spacing]**
- [ ] Art-less weapons read as swinging; the blade's clips land their hits on the visible mark. **[clips]**
- [ ] The docs cover the new surface, and every command and path in them works from an SDK bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Phases, each provable alone.** 1, a melee weapon on a host: the resolution mode, strikes, the sweep, combos, attack speed, knockback direction, all timed in milliseconds. 2, co-op: the lane, the declared speed, declarations, the payload rows. 3, quick melee. 4, clips: the `hit` span, host-resolved numbers, strike actions and the record **[clips]**. 5, NPC conversion and the removal of contact attacks, last.
- **First slice:** a milliseconds-timed blade on the host/client harness, with declarations judged at their own tick under 250 ms of delay. That falsifies the riskiest assumption: that a bound from the victim's speed admits honest hits and refuses distant ones with no position history.
- **Strongest rival:** the host sweeps for a client's swing itself, from its own bodies, and the client declares nothing. It needs no validation, and it hits what the client did not see and misses what it did, by up to a round trip of victim travel.
- **Seams, by symbol** (facts in `research.md` §Verified facts). `ResolutionMode` is compared with `==` at most sites, so the compiler will not list them: grep them all. `ActivationStep` and `advance_weapon_activation` gain the strike; the chain memory is a `WieldableState` variant. `entities_in_sphere` is the candidate boundary to extend with a wedge; `nearest_entity_hit_ignoring` supplies the zone. `knockback_impulse` takes the frame. `run_local_weapon_command_inner` returns before any lane runs when no weapon is held. `deliver_due_start` and `ActivationCadence` take the lane, the slot outside the ten and per-strike recovery ticks. `ingest_hit_declaration` and `apply_valid_hit_record` split a melee path that does not retire on bind. `AttackParams`, `validate_attacks`, `engagement_radius_for_action`, `resolve_projectile_attacks` and the `Contact` arms in `compute.rs` and `apply.rs` are the conversion; `AiWeaponControllers::advance_actor` expects a projectile on every shot.
- **Speed.** `WeaponSpeedDescriptor::entries` lists the block's entries; the NPC `reload` warning does not apply to `attack` **[timings]**. One composition function serves both peers here, since the host recomputes from the declared speed.
- **Payload.** `TuningPayload` holds ten rows; the quick slot is an eleventh beside them, and the attack speed sits with the switch speed **[timings]**. `strip_local_presentation` is the precedent for what a row leaves out.
- **Not verified:** listed in `research.md` §Not verified. The two that could change the plan are the order of `sample_into_registry` against a client's own sweep, and whether a host always holds a melee weapon's viewmodel.
- **Large files** this touches: `crates/netcode/src/lib.rs`, `crates/net/src/wire.rs`, `crates/postretro/src/main.rs`, `crates/sim/src/weapon/mod.rs`, foundation `types/behavior/recursive.rs`. New code goes in its own modules.
- **At landing.** `context/lib` marks this contract "decided, not yet built" in `entity_model.md` §Components (Weapon vocabulary, Weapon activations, Weapon speed, Knockback) and §7c, `networking.md` §Combat authority and §`shot_id`, `scripting.md` §2 and `input.md` §2. Drop the markers and state the version advances in §Version gates. Re-read `drafts/E10--coop-enemy-telegraph-sounds`: its contact `sound` half changes when NPC melee plays weapon cues.

## Open questions
- The melee weapon shape: `resolution: "melee"` with `activation.strike(name, options)` steps holding absolute `reach` and `damage`. Rivals: a `melee` block with a strike list; multipliers only. Recommend as written. — owner — **blocks build**
- Where a strike's clips are named: `clips.view.strikes` and `clips.body.strikes`, or inline on the strike. Recommend `clips`, so presentation stays out of the block the payload carries. — owner — **blocks build**
- The quick-melee slot: `inventory.quickMelee`, the SDK's `fists` as default, `null` for none, command `quick_melee`. Default bindings: recommend keyboard `V`, and no pad default, since every pad button is bound. — owner — **blocks build**
- `knockback.direction` as `{ right, up, forward }` in the attacker's yaw frame, or named presets. Recommend the vector. — owner — **blocks build**
- A converted NPC attack: one weapon with a mode per strike, no new attack field but `queueRange`. Rivals: the attack names a strike and its own `cooldownMs`; SDK sugar over one weapon per attack. Recommend modes. — owner — **blocks build**
- The numbers on `fists`. — **delegated**: propose values, then the owner settles them at playtest.
- The press buffer's length, the fixed slack on the victim bound, and the arc's tolerance. — **delegated**: set from the measured refusal share.
- The exact overlap test for a volume that straddles the arc's edge. — **delegated**
- Whether the 32-victim bound holds for hordes. — **delegated**: report the measured swing; a change returns to the owner.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| melee resolution | `ResolutionMode::Melee` | `"melee"` | `"melee"` | same | n/a |
| strike step | new `ActivationStepDescriptor` kind | `"strike"`: `"name"`, `"arc"`, `"reach"`, `"damage"`, `"swingMs"`, `"window"`, `"chain"`, `"knockback"`, `"scale"` | `activation.strike(name, options)` | same | n/a |
| window, chain | new structs | `"startMs"`, `"endMs"` | same | same | n/a |
| knockback direction | new field on `KnockbackDescriptor` | `"direction"`: `"right"`, `"up"`, `"forward"` | same | same | n/a |
| quick slot | new `Option` field on `InventoryDescriptor`, `quick_melee` | `"quickMelee"`: canonical name or null | `inventory.quickMelee` | same | n/a |
| default quick weapon | reserved canonical name | `"fists"` | `fists` | `fists` | n/a |
| attack speed | `attack` on `WeaponSpeedDescriptor` **[timings]** | `"attack"`: number or IR node | `weaponSpeed.attack` | same | n/a |
| charge interrupt | new key in the closed map | `"quickMelee"` | `interruptedBy.quickMelee` | same | n/a |
| strike clips | `strikes` map in each `clips` view **[clips]** | `"strikes"` | `clips.view.strikes`, `clips.body.strikes` | same | n/a |
| hit span | reserved event name | glTF animation `extras.events[]`: `"hit"` with `end` | n/a | n/a | n/a |
| command | `Command::QuickMelee`, `Action::QuickMelee` | `"quick_melee"` | manifest `input` name | same | n/a |
| quick lane | `ActivationLane::Quick` | lane tag 2 | n/a | n/a | n/a |
| owner attack speed | new field on `TuningPayload` | `"weapon_attack_speed"` | n/a | n/a | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example.

## Wire format
Bitcode owns the byte layout (`networking.md` §Wire/codec invariants); no manual layout.
- **Input command.** `InputCommand` gains the quick button as a `WireFireButtonState`, appended last. `WireActivationInput` gains the declared attack speed in unsigned whole thousandths, 0 when the start is not a strike. A lane tag of 2 names the quick lane.
- **Hit declaration.** `HitDeclaration` gains the client tick of its contacts, read for a melee shot and ignored for any other.
- **Tuning payload.** JSON, as the rest of it. A melee weapon's row gains its strikes with resolved length and window, in whole milliseconds at speed 1. The payload gains one optional row for the quick slot and `weapon_attack_speed` at pawn level, to the owning client only. The pawn-tuning compare ignores the speed; the resend compare does not.
- **Snapshot.** The weapon action record gains a strike kind with its lane and index **[clips]**, and the owner-private weapon projection gains the quick slot.
- **Versions.** `WIRE_VERSION` (49 at read), `SNAPSHOT_VERSION` (31 at read) and the tuning epoch (20 at read) advance by one each, after the advances the timings and clips briefs take. No message variant is added.
