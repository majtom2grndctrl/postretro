# S26 — Verifier

Reviewer: independent verifier lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

Overlay: since HEAD there is one uncommitted change on my paths. It adds a 5-line doc comment at `crates/sim/src/scripting/builtins/npc_equipment.rs:24–28`. I reviewed it and it is accurate (see Comment drift). Line numbers below are for the live file, which is 5 lines longer than the baseline after line 23. Uncommitted repairs exist outside my scope: `npc_mounts.rs` (comment only), `spawner.rs` and `refresh_plan/*`. I read the parts of them that feed my contract.

## Verdict
approve_after_fixes. Contract surface: equipment key on a placed enemy or spawner, explicit selection of a weight-0 set, fallback for an unknown name, default hand and built-in weapons, deterministic draw and provenance, and layer capacities in force at the first hit. These layers agree with each other: the brief's Decisions, entity_model §4 and §7c, scripting.md §2, the networking.md randomness exception, docs/level_design.md and docs/scripting-reference.md "Choosing equipment", the spawn code (`equip_at_spawn`, `attach_descriptor_components`), the reload mirror (`plan_equipment`), the runtime equip (`sim/npc_equipment.rs::equip`), the AI snapshot, and the tests. That covers key-else-draw, resolved weapons only, the set `wield` falling back to the first non-built-in carried weapon, gear and capacity copied, and capacities applied before `fill()` and before any hit. They disagree in one place: the FGD documents a blank key as a draw, but the runtime treats a blank key as an unknown name and warns. There is also one test-name nit.

## Code findings

### 🟡 Should fix
S26-CV-01 — `crates/sim/src/scripting/builtins/npc_equipment.rs:50`, `:55–61`, `:92–93`; also `sdk/TrenchBroom/postretro.fgd:83` and `:397`.
- The two layers that disagree:
  - The FGD declares `equipment(string) : "Equipment set (blank = weighted draw)" : ""` on `AiEnemy`.
  - The FGD declares `equipment(string) : "Equipment set for every spawn (blank = draw per NPC)" : ""` on `entity_spawner`.
  - The runtime reads `let key = entity.key_values.get("equipment").cloned();` and then `if let Some(key) = key.as_deref() { if let Some(entry) = entries.iter().find(|entry| entry.set.name == key) { return Some(entry); } warn_key(registry, id, spawner, entity, owner, key, true); }`.
  - Without equipment, the runtime runs `if let Some(key) = key.as_deref() { warn_key(..., false); }`.
- Nothing strips empty values on the way in. The compiler copies every non-reserved key through with no empty-value filter (`crates/level-compiler/src/parse.rs:1971–1974`, `is_runtime_map_entity_key` at :346). `get_map_kvp` returns `Some("")` (`crates/entities/src/registry.rs:1207–1209`). The spawner forwards that value into each copy's synthetic entity (`crates/sim/src/spawner.rs:394`, `:421–423`).
- Concrete sequence:
  1. A mapper sets `equipment` on a grunt and later clears it in TrenchBroom, leaving `"equipment" ""`. Editor default-property insertion produces the same result.
  2. At load, `equip_at_spawn` gets `Some("")` and finds no set named `""`.
  3. It logs `[Equipment] grunt @ (…): equipment key `` is unknown on archetype `grunt`; drawing a declared set`.
  4. On an archetype without `equipment`, it logs `... names a set on archetype `grunt` without equipment; carrying every attack weapon`.
- Expected: the FGD says blank means a draw, and docs/level_design.md:814 says "Unset → each NPC draws". So a blank key should behave like an absent key, with no warning.
- Actual: the draw result is right, but the code also warns, once per placement and once per spawner per level. It also stores `NpcEquipmentSpawn.key = Some("")`, so a later reload that adds `equipment` warns again (`refresh_plan/equipment.rs:56–58`, `:102`).
- Proposed fix: treat an empty or whitespace-only value as absent in the one reader, for example `entity.key_values.get("equipment").map(|k| k.trim()).filter(|k| !k.is_empty()).map(str::to_owned)`. This also fixes the spawner path, since copies pass through `equip_at_spawn`, and the stored provenance. Add a placement test and a spawner test for a blank key that assert no warning and a draw. If the owner prefers a blank key to warn instead, the fix is to change the FGD default and tooltip. That is an FGD wording change, not a Decision change.

### 🟢 Nits
S26-CV-02 — `crates/sim/src/scripting/builtins/npc_equipment/tests.rs:281` `npc_equipment_spawner_bad_key_warns_once_per_owner_and_resets_next_level`.
- Each loop iteration calls `spawner(&mut registry, ...)` after `registry.clear_for_level_unload()`. That unload bumps every slot's generation (`registry.rs:1856–1888`). The second spawner therefore gets a different `EntityId`, so its warning fires whether or not `NpcEquipmentTable::clear_level` clears `warned_keys` (`entities/src/registry/npc_equipment.rs:85–90`).
- The "resets next level" half of the name asserts nothing. The once-per-owner half is valid. The real behavior, once per level load, still holds because every level re-spawns with fresh ids.
- Proposed fix: rename the test, or add a check that the scope was cleared, such as marking the same key on a fresh owner after unload.

## Comment drift
None.
- The overlay comment at `npc_equipment.rs:24–28` says reload re-derives items by the same rules: key else draw, resolved weapons, `wield` fallback, gear and layer overrides. It also says "Spawn installs empty items when a declared list draws nothing; reload leaves the items alone." Both claims match `npc_equipment.rs:55–108` against `refresh_plan/equipment.rs:50–100` (`let Some(chosen) = chosen else { return; }`).
- `materialize.rs:275–279`, "A runtime spawner supplies its final placement/count salt before attach", matches `spawner.rs:414–445`.
- `materialize.rs:147–149` (layers spawn full) holds with overrides. Overridden capacities are skipped by `DefenseParameters::evaluate_with` (`sim/defense_parameters.rs:391–402`) and filled at `materialize.rs:166`.
- `npc_equipment.rs:11–12` (first-descriptor lookup) matches `find_descriptor` and the AI `EquipmentSnapshot::bind` (`ai/brain_programs/equipment.rs:30–41`).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/scripting/builtins/data_archetype.rs | +47/−349 | +0/−0 | full baseline diff (561 lines); live 1–80, 470–830 |
| crates/sim/src/scripting/builtins/data_archetype/materialize.rs | +415/−0 | +0/−0 | 1–415 (whole file) |
| crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs | +22/−0 | +0/−0 | full diff |
| crates/sim/src/scripting/builtins/host_replicated.rs | +2/−0 | +0/−0 | full diff; 30–47 |
| crates/sim/src/scripting/builtins/mod.rs | +1/−0 | +0/−0 | full diff |
| crates/sim/src/scripting/builtins/net_descriptor.rs | +9/−0 | +0/−0 | full diff; 120–175, 700–760 |
| crates/sim/src/scripting/builtins/npc_equipment.rs | +157/−0 | +5/−0 (uncommitted comment) | whole file at baseline and live |
| crates/sim/src/scripting/builtins/npc_equipment/tests.rs | +395/−0 | +0/−0 | 1–395 (whole file) |

Required context read:
- Read in full: `context/lib/index.md`, `development_guide.md`, `testing_guide.md`; the E10 brief `index.md` 1–425, `research.md` 1–265, `plan.md` 1–625, `proof-map.md` 1–168.
- `entity_model.md`: 21–184 (§2 Components and Equipment sets; §3; §4 including Equipment selection) and 321–434 (§7c).
- `scripting.md`: 85–96 (§2 declarations) plus the equipment clauses of §11 and §12 at 750, 755 and 844.
- `networking.md`: 375, 1456, 1487–1491 (NPC carried-equipment record, version gate, randomness posture and behavior-draw exception).
- `resource_management.md`: 496–540 (§7).

Producers and consumers read outside the slice:
- `crates/sim/src/spawner.rs` 80–160 and 330–483, plus its uncommitted diff.
- `crates/scripting-core/src/refresh_plan/equipment.rs` 1–170, plus its uncommitted diff covering 170–292.
- `crates/sim/src/sim/npc_equipment.rs` 1–160.
- `crates/ai/src/brain_programs/equipment.rs` 1–200.
- `crates/sim/src/scripting/builtins/npc_mounts.rs` 1–160.
- `crates/sim/src/sim/defense_parameters.rs` 295–482.
- `crates/entities/src/components/defense_layers.rs` 85–115.
- `crates/entities/src/registry/npc_equipment.rs` 1–225.
- `crates/entities/src/data_descriptors/types/mounts.rs` 30–75.
- `crates/entities/src/data_descriptors/types/entity.rs` 440–490.
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs` 200–240.
- `crates/foundation/src/behavior_draws/equipment.rs` 1–58.
- `crates/sim/src/scripting/map_entity.rs` 20–60.
- `crates/entities/src/registry.rs` 1207–1210 and 1856–1896.
- `crates/level-compiler/src/parse.rs` 346–348, 1300–1345 and 1955–1990.
- `sdk/TrenchBroom/postretro.fgd` 70–95 and 388–402.
- `docs/level_design.md` 800–834.
- `docs/scripting-reference.md` 503–664.

## Reading gaps
None in the scoped paths.
- Context: I did not read `scripting.md` §11 and §12 or `networking.md` beyond the equipment, version-gate and randomness paragraphs listed above. This flow, spawn selection and spawn materialization, does not cross the switching, guard or wire internals, which other slices own.
- `refresh_plan/equipment.rs` 170–292 was read through its uncommitted diff, not as a separate full read.

## What's done well
- The spawn, reload and runtime-equip paths use one rule for hand and carried list: resolved weapons only, `wield` filtered by carried and not built in, then the first non-built-in weapon. Built-in detection uses one per-rig predicate (`MeshDescriptor::is_builtin_weapon`), which the AI snapshot mirrors.
- The draw salt is computed once before attach and shared by the brain seed and the equipment draw. The tests assert seed equality against `BrainComponent` for both placements and spawner copies, and assert the spawn order is independent of interleaved spawns.
- Capacity overrides land before `evaluate` and `fill`. The parameter evaluator skips capacities of worn overrides, so the override is the capacity at the spawn-tick hit. The test covers a raised 0 → 40, an unraised 0 (the hit lands on health) and the f32 ceiling.
- Unknown-key warnings are scoped per key owner, the spawner for its copies. The original key and seed are kept as provenance only, and the drawn set is never stored.

## Self-check
- Every changed line of the eight scoped files was read, either as the whole file or through the full baseline diff.
- Each finding names the two layers that disagree, quotes both, and gives line numbers checked against the live tree, including the 5-line overlay offset in npc_equipment.rs.
- The blank-key path was traced through the compiler, `get_map_kvp`, the spawner's forwarding, `equip_at_spawn`, and the reload provenance.
- Already-resolved findings S01–S04 do not touch these paths. No finding would change a Decision or an Acceptance row.
- Load-time cost of rebuilding `resolved_weapon_names(descriptors)` for every placement (`data_archetype.rs:694`, `:799`) is outside this lens and is not reported as a finding.
- I executed no tests and ran no Cargo commands. No files were written.
