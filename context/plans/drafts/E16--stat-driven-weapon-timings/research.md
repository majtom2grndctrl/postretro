# E16--stat-driven-weapon-timings: research

Verified facts, derivation and pinned orderings behind `index.md`. Read at 3a70974e2.

## Verified facts

By symbol, at 3a70974e2.

**Where a duration is read today**
- `WeaponComponent::effective()` / `effective_in(mode)` (entities components/weapon.rs) takes no wielder. It projects `lower_ms`, `raise_ms` and, through `EffectiveAmmoStats`, `reload_ms`, each copied from the component's own field. The roadmap's augments item composes stat deltas "through the `effective()` seam".
- Reload reads the accessor: the begin in `tick_weapon_machine_phases` (sim weapon_stage/machine.rs) and the per-shell restart in `transition_wieldable_state` (weapon_stage/state.rs) both take `effective().ammo.reload_ms`. The restart re-reads it at every shell boundary, so each shell already latches its own duration.
- Lower and raise read raw fields, at every site:
  - `begin_wieldable_lower` (sim weapon_stage.rs) reads `component.lower_ms`. Callers: `run_local_weapon_command_inner` (weapon_stage/commands/local.rs, twice), `tick_remote_weapon_machine` (the deferred remote begin), `apply` in netcode host_switch_timing.rs, and `AiWeaponControllers::replay_operations` (ai weapon_controller/switching.rs).
  - `begin_raising` (weapon_stage/state.rs) reads `component.raise_ms`. Its caller, `begin_wieldable_raise` (weapon_stage/switching.rs), also clamps the incoming cooldown to at least `raise_ms`. Callers of that: local.rs at the repoint, and `AiWeaponControllers::swap_hand`.
  - local.rs tests `lower_ms == 0` after `complete_reload_before_lower` to resolve a zero lower in the begin tick.
  - netcode host_switch_timing.rs: `apply` derives the repoint tick from `wieldable_equip_ticks(component.lower_ms, …)` on the outgoing weapon; `repoint` derives the raise gate's `fire_tick` from `wieldable_equip_ticks(raise_ms, …)` on the target.
- The host never runs `begin_raising` for a remote pawn. Its raise is `RaiseGate { weapon, repoint_tick, fire_tick }`, judged in client ticks (`reload_refused`, `start_refused`).
- A transition latches its duration at begin: `begin_lowering`, `begin_raising` and the `BeginReload` row set `state_total_ms` and `state_remaining_ms` whole. A later field change moves nothing in flight.
- `(Raising, BeginLower)` restarts a full lower on the weapon in hand. `(Lowering, BeginLower)` keeps the running timer: a re-target begins no lower. The raise is read at the repoint, not at the press.
- `advance_timer` / `wieldable_equip_ticks` (sim reload.rs) step whole milliseconds with a fractional carry. A zero duration expires on its first pass.

**Fields and ranges**
- `WeaponDescriptor.lower_ms`, `raise_ms` (foundation data_descriptors/types/combat.rs): `#[serde(default)] u32`, any `u32`. `AmmoResource.reload_ms`: `u32`, documented range 1..=4,294,967,295, default 1000 (`components.weapon.resource`, kind `ammo`). `mode_switch_ms` is capped at `MAX_MODE_SWITCH_MS` (60000); activation durations are capped at 60000 ms.
- The repoint tick is `declaration.client_tick.wrapping_add(steps − 1)` and every comparison is `client_tick_le`, modular. A lower long enough to wrap the tick range would order wrongly. An authored value can reach that today; a declared one would reach it from the wire.
- `primitives/mod.rs` types the timing fields `u32`; both SDK type files type them `number`.

**Co-op switch path**
- `ClientSwitchDeclaration` (net wire.rs): `declaration_id`, `slot`, `client_tick`, `kind`. `SwitchDeclarationKind`: `Switch`, `Resync`. No duration.
- `WIRE_VERSION` is 48 (net handshake.rs). `TUNING_PAYLOAD_EPOCH` is 20 (combat-model carried_loadout.rs).
- `App::client_declare_switch` (postretro main.rs) sends a `Switch` at the press's client tick, after the local machine accepted it.
- A re-target stamped on or before the parked repoint tick replaces the parked declaration and keeps its repoint tick (`apply`: `original_repoint`). One stamped later repoints first, then begins a fresh lower from its own stamp.
- A `Resync` repoints at once, cancels the outgoing activation, and clears the raise gate. It starts no lower on either peer (`client_weapon/slot_resync.rs`; `networking.md`, A diverged active slot re-converges).
- Reload starts on the host. A connected client predicts lower, raise, charge and shots; reload progress reaches it as owner-private samples and its meter takes its slope from those samples, never local tuning (`networking.md`, Timed weapon meters).

**Tuning payload**
- `tuning_payload_for_pawn` (netcode lib.rs) builds each `WieldableTuningPayload` row from the weapon component: `lower_ms`, `raise_ms`, and `resource` through `resource_from_weapon`, which carries `reload_ms`.
- `host_resend_changed_tuning` rebuilds every participating pawn's payload before each snapshot send; `tuning_control_if_changed` resends on whole-struct inequality, on reliable Control, to that pawn's client only.
- The participation-entry send (postretro main.rs, after `seats.bind_pawn`) builds the first payload after the seat binds.
- `apply_net_wieldable_tuning` (sim scripting/builtins/net_descriptor.rs) returns early when `net_wieldable_gameplay_matches`; otherwise it calls `cancel_activation` and rewrites the weapon. A stat carried in a row field that compare reads would cancel a charge or burst.
- Precedents for a payload value that changes without rebuilding a weapon: `WieldableTuningPayload::same_tuning` ignores `instance` and `applied_mode`; `TuningPayload::same_pawn_tuning` ignores `environment` and `spawn_active_slot`, and `replace_client_tuning` holds the tuning generation across such a change.
- The client composes its inventory only from the payload (`materialize_net_local_wieldable_inventory_from_tuning`), and a pawn armed before its payload holds no inventory. It drops the payload at demotion and level unload.

**Owner-private channels that exist**
- Owner-private state slots (`ReplicationScope::OwnerPrivatePlayer`): unreliable snapshots with baselines and acks. Each weapon value is a `[host wieldable slot, value]` sample of the host's active weapon only, and each is a script-visible store slot.
- Authority metadata on the own-pawn snapshot record: the assist pair table (`WireAssistPairs`). Resent at the held baseline on change; delivered once a snapshot ack reaches it. A new record field moves `SNAPSHOT_VERSION`.
- Reliable Input-channel server messages scoped to one client (`ServerSwitchAccepted`, `ActivationOutcome`). A new message moves the application protocol.
- The pawn's tuning payload, above.

**Defense-layer parameters**
- Type: `NumberOrIr` (foundation data_descriptors/types/movement.rs), an untagged `Literal(f32)` or `Ir(IrNode)`. Typedef `NumberValue`; modders write `read(store.slot).plus(50)`.
- Accept: `classify_layer_read` (scripting-core ir/layer_validation.rs) allows the entity's `@state.<name>`, a global store slot, and a per-owner store slot only when the declaring descriptor has `movement`. It refuses every other `@` name, engine per-player slots, layer reads and `byPlayer`. The root must be a Number.
- Validate: `validate_layer_expressions` binds each expression against the value-free `LayerValidationScope` before the mod commits, on first load and reload. The first refusal names the descriptor and authored key path.
- Evaluate: `DefenseParameters` (sim sim/defense_parameters.rs) binds once per descriptor and field, role-free; every evaluation checks the host gate (`owner_slot_writes_enabled`). `recharge_defense_layers` evaluates at tick start. On-demand sites: spawn (`materialize.rs`), seat bind (`settle_layers_on_seat_bind`, from `EntityRegistry`), respawn, grants, a join seed write (`apply_host_join_seed`), NPC equip.
- Share: an expression that reads only global slots evaluates once per descriptor per tick (`BoundValue::Expr { global, shared }`).
- Fault: a missing read or a non-finite result keeps the entity's last good value and warns once per descriptor and field. A per-owner read on a pawn with no seat yet keeps the value in force without warning. A rebind re-arms the warnings.
- Clamp: results clamp into the literal range (`clamp_parameter`).
- Before the first good evaluation an expression field holds the field's default (`DefenseLayersComponent::from_descriptor`, `literal_or`).
- A slot record's `per_seat_value` (entities slot_table.rs) returns the declared default for a seat that has not written (test `per_seat_values_are_isolated_and_unwritten_seats_use_the_declared_default`).

**Wielders**
- A player's weapons are registry entities in `Inventory.wieldables`. An NPC's are `WeaponComponent`s held by name in the AI weapon controller (`ActorWeapons`), not registry entities.
- NPC switches run on the host through the shared machine: `replay_operations` begins the lower, `swap_hand` begins the raise, and `advance_switch` ends a lower on the timer or on a clip `swap` event.
- No NPC ammo reload runs through the weapon machine: nothing in `crates/ai/src/weapon_controller*` begins one. An NPC "reload" is a behavior-graph activity with a clip.
- A projectile trap's weapon never reloads (sim traps/install.rs) and has no wielder.
- `acquire_wieldable` / `release_wieldable` (sim scripting/builtins/wieldable_inventory.rs) are where a player's weapon gains and loses a wielder.

**One host tick** (`frame_loop/mod.rs`, in order)
1. `evaluate_pending_script_impacts`: script impacts queued before the tick. Slot writes land.
2. `sim::begin_tick`, then `recharge_defense_layers`: the tick-start evaluation.
3. `host_resolve_remote_commands`: remote declarations begin and repoint.
4. `simulate_started_tick_with_presentation_aim`: local and remote weapon commands, AI, touch, in-tick impact policies.
5. Slot accumulators, `host_settle_switches`, `player_events.run_tick`. Slot writes land.
6. After the tick loop: the frame-end reaction drain, then `host_resend_changed_tuning` before the snapshot send.

## Derivation

### The accessor and the host's mirror

The owner ruled both that every begin reads one accessor and that the host times a remote switch from the declared numbers, never its own. The mirror cannot do both, so it takes the declared numbers. The accessor serves the begins a peer starts itself: the local player's, an NPC's, and a connected client's own.

### Why the start rule makes delivery timing irrelevant

The client latches whatever value it holds when the press lands and declares it. The host times the repoint and the raise gate from the declaration. So no ordering of "stat changed", "client learned it" and "client pressed" can split the peers: a late value only means the switch ran at the old speed on both. Every channel choice below is therefore about freshness and lifecycle, never agreement.

### Channel

| Candidate | Carries a holstered weapon's raise | Before the first value | Cost |
|---|---|---|---|
| Owner-private state slots | no: samples describe the active weapon only | a window after every compose | new script-visible slots nothing reads |
| Own-pawn record metadata | yes, as a list | a window whenever the payload lands first; a held table whenever the record lands first | `SNAPSHOT_VERSION` and `WIRE_VERSION` |
| New reliable Input message | yes | a window; ordered against switch outcomes, not against the payload | application protocol and `WIRE_VERSION` |
| Pawn tuning payload, outside the rows | yes | none: the timings arrive in the payload that composes the weapon | tuning epoch; the whole payload per change |

The payload is the only candidate with no window: join, level change and pickup already send a payload before the client can hold the weapon, and demotion and level unload already drop it. Its cost is the whole payload on Control per stat change. A stat that moves every tick would send one per snapshot send. Because a stale value is safe, resends of a timing-only change may be capped; the brief delegates the cap and asks for the measured bytes.

The owner ruled the timings travel "outside the tuning row". A payload-level block is outside the row, and the pawn-tuning compare ignores it, so a change installs like an environment change: no generation bump, no `cancel_activation`. If the ruling meant outside the payload, the rival is own-pawn record metadata, with the client using the row's number until the first value lands.

### Where an evaluated value lives

`effective()` takes no wielder, but an instance has one wielder at a time, so the value can sit on the instance and `effective()` can keep projecting it. The owner's inventory holds the weapon in hand and the ones holstered, so both the next lower and the next raise are covered. The tuning row must not read the evaluated value, or a stat change would resend the row and cancel activation; the row keeps the base. On a connected client the same storage is written by the payload install instead of by evaluation. Rival: a table per pawn keyed by weapon instance, which adds a lifetime to manage beside the inventory's.

A change of hands must not inherit. The instance resets to its base when it gains a wielder, then evaluates for that wielder, so a fault or a seatless read on the first evaluation leaves the base, not the last wielder's stat.

### What fits from defense layers

Fits: the `NumberOrIr` field type and `NumberValue` typedef; value-free validation before commit with the authored key path; role-free bind and host-gated evaluation; tick-start evaluation beside the layer step; on-demand evaluation where the subject changes; one shared result for a global-only expression; clamp into the literal range; keep-last-good with one warning per descriptor and field; rebind on hot reload.

Does not fit:
- The scope's subject. A layer's subject is the declaring entity. A timing's is the wielder, a different entity from the weapon and of a kind unknown at load.
- Per-owner admission at load. A layer admits the read when its declaring descriptor has `movement`. A weapon descriptor is neither a player nor an NPC, and any weapon may reach either.
- "A seatless per-owner read keeps the value in force." For a layer that covers a pawn awaiting its seat. An NPC never gets one, so the rule would pin an NPC's timing to the field default whatever the expression says.
- Float results. Durations are whole milliseconds.

### Tick order

Evaluation sits at step 2 of the host tick, beside the layer step. Declared numbers apply at step 3 and never read it. Host-started begins at step 4 read it. A pickup at step 4 evaluates on demand for the new wielder. Writes at steps 4 to 6 wait for the next tick's step 2. P1 pins the result.

### Sibling fallout

`viewmodel-motion-layer` research suggests a client reload-dip clock from the tuning row's `reload_ms`. Once this lands that number is the base, not the stat value. The dip should take its pace from the host's reload progress samples, as the meter does. This brief sends no reload duration to the owner because nothing in it reads one.

## Scripting surface in Luau

```luau
local skills = defineStore("skills", {
  quickHands = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
  quickReload = { type = "number", default = 0, range = { 0, 1 }, perOwner = true, persist = true, network = "ownerPrivate" },
})

-- 0 to 1: a player's gear and level, plus the wielder's own haste.
local speed = read(skills.quickHands):plus(state("haste")):clamp(0, 1)

local rifle = defineEntity({
  canonicalName = "rifle",
  components = {
    weapon = {
      --[[ … ]]
      lowerMs = 120,
      raiseMs = speed:times(-80):plus(160),
      resource = {
        kind = "ammo", type = "bullets", magazine = 30, reserve = 90,
        reloadMs = read(skills.quickReload):times(-600):plus(1500),
      },
    },
  },
})

return defineMod({
  --[[ … ]]
  stores = { skills },
  entities = { rifle },
})
```

## Pinned orderings

Acceptance rows cite these by id. "Base" is the literal, or the field's default for an expression.

| Id | Scenario | Ordering | Expected outcome |
|---|---|---|---|
| P1 | A slot write and a host-started begin in one host tick | write before the tick-start evaluation, then the begin; or the begin, then a write later in the tick | First: the begin latches the new value. Second: it latches the old one, and the next begin the new |
| P2 | A stat change while a lower runs | press, change, repoint | The raise is the one latched at the press |
| P3 | A re-target mid-lower | press to B, change, re-target to C | The running lower keeps its end tick; C's raise is latched at the re-target |
| P4 | A switch pressed mid-raise | raise running, change, press | A fresh lower from the weapon in hand, latched at that press |
| P5 | A per-shell reload across a change | shell k running, change, shell k+1 begins | Shell k ends where it was; shell k+1 takes the new value |
| P6 | A client press against an arriving value | install then press; or press then install | The press latches what was installed before it. The host uses the declared pair either way, whatever its own value |
| P7 | A declared pair the host's value disagrees with | host re-evaluated before the declaration arrived | Accepted; repoint and raise gate from the declared pair |
| P8 | A re-target that reaches the host after a forced repoint | lane bound releases the parked lower, then the re-target applies | A fresh lower from the re-target's stamp, timed by its declared lower |
| P9 | Zero | declared or evaluated lower 0, raise 0, both; a change between 0 and non-zero across two switches | Each behaves as the same authored number does today (`networking.md`, Remote equip follows client ticks) |
| P10 | A declared value out of range | either field past the bound | Clamped to the bound, then applied; the switch is not refused for it |
| P11 | A resync | declaration of kind resync | Both fields zero; the host reads neither, starts no lower and no raise gate |
| P12 | A change of hands | release; acquire by another wielder; that wielder's first evaluation | Reset to base at the acquire, then that wielder's value in the same tick. A fault or seatless read leaves the base, never the last wielder's value |
| P13 | A join, a level change | seat bind and seed write, evaluation, first payload | The first payload the client installs carries the evaluated values |
| P14 | A payload that differs only in timings | lands mid-charge, mid-burst, mid-lower, mid-raise | Nothing cancels, no weapon is rebuilt, the running transition keeps its end |
| P15 | A hot reload of a timing | reload between two tick starts, mid-transition | Rebinds and re-arms warnings; first evaluation at the next tick start; the running transition keeps its end |
| P16 | A payload delayed past a switch | host re-evaluates, client presses, payload lands | Both peers time that switch by the old value; the next uses the new |
| P17 | A switch that ends without its raise | press latches a raise; then a refusal at begin, or a drop of the outgoing weapon | The latched raise is discarded; the weapon then in hand starts no raise, and the next switch latches its own |
