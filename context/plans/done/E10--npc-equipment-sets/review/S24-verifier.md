# S24 — Verifier
Reviewer: independent verifier lens (opus); HEAD efc8661; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve.** Every layer of the contract surface agrees: types, validation, errors, doc comments and runtime.

- **Host-only group commands:**
  - the group path is gated in `dispatch_group`;
  - the raw-tag path is gated by `owner_slot_writes_enabled` (`primitive_dispatch.rs:46-51`);
  - the bound path is gated by `execute_with_script_ctx`, and the plain `execute` path relies on host-only trigger ticks, as for every existing group command.
- **Subject generation.** Subjects are captured as generational `EntityId`s at dispatch or landing (`reactions/npc_equipment.rs` `queue_request`, filtered `is_npc && !is_player_pawn`). The apply step re-validates with `is_npc`, so stale ids drop silently. `clear_level` empties the queue.
- **Script priority.** `mark_npc_equipment_script_step` runs only for applied subjects, at `host_tick()`. The AI's `request_graph_switch` compares `script_applied_tick == host_tick`.
- **Down/held versus corpse.** `npc_death_has_settled` requires dead plus `death_handled`, so down, held and living-zero NPCs are reached. Four new tests in `health.rs` pin this.
- **Parity.** `wieldable_switch_request`, `begin_wieldable_raise` (the clamp `cooldown.max(raise_ms)`), `advance_wieldable_switch` and `cancel_wieldable_switch` are shared. Player paths in `commands/local.rs` and `sim/mod.rs` keep their old behaviour. The parity test drives the real client inner path.
- **Spawner provenance.** The key is read once per fire (`spawner.rs:394`) and carried into the synthetic key/values (`:422`). `DescriptorSpawnInputs{draw_salt: Spawned{ordinal,count}, spawner: Some}` makes the equipment seed equal to the brain seed. The count is peeked before attach and claimed only once a brain exists.

The remaining items are comment nits only.

## Code findings
None at 🔴 or 🟡.

## Comment drift

**S24-CV-01 · 🟢 · `crates/sim/src/scripting_systems/weapon_mounts.rs:85-90`**

Live text:
> "/// Level-install check of every declared weapon-mount table against the descriptor set: a loadout weapon the table lacks warns now, as does a weapon an NPC's attacks name (whether or not it spawns), and an entry naming no weapon descriptor warns that it never mounts."

Expected versus actual:
- After this change, an archetype with `equipment` warns for every weapon and gear item its sets name that the table lacks, through the new `warn_missing_gear_mount_entry`.
- Only an archetype without `equipment` falls back to the weapons its attacks name.
- An entry naming gear, which is learned from descriptors with behavior (the `gear` BTreeSet at line 91 onward), does not warn as "names no weapon descriptor".
- The doc mentions neither sets nor gear, so it under-describes the check and misstates the "entry naming no weapon" rule.

Proposed fix: reword it, for example:
> "…as does each weapon and gear item an NPC's equipment sets name (or, without sets, each weapon its attacks name), whether or not it spawns; an entry naming neither a weapon descriptor nor known gear warns that it never mounts."

**S24-CV-02 · 🟢 · `crates/sim/src/scripting/reactions/npc_equipment.rs:2`**

Live text:
> "//! See: context/lib/scripting.md §12 (NPC equipment)."

§12 is "Reaction Dispatch Model" (`scripting.md:765`), and the contract is the bullet "**Equipment steps (decided, not yet built).**" at `scripting.md:844`. The section number is right, but the parenthetical label matches no heading or bullet.

Proposed fix: "§12 (Equipment steps)".

**Resolved in the overlay (not reported):**
- `crates/sim/src/scripting/primitives/action_types.rs:7`. The earlier tree said `at` makes "the action" fire on clip reach instead of on entry, which contradicts the start-on-entry wield. The overlay now says "On an attack, the attack fires on the tick the activity's clip reaches the event… On a `wield`, the switch still starts on entry and `at` names the clip event that swaps the hand." This matches `ai/npc_equipment.rs:15-80`.

**Open questions (not findings):**
1. **Blank `equipment` key.** `spawner.rs:394` `get_map_kvp(...).ok().flatten()` and `builtins/npc_equipment.rs:50` treat `""` as `Some("")`. `:56-60` then finds no set named `""`, calls `warn_key(…, true)` and draws. The FGD's "blank = weighted draw" (`sdk/TrenchBroom/postretro.fgd:83`, `:397`) implies no warning. The behaviour is otherwise correct, since it still draws. Whether TrenchBroom or prl-build ever emits an empty-valued key is unverified; if one does, an `.filter(|k| !k.is_empty())` would align the code with the FGD.
2. **Healthless corpse.** It counts as settled before the death sweep (`npc_lifecycle.rs:100-121`). This is unreachable in practice, and the plan records it as a meaning-preserving clarification.
3. **Resolved by the overlay:** `refresh_npc_descriptors` (`spawner.rs:122-141`). A reload that drops `behavior` no longer replaces the cached AI entry: `:133` matches on `descriptor_materializes_ai_enemy(active)`, otherwise `:139` keeps the cached entry with `life_states = None`. The regression test is `spawner_refresh_keeps_level_ai_entry_when_reload_drops_behavior` at `:929`.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| sim/src/life_state_commands/tests.rs | +1/−0 | 0 | hunk |
| sim/src/npc_lifecycle/tests.rs | +6/−2 | 0 | hunks |
| sim/src/player_events/attack_mode_slot_tests.rs | +1/−0 | 0 | hunk |
| sim/src/respawn_commands/tests.rs | +1/−0 | 0 | hunk |
| sim/src/scripting/entity_world_primitives.rs | +1/−0 | 0 | hunk |
| sim/src/scripting/player_event_sdk_tests.rs | +1/−0 | 0 | hunk |
| sim/src/scripting/primitives/action_types.rs | +12/−0 | +1/−1 | full |
| sim/src/scripting/primitives/entity_types.rs | +38/−0 | 0 | full |
| sim/src/scripting/primitives/mesh_types.rs | +60/−0 | +1/−1 | full |
| sim/src/scripting/primitives/mod.rs | +9/−81 | 0 | full diff + registration order |
| sim/src/scripting/reactions/mod.rs | +1/−0 | 0 | hunk |
| sim/src/scripting/reactions/npc_equipment.rs | +63/−0 | 0 | full |
| sim/src/scripting/reactions/npc_state.rs | +1/−0 | 0 | hunk |
| sim/src/scripting/reactions/registry.rs | +1/−0 | 0 | hunk |
| sim/src/scripting_systems/group_command_tests.rs | +101/−0 | 0 | full hunk |
| sim/src/scripting_systems/health.rs | +127/−0 | 0 | full hunk |
| sim/src/scripting_systems/spawner_member_tests.rs | +1/−0 | 0 | hunk |
| sim/src/scripting_systems/weapon_mounts.rs | +42/−7 | 0 | full |
| sim/src/scripting_systems/weapon_mounts_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/activity_speed_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/assist_pairs_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/assist_pass_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/attack_mode_lifetime_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/damage_in_activity_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/damage_type_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/defense_parameter_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/defense_parameters.rs | +17/−7 | 0 | hunks + 380-475 |
| sim/src/sim/determinism_tests.rs | +6/−0 | 0 | hunks |
| sim/src/sim/determinism_tests/npc_muzzle_frame_split.rs | +4/−0 | 0 | hunks |
| sim/src/sim/life_state_restore_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/member_tick_test_fixtures.rs | +1/−0 | 0 | hunk |
| sim/src/sim/mod.rs | +13/−7 | 0 | hunks + 255-285 |
| sim/src/sim/player_life_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/respawn_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/teleport_tick_tests.rs | +1/−0 | 0 | hunk |
| sim/src/sim/tick.rs | +1/−0 | 0 | hunk + 60-100, 340-360 |
| sim/src/sim/touch.rs | +11/−2 | 0 | hunks |
| sim/src/sim/weapon_stage.rs | +10/−2 | 0 | hunks |
| sim/src/sim/weapon_stage/commands.rs | +1/−1 | 0 | hunk |
| sim/src/sim/weapon_stage/commands/local.rs | +18/−16 | 0 | 238-273, 360-385 |
| sim/src/sim/weapon_stage/switching.rs | +75/−0 | 0 | full |
| sim/src/sim/weapon_stage/switching_tests.rs | +179/−0 | 0 | full |
| sim/src/spawner.rs | +64/−31 | +37/−6 | all hunks; overlay diff full |
| sim/src/spawner/refresh_tests.rs | +365/−0 | 0 | full |
| sim/src/traps/tests.rs | +1/−0 | 0 | hunk |
| sim/src/traps/trap_test_fixtures.rs | +1/−0 | 0 | hunk |
| sim/src/trigger_bindings/command_binding.rs | +3/−17 | 0 | full diff |
| sim/src/trigger_bindings/group_tick_tests.rs | +3/−0 | 0 | hunk |
| sim/src/trigger_bindings/mod.rs | +1/−0 | 0 | hunk |
| sim/src/trigger_bindings/npc_commands.rs | +44/−0 | 0 | full |
| sim/src/trigger_bindings/partition.rs | +2/−0 | 0 | hunk |

The overlay grew after the packet was cut. On my paths:
- `action_types.rs` +1/−1: the ActionVerb `at` doc, now correct;
- `mesh_types.rs` +1/−1: the MountDescriptor doc, consistent with the brief;
- `spawner.rs` +37/−6: `weapon_names` and `replace_level_data` docs, the `descriptor_materializes_ai_enemy` refresh guard, and a regression test.

Off-scope sim overlays I read: `builtins/npc_equipment.rs` +5 (a doc cross-referencing `scripting-core/src/refresh_plan/equipment.rs:17` `plan_equipment`, which exists) and `builtins/npc_mounts.rs` (the `drain_equipment_changes` doc; its callers at `frame_loop/mod.rs:1171` and `staged_manifest_lifecycle.rs:165` match). There are many other overlays outside sim (entities, netcode, postretro, script-compiler, scripting-core, plan/proof-map/ledger), which I did not review.

**Required context read in full:**
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`;
- brief `index.md`, `research.md`, `plan.md` (1-626), `proof-map.md`;
- `entity_model.md` 21-184 and 321-435;
- `scripting.md` 33-135 and 690-933;
- `networking.md` 337-402 (plus equipment greps);
- `resource_management.md` 496-541.

**Producers and consumers read outside scope:**
- `trigger_commands.rs`, `trigger_commands/npc_commands.rs`;
- `primitive_dispatch.rs:46-51`, `group_dispatch.rs` gate;
- `scripting-core/reaction_dispatch/mod.rs:411-412`;
- `sim/npc_equipment.rs` (full);
- `entities/registry/npc_equipment.rs`, `requests.rs`, `switching.rs`;
- `npc_lifecycle.rs:100-121`;
- `weapon_controller/switching.rs:154-195`;
- `ai/npc_equipment.rs:15-80`;
- `weapon_stage/state.rs:195-369`, `reload.rs` `advance_timer`;
- `builtins/npc_equipment.rs` (full), `data_archetype/materialize.rs` 34-90, 195-215, 270-295;
- `sdk/TrenchBroom/postretro.fgd:83, 397`.

## Reading gaps
None in scope. Files outside scope were read selectively, as listed above. The sim overlays on `npc_equipment.rs` and `npc_mounts.rs` were read as diffs only.

## What's done well
- A single policy module (`weapon_stage/switching.rs`) now drives player switching, client prediction, NPC graph `wield` and script `wield`. The parity test compares it against the real client inner path, not a reimplementation.
- The host-only rule is enforced at every entry point and pinned by `group_command_tests.rs`: group, raw tag, and post-wait.
- Spawn provenance is precise. The count is peeked before attach and claimed only once a brain exists, so equipment and brain draws share one seed, and `refresh_tests.rs` thoroughly covers key and draw retention across live reload.
- The settled-death tests cover each edge case: living-zero, down, held, corpse with raise, positive-health corpse, and healthless.

## Self-check
- No tests, builds, Cargo or formatters were executed.
- No files were written or edited, and nothing was committed.
- Every finding cites live text at an exact line, re-checked against the working tree at HEAD efc8661 just before handback.
- No owner invariants are proposed for change, and no finding touches a Decision or Acceptance row.
- Previously resolved IDs (S01-CV-01, S02-HD-01/02/03, S03-HD-01/02, S03-CT-CD01, S04-CT-01) are not re-reported.
