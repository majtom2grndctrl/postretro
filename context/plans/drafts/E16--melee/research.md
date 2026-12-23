# E16--melee: research

Read at 0e9f834af (main caf2a1aa1 plus the handoff). Unmerged, read by ref only: `origin/claude/confident-lovelace-7xhq5e` @ 06ad1829f (stat-driven timings) and `origin/integration/viewmodel-motion-body-spacing` @ d7dac9fa3 (body spacing). `ready/E21--weapon-clips-and-hands` is a design with no code. Facts are named by symbol or doc section. Nothing here was run: no build, test or engine session.

Labels used below: **[timings]** rests on the unmerged timings branch, **[spacing]** on the unmerged spacing branch, **[clips]** on the unbuilt clips brief.

## Verified facts

Hits and validation
- `apply_valid_hit_record` (netcode `lib.rs`) checks, in order: the target resolves, `shot_damage_eligible`, a finite point, static-world `line_of_sight` from `attacker_eye` (hitscan only), distance from that eye to the point within `shot.range * HIT_RANGE_TOLERANCE` (1.25), and `verdict_lands`. It never compares the point with the target's position and checks no facing.
- `ingest_hit_declaration` calls `open_shots.retire` as soon as the declaration binds, then reads `records.iter().take(pellet_count)`. Nothing refuses two records that name one target.
- `ShotVerdict` carries a shot id, `accept` and `hit_accepted`, the last true when at least one record applied. A verdict is per shot, never per record.
- `HitRecord` is `target`, `point`, `zone`, `normal`. `HitDeclaration` is a `WireShotId` and the records. Neither carries a tick.
- Hitscan knockback direction is `point - shot.fire_origin` unless the shot holds a `projectile_direction`; `knockback_impulse(speed, upward_bias, direction)` (foundation `foundation_pods.rs`) blends toward world up and scales.
- `AuthorizedShot` (combat-model `shot_authority.rs`) freezes damage, range, pellet count, knockback, damage type, faction and life at FIRE. `MAX_OPEN_SHOT_AGE_TICKS` is 180.
- `networking.md` §Combat authority: no rewind and no position history; a client aims at bodies it draws in the past; an early HIT for a future ordinal waits for its decision; pending declarations are bounded to 64 per client.

Starts and cadence
- `deliver_due_start` (netcode `command_queue/activation_admission.rs`) delivers the oldest retained start once its command tick resolved, no execution is live and `host_time_allows`. It returns `None`, holding the start, while `live.is_some()`. `client_half_refuses` and `lags_allowance` refuse at once.
- `ActivationCadence` keeps one record per firing slot with its `recovery_ticks`; `window_bound` is the admission bound `networking.md` states.
- `ActivationLane` is `Primary` or `Secondary`; `from_tag` refuses any other tag. `ShotId` is pawn, start tick, lane and ordinal.
- `InputCommand` (net `wire.rs`) holds `fire_button`, `secondary_button`, `reload` and `WireActivationInput { initiation, release, cancel, attack_mode_press }`. A third button has no field.
- `WIRE_VERSION` is 49 and `SNAPSHOT_VERSION` 31 at read; `TUNING_PAYLOAD_EPOCH` is 20.

Weapon machine
- `WieldableState` is `Idle`, `Charging`, `Executing`, `Reloading`, `ShellLoading`, `Lowering`, `Raising`. `entity_model.md` §Components (Weapon state): a new timed state is a variant, never a field.
- `ActivationStep` is `Shot` or `Wait { ticks }`; `MAX_ACTIVATION_STEPS` is 64 and `MAX_ACTIVATION_SHOTS` 16. `entity_model.md` §Components (Weapon activations): a start never interrupts an execution, and a blocked press is consumed.
- `run_local_weapon_command_inner` (sim `weapon_stage/commands/local.rs`) returns the default result when `Inventory::active_wieldable` is `None`. A pawn with no weapon in hand runs no weapon logic.
- `Inventory` holds ten `wieldables`, `active_slot`, `switch_target`, `switch_origin` and `spawn_active_slot`. No slot lies outside the ten.
- `ResolutionMode` is `Hitscan` or `Projectile`. Most readers compare with `==` or `!=` (`weapon/mod.rs`, `weapon_stage/commands/remote.rs`, `traps/install.rs`, `weapon_validation.rs`); only a few `match`. A third variant compiles at the `==` sites and takes their false branch.
- `charge.interruptedBy` is a closed map whose one key is `vault` (`ChargeInterrupts`; `entity_model.md` §Components). The doc says later sources join that map.
- A switch abandons a magazine reload unless `blockDuringReload` refuses the switch (`may_switch` in `run_local_weapon_command_inner`; `networking.md` §Remote equip follows client ticks).

NPC attacks
- `AttackParams` (foundation `types/behavior.rs`) is one struct for both kinds: `weapon` and `mode`, or `damage`, `max_range`, `queue_range`, `cooldown_ms`, `damage_type`. The SDK type forbids mixing them.
- The attack gate in `compute.rs` needs a turn, a live selected target, `perception::fire_gate`, `within_attack_tolerance` (`ATTACK_FACING_TOLERANCE_RADIANS`, π/12) and the attack's cooldown. A contact attack then needs `distance <= max_range`; a weapon attack `distance <= resolved.range()`.
- `apply.rs` lands `AttackOutcome::Contact` on the selected target alone through `apply_contact_damage`, with `impulse: Vec3::ZERO`, source `ENEMY_ATTACK_SOURCE_ID` and the NPC as attacker.
- A weapon attack reads its weapon instead: `ResolvedProjectileAttack::range()` is the weapon's `range` times the mode's `range_scale`, and `cooldown_ms()` is the `recovery_ms` of the action the mode runs. `resolve_projectile_attacks` disables an attack whose weapon does not resolve as a projectile in that mode, with one warning.
- `AttackParams::queue_distance` is `queue_range.or(max_range)`: `None` for a weapon attack, which queues at any distance. `validate_attacks` requires `queueRange >= maxRange`.
- `engagement_radius_for_action` is the attack's `engagement_radius`, else its `max_range`, else the graph's. `standoff_distance_for_action` is the attack's `standoff_distance`, else that radius. So a weapon attack with neither falls to the graph's radius.
- `whiffed_release` starts the cooldown of a release that struck nothing: `params.cooldown_ms` for a contact attack, the resolved weapon's for a weapon attack.
- `AiWeaponControllers::advance_actor` runs every NPC weapon. A weapon is ready when the NPC has no equipment, or carries it and it is built in, or it is wielded with no switch running. It `expect`s a projectile on every shot.
- `MeshDescriptor::is_builtin_weapon` (entities `types/mounts.rs`) is true only for an entry with `muzzle_socket` and no `attachments`. `entity_model.md` §Components: an entry with neither rejects load.
- `entity_model.md` §7c: an impact flinch over a release cancels its hit and any burst in flight; a repeating release strikes once per pass and a later pass skips the cooldown; a dormant run resolves each moment inside its step once.

Queries
- `entities_in_sphere` (sim `splash.rs`) walks every hittable candidate, clamps the centre to each `damageable_volume` box, and optionally drops a candidate whose nearest point fails `line_of_sight_combined`. It has no arc and names no hit zone. It has no spatial index: cost is linear in hittable entities per call.
- `nearest_entity_hit_ignoring` (sim `scripting_systems/hit_zones.rs`) is zone-aware and returns the nearest hit only.

Timing content
- `done/E10--clip-timed-attacks`: "Clips stay in the compatibility digest's named gap; a client-predicted use of events would have to close it first."
- `TuningPayload` (combat-model `carried_loadout.rs`) holds ten optional `WieldableTuningPayload` rows and pawn fields. The host resends it when its whole-struct compare changes. `strip_local_presentation` already removes presentation fields from a row.
- **[clips]** A clip event with `end` becomes a span; fitted actions stretch a clip to a latched duration; the action record carries a pawn's running fitted action; `WireMeshAnimationState` gains a rate scale for the NPC `wield` rule.

Speed
- **[timings]** `WeaponSpeedDescriptor` has `switch` and `reload`, each `Option<NumberOrIr>`; `WEAPON_SPEED_RANGE` is (0.1, 10.0); `WeaponSpeedComponent` holds the evaluated values on the wielder. `EntityTypeDescriptor` refuses the block on a descriptor with neither `movement` nor `behavior`. Tasks 1 to 5 and 8 of its plan are done; the client's switch speed in the payload (task 6) and the measurements (task 7) are not.
- **[timings]** A switch declaration carries the latched lower and raise, and the host times from them without comparing.

Spacing
- **[spacing]** `min_body_distance(radius_a, radius_b)` (physics `movement/body_spacing.rs`) is the floor: `max(a + b, max(a, b) + 0.3)` metres, centre to centre on the ground plane. Its contract says melee reach, standoffs and lunge stops read it. An NPC stops at the floor and never pushes a player.

Input
- `Command` names are snake case (`shoot`, `alt_fire`, `reload`). Keyboard `KeyV` has no default. Every default pad button is taken: `RightThumb` crouch, `LeftThumb` sprint, both bumpers, the face buttons, the d-pad, `Select`.

Users of contact attacks
- TypeScript: `content/dev/scripts/reference-enemy.ts` (seven), `stance-surface.ts` (four), `shadow-hunter.ts`, `positional-sound.ts`, `equipment-surface.ts` (one of four), `sdk/behaviors/reference/entities.ts` (three), and the type tests `e10-typed-attacks.ts`, `e10-equipment.ts`, `e16-attack-modes.ts`. Luau mirrors exist for the dev scripts and the SDK reference. `docs/scripting-reference.md` names `maxRange` or `cooldownMs` on about 45 lines. The handoff counts roughly 45 test files, most in `crates/ai`.
- The dev brute alone has seven attacks with their own damage, range and cooldown, one with `repeat: 3`, one with `at: false` and `motion: "chaseTarget"`, one `leap` with `queueRange` 50 m.

## Corrections to the handoff
- **Built in.** The handoff says a `mesh.mounts` entry with no `attachments` is built in. Source needs `muzzleSocket` as well, and an entry with neither fails load. A melee weapon has no muzzle, so conversion needs its own built-in rule; the brief states one.
- **As guns do.** A gun's shot takes one declaration and then retires. Several declarations for one swing are a change to that rule, not a reuse of it.
- **Which fields a converted attack reads.** `queueRange`, standoff and cooldown read the attack's own fields only for a contact attack. A weapon attack queues at any distance, takes its engagement radius from the graph and its cooldown from the weapon's recovery. Converting an attack without new rules would silently change all three.
- **Versions.** `WIRE_VERSION` and `SNAPSHOT_VERSION` have each advanced by one since the clips brief was read.
- **Pad.** A new command has no free default pad button.
- Confirmed unchanged: every other fact the handoff lists that could be checked by symbol.

## Derivation

### A strike on the existing machine
The start lane holds a start while any execution is live (`deliver_due_start`). A combo press that cut into a live swing would therefore be delayed on the host and not on the client. So a strike is shaped to need no such cut: it is live until its chain opens, and the next strike is an ordinary start after that. The chain's end is only a deadline that decides whether that start is the next strike or the first. Both peers derive the strike from the client ticks of admitted starts, so no strike index crosses the wire. A refused start ends the chain on both, which keeps the two from counting differently.

A swing's hands-busy time is one number, `chain.startMs`, or the whole swing where no chain follows. It serves as the cancel point for every other start too. A second number for that would be a field nothing else reads.

The chain memory is weapon state. `entity_model.md` asks for a variant, and a lower already overwrites state, which gives "a switch resets the combo" for free.

### Conflict 1: a clip sets a gameplay duration
The clips brief keeps art out of balance and `clips` out of the payload. Melee has two owner rulings that a clip times a swing. Three ways to hold both:
- Digest the clips, as `done/E10--clip-timed-attacks` anticipates. It turns a mismatched model into a refused join and still leaves each peer reading its own file.
- Send clip names and let the client read its own clip. Two files can disagree.
- Resolve numbers on the host and send those. Chosen. A client's clip is then presentation again: it stretches to the host's duration like any fitted action. The gap the done plan names is closed because no client predicts from a clip at all.

An NPC's body clip stays host-only timing, as clip-timed attacks already are.

### Conflict 2: who fixes a swing's duration
The timings rule works for a switch because the host can follow any declared duration: a slow or fast switch changes nothing but that player's own lockout. A swing's speed sets damage per second, and cadence admission exists to bound that whatever a client stamps. So the host cannot follow blindly, and it cannot compare with its current value either: a client learns a new speed about one trip late, and an honest swing made as a buff ends would be refused.

The start therefore declares the speed its client latched, and the host follows it up to the fastest speed it evaluated for that pawn in the last second. A rise costs the client one trip of slower swings. A fall is followed for the trip it takes to arrive. Past a second the host clamps: the swing still runs, at the clamped speed, and that client's window drifts from the host's until the payload lands. The speed crosses as whole thousandths, so both peers compose from the same integer.

One number is declared, not a duration per phase: the host can bound a speed and cannot bound a vector of durations without recomputing it.

### Conflict 3: a window longer than a tick
Three shapes for the declaration:
- One declaration when the window closes. It keeps the retire rule and delays every hit by the window.
- One shot id per window tick, the tick as ordinal. It keeps the retire rule and the wire, and breaks on a long window: the ordinal is a byte.
- One shot per strike that stays open for its window, each declaration stamped with its contact tick. Chosen. A victim's damage leaves on the tick the client struck it, so melee waits no longer than a gunshot.

The swing sweeps as the view turns, so the attacker's yaw must be the one at the contact. On receipt the host's pawn is a few ticks behind that command, and a fast turn would refuse the leading edge of an honest sweep. The declaration therefore waits for the host to resolve its tick, as a HIT for a future ordinal already waits for its decision. Reach and arc are then judged from the pawn the host resolved for that tick.

The victim has no such tick: the client drew it in the past and the host has only the present. The bound is how far that victim could have moved in the staleness the engine already accepts, 250 ms, at the larger of its current speed and its top speed, plus a fixed slack. Current speed alone fails for a victim that has just stopped.

The verdict stays per shot, as a shell's is, and arrives when the shot retires. Feedback does not wait for it: the client predicts its impact sound, burst and hitmarker on the contact tick, as it does for hitscan.

### The sweep's shape
Reach is a distance in three dimensions from the eye to the nearest point of the victim's body volume, so height counts with no extra rule. The arc is a wedge about the wielder's yaw, not a cone about its aim: a level view still hits a low target inside reach, and an NPC needs no pitch. The knockback frame uses the same yaw. The hit zone comes from one ray along the full aim: a swing aimed at a head hits the head, and a victim caught off that ray takes an unzoned hit.

Static geometry and movers occlude, as for splash. Bodies do not, so a swing reaches the second row of a crowd.

### NPC conversion
The dev brute shows the cost: seven attacks, each with its own damage, range and cooldown. Three shapes carry that (rivals below). Modes need no new attack field, and an NPC attack already names a mode. The recovery of the action that mode runs is already the attack's cooldown.

An attack with no clip moment keeps every start gate: turn, live target, sight, facing, cooldown, target in reach. At a clip moment the gates that read the target go. The swing is on screen by then, and the owner ruled that it hits everyone in reach; cancelling it because the chosen target moved would pass it harmlessly through a teammate. The target itself fares as today: out of reach, out of the arc or behind a wall, the sweep misses it. The moment does not move.

The reach gate's distance becomes the sweep's own measure, so an NPC under a catwalk does not swing at a player it cannot reach.

### Reach and the spacing floor
**[spacing]** At default sizes a player and an NPC stand 0.7 m apart, centre to centre. Reach is measured to the body volume, so a strike lands at the floor only when its reach plus the victim's radius covers that distance. A weapon alone has no wielder, so the check runs per wielder that names it, against a body of default player size. Other victim sizes are not checked.

### Size
`entities_in_sphere` is linear in hittable entities. A horde of swinging NPCs with multi-tick windows pays that per NPC per window tick. The brief measures it and does not gate on it; a broad phase is the fix if the figure says so.

## Rivals as code

### The weapon and its strikes
Proposed (in the brief): strikes are steps of an action, with absolute `reach` and `damage`.

Rival A, a `melee` block with a strike list, as `projectile` is a block:
```ts
weapon: {
  resolution: "melee", damage: 30, range: 2.2,
  melee: {
    arc: 100,
    strikes: [
      { name: "slash", swingMs: 400, window: { startMs: 120, endMs: 200 }, chain: { startMs: 260, endMs: 650 } },
      { name: "overhead", arc: 50, reach: 2.6, damage: 55, swingMs: 600, window: { startMs: 250, endMs: 330 } },
    ],
  },
  primary: { trigger: "press", recoveryMs: 700, steps: [activation.shot()] },
}
```
It leaves `steps` meaning nothing on a melee weapon, and gives one strike list to a weapon whose `primary` and `secondary` should differ.

Rival B, multipliers only, as a shot's `scale` is:
```ts
activation.strike("overhead", { arc: 50, scale: { range: 1.18, damage: 1.83 }, swingMs: 600 })
```
One vocabulary, but a converted NPC attack with 14 damage becomes a ratio of its weapon's 8.

### Where a strike's clips are named
Proposed: `clips.view.strikes.<name>` and `clips.body.strikes.<name>`.

Rival, inline on the strike:
```ts
activation.strike("slash", {
  arc: 100, swingMs: 400,
  view: { clip: "slash" }, body: { state: "blade_slash" },
})
```
One place per strike, but a second home for clip links, and presentation names inside the block the payload carries.

### The quick-melee slot
Proposed: `inventory.quickMelee`, beside `loadout`.

Rival, a component of its own:
```ts
components: { inventory: { loadout: [rifle] }, quickMelee: { weapon: fists } }
```
Rival, a flag on a loadout entry, which the owner's ruling excludes: the slot is outside the switch cycle.

### Knockback direction
Proposed: `direction: { right, up, forward }` in the wielder's yaw frame.

Rival, named presets:
```ts
knockback: { speed: 9, direction: "up" }   // "away" | "aim" | "up" | "toward"
```
Fewer mistakes, and no sideways sweep or diagonal launch.

### A converted NPC attack
Proposed: a melee weapon with a mode per strike; the attack names weapon and mode.

Rival C, the attack names a strike of the weapon's one action:
```ts
const slam = defineAttack({ weapon: bruteFists, strike: "slam", cooldownMs: 1800, draws: [heavy] });
```
Shortest to write. It makes a player's combo order and an NPC's menu the same list, and adds `strike` and `cooldownMs` to the weapon form.

Rival D, SDK sugar over one weapon per attack:
```ts
const slamFist = meleeWeapon("brute_slam", { damage: 14, reach: 3, arc: 140, recoveryMs: 1800 });
const slam = defineAttack({ weapon: slamFist, draws: [heavy] });
```
No engine change beyond the proposed shape; a helper to maintain in two runtimes.

Rival E, inline melee on the attack, which the roadmap excludes: it is a contact attack under a new key.

## Scripting surface in Luau

```luau
local slash = { arc = 100, swingMs = 400, window = { startMs = 120, endMs = 200 }, chain = { startMs = 260, endMs = 650 } }

local blade = defineEntity({
  canonicalName = "blade",
  components = {
    weapon = {
      resolution = "melee",
      damage = 30,
      range = 2.2,
      knockback = { speed = 3 },
      primary = {
        trigger = "press",
        recoveryMs = 700,
        steps = {
          activation.strike("slash", slash),
          activation.strike("backhand", slash),
          activation.strike("overhead", {
            arc = 50, reach = 2.6, damage = 55, swingMs = 600,
            window = { startMs = 250, endMs = 330 },
            knockback = { speed = 9, direction = { forward = 1, up = 0.6 } },
          }),
        },
      },
      viewmodel = "models/blade/view.gltf",
      clips = {
        view = { strikes = { slash = { clip = "slash" }, backhand = { clip = "backhand" }, overhead = { clip = "overhead" } } },
        body = { strikes = { slash = { state = "blade_slash" }, overhead = { state = "blade_overhead" } } },
      },
    },
  },
})

local skills = defineStore("skills", {
  fury = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, network = "ownerPrivate" },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    --[[ movement, health, … ]]
    inventory = { loadout = { blade }, quickMelee = fists },
    weaponSpeed = { attack = read(skills.fury):plus(1) },
  },
})

local function once(name, recoveryMs, strike)
  return { trigger = "press", recoveryMs = recoveryMs, steps = { activation.strike(name, strike) } }
end
local jab = defineAttackMode("jab", { label = "JAB" })
local slam = defineAttackMode("slam", { primary = once("slam", 1800, { arc = 140, reach = 3, damage = 14 }) })

local bruteFists = defineEntity({
  canonicalName = "brute_fists",
  components = {
    weapon = { resolution = "melee", damage = 8, range = 2, primary = once("jab", 800, { arc = 90 }), modes = { jab, slam } },
  },
})

local jabAttack = defineAttack("jabAttack", { weapon = bruteFists, mode = jab, beginningStance = cock, release = { animation = "punch_strike" } })
local leap = defineAttack("leap", {
  weapon = bruteFists, mode = slam, queueRange = 50, standoffDistance = 1.5,
  beginningStance = crouch, release = { animation = "leap_strike", motion = "leap", speed = 14 },
})

return defineMod({ --[[ … ]] stores = { skills }, entities = { blade, player, bruteFists, brute } })
```

## Pinned orderings
Acceptance rows cite these by id. "Start" is the tick a strike begins; ms are after the wielder's attack speed.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | The window's ticks | start; window 120 to 200 ms at 30, 60 and 240 Hz | The sweep runs on every tick whose span touches the window, the first and the last included, and on no other |
| P2 | A window that falls between ticks | window 3 to 5 ms at 60 Hz; the same strike at speed 10; a bare strike | One sweep, on the tick that holds the window's start; a bare strike sweeps on the start tick |
| P3 | A victim crosses the window | enters reach on the window's second tick; leaves before its first; stands in it throughout | Hit on the second tick; never hit; hit once, on the first |
| P4 | Two victims on one tick | near and far, both in reach and arc | Both hit, nearest first; the near one's impact policies settle before the far one's damage |
| P5 | One victim, many ticks | in reach on every tick of a five-tick window | One hit, on the first; the next strike of the combo may hit it again |
| P6 | Chain boundaries | press at `chain.startMs` less the buffer and one tick; inside the buffer; on the opening tick; on the last tick of `chain.endMs`; one tick later | Consumed; kept and started on the opening tick; started as the next strike; started as the next strike; started as the first strike once recovery allows, else consumed |
| P7 | A combo's last strike | third strike of three ends; press | The first strike starts once `recoveryMs` from the third's start has passed |
| P8 | A stat change mid-combo | strike 1 starts at speed 1; speed becomes 2; strike 1's window and chain; strike 2 starts | Strike 1 keeps every tick it latched; strike 2 runs at 2 |
| P9 | A client's speed lags a rise | host speed 1 then 2; client starts at 1 before the payload lands | The host times that swing at 1 and admits it |
| P10 | A client's speed lags a fall | host speed 2 then 1; client starts at 2 within a second; again after two seconds | First: timed at 2 and admitted. Second: timed at 1; its start is admitted when cadence at 1 allows, never sooner |
| P11 | A declared speed the host never held | host speed 1 throughout; client declares 3 | Timed at 1; cadence admits no more starts than speed 1 allows over any window |
| P12 | A declaration ahead of its tick | client strikes on tick t; the declaration reaches the host before it resolves t; the host resolves t | Judged when t resolves, from the pawn resolved for t: a victim in the arc at t is hit though the attacker has since turned away |
| P13 | A declaration behind its tick | the host resolved past t during a catch-up; the declaration arrives | Judged at once from the live pawn |
| P14 | The victim has moved | client struck a victim that has since walked 1 m; one that stands 6 m from the declared point | First lands; second is refused with no damage, policy or event |
| P15 | The victim has just stopped | victim ran at top speed until the contact, then stood still when the host judges | Lands: the bound uses its top speed |
| P16 | Repeated victim | two declarations for one swing name one victim; two records in one declaration do | One hit; the second is refused |
| P17 | A swing cut short | window open; switch, drop, death, a fire-blocking vault, or a hot reload of the weapon; later window ticks | Victims already struck stay struck; no later tick sweeps; a declaration stamped after the cut is refused; the combo resets |
| P18 | Declarations after the window | the host resolves the window's last tick; a declaration stamped inside the window arrives one second later; one stamped outside it | First lands; second is refused |
| P19 | Quick melee over a reload | magazine reload half done; quick press; the swing ends | The reload is abandoned on the press tick with no progress kept; no reload resumes |
| P20 | Quick melee over a blocking reload | weapon with `blockDuringReload`; reload running; quick press | Consumed; the reload completes |
| P21 | Quick melee over a charge | charging; quick press; with `interruptedBy.quickMelee` false | The charge cancels with no shot and no debit, and the swing starts; with the key false the press is consumed |
| P22 | Quick melee and a switch | quick press while lowering; while raising; on the raise's last tick | Consumed; consumed; started |
| P23 | Quick melee and the gun | quick swing live; fire pressed; the swing's live time ends; fire held | Fire is consumed while live; a held trigger fires on the first tick after it |
| P24 | Quick and primary on one tick | both pressed on a free tick | The quick swing starts; the primary press is consumed |
| P25 | An NPC swing's victims | chosen target in reach; an ally of the target also in reach; a same-faction NPC in reach under default rows | Target and ally hit once each; the same-faction NPC takes nothing and no event |
| P26 | The target steps away | clip moment arrives; the chosen target is past reach, or behind the NPC; a player bystander is in reach and arc; then the same with nobody in reach | The swing sweeps: the bystander is hit once, the target is not. With nobody in reach it strikes no one. The cooldown runs in both |
| P27 | An NPC flinch mid-window | span open; one victim struck; impact flinch; a second victim enters | The second is never struck; the first stays struck; the attack's cooldown runs |
| P28 | A repeating release | three passes, each with a span; one victim in reach throughout | Three hits, one per pass; the cooldown runs from the last |
| P29 | Speed on an NPC swing | release entered at speed 2; speed becomes 1 mid-clip | The span opens at its clip time over 2 and closes at its end over 2; the next entry runs at 1 |
| P30 | A clip changes under a weapon | host reloads a strike's view clip with a longer span; a client mid-swing | The running swing keeps its latched ticks on both peers; the payload resends; the next swing uses the new numbers on both |
| P31 | Host and client hold different clips | client's `slash` clip is twice as long as the host's | Both end the swing and open the window on the host's ticks; the client's clip plays stretched |

## Not verified
- That `sample_into_registry` runs before a client resolves its own shots in a frame, so that a client's sweep reads the bodies it draws.
- That a declaration always reaches the host before the host resolves its tick in steady state. The brief's own-tick rule holds either way; only the common case is unconfirmed.
- That every melee weapon's viewmodel is in the host's preload when only a client or a pickup uses it.
- Where a victim's top speed is cheapest to read for an NPC under an activity `speed`, and for a dashing or sliding player.
- Whether a weapon attack's later `repeat` pass is gated by the weapon's own recovery today. Projectile attacks with `repeat` were not found in dev content.
- Payload growth from strike rows and the quick slot; the handoff estimates 1 to 2 KB.
- NPC window ticks on the idle tier, between decide ticks.
- That `selected_distance` is horizontal. The handoff's orchestrator spot-checked it; this session read only its use.
- How `drafts/E10--coop-enemy-telegraph-sounds` changes once an NPC's melee plays weapon sounds through the weapon cue.
