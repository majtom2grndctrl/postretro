# E16--stat-driven-weapon-timings: research

Verified facts, derivation and pinned orderings behind `index.md`. Read at 3a70974e2.

## Verified facts

By symbol, at 3a70974e2.

**Where a duration is read today**
- `WeaponComponent::effective()` (entities components/weapon.rs) takes no wielder. It projects `lower_ms`, `raise_ms` and, through `EffectiveAmmoStats`, `reload_ms`. The roadmap's augments item composes per-weapon stat deltas "through the `effective()` seam".
- Reload reads the accessor: the begin in `tick_weapon_machine_phases` (sim weapon_stage/machine.rs) and the per-shell restart in `transition_wieldable_state` (weapon_stage/state.rs) take `effective().ammo.reload_ms`. The restart re-reads it at every shell boundary.
- Lower and raise read raw fields:
  - `begin_wieldable_lower` (sim weapon_stage.rs) reads `component.lower_ms`. Callers: `run_local_weapon_command_inner` (weapon_stage/commands/local.rs), `tick_remote_weapon_machine`, `apply` in netcode host_switch_timing.rs, and `AiWeaponControllers::replay_operations` (ai weapon_controller/switching.rs).
  - `begin_raising` (weapon_stage/state.rs) reads `component.raise_ms`. Its caller, `begin_wieldable_raise` (weapon_stage/switching.rs), also clamps the incoming cooldown to at least `raise_ms`. Callers of that: local.rs at the repoint, and `AiWeaponControllers::swap_hand`.
  - local.rs tests `lower_ms == 0` after `complete_reload_before_lower`.
  - netcode host_switch_timing.rs: `apply` derives the repoint tick from `wieldable_equip_ticks(component.lower_ms, …)` on the outgoing weapon; `repoint` derives the raise gate's `fire_tick` from the target's `raise_ms`.
- None of these sites is handed the wielder's stats. local.rs holds the pawn; the AI controller holds the NPC id; `begin_wieldable_lower` and `begin_wieldable_raise` take only the weapon component.
- The host never runs `begin_raising` for a remote pawn. Its raise is `RaiseGate { weapon, repoint_tick, fire_tick }`, judged in client ticks.
- A transition latches its duration at begin (`state_total_ms`, `state_remaining_ms`). `(Raising, BeginLower)` restarts a full lower on the weapon in hand; `(Lowering, BeginLower)` keeps the running timer, so a re-target begins no lower. The raise is read at the repoint, not at the press.
- `advance_timer` / `wieldable_equip_ticks` (sim reload.rs) step whole milliseconds with a fractional carry. A zero duration expires on its first pass.

**Fields and ranges**
- `WeaponDescriptor.lower_ms`, `raise_ms` (foundation data_descriptors/types/combat.rs): `u32`, any value. `AmmoResource.reload_ms`: `u32`, documented 1..=4,294,967,295, default 1000. `mode_switch_ms` and activation durations cap at 60000.
- The repoint tick is `declaration.client_tick.wrapping_add(steps − 1)` under modular `client_tick_le`. A lower long enough to wrap the tick range would order wrongly. An authored value can reach that today; a declared one would reach it from the wire.
- `EntityTypeDescriptor` (entities data_descriptors/types/entity.rs) holds `health`, `movement`, `behavior`, `equipment` and `inventory` as sibling component blocks. A descriptor with `movement` is a player pawn; one with `behavior` is an NPC.

**Co-op switch path**
- `ClientSwitchDeclaration` (net wire.rs): `declaration_id`, `slot`, `client_tick`, `kind` (`Switch` or `Resync`). No duration. `WIRE_VERSION` is 48; `TUNING_PAYLOAD_EPOCH` is 20.
- `App::client_declare_switch` (postretro main.rs) sends a `Switch` at the press's client tick, after the local machine accepted it.
- A re-target stamped on or before the parked repoint tick replaces the parked declaration and keeps its repoint tick (`apply`: `original_repoint`). One stamped later repoints first, then begins a fresh lower from its own stamp.
- A `Resync` repoints at once and clears the raise gate. It starts no lower on either peer.
- Reload starts on the host. A connected client predicts lower, raise, charge and shots, never reload; its reload meter takes its slope from the host's samples (`networking.md`, Timed weapon meters).

**Tuning payload**
- `tuning_payload_for_pawn` (netcode lib.rs) builds one payload per pawn: movement, a row per wieldable slot carrying that weapon's `lower_ms`, `raise_ms` and `reload_ms`, the environment, life-state tables. `tuning_control_if_changed` resends on whole-struct inequality, on reliable Control, to that pawn's client only.
- The participation-entry send (postretro main.rs) builds the first payload after `seats.bind_pawn`.
- `apply_net_wieldable_tuning` (sim scripting/builtins/net_descriptor.rs) calls `cancel_activation` when a row's gameplay fields changed.
- `TuningPayload::same_pawn_tuning` ignores `environment` and `spawn_active_slot`, and `replace_client_tuning` holds the tuning generation across such a change, so nothing on the pawn is rebuilt.
- The client composes its inventory only from the payload, holds none before it lands, and drops the payload at demotion and level unload.
- The movement descriptor rides the payload with its expressions.

**Defense-layer parameters**
- Type `NumberOrIr` (foundation data_descriptors/types/movement.rs); typedef `NumberValue`; modders write `read(store.slot).plus(50)`.
- `classify_layer_read` (scripting-core ir/layer_validation.rs) admits the entity's `@state.<name>`, a global store slot, and a per-owner store slot only when the declaring descriptor has `movement`. It refuses engine per-player slots, layer reads, `byPlayer` and any other `@` name. The root must be a Number.
- `validate_layer_expressions` binds each expression before the mod commits, on first load and reload; a refusal names the descriptor and key path.
- `DefenseParameters` (sim sim/defense_parameters.rs) binds once per descriptor and field; every evaluation checks the host gate. `recharge_defense_layers` evaluates at tick start. On-demand sites: spawn, seat bind (`settle_layers_on_seat_bind`), respawn, grants, a join seed write (`apply_host_join_seed`).
- A literal binds to a constant and never evaluates. A global-only expression evaluates once per descriptor per tick.
- A missing read or non-finite result keeps the entity's last good value and warns once per descriptor and field. A per-owner read on a pawn whose seat has not bound keeps the value in force without warning; the bind evaluates again. A rebind re-arms the warnings. Results clamp into the literal range.
- The evaluated values live on a component of the entity (`DefenseLayersComponent`), keyed to its descriptor's canonical name.

**Wielders**
- A player's weapons are registry entities in `Inventory.wieldables`. An NPC's are `WeaponComponent`s held by name in the AI weapon controller (`ActorWeapons`). The NPC itself is a registry entity.
- NPC switches run on the host through the shared machine, and a lower ends on its timer or on a clip `swap` event (`advance_switch`).
- NPCs never reload and never pick up weapons (`done/E10--npc-equipment-sets`, Non-goals).
- Only impact policies and spawn seeding write an NPC's `@state`.

**One host tick** (`frame_loop/mod.rs`, in order)
1. `evaluate_pending_script_impacts`: slot writes queued before the tick land.
2. `sim::begin_tick`, then `recharge_defense_layers`: the tick-start evaluation.
3. `host_resolve_remote_commands`: remote declarations begin and repoint.
4. `simulate_started_tick_with_presentation_aim`: local and remote weapon commands, AI, touch, in-tick impact policies.
5. Slot accumulators, `host_settle_switches`, `player_events.run_tick`: slot writes land.
6. After the tick loop: the frame-end reaction drain, then `host_resend_changed_tuning` before the snapshot send.

## Derivation

### What the layer rules settle unchanged

The block sits on the wielder's own descriptor, as `health.layers` does, so the layer scope's subject is already the right entity. The rules an expression on the weapon would have needed fall away:

- No wielder scope. A player descriptor may read its seat's per-owner values; an NPC descriptor naming one fails load.
- No seatless default. A player pawn awaiting its seat keeps the value in force, which is 1, and the bind evaluates at once. An NPC cannot author the read.
- No reset when a weapon changes hands. The weapon holds only its baseline; the speed never leaves the wielder.

### Composition

```
duration = baseline / speed, rounded to the nearest millisecond
```

| Case | Result |
|---|---|
| baseline 0 | 0, at any speed |
| baseline above 0, quotient rounds to 0 | 1 |
| quotient above the field's upper bound (lower, raise or reload) | the bound |
| speed exactly 1 | the baseline, bit for bit |

Speed is clamped into its range before the division, so the divisor is finite and positive. The lower end of that range times any valid baseline can exceed the lower and raise bound; the clamp on the composed result covers it, so an honest client never declares past the bound.

The baseline comes from `effective()`, where augments will add per-weapon deltas; the wielder's speed divides the result. The order is fixed so a later per-weapon or per-class modifier composes inside the baseline without touching this block.

Both peers should share the composition function, but agreement does not rest on it: the declaration carries the latched whole milliseconds, and the host times the switch from those.

### Where the evaluated speeds live

On a component of the wielder entity, beside its layers: the pawn for a player, the NPC entity for an NPC. Both are registry entities, so one tick-start step and one set of on-demand sites cover them. The AI weapon controller reads its NPC's component at each begin. On a connected client the pawn's switch speed is written by the payload install. Rival: fold the speed into each weapon instance's fields, which would need a rewrite of every carried weapon per change and would resend every tuning row.

### Channel for the owner's switch speed

One small number per pawn. The client reads it only to latch its own lower and raise.

| Candidate | Before the first value | Per change | Other cost |
|---|---|---|---|
| Owner-private engine slot | a window after each join: the client switches at speed 1 until a state batch lands | one slot delta | a script-visible slot name nothing in this brief reads |
| Own-pawn snapshot record field | a window when the payload lands first | a record resend | `SNAPSHOT_VERSION` |
| New reliable Input message | a window | one message | application protocol |
| Pawn tuning payload, pawn-level field | none: the payload that composes the inventory carries it, built after the seat binds | the whole payload | tuning epoch |

Every candidate is safe, because the host follows the declaration. The payload is chosen for having no window: Acceptance asks that a join and a level change apply the stat from the first switch. Its cost is a whole payload per change of the evaluated switch speed, which gear and leveling make rare. The field sits at pawn level, outside every weapon row, and the pawn-tuning compare ignores it, so a change rebuilds nothing and cancels nothing. The engine slot is the rival if "owner-private" is read as the state-slot channel; it trades the window for a smaller send.

### Shapes the owner's rulings closed

- An expression in each weapon's timing fields. Every weapon must opt in, a perk never reaches another author's weapons, and each hand-over needs a reset.
- Revision-stamped speeds: the declaration names a speed revision and the host times from its own history of values. It needs kept history and a fallback for an unknown revision. It stays a candidate where the host must judge a cadence, such as fire rate or a melee swing.

### Why the expression does not ship to clients

Movement expressions ride tuning whole. A speed expression may read a host-local slot the client never holds, so only the result crosses.

### An NPC that authors `reload`

Accepted, with one load warning, and unused. Refusing it would stop one block value being shared between a player and an allied NPC descriptor, and the entry starts working unchanged if NPC reload is built. A block on a descriptor that is neither fails load: it can never work there, and the likely cause is an author putting it on the weapon.

## Scripting surface in Luau

```luau
local skills = defineStore("skills", {
  quickHands = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
  quickReload = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
})

local player = defineEntity({
  canonicalName = "player",
  components = {
    --[[ movement, health, … ]]
    weaponSpeed = {
      switch = read(skills.quickHands):plus(1),
      reload = read(skills.quickReload):plus(1),
    },
  },
})

local veteran = defineEntity({
  canonicalName = "veteran",
  components = {
    --[[ behavior, equipment, … ]]
    weaponSpeed = { switch = 1.25 },
  },
})

return defineMod({
  --[[ … ]]
  stores = { skills },
  entities = { player, veteran },
})
```

## Pinned orderings

Acceptance rows cite these by id.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A slot write and a host-started begin in one host tick | write before the tick-start evaluation, then the begin; or the begin, then a write later in the tick | First: the begin latches the new speed. Second: it latches the old one, and the next begin the new |
| P2 | A speed change while a lower runs | press, change, repoint | The raise is the one latched at the press |
| P3 | A re-target mid-lower | press to B, change, re-target to C | The running lower keeps its end tick; C's raise is latched at the re-target, at the speed then current |
| P4 | A switch pressed mid-raise | raise running, change, press | A fresh lower from the weapon in hand, latched at that press |
| P5 | A per-shell reload across a change | shell k running, change, shell k+1 begins | Shell k ends where it was; shell k+1 takes the new speed |
| P6 | A client press against an arriving speed | install then press; or press then install | The press latches from what was installed before it. The host uses the declared pair either way, whatever its own speed |
| P7 | A re-target that reaches the host after a forced repoint | a lane bound releases the parked lower, then the re-target applies | A fresh lower from the re-target's stamp, timed by its declared lower |
| P8 | Zero | a 0 ms baseline at a speed above and below 1; a declared 0 for the lower, the raise and both | The composed duration is 0, and a declared 0 behaves as an authored 0 does today (`networking.md`, Remote equip follows client ticks) |
| P9 | A declared value out of range | either field past the bound | Clamped to the bound, then applied; the switch is not refused for it |
| P10 | A resync | declaration of kind resync | Both fields zero; the host reads neither, starts no lower and no raise gate |
| P11 | A join, a level change | seat bind and seed write, evaluation, first payload | The first payload the client installs carries the evaluated switch speed. Before the bind an entry that reads a per-owner slot is 1 |
| P12 | A payload that differs only in switch speed | lands mid-charge, mid-burst, mid-lower, mid-raise | Nothing cancels, nothing is rebuilt, the running transition keeps its end |
| P13 | A payload delayed past a switch | host re-evaluates, client presses, payload lands | Both peers time that switch by the old speed; the next uses the new |
| P14 | A switch that ends without its raise | press latches a raise; then a refusal at begin, or a drop of the outgoing weapon | The latched raise is discarded; the next switch latches its own |
| P15 | A raise cut short, then a faster raise of the same weapon | slow raise running, switch away or drop, speed rises or a faster wielder picks it up, raise again | Fire is admitted when the new raise ends. What is left of the old raise's minimum cooldown adds nothing; recovery owed from the weapon's own shot still holds |
| P16 | A weapon's baseline changes while a lower runs | press, hot reload or tuning resend changes `lowerMs` and `raiseMs`, repoint | The lower and the raise after it keep the milliseconds latched at the press; the next switch uses the new baselines |
| P17 | First payload against the pawn's baseline | payload then baseline; or baseline then payload | The first switch composes from the payload's speed in both orders |
| P18 | A superseded declaration's refusal | press to B, re-target to C, B's refusal lands, repoint | The refusal discards nothing of C's; C raises by its own latch |
