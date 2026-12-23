# E16--melee

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §Components (Weapon vocabulary, Weapon state, Weapon activations, Weapon speed, Weapon clips, Attack modes, Knockback, Allegiance, Equipment sets), §7 (Radial entity overlap), §7c (What behavior sees, Stances and attacks, Clip-timed attacks, Leap) · `context/lib/networking.md` §Combat authority, §World-LOS-only validation, §Version gates · `context/lib/scripting.md` §1, §2, §11 · `context/lib/input.md` §2 · `context/lib/movement.md` §6 (Body spacing) · `docs/agent-runs.md` · read at 99c4208b8 · unmerged, by ref: `origin/claude/confident-lovelace-7xhq5e` @ 06ad1829f

**Sequence:** third stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). It builds after `E16--stat-driven-weapon-timings`, `ready/E21--weapon-clips-and-hands` and `in-progress/see-through-surfaces` land, and their Decisions are contracts here. Claims that rest on them are tagged **[timings]**, **[clips]** and **[surfaces]**; Path says which phase needs which. `research.md` holds the facts by symbol, the derivation, each rival as code, and the pinned orderings (P rows) that Acceptance cites.

## Problem
Requested capability (owner, 2026-12-15): one melee vocabulary for every wielder. Today a player has no melee at all. An NPC's contact attack is a separate system: one distance check on its chosen target, on the ground plane, with no knockback, and nothing a player's weapon shares. When this is done, any wielder swings strikes. A swing hits everyone within its reach and arc during its hit window, once each, whom friendly-fire rows allow. Weapons chain strikes into combos. A player has a quick melee on its own command with any weapon in hand. NPC contact attacks are gone, replaced by strikes. Knockback takes an authored direction, and attack speed is a stat of the wielder. In co-op a client's hit lands as soon as a gunshot's would, and peers agree on every swing's ticks.

## Decisions
- **One vocabulary** (owner, 2026-12-15). `resolution` gains `melee`. A melee weapon's actions hold strikes in place of shots, and run on the weapon machine every wielder already shares. The engine owns the sweep, the window, the chain, admission and validation; the author owns every number. A weapon is melee on both actions and in every mode (session).
- **Strikes are handles** (owner, 2026-12-23). `defineStrike` returns a handle named by its binding, as `defineAttack` does; Luau passes the name first. An action's `steps` list the handles. A string where a strike belongs fails load.
- **A strike's name is a label, not a registry key** (session). Nothing looks a strike up by name, so no name is game-wide, unlike a mode's. One handle may repeat in a combo and serve any number of weapons and attacks. Two different strikes of one name in one weapon, or in one archetype's attacks, fail load; a diagnostic names the weapon or attack, the action, the step's position and the strike.
- **A strike is one execution** (session). It is live from its start until its chain opens, or to the end of its swing where no chain follows. While it is live a player's pawn starts nothing else, so no start ever cuts into an execution, as `entity_model.md` §Components (Weapon activations) requires. A strike spends, emits and plays its `fire` sound as a shot does, and takes `charge` as any action does.
- **The sweep** (owner, 2026-12-20: reach and arc place a hit, never the drawn blade; the shape is session). On each tick its window is open, after that tick's movement, a strike hits every body with a point of its volume within `reach` of the wielder's eye, in three dimensions, and inside a wedge of `arc` degrees about the wielder's yaw. Static geometry and movers block it where they stop a shot **[surfaces]**; bodies do not. It hits what a shot hits, a corpse by its `shots` rule, through the allegiance check and the damage chokepoint, nearest first, each victim once per strike, at most 32 per strike. The hit's zone is the one a ray along the aim strikes on that victim, or none.
- **Hittable bodies get a spatial lookup** (owner, 2026-12-23). The sweep and splash both find candidates through it; no query walks every hittable body. A query returns what a walk of every hittable body would return at that moment. NPCs steer after the projectile and NPC stages and before the weapon stage, so one build per tick is stale for a player's swing. The structure, and how it stays current, are the executor's.
- **Window ticks** (session). A window is open on every tick whose span touches it, the first and last included. One that falls between ticks, or is shorter than a tick, sweeps once, on the tick holding its start.
- **What times a swing** (owner, 2026-12-22). A player's strike takes its length and window from its view clip when that clip resolves and carries a `hit` span; otherwise from `swingMs` and `window`, and a clip without the span stretches to `swingMs`. The body clip always stretches to match. A strike with neither sweeps on its start tick, so a weapon works before it has art.
- **A strike's clips live on the strike** (owner, 2026-12-23) **[clips]**. `view` and `body` take the entry shapes the clips brief defines; a weapon's other clips stay under `clips`. Clip and state names stay strings, since content resolves them.
- **The host resolves clip timing, and sends numbers.** This diverges from the clips brief, which keeps art out of balance **[clips]**; the owner's ruling on swing timing makes the strike the one exception. The host resolves each strike's length and window from its own clips at level install and on hot reload, and sends them in the weapon's payload row. A client never times from its own clip: it stretches the clip to the host's numbers, and no clip name crosses.
- **Resolved timing is readable as text** (owner, 2026-12-23; the surface is session). An edit to a clip changes balance, so the run dump gains a `strikes` section: one row per strike of each weapon and attack the level installs, with its length, window, chain, and where each came from. A named clip that does not resolve, or lacks a `hit` span, says so in its row and warns once per level install. `postretro run --headless` and the live channel's `dump` both print it (`docs/agent-runs.md`).
- **Attack speed** (owner, 2026-12-15; the entry is **[timings]**). `weaponSpeed` gains `attack`, valid on a player and an NPC. It divides a strike's swing, window and chain, and the recovery or cooldown that follows, by the composition rule that block already has. Other weapons ignore it: fire rate stays out, as that brief rules. Each strike latches its speed at its start, and a change moves nothing in flight.
- **The host follows the declared speed** (owner, 2026-12-23). A start declares the speed its client latched, and the host times that swing by it, held only to the authored range, as it follows a switch's durations **[timings]**. Cadence admission therefore bounds a client's starts by the speed that client declares, not by one the host evaluated. That is accepted: co-op is PvE and anti-cheat is a non-goal (`context/lib/index.md` §4), and a compare would refuse honest swings made while a stat change travels.
- **Combos** (session). Every strike but an action's last authors `chain`. A start inside the previous strike's chain, both ends included, is the next strike; any other start is the first, gated by `recoveryMs` from the last strike's start. Host and client each derive the strike from the client ticks of admitted starts, and a refused start ends the chain on both.
- **An early press is kept** (session). A press up to a fixed buffer before the pawn is free starts on the first open tick, on the client, which stamps the start with that tick. This diverges from `entity_model.md` §Components (Weapon activations), where a blocked press is consumed: a combo that drops every slightly early press reads as broken. It holds for a melee action only, and an earlier press is consumed.
- **A swing takes many declarations.** A strike mints one shot. The client sweeps the bodies it draws and, on each tick that finds new victims, declares them at once, stamped with that tick. This diverges from "one authorized fire accepts at most one declaration" (`networking.md` §`shot_id`), for melee shots only.
- **How long a melee shot stays open** (session). It retires `MAX_OPEN_SHOT_AGE_TICKS` after the host resolves its window's last tick, or its cut. Until then a record stamped inside the window and before any cut can land; one stamped outside never does. The host answers each declaration with a verdict as it judges it.
- **What the host compares** (owner, 2026-12-23: never the victim's pose; the rest is session). A record waits until the host resolves its tick, then is judged from the pawn resolved for that tick; one that arrives later is judged from the live pawn. It lands when the shot is open, its tick is in the window, the victim is live and not yet struck by this strike, the friendly-fire row lands, the static world gives sight from the eye to the point, and the point is within reach times `HIT_RANGE_TOLERANCE` and inside the arc. The host never compares the point with the victim's pose (`networking.md` §World-LOS-only validation), so a client can name any live body with a point its own swing reaches, as a gun's declaration can.
- **Immediate hits** (session). The owning client predicts the swing and its contacts: impact sound, burst and hitmarker play on the contact tick, as for hitscan. Health and knockback stay the host's. A host player's and an NPC's swing sweep on the host with no declaration.
- **Quick melee** (owner, 2026-12-22; the lane and gates are session). A player's `inventory.quickMelee` names a melee weapon held in a slot outside the ten and outside the switch cycle; omitted, it is the SDK's `fists`, and `null` is none. The `quick_melee` command starts its primary action on a third activation lane, which wins a tick it shares with a primary or secondary press. It works with no weapon in hand. Life state, a fire-blocking vault, a lower and a raise refuse it, as they refuse fire, and the raise's last tick admits it.
- **What quick melee interrupts** (owner, 2026-12-22). It cancels a charge with no shot, and ends a reload, whose progress is lost.
- **Its limits** (session). An action that sets `charge.interruptedBy.quickMelee` to `false` consumes the press. A reload ends as a switch ends it, so a shell reload keeps its shells and a weapon whose reload blocks a switch consumes the press. A live burst or swing consumes it. The slot is never holstered: its recovery, heat and cell always run, and a quick swing freezes nothing on the weapon in hand.
- **`quick_melee` has no engine binding** (owner, 2026-12-23; `input.md` §2 Layering). A mod binds it in its manifest `input` block. The dev mod binds keyboard `KeyV` and gamepad `right_shoulder`, and gives `cycle_attack_mode_next` an empty gamepad list, since that command's engine default holds the button. No engine default of an existing command changes.
- **Its relevance and its warning** (session). The command is relevant when a player's inventory resolves a quick-melee weapon, and follows host tuning in co-op. It accepts `press` only, since the slot's action may charge. A relevant `quick_melee` whose author block names no input for a device class warns once at load, naming the command, the class and the `input` block; an authored empty list is a choice and logs nothing. The controls panel lists the command either way, so a player can bind it.
- **Knockback direction** (owner, 2026-12-15; the frame is session). A `knockback` block may author `direction` in the attacker's yaw frame at the hit: right, world up, and level forward. Omitted, a gun keeps its travel direction and a strike pushes from the wielder's centre toward the victim's. A strike's own `knockback` replaces the weapon's whole. The host computes it from the pawn it judged; a client's point never steers a melee push.
- **`direction` and `upwardBias` exclude each other** (owner, 2026-12-23). A block with both fails load: they do the same job.
- **Contact attacks are removed** (owner, 2026-12-15 and 2026-12-22), in the change that converts every consumer, with no alias. `damage`, `maxRange` and `damageType` on an attack fail load, naming the attack and the fix: put them on a strike.
- **An attack names its strike** (owner, 2026-12-23). `defineAttack({ strike, cooldownMs, … })` is the form for an NPC that strikes with its body. Load-time lowering builds a built-in melee weapon behind each such attack, with one action holding that strike and `cooldownMs` as its recovery, so the runtime has one melee path and each attack keeps its own cooldown. The weapon is carried under every equipment set, never wielded or holstered, always ready, and needs no `mesh.mounts` entry. An NPC that carries a real melee weapon names it with `weapon`, under today's equipment rules, and swings the first strike of its primary action in the attack's mode.
- **What a strike supplies there** (session). With no weapon to fall back on, a strike an attack names must author `reach` and `damage`; `damageType` is the strike's, else the default type. `release` owns the animation and a graph owns the chain, so that swing reads no `view`, `body`, `swingMs` or `chain`. `window` runs from the swing's start when the release clip has no `hit` span. A strike that authors one of the unread fields and that no weapon lists fails load, naming the field.
- **Attack fields by form** (session). `strike` takes `cooldownMs`, required, and refuses `weapon` and `mode`. `weapon` refuses `strike` and `cooldownMs`. Both keep `sound`, `draws`, `engagementRadius` and `standoffDistance`, and the attack's `sound` plays as today; a built-in weapon has no sounds of its own. `queueRange` is legal with `strike` and with a melee `weapon`, at least the reach, and defaults to it; `engagementRadius` and `standoffDistance` default from the reach, and a standoff is never held below the body-spacing distance. `leap` reads the same standoff.
- **The built-in weapon's name** (session). It is `<archetype>:<attack name>`, as `brute:slam`, since two archetypes may each declare a different attack of one name. A mod entity whose `canonicalName` equals one fails load. Kill credit, the damage source, weapon cues and the `strikes` dump read it; a load error names the attack and its strike instead.
- **When an attack swings** (owner, 2026-12-22: close to today's timing and range, and everyone in reach is hit). With no clip moment, a swing starts on the first tick that clears today's gates: turn, cooldown, live target, sight, the 15 degree facing check and reach, measured as the sweep measures, so height counts. At a clip moment only turn and cooldown gate it: the NPC is seen to swing, so the sweep runs wherever its target has gone and hits whoever stands in it. A `hit` span on the release clip is the window. An NPC's wedge follows its body yaw.
- **A surface that passes sight and stops shots still holds the attack** (owner, 2026-12-23) **[surfaces]**. The fire gate's check stands at a clip moment too: no swing starts, and the hold counts in `attacksHeldInActivity`, once per hold and once for each moment it whiffs. A swing that starts ends its own attack's hold, as a launched shot does, whether or not it hits.
- **Swings in the graph** (session). A swing's start begins the attack's cooldown and counts as its strike, so a release that started none still whiffs into its cooldown as today. Each pass of a repeating release starts a swing at its moment, and no recovery gates a later pass. An impact flinch closes an open window: victims already struck stay struck. A window sweeps on the ticks its NPC acts, and a dormant run resolves it once.
- **An NPC's live swing stands alone** (session). Once started, a swing runs its window whatever becomes of the target it was aimed at, and whatever attack starts next. A strike never cancels a burst from the weapon the NPC wields, nor a burst a strike, so melee and ranged attacks still overlap (`entity_model.md` §7c, Turns). Only a flinch, the NPC's own death or removal, and a lifecycle cut end it early.
- **NPC attack speed** (session) **[clips]**. An activity whose attack swings a strike plays its release and recover states at their rate times the NPC's `attack` speed, latched on entry, through the rate scale the clips brief adds for `wield`. A tell's hold is never scaled.
- **A reach that can never land warns** (session). Body spacing keeps an NPC off a player by a distance the author can raise (`movement.md` §6). An NPC attack whose strike cannot touch a player of default size across it warns when the graph binds and on each reload, naming the attack and the least reach that works, as a contact attack does today.
- **Presentation** (session) **[clips]**. A strike is a fitted action, and the action record names the running strike so observers and late joiners see it. A strike with no resolved view entry fires the drawn weapon's `fireKick`. A quick swing draws the quick weapon's viewmodel in place of the weapon in hand, or kicks the weapon in hand where it has none.
- **Lifecycle.** A switch, drop, death, fire-blocking vault, descriptor replacement or level change cuts a swing as it cancels any execution: the window closes, struck victims stay struck, and the chain resets. A hot reload that changes a strike resends the payload and cancels the client's work in flight, as any tuning change does.
- **Shape errors** (session) fail load in both parsers, naming descriptor and key path: a strike on a weapon that is not melee, or a shot on one that is; `pelletCount` above 1, a spread or bloom field, `projectile`, `splash` or `muzzleOffset` on a melee weapon; a window outside its swing; a chain that opens before its window closes; a missing chain before a later strike; `quickMelee` naming a weapon that is not melee or has an `ammo` resource; a mod entity named `fists`. A chain on an action's last strike is legal and unread, so a handle can end one combo and continue another.
- **Asset errors** (session) never fail load. A `hit` span that ends after its strike's chain opens raises the chain to the span's end, with one warning per level install.
- **Docs.** `docs/scripting-reference.md` gains strikes, melee weapons, the `strike` attack form, `inventory.quickMelee`, the `quick_melee` command and its binding, `knockback.direction` and `weaponSpeed.attack`, and loses contact attacks. `docs/character-animation.md` gains the `hit` span, and `docs/agent-runs.md` the `strikes` section.
- **Not doing.**
  - Lunge (its own roadmap item), executions, hitstop, blocking and parries.
  - A weapon that shoots on one action and strikes on another: quick melee covers a gun's melee.
  - Rewind, position history, or any check of a hit against the victim's pose.
  - NPC combos by chain: a graph already chains attacks.
  - A mode per NPC strike: a weapon's modes share one recovery, so one attack's cooldown would block the next.
  - Hitscan NPC attacks, and melee on a projectile trap.
  - A swept blade or per-bone hit volumes: reach and arc place a hit.
  - Quick melee for NPCs; a quick slot a pickup or drop can change.

### Scripting surface
```ts
import { configureCommand, defineAttack, defineEntity, defineMod, defineStore, defineStrike, fists, read } from "postretro";

// The numbers time a strike until its view clip carries a `hit` span.
const slash = defineStrike({
  arc: 100, swingMs: 400,
  window: { startMs: 120, endMs: 200 }, chain: { startMs: 260, endMs: 650 },
  view: { clip: "slash" }, body: { state: "blade_slash" },
});
const overhead = defineStrike({
  arc: 50, reach: 2.6, damage: 55, swingMs: 600,
  window: { startMs: 250, endMs: 330 },
  knockback: { speed: 9, direction: { forward: 1, up: 0.6 } },
  view: { clip: "overhead" }, body: { state: "blade_overhead" },
});

export const blade = defineEntity({
  canonicalName: "blade",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      range: 2.2, // reach, from the wielder's eye
      knockback: { speed: 3 }, // no direction: away from the wielder
      primary: { trigger: "press", recoveryMs: 700, steps: [slash, slash, overhead] },
      viewmodel: "models/blade/view.gltf",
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

// An NPC strikes with its body: the attack names the strike and keeps its own cooldown.
const jab = defineStrike({ arc: 90, reach: 2, damage: 8 }); // sweeps once, at its moment
const slam = defineStrike({ arc: 140, reach: 3, damage: 14 });

const jabAttack = defineAttack({
  strike: jab, cooldownMs: 800,
  beginningStance: cock, release: { animation: "punch_strike" },
});
const leap = defineAttack({
  strike: slam, cooldownMs: 6000, queueRange: 50, standoffDistance: 1.5,
  beginningStance: crouch, release: { animation: "leap_strike", motion: "leap", speed: 14 },
});

export default defineMod({
  /* … */
  stores: [skills],
  entities: [blade, player /* , brute */],
  input: {
    commands: [
      configureCommand("quick_melee", {
        label: "Melee", category: "COMBAT",
        keyboardMouse: [{ input: "KeyV", activator: "press" }],
        gamepad: [{ input: "right_shoulder", activator: "press" }],
      }),
      configureCommand("cycle_attack_mode_next", { gamepad: [] }), // frees the button
    ],
  },
});
```

| Field | Accepts | Omitted |
|---|---|---|
| `defineStrike(options)` | TS names it by its binding; Luau passes the name first | required |
| strike `arc` | degrees in (0, 360] | required |
| strike `reach`, `damage` | metres above 0; 0 or more | the weapon's `range`, `damage`; required for an attack's `strike` |
| strike `damageType` | a damage type handle | the weapon's; the default type for an attack's `strike` |
| strike `swingMs` | whole ms in [0, 60000] | `window.endMs` |
| strike `window` | `{ startMs, endMs }`, 0 ≤ start ≤ end ≤ `swingMs` | `{ 0, 0 }`: the start tick |
| strike `chain` | `{ startMs, endMs }`, start ≥ `window.endMs`, end ≥ start | required before a later strike |
| strike `knockback`, `scale` | a `knockback` block; a shot's `damage`, `range`, `knockbackSpeed`, `resourceCost` | the weapon's, else none; 1 |
| strike `view`, `body` | a view entry `{ clip }`; a body entry `{ state }` **[clips]** | no clip for that strike |
| action `steps`, melee weapon | strike handles, at most 16 | required |
| `knockback.direction` | `{ right?, up?, forward? }`, finite, not all 0; never with `upwardBias` | travel direction; for a strike, away from the wielder |
| `inventory.quickMelee` | a melee weapon entity, or `null` | `fists` |
| `weaponSpeed.attack` | number or Number expression, [0.1, 10] | 1 |
| `charge.interruptedBy.quickMelee` | boolean | `true` |
| attack `strike` | a strike handle; never with `weapon` or `mode` | the attack names a `weapon` |
| attack `cooldownMs` | whole ms, 0 or more; only with `strike` | required with `strike` |
| attack `queueRange` | metres, at least the reach; with `strike` or a melee `weapon` | the reach |
| command `quick_melee` | `press` bindings in the manifest `input` block | unbound, with the warning above |
| dump `strikes` | boolean, in a runspec's `dump` and the live `dump` spec | `true` |

Asset contract: a clip a strike's `view` names, and an NPC's release clip, may carry one event named `hit`, a span or a point, in the event format the clips brief defines.

A `strikes` row holds `owner` (a weapon's canonical name, or `<archetype>:<attack>`), `action`, `step`, `strike`, `length_ms`, `window_ms`, `chain_ms` or `null`, `clip` or `null`, and `source`: `clip`, `ms`, `ms_clip_lacks_hit` or `ms_clip_missing`.

## Acceptance
Co-op rows run on the host/client harness `coop--host-switch-timing` built, under its conditioned-link profile and again at 250 ms of injected delay. Automated rows use strikes timed in milliseconds and small models the tests build, so none waits on art.

### Automated
Surface
- [ ] The Scripting surface example loads in TypeScript and its Luau mirror to the same descriptors. On a host the blade's three presses run `slash`, `slash`, `overhead`; the player's `quick_melee` swings `fists`; the brute's `jabAttack` strikes with 8 damage at 2 m and its `leap` queues from 50 m.
- [ ] Both parsers accept each field in the table alone and refuse each shape error Decisions lists, on first load and on reload, naming descriptor and key path. A melee weapon whose strikes omit every optional field loads.
- [ ] A strike name string in `steps` or in an attack's `strike` fails load. One handle listed twice in a combo, and in two weapons and an attack, loads; two different strikes of one name in one weapon fail load, and in two weapons load.
- [ ] An attack that authors `damage`, `maxRange` or `damageType` fails load with a message that names the attack and tells the author to put them on a strike. `strike` with `weapon` or `mode`, `strike` without `cooldownMs`, `weapon` with `cooldownMs`, and an attack's strike without `reach` or `damage` each fail load; each loads once corrected. No contact attack remains in `content/dev`, the SDK, its type tests or `docs/`.
- [ ] A strike that authors `view` and is named only by attacks fails load naming `view`; the same strike also listed by a weapon loads.
- [ ] A `knockback` block with `direction` and `upwardBias` fails load; one with either loads.
- [ ] An NPC attack whose strike cannot touch a default player across the body-spacing distance warns once at bind and once per reload, naming the least reach that works; one a centimetre past it logs nothing. Raising the archetype's `spacingRadius` turns the second into the first.

Sweep
- [ ] A body ahead within reach is hit; one behind the wielder at the same distance, one past reach, and one whose volume lies wholly outside the arc are not. A body in reach on the ground plane but a floor above, past reach in three dimensions, is not hit; one on a low step inside reach is.
- [ ] A wall between wielder and victim blocks the hit, a closed mover does, a pane that stops shots does, a fence that passes them does not, and a body standing between does not. **[surfaces]**
- [ ] Under default rows a same-faction body takes no damage, knockback, policy or event; under a row that lands it, it is hit. A corpse whose state passes shots is passed; one whose state stops them is hit.
- [ ] Window ticks at 30, 60 and 240 Hz, and a window between ticks. (P1, P2)
- [ ] A victim that enters, leaves, or stays through the window; two victims on one tick; one victim across many ticks. (P3, P4, P5)
- [ ] With 40 bodies in reach, a strike hits the nearest 32 and no other.
- [ ] A swing aimed at a head zone applies that zone's multiplier; the same victim caught off the aim ray takes the unzoned amount.
- [ ] A sweep and a splash each return, through the lookup, the victims a walk of every hittable body returns, over seeded crowds; with 500 bodies in a level and three in reach, a sweep tests a counted handful of candidates, never all 500. A body that steers, spawns, is displaced or dies earlier in a tick is found, or not, as it stands when the sweep runs, for a host player's swing and an NPC's.

Timing and speed
- [ ] A strike whose view clip carries a `hit` span takes its length and window from the clip; one whose clip lacks the span, or does not resolve, takes `swingMs` and `window`. The body clip reaches its last frame on the swing's last tick in both cases. **[clips]**
- [ ] The `strikes` section of a headless run's dump lists the example's strikes with the numbers above and the right `source` for each of: a clip with the span, a clip without it, a clip that does not resolve, and no clip. Lengthening the span in the clip changes that row and nothing else in the document; `strikes: false` omits the section. **[clips]**
- [ ] At attack speeds below and above 1, swing, window, chain and recovery each compose from their own baseline, and a hitscan weapon's cadence is unchanged. A stat change mid-combo moves nothing in flight. (P8)
- [ ] A reload of a strike's clip mid-swing, and peers holding different clips. (P28, P29)
- [ ] A `hit` span that ends after its strike's chain opens loads, raises the chain's start to the span's end and warns once per level install; a span that ends before it changes nothing and logs nothing. **[clips]**
- [ ] The payload row a shipped host sends carries each strike's resolved numbers and no clip name; the tuning epoch advances; a teammate's client receives none of the owner's attack speed.

Combos
- [ ] A press at each chain boundary, and after the last strike. (P6, P7)
- [ ] A hold trigger on a melee action runs the combo through and restarts it after recovery.
- [ ] In co-op, a start the host refuses mid-combo ends the chain on both peers: the client's next press runs the first strike on both.
- [ ] An early press on a hitscan weapon is consumed, as today.

Co-op hits
- [ ] Each check the host makes has a record it refuses and one it permits: a retired shot, a tick outside the window, a dead victim, a row that reduces the hit to nothing, a point behind a wall, a point past reach times the tolerance, a point outside the arc. A refused record applies no damage, knockback, policy or event.
- [ ] A declaration ahead of its tick and one behind it. (P11, P12)
- [ ] A victim that has moved since the client struck it. (P13)
- [ ] One hit per victim per strike across records and declarations. (P14)
- [ ] The declarations the shipped client sends, not ones a fixture builds: one per tick that found a new victim, each stamped with that tick, none for a tick that found none.
- [ ] On the owning client the impact sound, burst and hitmarker play on the contact tick, before any verdict. The victim's health changes on the host tick the record lands, and knockback follows the judged pawn's yaw whatever point the record names.
- [ ] A swing cut short, and declarations that arrive late. (P15, P16)
- [ ] The host times each swing by the speed its start declares, and holds a speed outside the range to the range. (P9, P10)
- [ ] A quick start and a primary start on one client tick carry distinct shot ids, and the host admits the quick one.
- [ ] Wire: the quick button, the third lane, the declared speed and the declaration tick round-trip the codec; a lane tag past the third is refused at intake; the wire and snapshot versions advance.

Quick melee
- [ ] With a rifle in hand, with a blade in hand and with no weapon, `quick_melee` swings the slot's weapon. The switch cycle and the number row never select it, and a drop never drops it.
- [ ] Over a reload, a blocking reload, a charge, a switch, the gun's trigger, and a primary press on the same tick. (P17, P18, P19, P20, P21, P22)
- [ ] A shell reload cut by a quick swing keeps the shells it loaded. A weapon holstered through a quick swing keeps its recovery frozen, and the weapon in hand does not.
- [ ] `quickMelee` omitted swings `fists`; `null` makes the command irrelevant: unbound, unlisted, with no warning.
- [ ] With no `input` entry, `quick_melee` has no input on either device class, each class warns once naming the command, and the controls panel lists it and accepts a rebind. With `gamepad: []` authored, the gamepad class logs nothing. A `hold` binding on it is refused.
- [ ] Every command that exists at read keeps its engine default inputs. In the dev mod, `KeyV` and `right_shoulder` swing, `right_shoulder` does not cycle the attack mode, and the binding table reports no conflict.

Knockback
- [ ] A strike with `direction` forward and up pushes along the attacker's yaw whatever its pitch; one with right pushes to the attacker's right; one with none pushes from the wielder's centre toward the victim's. A hitscan weapon with no `direction` pushes as today, bit-equal.

NPCs
- [ ] An NPC swing's victims, and a target that steps away before the clip moment. (P23, P24)
- [ ] An attack with no `hit` event strikes on its entry tick; one with a point `hit` strikes on the moment's tick; one with a span sweeps through it. The dev brute's jab, slam, lunge, charge, combo and leap start on the ticks their contact forms did, for a still target at each attack's reach.
- [ ] Each attack's cooldown is its own. (P33)
- [ ] An NPC under a catwalk whose target is in reach on the ground plane but not in three dimensions starts no swing without a clip moment, and misses that target at one.
- [ ] `queueRange` with `strike` queues from that distance and omitted from the reach; below the reach it fails load. An attack with no `standoffDistance` stands off at its reach, and never inside the body-spacing distance.
- [ ] A flinch mid-window, and a repeating release. (P25, P26)
- [ ] A strike beside a rifle burst, each started first, and a target killed or removed mid-window. (P34, P35)
- [ ] Holds at a pane: in reach across it, across a fence, at a clip moment, and held, swung, held again. (P30, P31, P32) **[surfaces]**
- [ ] An NPC with equipment sets strikes with a `strike` attack whichever weapon it wields, mid-switch included, and logs no missing-entry warning. A melee `weapon` it carries is ready only while wielded.
- [ ] A kill by a `strike` attack credits the NPC with `<archetype>:<attack>` as its weapon, and the attack's `sound` plays once per swing. Two archetypes whose attacks share a name and differ in strike load, and each strikes with its own numbers. A mod entity with the `canonicalName` of a built-in weapon fails load.
- [ ] Speed on an NPC swing; a client draws the release at the same rate. (P27) **[clips]**

Lifecycle and presentation
- [ ] A weapon swing's `fire` sound and Activate cue come once per strike, and an Impact cue once per victim's tick, on host and observers.
- [ ] An observer, and a client that joins mid-swing, see a remote pawn's strike on its body from the tick the record names. **[clips]**
- [ ] A strike with no view entry fires `fireKick` once; one with a resolved entry fires none.

Measured
- [ ] Payload bytes for a melee row and the quick slot; declaration bytes for a 32-victim swing; the lookup's upkeep time, and host tick time, with 100 NPCs swinging multi-tick windows among 200 and among 2000 bodies: measure and report.

### Manual
- [ ] Two-machine co-op playtest with injected latency, early in the co-op phase: a client's hits read as immediate, a turning sweep catches what it passes, combos chain without dropped presses, and a partner's swing reads right from outside.
- [ ] Quick melee with each dev weapon in hand, on keyboard and on a pad: the interrupt of a reload and a charge reads as intended, and the return to the gun has no hitch.
- [ ] The dev brute and shadow hunter after conversion: each attack looks and paces as before, and a jab whose target has stepped away still hits a teammate standing in it.
- [ ] A player pressed against an NPC, a hulking one included, lands and takes hits.
- [ ] Art-less weapons read as swinging; the blade's clips land their hits on the visible mark. **[clips]**
- [ ] From an SDK bundle alone, a person edits a clip's `hit` span, runs a headless run, and reads the changed timing in `strikes`. The docs cover the new surface, and every command and path in them works from the bundle.

## Path
Non-binding. Derivation is in `research.md`.
- **Phases, each provable alone.** 1, strikes on a host: the handle, the resolution mode, the sweep through the lookup, combos, attack speed, knockback direction, the `strikes` dump, all timed in milliseconds; and one brute chain (charge, cock, jab) on the `strike` form beside the contact attacks that remain. 2, co-op: the lane, the declared speed, declarations, the payload rows. 3, quick melee and its binding. 4, clips: the `hit` span, host-resolved numbers, strike actions and the record **[clips]**. 5, the remaining conversions and the removal of contact attacks, last. Phase 1 needs the timings brief for attack speed, phase 4 the clips brief, and phase 5 the see-through brief; a tagged row in an earlier phase waits for its brief.
- **First slice:** a milliseconds-timed blade on the host/client harness under 250 ms of delay. It falsifies two assumptions: that judging the arc at the declaration's own tick admits the leading edge of a fast turning sweep, and that both peers agree on the chain after the host refuses a start mid-combo.
- **Strongest rival:** the host sweeps for a client's swing itself, from its own bodies, and the client declares nothing. It needs no validation, and it hits what the client did not see and misses what it did, by up to a round trip of victim travel.
- **Strongest rival for NPCs:** the same authored form, with the brain calling the shared sweep directly and no weapon behind it. It needs no change to the weapon controller. It loses because an NPC may also carry a real melee weapon, so the weapon path must run strikes anyway, and two melee paths would drift.
- **Seams, by symbol** (facts in `research.md` §Verified facts). `ResolutionMode` is compared with `==` at most sites, so the compiler will not list them: grep them all. `ActivationStep` and `advance_weapon_activation` gain the strike; the chain memory is a `WieldableState` variant. `entities_in_sphere` and `for_each_hittable_candidate` are what the lookup replaces; `nearest_entity_hit_ignoring` supplies the zone. `knockback_impulse` takes the frame. `run_local_weapon_command_inner` returns before any lane runs when no weapon is held. `deliver_due_start` and `ActivationCadence` take the lane, the slot outside the ten and per-strike recovery ticks. `ingest_hit_declaration` and `apply_valid_hit_record` split a melee path that does not retire on bind. `AttackParams`, `validate_attacks`, `engagement_radius_for_action`, `resolve_projectile_attacks` and the `Contact` arms in `compute.rs` and `apply.rs` are the conversion; `AiWeaponControllers::advance_actor` expects a projectile on every shot, keeps one `active` weapon per NPC, cancels it when another is requested, and cancels everything when `weapon_aim` is `None`, which `apply.rs` makes it when the target dies. `derived_relevance` and `RelevanceFacts` take the command.
- **Speed.** `WeaponSpeedDescriptor::entries` lists the block's entries; the NPC `reload` warning does not apply to `attack` **[timings]**. One composition function serves both peers, since the host recomputes from the declared speed.
- **Payload.** `TuningPayload` holds ten rows; the quick slot is an eleventh beside them, and the attack speed sits with the switch speed **[timings]**. `strip_local_presentation` is the precedent for what a row leaves out.
- **Not verified:** listed in `research.md` §Not verified. Those that could change the plan: the order of `sample_into_registry` against a client's own sweep; whether a host always holds a melee weapon's viewmodel.
- **Large files** this touches: `crates/netcode/src/lib.rs`, `crates/net/src/wire.rs`, `crates/postretro/src/main.rs`, `crates/sim/src/weapon/mod.rs`, foundation `types/behavior/recursive.rs`. New code goes in its own modules.
- **At promotion** `context/lib` takes this contract, marked "decided, not yet built", in `entity_model.md` §Components (Weapon vocabulary, Weapon activations, Weapon speed, Weapon clips, Weapon mounts, Equipment sets, Knockback), §7 and §7c, `networking.md` §Combat authority and §`shot_id`, `scripting.md` §2 and `input.md` §2 (Relevance). **At landing** drop the markers and state the version advances in §Version gates.
- **Re-read at landing:** `drafts/E10--coop-enemy-telegraph-sounds`, whose contact `sound` half meets the `strike` form; `in-progress/see-through-surfaces`, whose pins S34 and S40 say "contact"; `drafts/E10--stealth-opener`, whose P51 assumes a melee shot's hits resolve on one tick; `drafts/coop--predicted-combat-feedback`, which hands a predicted push over at the tick a shot's first verdict names, where a melee shot draws several.

## Open questions
- The built-in weapon's name, `<archetype>:<attack name>`, which scripts meet in kill credit and the dump. Rival: `attack:<name>`, which two archetypes' attacks of one name would share. Recommend the archetype form. — owner — **blocks build**
- The `strikes` dump section and its `source` values as the Scripting surface gives them. Rival: one log line per strike at level install, which a bundle reads only with `RUST_LOG` set. Recommend the dump, with the warning beside it. — owner — **blocks build**
- The numbers on `fists`. — **delegated**: propose values, then the owner settles them at playtest.
- The press buffer's length and the arc's tolerance. — **delegated**
- The exact overlap test for a volume that straddles the arc's edge. — **delegated**
- Whether the 32-victim bound holds for hordes. — **delegated**: report the measured swing; a change returns to the owner.

## Boundary inventory

| Name | Rust | Wire / serde | JS / TS | Luau | FGD KVP |
|---|---|---|---|---|---|
| melee resolution | `ResolutionMode::Melee` | `"melee"` | `"melee"` | same | n/a |
| strike handle | new declaration, lowered into its step | `{ "kind": "strike", "name", … }`: `"arc"`, `"reach"`, `"damage"`, `"damageType"`, `"swingMs"`, `"window"`, `"chain"`, `"knockback"`, `"scale"`, `"view"`, `"body"` | `defineStrike(options)` | `defineStrike(name, options)` | n/a |
| window, chain | new structs | `"startMs"`, `"endMs"` | same | same | n/a |
| strike clips | fields of the strike **[clips]** | `"view"`: `"clip"`; `"body"`: `"state"` | same | same | n/a |
| attack strike form | new fields on `AttackParams` | `"strike"`, `"cooldownMs"` | `defineAttack({ strike, cooldownMs })` | same | n/a |
| built-in weapon | lowered weapon descriptor | `"<archetype>:<attack>"` | n/a | n/a | n/a |
| knockback direction | new field on `KnockbackDescriptor` | `"direction"`: `"right"`, `"up"`, `"forward"` | same | same | n/a |
| quick slot | new `Option` field on `InventoryDescriptor`, `quick_melee` | `"quickMelee"`: canonical name or null | `inventory.quickMelee` | same | n/a |
| default quick weapon | reserved canonical name | `"fists"` | `fists` | `fists` | n/a |
| attack speed | `attack` on `WeaponSpeedDescriptor` **[timings]** | `"attack"`: number or IR node | `weaponSpeed.attack` | same | n/a |
| charge interrupt | new key in the closed map | `"quickMelee"` | `interruptedBy.quickMelee` | same | n/a |
| hit event | reserved event name | glTF animation `extras.events[]`: `"hit"`, with `end` for a span | n/a | n/a | n/a |
| command | `Command::QuickMelee`, `Action::QuickMelee` | `"quick_melee"` | `configureCommand("quick_melee", …)` | same | n/a |
| quick lane | `ActivationLane::Quick` | lane tag 2 | n/a | n/a | n/a |
| owner attack speed | new field on `TuningPayload` | `"weapon_attack_speed"` | n/a | n/a | n/a |
| timing dump | new dump section | `"strikes"`; rows: `"owner"`, `"action"`, `"step"`, `"strike"`, `"length_ms"`, `"window_ms"`, `"chain_ms"`, `"clip"`, `"source"` | n/a | n/a | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example.

## Wire format
Bitcode owns the byte layout (`networking.md` §Wire/codec invariants); no manual layout.
- **Input command.** `InputCommand` gains the quick button as a `WireFireButtonState`, appended last. `WireActivationInput` gains the declared attack speed in unsigned whole thousandths, 0 when the start is not a strike. A lane tag of 2 names the quick lane.
- **Hit declaration.** `HitDeclaration` gains the client tick of its contacts, read for a melee shot and ignored for any other. A melee shot id may draw several `ShotVerdict`s, one per declaration.
- **Tuning payload.** JSON, as the rest of it. A melee weapon's row gains its strikes with resolved length and window, in whole milliseconds at speed 1. The payload gains one optional row for the quick slot and `weapon_attack_speed` at pawn level, to the owning client only. The pawn-tuning compare ignores the speed; the resend compare does not.
- **Snapshot.** The weapon action record gains a strike kind with its lane and index **[clips]**, and the owner-private weapon projection gains the quick slot.
- **Versions.** `WIRE_VERSION` (50 at read), `SNAPSHOT_VERSION` (32 at read) and the tuning epoch (21 at read) advance by one each, after the advances the timings and clips briefs take. No message variant is added.
