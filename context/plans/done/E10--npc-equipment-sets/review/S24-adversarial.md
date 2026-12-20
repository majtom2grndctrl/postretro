# S24 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30, plus the live uncommitted overlay on spawner.rs (+37/−6), weapon_mounts.rs (+7/−6), action_types.rs (+1/−1), mesh_types.rs (+1/−1) and the out-of-scope consumer builtins/npc_equipment.rs (+5/−0). No overlay is committed between 26a1227f8 and HEAD on the scoped paths.

## Verdict

**approve_after_fixes.** These parts hold up under adversarial sequences:
- The host-only reaction queue
- Generational subject capture
- FIFO apply at tick start, before deferred effects
- Shared switch request/timer policy, with the pawn path refactor preserving behaviour
- Draw-salt peek/claim for spawner copies
- Clearing the queue on level unload

One real contract gap remains. The plan assumes "the death sweep settles a death on its own tick, before the next tick's start" (research.md:99, E-8). That premise is false for kills landing in the post-sweep phases: player events and frame-end wait-tail landings. As a result, a dead NPC with no life states is equipped or switched at the next tick's apply. A test locks this in. Choosing the remedy changes what "settled" means at apply, so it is an owner decision. The 🟢 items are local fixes.

## Code findings

### 🟡 S24-AT-01 — crates/sim/src/sim/npc_equipment.rs:23 — post-sweep kills reach apply unsettled (owner decision)

Live text:
```rust
if !registry.is_npc(id) || registry.npc_death_has_settled(id) {
    continue;
}
```
`npc_death_has_settled` (crates/entities/src/registry/npc_lifecycle.rs:115-121) returns `health.death_handled` for an NPC that has Health. In production, only `sweep_deaths` sets that latch (crates/sim/src/scripting_systems/health.rs:159, 186, 208). Every other `death_handled = true` site is inside `#[cfg(test)]`: impact_policy.rs:2333/2635, components/health.rs:416/451/768, grant.rs:172, npc_lifecycle.rs:499. The test at npc_lifecycle.rs:494 says so itself: "the latch's only production writer".

Sequence:
1. Tick N runs its death sweep at crates/sim/src/sim/tick.rs:761, then the host remote-hit sweep (frame_loop/mod.rs:1216-1222).
2. After the tick settles, `app.player_events.run_tick` (frame_loop/mod.rs:1238) applies in-tick commands from fire lists. scripting.md:883 says player events run after the death sweep. Frame-end `scheduler.drain_landings_resolving_seats` (frame_loop/mod.rs:1646) likewise resumes wait tails after the tick.
3. In either phase, a script runs `npcs(tag).damage(lethal)` and `npcs(tag).equip("kitB")`, in either order. The equip queues with the captured subject.
4. Tick N+1 starts. tick.rs:78 `apply_requests` runs before any sweep. The subject has `current == 0` and `death_handled == false`, so `npc_death_has_settled` is false and the equip applies. Items, mounts, layer fill (lines 135-163), the script priority stamp and switch cancel all reach a dead NPC. The tick N+1 sweep then settles it while it carries kitB. A `wieldNpc` queued the same way starts a switch on the corpse.

Expected: index.md:327 (E-8) says "An NPC without life states, alive when a reaction equips it and killed later on that tick, is skipped without a warning when the equip applies". index.md:283 (E-25) says the same for wield.

Actual: it is applied. The test npc_equipment_queue_group_skips_only_settled_dead_and_warns_only_for_missing_set enshrines this. It sets `zero` to `health.current = 0.0` without a sweep (sim/npc_equipment/tests.rs:312-318), asserts `!registry.npc_death_has_settled(zero)` (:319), and then asserts that `zero` is fully equipped and script-stamped (:355-358). That test proves only that "unsettled corpse gets equipped". It does not separate a held/down NPC from a dead one.

Fix options (owner choice, because it changes what "settled" means relative to the Decision):
- (a) At apply, skip NPCs where `npc_is_dead(id)` is true and that have no life states. Nothing between the previous tick's post-sweep phases and apply can revive them except script heals, which are also post-sweep. Keep `npc_death_has_settled` for NPCs that have life states, so down/held keep their E-23 semantics.
- (b) Run a death sweep before `apply_requests` at tick start.
- (c) Restate E-8 and E-25 to say "settled by the previous tick's sweep" and accept post-sweep kills.

In every case, change the `zero` test to state the chosen contract.

### 🟢 S24-AT-02 — crates/sim/src/sim/npc_equipment.rs:154-163 — equip leaves expression-based layers unfilled

Live text:
```rust
.and_then(|entry| match &entry.capacity {
    NumberOrIr::Literal(capacity) => Some(*capacity),
    NumberOrIr::Ir(_) => None,
})
...
if let Some(capacity) = capacity
    && layer.capacity != capacity
{
    layer.capacity = capacity;
    layer.value = capacity;
```
Sequence:
1. The NPC wears set A, whose gear overrides layer `armor` with literal 50.
2. A reload changes the archetype's `armor` base capacity to an expression. defense_parameters.rs:393-402 keeps the worn override ("Its worn literal override also survives a newly expression-authored base").
3. A script equips set B, which has no `armor` override. At apply, `capacity` is `None` (an Ir base), so the layer keeps capacity 50 and its current value. `replace_npc_equipment_items` drops the override.
4. On the next tick, defense_parameters.rs:393-402 sees no override, evaluates the expression and writes a new capacity through `evaluate_into`. Nothing fills the layer.

Expected: the layer arrives full at its new capacity, as literal-base layers do (E-2).

Actual: during the apply tick, hits use the old override capacity. The next tick switches capacity silently without a fill.

Fix: when the override is dropped over an Ir base, mark the layer for the deferred fill used for reload-added expression layers, or evaluate the expression at apply.

### 🟢 S24-AT-03 — crates/sim/src/spawner.rs:133-139 (overlay) — found but non-AI descriptor clears life_states

Live text:
```rust
Some(active) if descriptor_materializes_ai_enemy(active) => {
    *cached = active.clone();
}
_ => {
    // Retain the level-resolved spawn entry until the next
    // level load; only its stale lifecycle table stops applying.
    cached.life_states = None;
}
```
Sequence: a reload drops `behavior` from `cultist` but keeps its `life_states`, so the descriptor is still registered. The `_` arm also catches this found-but-non-AI case and clears `life_states`. Copies the spawner releases later then die with no life states. The new regression test `spawner_refresh_keeps_level_ai_entry_when_reload_drops_behavior` checks only `behavior.is_some()`.

Expected: the comment's own rationale, "no-longer-registered lifecycle table", applies only when the descriptor is not found.

Fix: in the found-but-non-AI case, copy `active.life_states` into the retained entry. Clear it only when nothing is found. Assert this in the regression test.

### 🟢 S24-AT-04 — crates/sim/src/spawner.rs:394, 421-422 and crates/sim/src/scripting/builtins/npc_equipment.rs:50 — blank `equipment` KVP is treated as a set name

Live text: spawner.rs:394 `let equipment_key = registry.get_map_kvp(spawner_id, "equipment").ok().flatten();`, then :421-422 `if let Some(key) = &equipment_key { key_values.insert("equipment".into(), key.clone());`. builtins/npc_equipment.rs:50 `let key = entity.key_values.get("equipment").cloned();`.

Sequence: the SDK FGD declares `equipment(string) : "Equipment set (blank = weighted draw)" : ""`. On the spawner it means "blank = draw per NPC". If a mapper types the key and clears it, or an editor writes the default, the value is `""`. Nothing in these paths strips empty values. The NPC then takes the key path with an unknown set `""`, and warn_key emits an unknown-set or no-equipment warning instead of drawing.

Expected: blank means draw.

Fix: treat empty or whitespace-only values as absent in both reads, e.g. `.filter(|k| !k.trim().is_empty())`.

## Comment drift

- 🟢 crates/sim/src/sim/weapon_stage/switching.rs:41 — "Returns true when the lower has expired, never advances a newly begun raise." The function advances any `Raising` it is given. "Never a newly begun raise" depends on callers not invoking it on the begin tick. Reword it as a caller contract.
- 🟢 crates/sim/src/sim/weapon_stage/switching_tests.rs:1 ("compared with the real local-pawn equip path") and the test names at :127/:136 ("…match the local pawn…"). The comparison actually drives `super::commands::run_client_weapon_equip` (:85), which is the client-prediction equip-only pass and not `run_local_weapon_command`. Either rename the tests or drive the local command path.
- 🟢 crates/sim/src/scripting_systems/weapon_mounts.rs:119 — the log says "which names no weapon", but entries naming set gear are now valid. The overlay doc at :85-91 already says "neither a weapon descriptor nor a set's gear". The message should say "names no weapon or gear".

## Coverage table

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/life_state_commands/tests.rs | +1/−0 | 0 | diff hunk + context |
| crates/sim/src/npc_lifecycle/tests.rs | +6/−2 | 0 | diff hunks + context |
| crates/sim/src/player_events/attack_mode_slot_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/respawn_commands/tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/scripting/entity_world_primitives.rs | +1/−0 | 0 | diff hunk + context |
| crates/sim/src/scripting/player_event_sdk_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/scripting/primitives/action_types.rs | +12/−0 | +1/−1 | full (live) |
| crates/sim/src/scripting/primitives/entity_types.rs | +38/−0 | 0 | full |
| crates/sim/src/scripting/primitives/mesh_types.rs | +60/−0 | +1/−1 | full (live) |
| crates/sim/src/scripting/primitives/mod.rs | +9/−81 | 0 | full diff (registration moves) |
| crates/sim/src/scripting/reactions/mod.rs | +1/−0 | 0 | diff + module list |
| crates/sim/src/scripting/reactions/npc_equipment.rs | +63/−0 | 0 | full |
| crates/sim/src/scripting/reactions/npc_state.rs | +1/−0 | 0 | diff + context |
| crates/sim/src/scripting/reactions/registry.rs | +1/−0 | 0 | diff + context |
| crates/sim/src/scripting_systems/group_command_tests.rs | +101/−0 | 0 | full diff (new tests) |
| crates/sim/src/scripting_systems/health.rs | +127/−0 | 0 | production 1-250; new tests as diff |
| crates/sim/src/scripting_systems/spawner_member_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/scripting_systems/weapon_mounts.rs | +42/−7 | +7/−6 | full 1-174 (live) |
| crates/sim/src/scripting_systems/weapon_mounts_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/activity_speed_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/assist_pairs_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/assist_pass_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/attack_mode_lifetime_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/damage_in_activity_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/damage_type_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/defense_parameter_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/defense_parameters.rs | +17/−7 | 0 | 330-480 |
| crates/sim/src/sim/determinism_tests.rs | +6/−0 | 0 | diff hunks + context |
| crates/sim/src/sim/determinism_tests/npc_muzzle_frame_split.rs | +4/−0 | 0 | diff hunks + context |
| crates/sim/src/sim/life_state_restore_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/member_tick_test_fixtures.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/mod.rs | +13/−7 | 0 | diff + surrounding client-prediction fn |
| crates/sim/src/sim/player_life_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/respawn_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/teleport_tick_tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/sim/tick.rs | +1/−0 | 0 | 60-90, 740-770 |
| crates/sim/src/sim/touch.rs | +11/−2 | 0 | 280-420 |
| crates/sim/src/sim/weapon_stage.rs | +10/−2 | 0 | diff + context |
| crates/sim/src/sim/weapon_stage/commands.rs | +1/−1 | 0 | diff + context |
| crates/sim/src/sim/weapon_stage/commands/local.rs | +18/−16 | 0 | full |
| crates/sim/src/sim/weapon_stage/switching.rs | +75/−0 | 0 | full |
| crates/sim/src/sim/weapon_stage/switching_tests.rs | +179/−0 | 0 | full |
| crates/sim/src/spawner.rs | +64/−31 | +37/−6 | 1-200, 330-500 (live), overlay diff incl. new test |
| crates/sim/src/spawner/refresh_tests.rs | +365/−0 | 0 | full |
| crates/sim/src/traps/tests.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/traps/trap_test_fixtures.rs | +1/−0 | 0 | diff hunk |
| crates/sim/src/trigger_bindings/command_binding.rs | +3/−17 | 0 | diff + context |
| crates/sim/src/trigger_bindings/group_tick_tests.rs | +3/−0 | 0 | diff hunks |
| crates/sim/src/trigger_bindings/mod.rs | +1/−0 | 0 | diff + context |
| crates/sim/src/trigger_bindings/npc_commands.rs | +44/−0 | 0 | full |
| crates/sim/src/trigger_bindings/partition.rs | +2/−0 | 0 | diff + context |

**Required context read:**
- In full: context/lib/index.md, development_guide.md, testing_guide.md; E10 index.md (1-425), research.md (1-265), plan.md (1-625), proof-map.md (1-168).
- Routed sections: entity_model.md §5 (186-215), §7c, plus the equipment-set lines 71, 114, 175, 426; scripting.md 55, 91, 682-686, 750-755, 821, 844, 883; networking.md 374-375, 1456, 1491; resource_management.md §7 (496-519).

**Producers/consumers read:**
- crates/sim/src/sim/npc_equipment.rs: full 1-174 (apply_requests, equip)
- crates/sim/src/sim/npc_equipment/tests.rs: 1-72, 290-380
- crates/sim/src/trigger_commands.rs: 100-120, 200-670 (host gate at :279 in execute_with_script_ctx)
- crates/entities/src/registry/npc_lifecycle.rs: full
- crates/entities/src/registry/npc_equipment.rs: 1-225
- npc_equipment/requests.rs and npc_equipment/switching.rs: full
- crates/sim/src/scripting/builtins/npc_equipment.rs: 1-160 (live; equip_at_spawn, warn_key)
- data_archetype/materialize.rs: 1-120, 195-215, 275-345
- weapon_stage state/machine/reload timers
- crates/postretro/src/frame_loop/mod.rs: 850-1080, 1136-1150, 1180-1330, 1630-1665, 1785-1806
- main.rs: 5925-5965, 12505-12535
- startup/lifecycle_spawners.rs: 1-140
- startup/staged_manifest_lifecycle.rs: 140-175
- crates/ai weapon_controller/lifecycle.rs: 20-200; switching.rs: 30-80, 180-200
- SDK FGD lines 83 and 397
- I grepped every `death_handled = true` site to confirm the sweep is the only production writer.

## Reading gaps

- I read fixture-only test diffs (one-line `equipment: None`, `holstered: None`, `rest_exits`, `&[]` additions) as hunks with context, not whole files.
- crates/sim/src/sim/npc_equipment/tests.rs: only 1-72 and 290-380. I did not read the priority and impact-mount tests.
- scripting_systems/health.rs: I read the new test region as diff only.
- scripting.md and networking.md: routed sections only, not whole documents.
- I sampled the AI-side switch advancement in crates/ai but did not read it end to end. Pawn/NPC parity was checked through the shared `switching.rs` functions and their callers.
- I did not check whether `app.evaluate_pending_script_impacts()` (frame_loop/mod.rs:1790) can revive or kill. The death_handled grep shows it does not latch deaths.
- Many unrelated files carry concurrent uncommitted overlays from other agents: entities, netcode, scripting-core, and frame_loop/mod.rs itself. Line numbers quoted for frame_loop are from the live tree.

## What's done well

- Subjects are captured as generational `EntityId`s and validated at apply. Despawned or reused slots are dropped silently, and level unload clears the queue.
- Host-only gating covers both the reaction path and `execute_with_script_ctx`. The ScriptCtx-less `execute` path is used only by literal fixtures.
- `apply_requests` sits before `tick_deferred_effects` and before AI and weapons (tick.rs:78-79). Reaction FIFO order is kept, so equip-then-wield and wield-then-equip resolve deterministically with zero elapsed time.
- Extracting `wieldable_switch_request`, `begin_wieldable_raise`, `advance_wieldable_switch` and `cancel_wieldable_switch` preserves behaviour for local.rs and the client prediction pass. The deploy clamp, retarget and same-weapon refusal match, and cancel keeps recovery.
- The spawner draw salt is peeked before attach and claimed after Brain, which matches the old count semantics. refresh_tests.rs covers key retention and provenance thoroughly.
- The overlay fixes a real regression: a reload that stripped `behavior` used to turn a spawner into a prop source.

## Self-check

- No tests, Cargo builds or runtime were executed. All claims come from reading source.
- No files were written or edited.
- Every finding cites live file:line with quoted text.
- AT-01 is marked owner decision because its remedy changes the meaning of "settled" relative to the E-8/E-25 Decision premise.
- I did not re-report any of the already-resolved items (S01-CV-01, S02-HD-01/02/03, S03-HD-01/02, S03-CT-CD01, S04-CT-01).
