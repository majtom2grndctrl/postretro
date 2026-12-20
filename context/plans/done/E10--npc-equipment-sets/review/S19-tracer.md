# S19 — Tracer

Reviewer: independent tracer lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths: `git diff 26a1227f8..HEAD -- crates/scripting-core/src/` is empty).

## Verdict
**approve.** I traced the reload flow end to end and found no 🔴 or 🟡 defect: staged commit, then the plan step, then `equipment::plan_equipment`, the combat, movement and presentation builders, then apply, then the registry, then the AI and parameter-evaluation consumers.

- **Ordering.** The `NpcEquipment` action is planned before the same entity's Health and DefenseLayers refresh (refresh_plan.rs:180-187). `effective_health` and `fill_added_capacities` therefore see the pending items, and the worn overrides are applied before `DefenseLayersComponent::refreshed` clamps kept values. At apply time the items change before the layer Replace lands.
- **Never re-equips.** An instance that already has equipment, on a descriptor that still declares it, returns early (equipment.rs:23-25). Set edits never reach live items, and no switch is cancelled.
- **Toggling and repoint.** Adding, removing and the implicit repoint use the same selection and `wield` logic as spawn (sim/scripting/builtins/npc_equipment.rs:50-103). The draw seed and key are the original ones, and no selected set identity is kept.
- **Moved builders.** The combat, movement and presentation builders are byte-identical moves. I checked this with a diff of the removed lines against the new files. The only differences are the two equipment hooks in `plan_defense_layers_refresh` and a line re-wrap.

The three 🟢 items and two owner questions below do not block.

## Code findings
### 🟢 Nits
**S19-CT-01** — crates/scripting-core/src/refresh_plan.rs:214-217
```
if !registry.exists(*entity) {
    summary.dropped_missing_targets += 1;
    continue;
}
```
- Sequence: a plan holds an `NpcEquipment` action whose entity no longer exists at apply.
- Expected: the same "dropping descriptor refresh action for missing entity" warning that `Replace` (232-237) and `Remove` (248-253) log.
- Actual: only the count increments. The count still shows in the commit log line (staged_commit.rs:474-481), so this is observability only. The case is unreachable within one `commit_staged_manifest_result` call, because plan and apply run back to back.
- Fix: add the same `log::warn!`.

## Comment drift
- 🟢 **S19-CD-01** — refresh_plan/combat.rs:6-8: "rebuild them by layer name, keeping values, last good parameters and the last-hit stamp". Since this change, the function also substitutes the instance's worn literal capacities before the clamp (19-24). When a reload adds `equipment`, it also fills each literal layer whose capacity changed (27-33, equipment.rs:202-225). "Keeping values" is no longer always true. Fix: add one clause naming the worn-override substitution and the add-equipment fill.
- 🟢 **S19-CD-02** — refresh_plan/combat.rs:2, movement.rs:2, presentation.rs:2: `//! See: context/lib/scripting.md §2 (Hot reload).` scripting.md §2 is "Context Model" and has no Hot reload subsection; it mentions staged hot reload only in passing (line 133). The governing rules these builders follow are elsewhere:
  - layer refresh: entity_model.md §2, Defense layers;
  - movement refresh: entity_model.md §7b and movement.md;
  - presentation refresh: entity_model.md §2 Components and §4.

  Fix: point each header at its actual governing section.
- Not drift, a narrow wording: equipment.rs:214-215 says "New expression layers must retain their deferred Fill". The skip covers every expression-capacity layer that has no worn override, existing ones included. For existing layers the behaviour is correct (they keep their value, as an ordinary refresh does), so the wording is only narrower than the code.

## Open questions (owner decision; not findings)
- **OQ-1: settled corpses under the reload exceptions.** `plan_equipment` (equipment.rs:16-21) checks only that `npc_equipment` exists and `is_npc` is true. It has no `npc_death_has_settled` check, unlike runtime equip (sim/sim/npc_equipment.rs:23).
  - Sequence:
    1. An NPC with life states dies into a corpse and its death settles. It carries the plasma rifle and the rifle, wields the plasma rifle and wears the visor.
    2. A hot reload removes `equipment` from its archetype.
    3. The planner finds the instance declared but the descriptor not declaring (equipment.rs:82-101). It pushes items carrying the rifle (the attack weapon), wielding the rifle, with no gear.
    4. Apply replaces the items and marks a mount change (npc_equipment.rs:172-199). The corpse's hand changes, the visor comes off, and the wire record turns absent.
  - The brief's reload Decision says "each live instance". The same brief says "The corpse keeps its carried weapons, wielded weapon and worn gear" and skips corpses for `equip`. Whether a corpse counts as a "live instance" for the add, remove and repoint exceptions is not stated. The same applies to addition and the implicit repoint.
- **OQ-2: fill when a reload adds equipment and edits a base capacity.** At equipment.rs:202-225, `literal` is also true for a base literal layer the set does not override (205-213). Such a layer is filled whenever its refreshed capacity differs from the live one.
  - Sequence:
    1. An archetype without `equipment` has armor at base literal 10, and the live layer reads 4/10.
    2. One reload adds `equipment` (a set with no `layers`) and raises the base armor to 20.
    3. Result: armor reads 20/20.
  - The same base edit without adding equipment leaves 4/20 (the kept value, per entity_model.md §2 Defense layers). Runtime equip fills only a capacity "the equip changes" (brief, Runtime equip). "As at spawn" would fill everything.
  - The code is between those rules and attributes the base edit to the equip. The contract does not settle which is right.
- Observation, not a question: removing `equipment` over an expression-capacity base. `effective_health` passes the IR entry through, and `refreshed` keeps the old capacity (the former override, 40) and value (defense_layers.rs:204-205). The base capacity returns at the next tick-start evaluation (defense_parameters.rs:392-401, override now absent) and the value clamps at the following settle. This matches the existing rule that an expression capacity clamps at the next settle (entity_model.md §2) and adds no hit-visible lag, because hits follow tick-start evaluation. No literal-base test covers this expression variant.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/refresh_plan.rs | +251/−444 | +0/−0 | 1-580 (all production code), 2140-2356 (new tests); full baseline diff (both hunks, all 444 removed lines diffed against the new modules) |
| crates/scripting-core/src/refresh_plan/combat.rs | +109/−0 | +0/−0 | 1-109 (whole file) |
| crates/scripting-core/src/refresh_plan/equipment.rs | +227/−0 | +0/−0 | 1-227 (whole file) |
| crates/scripting-core/src/refresh_plan/movement.rs | +149/−0 | +0/−0 | 1-149 (whole file) |
| crates/scripting-core/src/refresh_plan/presentation.rs | +209/−0 | +0/−0 | 1-209 (whole file) |

The move is verified: `diff` of the baseline's removed lines (with `pub(super)` stripped) against combat.rs, movement.rs and presentation.rs shows only the module headers, the `use super::*` lines, the two equipment hooks at combat.rs:19-33 and one signature re-wrap at presentation.rs:71-73.

**Required context read completely:** context/lib/index.md 1-216; development_guide.md 1-454; testing_guide.md 1-272; the E10 brief index.md 1-425; research.md 1-265; plan.md 1-625 (three chunks); proof-map.md 1-168.

**Routed sections read:**
- scripting.md §2 in full (33-137), §11 Defense layers paragraph (754), §12 Player and NPC life states (894-916), and the hot-reload remap lines 900 and 913.
- entity_model.md 29-189 (§2 Components, Weapon vocabulary and mounts, Equipment sets, Weapon state, Defense layers; §3; §4 Equipment selection) and 321-436 (§7c in full).
- networking.md 375 (NPC carried equipment), 1456 (version gate) and 1480-1495 (randomness posture, client spawn suppression).
- resource_management.md §7 Sockets paragraph (514).

**Producers and consumers read outside the slice:**
- crates/scripting-core/src/runtime/staged_commit.rs 200-499: the caller passes the post-deferral `next_descriptors`; plan and apply sit after validation; the descriptor table is replaced after apply.
- crates/scripting-core/src/runtime/staged_preflight.rs 80-150 and runtime/data_script.rs 95-125: the other consumers of plan actions.
- crates/entities/src/registry/npc_equipment.rs 1-225 and npc_equipment/switching.rs 1-200: install, `set_npc_equipment_declared`, `replace_npc_equipment_items`, cancel and operations, revisions, the mount-change list, warn-once scope.
- crates/entities/src/registry/npc_lifecycle.rs 55-120: `is_npc`, `npc_death_has_settled`.
- crates/entities/src/components/defense_layers.rs 43-54 and 180-262: `LayerRefill`, `refreshed`.
- crates/entities/src/data_descriptors/types/mounts.rs 52-72: `is_builtin_weapon`.
- crates/foundation/src/data_descriptors/types/behavior/recursive.rs 214-223: `attack_weapons` (sorted).
- crates/sim/src/scripting/builtins/npc_equipment.rs 1-157: spawn selection, compared with the reload logic.
- crates/sim/src/scripting/builtins/data_archetype/materialize.rs 40-200: spawn seed and layer overrides.
- crates/sim/src/sim/npc_equipment.rs 1-174: runtime equip, compared with the reload logic.
- crates/sim/src/sim/defense_parameters.rs 370-490: overrides honoured in whole-stack and capacity evaluation.
- crates/ai/src/weapon_controller/lifecycle.rs 1-260 and weapon_controller/switching.rs 1-140: revision-keyed sync, `CancelSwitch` replay.
- crates/ai/src/lib.rs 640-651: sync runs before `begin_tick`.
- crates/sim/src/sim/weapon_stage.rs 31-48 and weapon_stage/switching.rs 31-75: the component switch entries.
- crates/netcode/src/snapshot_apply.rs 180-240: clients install no registry equipment, so `plan_equipment` returns early there.

## Reading gaps
- crates/scripting-core/src/refresh_plan.rs 581-2139: the unchanged pre-existing test module. Its only baseline-changed lines are the `equipment: None,` fixture additions, which I reviewed in the diff hunks. I did not read the unchanged test bodies.
- networking.md outside lines 375, 1456 and 1480-1495, including the full snapshot-ordering and version-gate sections. This flow reaches the wire only through the registry revision and declared flag; capture and codec belong to other slices.
- scripting.md §11 outside the Defense layers paragraph, and §12 outside 894-916. entity_model.md 1-28, 190-320 and 437-497. resource_management.md §7 outside line 514. None of these is crossed by the planner or apply flow beyond what was read.
- Outside-slice files were read only in the ranges listed above, for example AI lifecycle beyond 260 and staged_commit before 200. They feed or read the flow only at the lines read.

## What's done well
- Planning is strictly read-only. Every registry change goes through apply, and the test at refresh_plan.rs:2226-2231 asserts it.
- One pending-items lookup (equipment.rs:150-163) gives the layer refresh the exact post-reload overrides, so overrides are applied before the clamp and kept values clamp to the override capacity.
- Removal, addition and the implicit repoint reuse spawn's rules: first-descriptor weapon resolution, a built-in fall-through `wield`, the same draw seed and key, and the same warn-once scope tuple. A re-added set therefore reproduces the original spawn-time choice.
- The extraction is genuinely behaviour-preserving and lands in cohesive modules. The governing equipment exceptions sit in their own child module.

## Self-check
- I re-checked every cited line number against the live file reads in this session.
- Coverage: all five scoped files were read in full for production code and new tests. The 444 removed lines were diffed mechanically against the new modules. The required context items 1 and 3 were read end to end.
- Each owner question names a concrete sequence and the brief text in tension. None proposes changing a Decision or Acceptance row.
- I executed no tests or Cargo commands. All behaviour is from reading the source and makes no runtime claim. I edited no files.
- Nothing from user memory was used.
