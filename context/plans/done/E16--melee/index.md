# E16--melee

Brief · resumable · Epic 16 · reads: `context/lib/entity_model.md` §Components (Weapon vocabulary, Weapon state, Weapon activations, Weapon speed, Weapon clips, Attack modes, Knockback, Allegiance, Equipment sets), §7 (Radial entity overlap), §7c (What behavior sees, Stances and attacks, Clip-timed attacks, Leap) · `context/lib/networking.md` §Combat authority, §World-LOS-only validation, §Version gates · `context/lib/scripting.md` §1, §2, §11 · `context/lib/input.md` §2 · `context/lib/movement.md` §6 (Body spacing) · `docs/agent-runs.md` · read at 7a1b43d7b, with `done/E16--stat-driven-weapon-timings` merged

**Sequence:** third stride of Epic 21's weapon-animation sequence (roadmap §Weapon Animation). `done/E16--stat-driven-weapon-timings` and `done/E21--weapon-clips-and-hands` are built. This builds after `done/see-through-surfaces` lands. The Decisions of all three are contracts here. `done/E10--npc-pose-and-stagger` landed before any swing window existed, so this brief builds what it tagged **[melee]**: entering a `staggered` activity closes an open window, and victims already struck stay struck. Claims that rest on them are tagged **[timings]**, **[clips]** and **[surfaces]**; Path says which phase needs which. `research.md` holds the facts by symbol, the derivation, each rival as code, and the pinned orderings (P rows) that Acceptance cites.

## Problem
Requested capability (owner, 2026-12-15): one melee vocabulary for every wielder. Today a player has no melee at all. An NPC's contact attack is a separate system: one distance check on its chosen target, on the ground plane, with no knockback, and nothing a player's weapon shares. When this is done, any wielder swings strikes. A swing hits everyone within its reach and arc during its hit window, once each, whom friendly-fire rows allow. Weapons chain strikes into combos. A player has a quick melee on its own command with any weapon in hand. NPC contact attacks are gone, replaced by strikes. Knockback takes an authored direction, and attack speed is a stat of the wielder. In co-op a client's hit lands as soon as a gunshot's would, and peers agree on every swing's ticks.

## Decisions
- **One vocabulary** (owner, 2026-12-15). `resolution` gains `melee`. A melee weapon's actions hold strikes in place of shots, and run on the weapon machine every wielder already shares. The engine owns the sweep, the window, the chain, admission and validation; the author owns every number. A weapon is melee on both actions and in every mode (session).
- **Strikes are handles** (owner, 2026-12-23). `defineStrike` returns a handle named by its binding, as `defineAttack` does; Luau passes the name first. An action's `steps` list the handles. A string where a strike belongs fails load.
- **A strike's name is a label, not a registry key** (session). Nothing looks a strike up by name, so no name is game-wide, unlike a mode's. One handle may repeat in a combo and serve any number of weapons and attacks. Two strikes may share a name; a diagnostic names the weapon or attack, the action, the step's position and the strike.
- **A strike is one execution** (session). A swing is one run of a strike. The strike is live from its start until its chain opens and its window has closed, or to the end of its swing where no chain follows. While it is live a player's pawn starts nothing else, so no start ever cuts into an execution, as `entity_model.md` §Components (Weapon activations) requires. A strike spends, emits and plays its `fire` sound as a shot does.
- **A charged strike** (owner, 2026-12-23). The press decides which strike of the combo it is; its window, chain and recovery count from the release. `scale` multiplies the strike's resolved damage, reach and knockback speed, authored or inherited, and the action's cost, so charge reaches a strike through it as it reaches a shot.
- **The sweep** (owner, 2026-12-20: reach and arc place a hit, never the drawn blade; the shape is session). On each tick its window is open, after that tick's movement, a strike hits every body with a point of its volume within `reach` of the wielder's body, in three dimensions, and inside a wedge of `arc` degrees about the wielder's yaw. The body here is the upright line from its feet to its eye, so a tall NPC, or one uphill, reaches down as far as it stands off (owner, 2026-12-23). Sight still starts at the eye. Static geometry and movers block it where they stop a shot **[surfaces]**; bodies do not. It hits what a shot hits, a corpse by its `shots` rule, through the allegiance check and the damage chokepoint, nearest first, each victim once per strike, at most 32 per strike. The hit's zone is the one a ray along the aim strikes on that victim, or none.
- **Hittable bodies get a spatial lookup** (owner, 2026-12-23). The sweep and splash both find candidates through it; no query walks every hittable body. A query returns what a walk of every hittable body would return at that moment, whatever has moved since the tick began.
- **Window ticks** (session). A window is open on every tick whose span touches it, the first and last included. One that falls between ticks, or is shorter than a tick, sweeps once, on the tick holding its start.
- **What times a swing** (owner, 2026-12-22). A player's strike takes its length and window from its view clip when that clip resolves and carries a `hit` span; otherwise from `swingMs` and `window`, and a clip without the span stretches to `swingMs`. The body clip always stretches to match. With no span and no numbers, a clip plays at its own length and the strike sweeps on its start tick; with no clip either, it only sweeps, so a weapon works before it has art.
- **A strike's clips live on the strike** (owner, 2026-12-23) **[clips]**. `view` and `body` take the entry shapes the clips brief defines; a weapon's other clips stay under `clips`. Clip and state names stay strings, since content resolves them.
- **The host resolves clip timing, and sends numbers.** This diverges from the clips brief, which keeps art out of balance **[clips]**; the owner's ruling on swing timing makes the strike the one exception. The host resolves each strike's length and window from its own clips at level install and on hot reload, and sends them in the weapon's payload row. A client never times from its own clip: it stretches the clip to the host's numbers, and no clip name crosses.
- **Resolved timing is readable as text** (owner, 2026-12-23). An edit to a clip changes balance, so the run dump gains a `strikes` section, one row per strike of each weapon and attack the level installs. A clip a strike's `view` names that does not resolve, or lacks a `hit` span, also warns once per level install. A release clip does not: a point, or no event, is a normal way to time an NPC's attack (owner, 2026-12-23). `postretro run --headless` and the live channel's `dump` both print it (`docs/agent-runs.md`).
- **Attack speed** (owner, 2026-12-15; the entry is **[timings]**). `weaponSpeed` gains `attack`, valid on a player and an NPC. It divides a strike's swing, window and chain, and the recovery or cooldown that follows, by the composition rule that block already has. Other weapons ignore it: fire rate stays out, as the timings brief rules. A player's strike latches its speed at its start, and a change moves nothing in flight.
- **The host follows the declared speed** (owner, 2026-12-23). A start declares the speed its client latched. The host times that swing by it, clamped to the range `weaponSpeed` accepts, as it follows a switch's durations **[timings]**. Cadence admission is bounded by that declared speed too. Accepted: co-op is PvE, anti-cheat is a non-goal (`context/lib/index.md` §4), and a compare would refuse honest swings.
- **Combos** (session). Every strike but an action's last authors `chain`. A start inside the previous strike's chain, both ends included, is the next strike; any other start is the first, gated by `recoveryMs` from the last strike's start. A chain belongs to its action and mode: a press on the other action, or after a mode change, waits for recovery and starts that action's own first strike (owner, 2026-12-23). A chain is open on every tick its span touches, and on one at least. Host and client each derive the strike from the client ticks of admitted starts, and a refused start ends the chain on both.
- **A melee stance is an attack mode** (owner, 2026-12-23). A mode replaces an action whole, its combo included, so each stance has its own strikes, and the mode commands and alt-fire routes change stance as they change any mode. A mode's `rangeScale` and `damageType` change only what a strike inherits from the weapon; an authored `reach` or `damageType` stands.
- **A mode's held pose** (owner, 2026-12-23; the fallbacks are session) **[clips]**. A mode on any weapon may carry an `idle` entry for each view, played in place of the weapon's `idle` while the mode is applied. An omitted entry falls back to the weapon's, and a view entry is unread on a weapon with no viewmodel, since weapons share modes. The pose fades in as any change of action does, after a swing under way ends. The owner's view follows its own selection. A connected owner's own body, and every other peer, a late joiner included, read the applied mode from the pawn's record. A pose never enters the tuning payload.
- **A start names its strike** (owner, 2026-12-23). A client learns of a refusal a round trip late, and by then may have started the next strike. So a start carries its strike's index in the action, and the host refuses one that is not the strike it derives. The client retracts it as any refused start, and its next press begins the combo on both.
- **An early press is kept** (session). A press up to a fixed buffer before the pawn is free starts on the first open tick, on the client, which stamps the start with that tick. A live swing or burst, recovery, a raise and the hold after a mode change (`modeSwitchMs`) all count, and quick melee is buffered alike (owner, 2026-12-23). This diverges from `entity_model.md` §Components (Weapon activations), where a blocked press is consumed: a combo that drops every slightly early press reads as broken. It holds for a melee action only, and an earlier press is consumed.
- **A swing takes many declarations.** A strike mints one shot. The client sweeps the bodies it draws and, on each tick that finds new victims, declares them at once, stamped with that tick. This diverges from "one authorized fire accepts at most one declaration" (`networking.md` §`shot_id`), for melee shots only.
- **How long a melee shot stays open** (session). It retires `MAX_OPEN_SHOT_AGE_TICKS` after the host resolves its window's last tick, or its cut. Until then a declaration stamped inside the window and before any cut can land; one stamped outside never does. The host answers a swing with one verdict, on its first declaration; later ones are judged and draw none (owner, 2026-12-23).
- **What the host compares** (owner, 2026-12-23). A declaration waits until the host resolves its tick, or passes it. The arc is judged by the yaw that the client's own command for that tick carried, kept from intake, so a player turning through a stall loses no honest hit. Reach and sight are judged from the pawn resolved for that tick, or from the live pawn once the tick has passed. A record lands when the shot is open, the tick is in the window, the victim is one a shot may hit and not yet struck by this strike, the friendly-fire row lands, the static world gives sight from the eye to the point, and the point is within reach times `HIT_RANGE_TOLERANCE`, measured from the body as the sweep measures, and inside the arc. So a client can name any live body with a point its own swing reaches, as a gun's can (`networking.md` §World-LOS-only validation).
- **Immediate hits** (session). The owning client predicts the swing and its contacts: impact sound and burst play on the contact tick, as for hitscan. Health and knockback stay the host's. A host player's and an NPC's swing sweep on the host with no declaration.
- **Quick melee** (owner, 2026-12-22; the lane and gates are session). A player's `inventory.quickMelee` names a melee weapon held in a slot outside the numbered wieldable slots and the switch cycle; omitted, it is the SDK's `fists`, and `false` is none, since Luau cannot tell `nil` from omitted. A weapon's own `quickMelee` takes its place while that weapon is in hand, and `false` there is none (owner, 2026-12-29). Each quick weapon is an ordinary instance, with its own recovery and resource. The `quick_melee` command starts its primary action on a third activation lane, which wins a tick it shares with a primary or secondary press. It works with no weapon in hand. Life state, a fire-blocking vault, a lower and a raise refuse it, as they refuse fire, and the raise's last tick admits it.
- **What quick melee interrupts** (owner, 2026-12-22; the limits are session). It cancels a charge with no shot, unless the action sets `charge.interruptedBy.quickMelee` to `false`, which consumes the press. It ends a reload as a switch does, losing its progress: a shell reload keeps its shells, and a weapon whose reload blocks a switch consumes the press. A live burst or swing consumes it, outside the buffer. The slot is never holstered: its recovery, heat and cell always run, and a quick swing freezes nothing on the weapon in hand.
- **`quick_melee` has no engine binding** (owner, 2026-12-23; `input.md` §2 Layering). A mod binds it in its manifest `input` block, and no existing command's engine default changes. The dev mod binds it as the example does, which frees `right_shoulder` from `cycle_attack_mode_next`.
- **Its relevance and its warning** (session). The command is relevant when a player's inventory resolves a quick-melee weapon, and follows host tuning in co-op. It accepts `press` only, since the slot's action may charge. Where the mod authored `quickMelee` and its `input` block names no input for a device class, one warning at load names the command, the class and the block (owner, 2026-12-23). The default `fists`, and an authored empty list, log nothing. The controls panel lists the command either way, so a player can bind it.
- **Knockback direction** (owner, 2026-12-15; the frame is session). A `knockback` block may author `direction` in the attacker's yaw frame at the hit: right, world up, and level forward. Omitted, a gun keeps its travel direction and a strike pushes from the wielder's centre toward the victim's. A strike's own `knockback` replaces the weapon's whole. The host computes it from the pawn and yaw it judged by; a client's point never steers a melee push. A block with both `direction` and `upwardBias` fails load: they do the same job (owner, 2026-12-23).
- **Contact attacks are removed** (owner, 2026-12-15 and 2026-12-22), in the change that converts every consumer, with no alias. `damage`, `maxRange` and `damageType` on an attack fail load, naming the attack and the fix: put them on a strike.
- **An attack names its strike** (owner, 2026-12-23). `defineAttack({ strike, cooldownMs, … })` is the form for an NPC that strikes with its body. Load-time lowering builds a built-in melee weapon behind each such attack, so the runtime has one melee path and each attack keeps its own cooldown. The weapon is carried under every equipment set, never wielded or holstered, always ready, and needs no `mesh.mounts` entry. An NPC that carries a real melee weapon names it with `weapon`, under today's equipment rules, and swings the first strike of its primary action in the attack's mode.
- **What an attack's strike supplies** (session). `release` owns the animation and a graph owns the chain, so that swing reads no `view`, `body`, `swingMs` or `chain`. `window` runs from the swing's start when no span times the release. A strike that authors one of the unread fields and that no weapon lists warns once at load, naming the field.
- **Attack fields by form** (session). The field table says what each form takes. Both keep `sound`, `draws`, `engagementRadius` and `standoffDistance`, and the attack's `sound` plays as today; a built-in weapon has no sounds of its own. `engagementRadius` and `standoffDistance` default from the reach, and a standoff is never held below the body-spacing distance. `leap` reads the same standoff.
- **The built-in weapon's name** (owner, 2026-12-23). It is `<archetype>:<attack name>`, as `brute:slam`, since two archetypes may each declare a different attack of one name. Kill credit, the damage source, weapon cues and the `strikes` dump read it; a load error names the attack and its strike instead.
- **When an attack swings** (owner, 2026-12-22: close to today's timing and range, and everyone in reach is hit). With no clip moment, a swing starts on the first tick that clears today's gates: turn, cooldown, live target, sight, the 15 degree facing check and reach, measured as the sweep measures, so height counts. At a clip moment only turn, cooldown and the surface hold below gate it: the NPC is seen to swing, so the sweep hits whoever stands in it, wherever its target has gone. A release that began with its turn keeps it through its last moment, even when its target leaves the game; a projectile then has no one to aim at, so it whiffs into its cooldown, as today (owner, 2026-12-23). The clip event `release.at` names is the moment, `hit` when omitted, as today; where that event is a span, the span is the window. With `at: false` no event is read (owner, 2026-12-23). An NPC's wedge follows its body yaw.
- **An NPC waits for a target it can reach in height** (owner, 2026-12-23). A row into a strike attack waits in line and takes its turn only while the target is within `queueRange`, measured as the sweep measures. So an NPC under a catwalk holds its stance and does not swing at the air. `brain.targetDistance` stays on the ground plane, so a hand-written wind-up that reads it still ignores height.
- **A surface that passes sight and stops shots still holds the attack** (owner, 2026-12-23) **[surfaces]**. The fire gate checks for such a surface at a clip moment too: no swing starts, and the hold counts in `attacksHeldInActivity`, once per hold and once for each moment it whiffs. A swing that starts ends its own attack's hold, as a launched shot does, whether or not it hits.
- **Swings in the graph** (session). A swing's start begins the attack's cooldown; a release that started no swing whiffs into it, as today. Each pass of a repeating release starts a swing at its moment, and no recovery gates a later pass. A swing that starts while the same attack's last window is open closes that window first. An impact flinch closes an open window: victims already struck stay struck. A window sweeps on the ticks its NPC acts, and a dormant run resolves it once.
- **An NPC keeps its target through an attack** (owner, 2026-12-23). From the start of an attack's tell until its strikes and shots end and its `recover` animation is done, the NPC switches to no other target, neither a nearer one nor one that hurts it. This holds for every attack, a gun burst or a lobbed grenade as much as a swing, and until the last of two overlapping attacks ends. Waiting for a turn, in a stance or a hand-written wind-up, is not yet an attack, and a cooldown is not part of one. The next decide after it ranks targets as today. It replaces two built rules: a switch mid-tell carried the tell to the new target, and one mid-burst cancelled the burst (`done/E10--enemy-stances-and-telegraphs` P33, `done/E10--enemy-combat-movement` P6). A target that dies or leaves is not replaced mid-attack: a live swing runs on, a release that has begun still swings (**When an attack swings**), and a tell or burst ends as it does today without a target. Authored rows still end an attack where they can today.
- **An NPC's live swing stands alone** (session). Once started, a swing runs its window and holds its turn until the window closes, whatever becomes of its target and whatever attack starts next. A strike never cancels a burst from the weapon the NPC wields, nor a burst a strike, so melee and ranged attacks still overlap (`entity_model.md` §7c, Turns). Only the same attack's next swing, a flinch, the NPC's own death or removal, and a cut under **Lifecycle** below end it early.
- **NPC attack speed** (session) **[clips]**. An activity whose attack swings a strike plays its release and recover states at their rate times the NPC's `attack` speed, latched on entry, through the rate scale the clips brief adds for `wield`. The latched speed also divides the swing's window and the cooldown after it. A tell's hold is never scaled.
- **A reach that can never land warns** (session). Body spacing keeps an NPC off a player by a distance the author can raise (`movement.md` §6). An NPC attack whose strike cannot touch any player the mod declares across it warns when the graph binds and on each reload, naming the attack and the least reach that works. It runs whether or not `spacingRadius` is authored.
- **Presentation** (session) **[clips]**. A strike is a fitted action, and the action record names the running strike and the mode it started in, so observers and late joiners see it. A strike with no resolved view entry fires the drawn weapon's `fireKick`. A quick swing draws the quick weapon's viewmodel beside the weapon in hand, which dips out of the way and comes back (owner, 2026-12-28). A quick weapon on the hand's own viewmodel plays its clips there, so a rifle can strike with its butt. One with no viewmodel kicks the weapon in hand. A charge can name a wind-up clip in each view, which plays over the time to full charge and holds its last frame.
- **Lifecycle.** A switch, drop, death, fire-blocking vault, descriptor replacement or level change cuts a swing as it cancels any execution: the window closes, struck victims stay struck, and the chain resets. A hot reload that changes a strike, its clip's timing included, cuts a running swing on host and client and resends the payload, as any tuning change does (owner, 2026-12-23). An edit to the clip file itself takes effect at the next level load, as every model edit does.
- **Shape errors** (session) fail load in both parsers, naming descriptor and key path: anything the field table refuses, and also a strike on a weapon that is not melee, or a shot on one that is; `pelletCount` above 1, a spread or bloom field, `projectile`, `splash` or `muzzleOffset` on a melee weapon or on a mode it lists; `quickMelee` naming a weapon with an `ammo` resource; a mod entity named `fists`. A chain on an action's last strike is legal and unread, so a handle can end one combo and continue another.
- **Asset errors** (session) never fail load. A `hit` span that ends after its strike's chain opens delays the next strike to the span's end, and one that ends after the chain closes leaves no next strike; either warns once per level install.
- **Not doing.**
  - Lunge (its own roadmap item), executions, hitstop, blocking and parries.
  - A weapon that shoots on one action and strikes on another: quick melee covers a gun's melee.
  - A clip for the change of stance, a combo that flows from one stance into another, and movement speed or blocking per stance: a stance here is its strikes and its pose, and each of these can be added later.
  - Rewind or position history.
  - NPC combos by chain: a graph already chains attacks.
  - Hitscan NPC attacks.
  - Melee on a projectile trap: a trap already refuses any weapon that is not a projectile.
  - Drawing a hitmarker: nothing draws one today, and `drafts/coop--predicted-combat-feedback` sends it to its own session.
  - Quick melee for NPCs: an NPC's attacks already strike beside whatever it wields.
  - A quick slot a pickup or drop can change: a later brief may add it.

### Scripting surface
```ts
import {
  attackMode, brain, configureCommand, defineAttack, defineAttackMode, defineEntity, defineMod, defineStance, defineStore,
  defineStrike, fists, read,
} from "postretro";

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

const rising = defineStrike({
  arc: 60, swingMs: 350,
  window: { startMs: 90, endMs: 170 },
  view: { clip: "rising" }, body: { state: "blade_rising" },
});

// Two stances. The high one sets nothing, so it is the blade's own combo and pose.
export const highStance = defineAttackMode({ label: "High" });
export const lowStance = defineAttackMode({
  label: "Low",
  primary: { trigger: "press", recoveryMs: 500, steps: [rising] },
  clips: { view: { idle: { clip: "low_idle" } }, body: { idle: { state: "blade_low" } } },
});

export const blade = defineEntity({
  canonicalName: "blade",
  components: {
    weapon: {
      resolution: "melee",
      damage: 30,
      range: 2.2, // reach, from the wielder's body
      knockback: { speed: 3 }, // no direction: away from the wielder
      primary: { trigger: "press", recoveryMs: 700, steps: [slash, slash, overhead] },
      secondary: attackMode.cycle(), // alt-fire changes stance
      modes: [highStance, lowStance],
      viewmodel: "models/blade/view.gltf",
      clips: { view: { idle: { clip: "high_idle" } }, body: { idle: { state: "blade_high" } } },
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
    inventory: { loadout: [blade], quickMelee: fists }, // the default; false for none
    weaponSpeed: { attack: read(skills.fury).plus(1) }, // 1 to 2
  },
});

// An NPC strikes with its body: the attack names the strike and keeps its own cooldown.
const jab = defineStrike({ arc: 90, reach: 2, damage: 8 }); // sweeps once, at its moment
const slam = defineStrike({ arc: 140, reach: 3, damage: 14 });

const cock = defineStance({ animation: "punch_windup", holdMs: [400, 800] });
const crouch = defineStance({ animation: "leap_windup", holdMs: 666 });

const jabAttack = defineAttack({
  strike: jab, cooldownMs: 800,
  beginningStance: cock, release: { animation: "punch_strike" },
});
const leap = defineAttack({
  strike: slam, cooldownMs: 6000, queueRange: 50, standoffDistance: 1.5,
  beginningStance: crouch, release: { animation: "leap_strike", motion: "leap", speed: 14 },
});

export const brute = defineEntity({
  canonicalName: "brute",
  components: {
    /* health, mesh, … */
    behavior: {
      initial: "chase",
      moveSpeed: 3,
      activities: { chase: { animation: "walk", motion: "chaseTarget" } },
      transitions: {
        chase: [
          { to: cock, when: brain.targetDistance.le(2) },
          { to: crouch, when: brain.targetDistance.le(50) },
        ],
        cock: [{ to: jabAttack }, { to: "chase", when: brain.targetDistance.gt(2) }],
        crouch: [{ to: leap }, { to: "chase", when: brain.targetDistance.le(2) }],
      },
    },
  },
});

export default defineMod({
  /* … */
  stores: [skills],
  entities: [blade, player, brute],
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
| strike `swingMs` | whole ms in [0, 60000] | `window.endMs`; with no `window`, its view clip's own length, else 0 |
| strike `window` | `{ startMs, endMs }`, 0 ≤ start ≤ end ≤ `swingMs` | `{ 0, 0 }`: the start tick |
| strike `chain` | `{ startMs, endMs }`, start ≥ `window.endMs`, end ≥ start | required before a later strike |
| strike `knockback`, `scale` | a `knockback` block; `damage`, `reach`, `knockbackSpeed`, `resourceCost`, a shot's axes but for `reach`, multiplying the strike's resolved values; an attack's strike has no charge to read | the weapon's, else none; 1 |
| strike `view`, `body` | a view entry `{ clip }`; a body entry `{ state }` **[clips]** | no clip for that strike |
| action `steps`, melee weapon | strike handles, at most 16 | required |
| mode `clips` | `{ view?: { idle }, body?: { idle } }`, in the entry shapes the clips brief defines **[clips]**; any other action fails load | the weapon's `idle` |
| `knockback.direction` | `{ right?, up?, forward? }`, finite, not all 0; never with `upwardBias` | travel direction; for a strike, away from the wielder |
| `inventory.quickMelee` | a melee weapon entity, or `false` | `fists` |
| `weaponSpeed.attack` | number or Number expression, [0.1, 10] | 1 |
| `charge.interruptedBy.quickMelee` | boolean | `true` |
| attack `strike` | a strike handle; never with `weapon` or `mode` | the attack names a `weapon` |
| attack `cooldownMs` | whole ms, 0 or more, where today 0 fails load; only with `strike` | required with `strike` |
| attack `queueRange` | metres, at least the reach, measured as the sweep measures; with `strike` or a melee `weapon` | the reach |
| command `quick_melee` | `press` bindings in the manifest `input` block | unbound; warns where `quickMelee` is authored |
| dump `strikes` | boolean, in a runspec's `dump` and the live `dump` spec | `true` |

Asset contract: a clip a strike's `view` names may carry one event named `hit`, and an NPC's release clip one of the name `release.at` gives, `hit` when omitted. Either is a span or a point, in the event format the clips brief defines.

A `strikes` row holds `owner` (a weapon's canonical name, or `<archetype>:<attack>`), `mode` (the mode whose own action holds the strike, `null` for the weapon's), `action`, `step`, `strike`, `length_ms`, `window_ms`, `chain_ms` or `null`, `clip` or `null`, and `source`: `clip`, `ms`, `ms_clip_lacks_hit` or `ms_clip_missing`. A length taken from a clip with no span and no numbers reads `ms_clip_lacks_hit`. An attack's row reads `clip` when a span times it, else `ms`.

## Acceptance
Co-op rows run on the host/client harness `coop--host-switch-timing` built, under its conditioned-link profile and again at 250 ms of injected delay. Automated rows use strikes timed in milliseconds and small models the tests build, so none waits on art.

### Automated
Surface
- [ ] The Scripting surface example, its elided blocks filled in, loads in TypeScript and its Luau mirror to the same descriptors. On a host the blade's three presses run `slash`, `slash`, `overhead`, and after alt-fire a press runs `rising`; the player's `quick_melee` swings `fists`; the brute's `jabAttack` strikes with 8 damage at 2 m and its `leap` queues from 50 m.
- [ ] Both parsers accept each field in the table alone and refuse each value the table or Decisions refuses, on first load and on reload, naming descriptor and key path. A melee weapon whose strikes omit every optional field loads.
- [ ] A strike name string in `steps` or in an attack's `strike` fails load. One handle listed twice in a combo, and in two weapons and an attack, loads; so do two different strikes of one name in one weapon.
- [ ] An attack that authors `damage`, `maxRange` or `damageType` fails load with a message that names the attack and tells the author to put them on a strike. Grep gate: no attack in `content/dev`, the SDK, its type tests or `docs/` authors one of the three.
- [ ] A strike that authors `view` and is named only by attacks loads and warns once naming `view`; the same strike also listed by a weapon logs nothing.
- [ ] An NPC attack whose strike cannot touch any declared player across the body-spacing distance warns once at bind and once per reload, naming the least reach that works, with `spacingRadius` authored and without; one a centimetre past it logs nothing. A mod with one player it can reach and one it cannot logs nothing.

Sweep
- [ ] A body ahead within reach is hit; one behind the wielder at the same distance, one past reach, and one whose volume lies wholly outside the arc are not. A body in reach on the ground plane but a floor above, past reach in three dimensions, is not hit; one on a low step inside reach is.
- [ ] A wall between wielder and victim blocks the hit, a closed mover does, a pane that stops shots does, a fence that passes them does not, and a body standing between does not. **[surfaces]**
- [ ] Under default rows a same-faction body takes no damage, knockback, policy or event; under a row that lands it, it is hit. A corpse whose state passes shots is passed; one whose state stops them is hit.
- [ ] Window ticks at 30, 60 and 240 Hz, and a window between ticks. (P1, P2)
- [ ] A victim that enters, leaves, or stays through the window; two victims on one tick; one victim across many ticks. (P3, P4, P5)
- [ ] With 40 bodies in reach, a strike hits the nearest 32 and no other.
- [ ] A swing aimed at a head zone applies that zone's multiplier; the same victim caught off the aim ray takes the unzoned amount.
- [ ] A sweep and a splash each return, through the lookup, the victims a walk of every hittable body returns, over seeded crowds; with 500 bodies in a level and three in reach, a sweep tests no body farther from the wielder's body than its reach plus the largest hittable body's extent. A body that steers, spawns, is displaced or dies earlier in a tick is found, or not, as it stands when the sweep runs, for a host player's swing and an NPC's.

Timing and speed
- [ ] A strike whose view clip carries a `hit` span takes its length and window from the clip; one whose clip lacks the span, or does not resolve, takes `swingMs` and `window`. A clip with no span on a strike with no numbers plays once at its own length and hits on the start tick. The body clip reaches its last frame on the swing's last tick in both cases. **[clips]**
- [ ] The `strikes` section of a headless run's dump lists the example's strikes with the numbers above and the right `source` for each of: a clip with the span, a clip without it, a clip that does not resolve, and no clip. A strike in a mode's own action names the mode, and one in the weapon's reads `null`. Lengthening the span in the clip changes that row and nothing else in the document; `strikes: false` omits the section. An attack timed by a point event reads `ms` and logs nothing. **[clips]**
- [ ] At attack speeds below and above 1, swing, window, chain and recovery each compose from their own baseline, and a hitscan weapon's cadence is unchanged. A stat change mid-combo moves nothing in flight, on a host, and on a joined client when the resend that carries it arrives mid-swing. (P8)
- [ ] Attack speed, and attack and switch speed together, that change on every tick. (P49)
- [ ] A reload of a strike's clip mid-swing, and peers holding different clips. (P28, P29)
- [ ] A `hit` span that ends after its strike's chain opens loads and warns once per level install, and a press in the chain starts the next strike once the span ends; one that ends after the chain closes warns, and the next press runs the first strike. A span that ends before the chain opens logs nothing. **[clips]**
- [ ] The payload row a shipped host sends carries each strike's resolved numbers and no clip name; the tuning epoch advances; a teammate's client receives none of the owner's attack speed.

Combos
- [ ] A press at each chain boundary, and after the last strike. (P6, P7)
- [ ] A secondary press inside a primary strike's chain, and a primary press inside it after a mode change, or after a stance changed and changed back, each wait for recovery and run their own first strike, on a host and on a joined client. (P53)
- [ ] A mode with a `rangeScale` and a `damageType` changes the reach and type of a strike that inherits both, and neither on a strike that authors both.
- [ ] A hold trigger on a melee action runs the combo through and restarts it after recovery.
- [ ] In co-op, a start the host refuses mid-combo, with the client's next start already sent and with none. (P39)
- [ ] A chain shorter than a tick, at 30, 60 and 240 Hz, opens on one tick, and a press on it runs the next strike.
- [ ] A charged strike sweeps nothing while charging. On release its window, chain and recovery count from the release tick on both peers, its damage and reach scale by the charge, and a release before the minimum swings nothing.
- [ ] A press inside the buffer starts the next strike on its first open tick for a single-player pawn, a host's own pawn and a co-op client alike. An early press on a hitscan weapon is consumed, as today.
- [ ] On a melee weapon with a `modeSwitchMs` longer than the buffer, a press inside the buffer before the hold ends starts the new stance's first strike on the first open tick, on a host and on a joined client; an earlier one is consumed. A press kept before a stance change starts the new stance's first strike if the pawn is free inside the buffer, else nothing.
- [ ] A kept press whose swing is cut before it opens. (P37)
- [ ] In co-op with no loss, a combo pressed at each chain's opening tick starts every strike on the host as it resolves that start's own client tick, the last strike as well as the first.

Co-op hits
- [ ] Each check the host makes has a record it refuses and one it permits: a retired shot, a tick outside the window, a corpse whose state passes shots, a row that reduces the hit to nothing, a point behind a wall, a point past reach times the tolerance, a point outside the arc. A corpse whose state stops shots is hit, from a client as from a host. A refused record applies no damage, knockback, policy or event.
- [ ] A declaration ahead of its tick and one behind it. (P11, P12)
- [ ] A victim that has moved since the client struck it. (P13)
- [ ] One hit per victim per strike across records and declarations. (P14)
- [ ] Two declarations of one swing that wait at the host together. (P36)
- [ ] A swing that declares on three ticks draws one verdict. After swings that hit nothing, one cut before contact and one that hit, the client keeps no predicted-shot record once each swing can declare no more.
- [ ] A swing across a teleporter that turns the pawn. (P44)
- [ ] A declaration stamped on a window's first tick and arriving on the last tick its shot is open is judged by that tick's own yaw. One stamped with a tick whose command the host never received is refused.
- [ ] The declarations the shipped client sends, not ones a fixture builds: one per tick that found a new victim, each stamped with that tick, none for a tick that found none.
- [ ] On the owning client the impact sound and burst play on the contact tick, before any verdict. The victim's health changes on the host tick the record lands, and knockback follows the judged pawn's yaw whatever point the record names.
- [ ] A swing cut short, and declarations that arrive late. (P15, P16)
- [ ] The host times each swing by the speed its start declares, and holds a speed outside the range to the range; the client times its own by the same value. (P9, P10, P45, P46)
- [ ] A quick start and a primary start on one client tick carry distinct shot ids, and the host admits the quick one.
- [ ] Wire: the quick button, the third lane, the declared speed, the strike index, the declaration tick, the applied mode and a recorded strike's mode round-trip the codec; a mode position past the weapon's list draws the weapon's own pose; an index past the action's strikes is refused; a lane tag past the third is refused at intake; the wire and snapshot versions advance.

Quick melee
- [ ] With a rifle in hand, with a blade in hand and with no weapon, `quick_melee` swings the slot's weapon. The switch cycle and the number row never select it, and a drop never drops it.
- [ ] Over a reload, a blocking reload, a charge, a switch, the gun's trigger, a primary press on the same tick, and a stance change on the same tick. (P17, P18, P19, P20, P21, P22, P52)
- [ ] A shell reload cut by a quick swing keeps the shells it loaded. A weapon holstered through a quick swing keeps its recovery frozen, and the weapon in hand does not.
- [ ] On a joined client with a rifle in hand, two quick presses one recovery apart are both admitted, each at its own client tick, and the rifle's recovery loses no tick to either swing.
- [ ] With and without a weapon in hand, on a host and on a joined client, a quick press swings nothing in a life state that blocks fire and in a fire-blocking vault.
- [ ] A quick swing with a rifle in hand draws the quick weapon's viewmodel beside it until the swing ends, while the rifle dips and is back up as it ends. A quick weapon on the rifle's own viewmodel plays its clip on the rifle, which does not dip; one with no viewmodel leaves the rifle up and kicks it.
- [ ] `quickMelee` omitted swings `fists`; `false`, in TypeScript and in Luau, makes the command irrelevant: unbound, unlisted, with no warning.
- [ ] With no `input` entry, `quick_melee` has no input on either device class, and the controls panel lists it and accepts a rebind. Each class warns once naming the command when the mod authored `quickMelee`; with `quickMelee` omitted, or for a class with `[]` authored, nothing logs. A `hold` binding on it is refused.
- [ ] Every command that exists at read keeps its engine default inputs. In the dev mod, `KeyV` and `right_shoulder` swing, `right_shoulder` does not cycle the attack mode, and the binding table reports no conflict.

Knockback
- [ ] A strike with `direction` forward and up pushes along the attacker's yaw whatever its pitch; one with right pushes to the attacker's right; one with none pushes from the wielder's centre toward the victim's. A hitscan weapon with no `direction` pushes as today, bit-equal.

NPCs
- [ ] An NPC swing's victims, and a target that steps away before the clip moment. (P23, P24)
- [ ] An attack with no `hit` event strikes on its entry tick; one with a point `hit` strikes on the moment's tick; one with a span sweeps through it. A release whose `at` names another event is timed by that event, and one with `at: false` on a clip that carries a `hit` span strikes on its entry tick for its own `window`. The dev brute's jab, slam, lunge, charge, combo and leap start on the ticks recorded from their contact forms before removal, for a still target at each attack's reach.
- [ ] Each attack's cooldown is its own. (P33)
- [ ] An NPC under a catwalk whose target is in reach on the ground plane but not in three dimensions starts no swing without a clip moment, and misses that target at one.
- [ ] An NPC in a stance under a catwalk, its target inside `queueRange` on the ground plane but not in three dimensions, takes no turn and stays in its stance; it swings once the target drops into range. (P50)
- [ ] An NPC that stands off at its reach starts its swing, without moving closer, at a target 1.5 m below it on a ramp, and at a crouched player on level ground when the NPC is twice that player's height. A target 5 m above it at the same ground distance draws no swing.
- [ ] `queueRange` with `strike` queues from that distance and omitted from the reach. An attack with no `standoffDistance` stands off at its reach, and never inside the body-spacing distance.
- [ ] A flinch mid-window, a repeating release, and a pass that overlaps the last. (P25, P26, P38)
- [ ] An NPC whose five-tick window falls inside one dormant run sweeps it once and hits each victim once.
- [ ] A strike beside a rifle burst, each started first, and a target killed or removed mid-window. (P34, P35)
- [ ] A better target offered mid-attack, for a swing, a gun burst and a telegraphed projectile; two overlapping attacks; a target lost mid-attack; a target that disconnects between the release and its moment; one attack straight into the next. (P40, P41, P42, P43, P47)
- [ ] An attack with no tell and no `recover`, on a 6000 ms cooldown, switches to a better target on the first decide after its last shot or window tick. An NPC in a hand-written wind-up whose turn is not granted switches to a better target whose allowance has room.
- [ ] With a budget of one and a strike whose window outlasts its release and recover, a second NPC's turn is granted only after the window closes.
- [ ] Holds at a pane: in reach across it, across a fence, at a clip moment, and held, swung, held again. (P30, P31, P32) **[surfaces]**
- [ ] An NPC with equipment sets strikes with a `strike` attack whichever weapon it wields, mid-switch included, and logs no missing-entry warning. A melee `weapon` it carries is ready only while wielded.
- [ ] A kill by a `strike` attack credits the NPC with `<archetype>:<attack>` as its weapon, and the attack's `sound` plays once per swing. Two archetypes whose attacks share a name and differ in strike load, and each strikes with its own numbers.
- [ ] Speed on an NPC swing; a client draws the release at the same rate. (P27) **[clips]**

Lifecycle and presentation
- [ ] A weapon swing's `fire` sound and Activate cue come once per strike, and an Impact cue once per victim's tick, on host and observers.
- [ ] An observer, and a client that joins mid-swing, see a remote pawn's strike on its body from the tick the action record names. **[clips]**
- [ ] A stance changed mid-swing, seen by the owner, an observer and a client that joins. (P48) **[clips]**
- [ ] A switch between two weapons that both list modes, seen by an observer and on the host seat. (P51) **[clips]**
- [ ] A mode's `idle` entry plays in each view while the mode is applied; one it omits plays the weapon's. The same mode on a weapon with no viewmodel loads. The payload row names no pose, and a pose edit resends nothing. **[clips]**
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

### Added after the first playtest (owner, 2026-12-28 and 2026-12-29)
- [ ] A weapon's own `quickMelee` is what the command swings while that weapon is in hand, on a host, a joined client and in an observer's view; `false` swings nothing; omitted, the player's own swings. Each keeps its own recovery across a switch.
- [ ] A charge's wind-up clip plays over the time to full charge in each view, holds its last frame, and ends on release, on a cancel and on a switch, for the wielder and for an observer.
- [ ] In the dev mod, three hunters claw one target, and a fourth stays out of reach and does not claw until one of them dies.
- [ ] Manual: the blade's two stances look and feel different, the hammer's and the fists' charged strikes read as wound up, and the gun's return from a punch and from a rifle butt has no hitch.

## Path
Non-binding. Derivation is in `research.md`.
- **Phases, each provable alone.** 1, strikes on a host: the handle, the resolution mode, the sweep through the lookup, combos, attack speed, knockback direction, the `strikes` dump, all timed in milliseconds; the target kept through an attack; and one brute chain (charge, cock, jab) on the `strike` form beside the contact attacks that remain. 2, co-op: the lane, the declared speed, declarations, the payload rows. 3, quick melee and its binding. 4, clips: the `hit` span, host-resolved numbers, strike actions and the record, and a mode's held pose **[clips]**. 5, the remaining conversions and the removal of contact attacks, last. Phase 4 needs the clips brief and phase 5 the see-through brief; a tagged row in an earlier phase waits for its brief.
- **First slice:** a milliseconds-timed blade on the host/client harness under 250 ms of delay. It falsifies two assumptions: that judging the arc by the yaw the client sent for that tick admits the leading edge of a fast turning sweep, and that both peers agree on the chain after the host refuses a start mid-combo.
- **Strongest rival:** the host sweeps for a client's swing itself, from its own bodies, and the client declares nothing. It needs no validation, and it hits what the client did not see and misses what it did, by up to a round trip of victim travel.
- **Strongest rival for NPCs:** the brain calls the shared sweep with no weapon behind it. It loses because an NPC may also carry a real melee weapon, so the weapon path must run strikes anyway, and two paths would drift.
- **Seams, by symbol** (facts in `research.md` §Verified facts). `ResolutionMode` is compared with `==` at most sites, so the compiler will not list them: grep them all. `ActivationStep` and `advance_weapon_activation` gain the strike; the chain memory is a `WieldableState` variant. `entities_in_sphere` and `for_each_hittable_candidate` are what the lookup replaces; `nearest_entity_hit_ignoring` supplies the zone. `knockback_impulse` takes the frame. `run_local_weapon_command_inner` returns before any lane runs when no weapon is held. `deliver_due_start` and `ActivationCadence` take the lane, the slot outside the ten and per-strike recovery ticks. `ingest_hit_declaration` and `apply_valid_hit_record` split a melee path that does not retire on bind. `AttackParams`, `validate_attacks`, `engagement_radius_for_action`, `resolve_projectile_attacks` and the `Contact` arms in `compute.rs` and `apply.rs` are the conversion; `AiWeaponControllers::advance_actor` holds the one-active-weapon, lost-aim and projectile-only rules a strike must escape. `PendingHitDeclarations::push_at` drops a second declaration for a shot id already pending. `predict_with_liveness` and `predict_client_weapon_command` return early with empty hands, as the host does. `derived_relevance` and `RelevanceFacts` take the command. `compute.rs` re-ranks a retained target on every decide (`evaluate_acquisition`), which is where an attack in progress must hold it; `arbitrate_attack_turns` ends a turn, and so an execution, on a switch. `AttackParams::queue_distance` is read once, in `graph_eval/transitions.rs`, against the ground-plane `target_distance`. `observe_activation` is the precedent for keeping a command's yaw at intake. `HostSwitchTiming::start_refused` matches the weapon being lowered or raised, so the quick lane must ask it about the weapon in hand, not its own.
- **Speed.** `WeaponSpeedDescriptor::entries` lists the block's entries; the NPC `reload` warning does not apply to `attack` **[timings]**. One composition function serves both peers, since the host recomputes from the declared speed.
- **Payload.** `strip_local_presentation` is the precedent for what a row leaves out, and `modes_from_weapon` builds the modes a row carries; `differs_only_in_switch_speed` gates the resend cadence; the attack speed sits with the switch speed **[timings]**.
- **Not verified:** listed in `research.md` §Not verified. One could change the plan: whether a headless run preloads viewmodels, whose clips time a player's strike.
- **Docs.** `docs/scripting-reference.md` gains strikes, melee weapons, the `strike` attack form, `inventory.quickMelee`, the `quick_melee` command and its binding, `knockback.direction`, `weaponSpeed.attack` and a mode's `clips`, with stances as its example, and loses contact attacks. Its passages on a tell that follows a switched target, on passes lost to a switch, and on switching while engaged take the kept target. It says that `brain.targetDistance` ignores height and `queueRange` does not. `docs/character-animation.md` gains the `hit` span, and `docs/agent-runs.md` the `strikes` section.
- **Large files** this touches: `crates/netcode/src/lib.rs`, `crates/net/src/wire.rs`, `crates/postretro/src/main.rs`, `crates/sim/src/weapon/mod.rs`, foundation `types/behavior/recursive.rs`. New code goes in its own modules.
- **At promotion** `context/lib` takes this contract, marked "decided, not yet built", in `entity_model.md` §Components (Weapon vocabulary, Weapon activations, Weapon speed, Weapon clips, Attack modes, Weapon mounts, Equipment sets, Knockback), §7 and §7c, `networking.md` §Combat authority and §`shot_id`, `scripting.md` §2 and `input.md` §2 (Relevance). §7c takes the kept target as an amendment to Noticing, the retaliation bullet (Peers are candidates), Turns and Release exit. **At landing** drop the markers and state the version advances in §Version gates.
- **Re-read at landing:** `drafts/E10--coop-enemy-telegraph-sounds`, whose contact `sound` half meets the `strike` form; `done/see-through-surfaces`, whose pins S34 and S40 say "contact"; `in-progress/movement--slope-following`, which moves `spacingRadius` and an NPC's `knockback` into `movement`, keeps a leap off ground its NPC would slip on, and advances the tuning epoch; `drafts/E10--stealth-opener`, whose P51 assumes a melee shot's hits resolve on one tick; `drafts/coop--predicted-combat-feedback`, which hands a predicted push over at the tick a shot's first verdict names, where a melee shot's later victims land on later ticks; `drafts/E10--npc-response-to-downed-targets`, whose example authors a contact attack; the roadmap's **Mobile stances and per-enemy reach**, whose choice after a target switch mid-tell no longer arises.

## Open questions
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
| mode pose | new field on `AttackModeDescriptor` **[clips]** | `"clips"`: `"view"`, `"body"`, each with `"idle"`; not in the tuning payload | `defineAttackMode({ clips })` | same | n/a |
| attack strike form | new field `strike` on `AttackParams`, beside today's `cooldown_ms` | `"strike"`, `"cooldownMs"` | `defineAttack({ strike, cooldownMs })` | same | n/a |
| built-in weapon | lowered weapon descriptor | `"<archetype>:<attack>"` | n/a | n/a | n/a |
| knockback direction | new field on `KnockbackDescriptor` | `"direction"`: `"right"`, `"up"`, `"forward"` | same | same | n/a |
| quick slot | new field on `InventoryDescriptor`, `quick_melee` | `"quickMelee"`: canonical name or `false` | `inventory.quickMelee` | same | n/a |
| default quick weapon | reserved canonical name | `"fists"` | `fists` | `fists` | n/a |
| attack speed | `attack` on `WeaponSpeedDescriptor` **[timings]** | `"attack"`: number or IR node | `weaponSpeed.attack` | same | n/a |
| charge interrupt | new key in the closed map | `"quickMelee"` | `interruptedBy.quickMelee` | same | n/a |
| hit event | reserved event name; an NPC release reads the name in `release.at` | glTF animation `extras.events[]`: `"hit"`, with `end` for a span | n/a | n/a | n/a |
| command | `Command::QuickMelee`, `Action::QuickMelee` | `"quick_melee"` | `configureCommand("quick_melee", …)` | same | n/a |
| quick lane | `ActivationLane::Quick` | lane tag 2 | n/a | n/a | n/a |
| owner attack speed | new field on `TuningPayload` | `"weapon_attack_speed"` | n/a | n/a | n/a |
| timing dump | new dump section | `"strikes"`; rows: `"owner"`, `"mode"`, `"action"`, `"step"`, `"strike"`, `"length_ms"`, `"window_ms"`, `"chain_ms"`, `"clip"`, `"source"` | n/a | n/a | n/a |

TypeScript and Luau both ship; `research.md` §Scripting surface in Luau mirrors the whole example.

## Wire format
Bitcode owns the byte layout (`networking.md` §Wire/codec invariants); no manual layout.
- **Input command.** `InputCommand` gains the quick button as a `WireFireButtonState`, appended last. `WireActivationInput` gains the declared attack speed in unsigned whole thousandths, 0 when the start is not a strike, and the strike's index in its action, one byte, 0 likewise. A lane tag of 2 names the quick lane.
- **Hit declaration.** `HitDeclaration` gains the client tick of its contacts, read for a melee shot and ignored for any other. A melee shot id draws one `ShotVerdict`, for its first declaration.
- **Tuning payload.** JSON, as the rest of it. A melee weapon's row gains its strikes with resolved length and window, in whole milliseconds at speed 1. The payload gains one optional row for the quick slot and `weapon_attack_speed` at pawn level, to the owning client only. The pawn-tuning compare ignores the speed; the resend compare does not. A resend that changes only the switch speed, the attack speed or both keeps the switch speed's cadence and its one clock **[timings]**, since a start declares the speed it runs at (owner, 2026-12-23).
- **Snapshot.** The weapon action record gains a strike kind with its lane, its index and the mode it started in **[clips]**. A player pawn's record gains its weapon's applied mode, valid only where `active_weapon_archetype` is. A mode is one byte, its position in the weapon's list counted from 1, 0 for none. The owner-private weapon projection gains the quick slot.
- **Versions.** `WIRE_VERSION`, `SNAPSHOT_VERSION` and the tuning epoch advance by one each, after the advances the clips brief takes. No message variant is added.
