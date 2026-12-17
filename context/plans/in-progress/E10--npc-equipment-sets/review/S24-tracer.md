# S24 — Tracer
Reviewer: independent tracer lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. The named flow is correct in every ordinary sequence:
- **Queue and capture.** `equipNpc` and `wieldNpc` parse with unknown fields denied. Subjects are filtered to NPCs that are not the player pawn and are captured as generational ids when the reaction fires. Nothing is queued when the filtered list is empty.
- **Host-only gates.** The trigger path (trigger_commands.rs:279, `group_commands_apply_here`) and the raw-tag path (primitive_dispatch.rs:46-52, `owner_slot_writes_enabled`) both gate on host authority.
- **Apply timing.** Requests apply at tick.rs:78, after `begin_tick` and `recharge_defense_layers` (frame_loop/mod.rs order verified) and before `tick_deferred_effects` and impacts. Apply re-checks liveness and settled death, resolves set and weapon names then, and drains in FIFO order.
- **Settled death.** `npc_death_has_settled` reads the `Health.death_handled` latch that `sweep_deaths` sets. A fresh life clears it through `reset_npc_equipment_weapons`. Only latched deaths cancel a switch, which matches the brief.
- **Shared switch policy.** `wieldable_switch_request` refuses the weapon already in hand and the target already in flight. Swapping it into commands/local.rs and the client prediction in sim/mod.rs preserves the old branches exactly.
- **Spawner.** Peek-then-claim spawn counting, the `Spawned{spawner,count}` salt and provenance produce the same identity as the old reseed.

The one should-fix concerns the brief's runtime-equip promise for a layer whose override is removed after a reload made its base capacity an expression.

## Code findings

### 🟡 Should fix

S24-CT-01 — crates/sim/src/sim/npc_equipment.rs:140-165, interacting with crates/sim/src/sim/defense_parameters.rs:393-402 and 467-472.

Live text at npc_equipment.rs:155-156:
```
NumberOrIr::Literal(capacity) => Some(*capacity),
NumberOrIr::Ir(_) => None,
```
Live text at npc_equipment.rs:159-164:
```
if let Some(capacity) = capacity
    && layer.capacity != capacity
{
    layer.capacity = capacity;
    layer.value = capacity;
    layer.refill = Default::default();
```
Live text at defense_parameters.rs:391-395:
```
// Set edits do not unequip a live instance. Its worn literal
// override also survives a newly expression-authored base.
if registry.npc_equipment(entity).is_none_or(|equipment| {
    !equipment.items().layer_capacities.contains_key(&layer.name)
}) {
```

Sequence:
1. An NPC wears set A, which carries a literal override of 40 on its shield layer. The layer stands at value 30 of capacity 40.
2. A hot reload changes the archetype's base shield capacity to an expression E that evaluates to 100. As designed, the worn override survives (plan.md:507; defense_parameters.rs:391-392), so capacity stays 40.
3. A script runs `equipNpc{set:"B"}`, and set B has no shield override.
4. Apply at tick N+1 (tick.rs:78) gets `None` from `items.layer_capacities.get("shield")`. The base lookup returns `None` because the base is `Ir`. So `capacity` is `None` and the `if let` skips the layer, which stays at 30/40.
5. Apply runs after this tick's `recharge_defense_layers`, so E is not evaluated until tick N+2 starts. That evaluation writes capacity 100. Settle only clamps, so the value stays 30, and hits taken during N+1 drain a 30/40 layer.

Expected, from the brief's runtime equip rule: "A layer whose capacity the equip changes arrives full at its new capacity," which here means 100/100 at apply. Actual: 30/40 for tick N+1, then 30/100, never refilled.

The only way to reach this is a reload between spawn and equip. Without a reload, a layer with an expression base never has an override at the moment it is removed.

Proposed fix: in `equip`, when a layer loses its override and its base is `Ir`, evaluate the capacity now, through the defense-parameter evaluation path (`evaluate_capacity`/settle with a fill refill), and set value equal to capacity. Alternatively, mark the layer for a fill at the next evaluation. Add a reload-then-equip test.

### 🟢 Nits

S24-CT-02 — crates/sim/src/sim/npc_equipment.rs:26-32.

Live text:
```
let Some(descriptor) = descriptor else {
    continue;
};
```
Sequence: a request is queued, then a reload deletes the NPC's archetype before the next tick. Apply drops the request for that subject without a log entry. Unknown set and weapon names do warn elsewhere in `equip`/wield, so this skip is the one silent case. Proposed fix: add a warn-once naming the subject and the request kind, or a comment saying the skip is deliberate.

S24-CT-03 — crates/sim/src/weapon_stage/switching_tests.rs (whole file, 179 lines). The parity tests run `ComponentHolder` against `run_client_weapon_equip`, the equip-only machine phases, and compare state and timers. They never assert:
- that `begin_wieldable_raise` keeps the larger of the existing cooldown and raise_ms (the deploy clamp);
- that `cancel_wieldable_switch` keeps cooldown and resources;
- that `advance_wieldable_switch` keeps returning true while the switch is parked at Lowered.
The source is correct (switching.rs read in full). This is a gap in proof scope only. Proposed fix: add three short assertions.

S24-CT-04 — crates/sim/src/scripting/primitives/group_command_tests.rs (the two new tests). The test named for issue order checks each request kind's queued contents. It never issues an `equipNpc` and a `wieldNpc` in one drain and asserts their relative order, which is what makes a "wield after equip" script deterministic. Proposed fix: one combined test.

## Comment drift
None found.

Overlay comments checked:
- spawner.rs: the docs on `weapon_names` and `replace_level_data` and the AI-only guard comment match the code. Install admits only AI enemies to the cache, and the found-but-not-AI branch keeps the cached entry and clears `life_states`.
- builtins/npc_equipment.rs: the new `equip_at_spawn` doc points to `plan_equipment` at crates/scripting-core/src/refresh_plan/equipment.rs:17. That function exists and its comment mirrors back ("key else draw, resolved weapons only, wield else first non-builtin carried"; "a declared list that draws nothing leaves the items alone"). Its weapon lookup matches `resolved_weapon_names` (npc_equipment.rs:11-22), which uses the same first-descriptor rule.
- builtins/npc_mounts.rs: the `drain_equipment_changes` doc names a staged-reload-commit caller. It exists at crates/postretro/src/startup/staged_manifest_lifecycle.rs:165, beside the per-tick caller at frame_loop/mod.rs:1171.
- action_types.rs and mesh_types.rs: the doc-string expansions are accurate.

Open question, not a finding: in the overlay's found-but-not-AI branch of spawner refresh, the cache keeps the level's descriptor but clears `life_states`. Spawns until the next level load therefore use the mod's default life states, not the archetype's table. This is consistent with the comment ("only its stale lifecycle table stops applying"). Whether that is what the owner intends for a reload that drops `behavior` is an owner question.

## Coverage
Baseline diff counts come from `git diff --stat cfbcaad14..26a1227f8`. I read every scoped diff hunk and every new file in full. The ranges below are the surrounding live code I read.

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/scripting/reactions/npc_equipment.rs (new) | +63 | 0 | 1-63 |
| crates/sim/src/scripting/reactions/mod.rs | small + | 0 | diff hunks |
| crates/sim/src/scripting/trigger_bindings/npc_commands.rs (new) | +44 | 0 | 1-44 |
| crates/sim/src/scripting/trigger_bindings/command_binding.rs, partition.rs, mod.rs | small +/- | 0 | diff hunks |
| crates/sim/src/scripting/primitives/mod.rs | small + | 0 | diff hunks |
| crates/sim/src/scripting/primitives/action_types.rs | doc | +1/-1 | full |
| crates/sim/src/scripting/primitives/entity_types.rs | small | 0 | full |
| crates/sim/src/scripting/primitives/mesh_types.rs | doc | +1/-1 | full |
| crates/sim/src/scripting/primitives/group_command_tests.rs | +2 tests | 0 | diff hunks |
| crates/sim/src/scripting/primitives/group_tick_tests.rs | small | 0 | diff hunks |
| crates/sim/src/scripting/builtins/npc_equipment.rs | new/changed | +5/0 | 1-157 |
| crates/sim/src/scripting/builtins/npc_mounts.rs | small | +4/-2 | 140-160 plus diff |
| crates/sim/src/scripting/builtins/data_archetype/materialize.rs | small | 0 | 30-90, 190-300 |
| crates/sim/src/sim/npc_equipment.rs (new) | +174 | 0 | 1-174 |
| crates/sim/src/sim/defense_parameters.rs | +/- | 0 | 296-480 |
| crates/sim/src/sim/mod.rs | +/- | 0 | diff, 520-560 |
| crates/sim/src/sim/tick.rs | +1 (line 78) | 0 | 1-140, 280-380 |
| crates/sim/src/sim/health.rs | tests only | 0 | 1-250, 943-1072 |
| crates/sim/src/sim/touch.rs | small | 0 | 330-400, 650-680 |
| crates/sim/src/sim/weapon_mounts.rs | small | 0 | diff hunks |
| crates/sim/src/weapon_stage/switching.rs (new) | +75 | 0 | 1-75 |
| crates/sim/src/weapon_stage/switching_tests.rs (new) | +179 | 0 | 1-179 |
| crates/sim/src/weapon_stage.rs, weapon_stage/commands.rs | small | 0 | diff hunks |
| crates/sim/src/weapon_stage/commands/local.rs | refactor | 0 | 1-471 |
| crates/sim/src/spawner.rs | +/- | +34/-8 | 1-200, 330-490, 900-950 plus diff |
| crates/sim/src/spawner/refresh_tests.rs | rename plus tests | 0 | 1-365 |
| crates/sim determinism and test files with one-line mechanical changes (`equipment: None`, `rest_exits`, `holstered: None`, `&[]`, rename to `refresh_npc_descriptors`) | +1 to +few each | 0 | each diff hunk |

The table groups some paths. All 51 scoped paths had their diff hunks read. The mechanical one-line test edits were checked for semantic changes and contain none.

Required context read in full: context/lib/index.md, development_guide.md, testing_guide.md; the E10 index.md, research.md, plan.md and proof-map.md.

Routed context read: entity_model.md lines 21-215 and 321-436 (§7c); scripting.md lines 33-136 (§2) and 690-935 (§11, §12); networking.md lines 337-381.

Producers and consumers read outside scope:
- crates/sim/src/scripting/trigger_commands.rs: 87-131, 226-305, 395-470, 520-640
- crates/scripting-core/src/primitive_dispatch.rs: 1-120
- crates/scripting-core/src/group_dispatch.rs: 1-80
- crates/scripting-core/src/reaction_dispatch/mod.rs: 403-419
- crates/scripting-core/src/group_resolution.rs: 20-22, 72-74
- crates/scripting-core/src/refresh_plan/equipment.rs: 1-80
- crates/entities/src/registry/npc_equipment.rs: 1-225
- crates/entities/src/registry/npc_equipment/requests.rs: 1-75
- crates/entities/src/registry/npc_equipment/switching.rs: 1-322
- crates/entities/src/registry/npc_lifecycle.rs: 1-266
- crates/entities/src/components/defense_layers.rs: 25-289
- crates/sim/src/sim/tick_start.rs: 1-230
- crates/sim/src/sim/defense_layers.rs: 1-60
- crates/sim/src/weapon_stage/state.rs: 199-220, 337-369
- crates/sim/src/weapon_stage/reload.rs: 89-117
- crates/sim/src/weapon_stage/machine.rs: 26-150
- crates/postretro/src/frame_loop/mod.rs: 840-1000, 1171
- crates/postretro/src/startup/staged_manifest_lifecycle.rs: 140-175
- crates/ai weapon_controller/lifecycle.rs: 1-80
- crates/ai/src/apply.rs: 265-300
- lifecycle_spawners.rs: 30-100
- host_replicated.rs: 30-50
- crates/postretro/src/main.rs: 12505-12530
- crates/entities npc_lifecycle/tests.rs: 860-960

## Reading gaps
- resource_management.md §7: not read. The flow does not cross it.
- networking.md: only lines 337-381 read (apply invariant, snapshot apply order, metadata gates). The version-gate text is not on this flow.
- The S04 AI policy, S19 netcode descriptor refresh and S26 spawn exits are covered only to their boundaries; their internals were not traced.
- Not traced past the call boundary: `install_npc_equipment` re-install resets incarnations to 1 (crates/entities, outside scope). I raised no finding on it because I could not ground one.
- The working tree also has uncommitted changes outside crates/sim: plan.md, proof-map.md, ledger.md, crates/ai clip_clock tests, and several crates/entities files. Those paths are outside this scope and I did not review them.

## What's done well
- Subjects are captured at reaction time and names resolved at apply time. This cleanly separates "who was asked" from "what the name means now", and the liveness and settled-death checks at apply time close the gap between queue and apply.
- One shared function, `wieldable_switch_request`, now holds the switch-request policy for the local pawn, client prediction and NPCs. The refactor preserves the old branches exactly.
- The overlay's AI-only guard on spawner refresh, with its regression test, closes a real failure where a reload could turn a spawner into a source of brainless props.
- Cross-referenced "change both together" comments between `equip_at_spawn` and `plan_equipment` guard against the two drifting apart.

## Self-check
- I ran no tests, no Cargo commands and no builds. I make no runtime claims; every finding is drawn from the source.
- I modified no files, made no commits and spawned no agents.
- All line numbers are exact, taken from the live working tree at HEAD efc8661f7 plus the overlay.
- I did not re-report the already-resolved findings: S01-CV-01, S02-HD-01/02/03, S03-HD-01/02, S03-CT-CD01 and S04-CT-01.
- No finding changes a Decision or Acceptance row. S24-CT-01 enforces an existing brief rule, so it is not an owner decision.
