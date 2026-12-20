# S26 — Tracer

Reviewer: independent tracer lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve_after_fixes.** I traced this path end to end:

1. Map placement or spawner copy.
2. `spawn_descriptor_instance` / `spawn_resolved_spawners`.
3. `attach_descriptor_components`.
4. `equip_at_spawn`: key, else weighted draw from the behavior seed.
5. Canonical storage and the declared flag.
6. Mesh composition over the carried items.
7. Defense layers: override, then evaluate, then fill.
8. Brain seeding with the same salt.

The order is sound. Equipment is installed before anything reads it: mesh, layers, brain. The equipment seed and the brain seed come from one `draw_salt`, and a spawner passes its final spawned salt before attach. The spawn count is peeked and claimed only when a Brain exists, which matches baseline semantics. Overridden capacities survive `evaluate` at spawn, at tick start and in capacity-only evaluation (`defense_parameters.rs:393-402, 467-473`). Layers fill at the override before any hit. A key selects a weight-0 set. An unknown key warns once per owner per level and then draws. An unresolved weapon is left out of the set. A built-in or unresolved `wield` falls through to the first carried non-built-in weapon, in set order. The reload re-derivation (`refresh_plan/equipment.rs:50-120`) mirrors spawn rule for rule.

One concrete input-normalization defect remains (S26-CT-01), plus a test that can't fail where its name says it checks and one comment drift.

## Code findings
### 🟡 Should fix
**S26-CT-01** — `crates/sim/src/scripting/builtins/npc_equipment.rs:50`. Live code: `let key = entity.key_values.get("equipment").cloned();`. Spawner copies inherit the raw value through `spawner.rs:394` (`registry.get_map_kvp(spawner_id, "equipment")`) and `spawner.rs:421-422`.

Sequence:
1. The shipped FGD declares `equipment(string) : "Equipment set (blank = weighted draw)" : ""` (`sdk/TrenchBroom/postretro.fgd:83`). The spawner key says `"(blank = draw per NPC)"` (`:397`).
2. A mapper sets the key, then clears its value. TrenchBroom keeps `"equipment" ""`.
3. The compiler keeps empty values. `collect_entity_properties` copies every pair (`crates/level-compiler/src/parse.rs:336-344`). `is_runtime_map_entity_key` drops only reserved and editor keys (`:346-348`).
4. At spawn, `key = Some("")`. On an archetype with sets, `entries.iter().find(|e| e.set.name == "")` misses. `warn_key(.., declared=true)` then logs ``equipment key `` is unknown on archetype `grunt`; drawing a declared set``, once per placement, or once per spawner.
5. On an archetype without sets it logs "names a set on archetype … without equipment".
6. A key with stray whitespace, such as `"rifleKit "`, misses the same way. It warns and draws instead of selecting `rifleKit`.

Expected: blank behaves as absent (FGD text; `docs/level_design.md:811-816` "Unset → draws"), with no warning. Codebase precedent trims and treats blank as default (`attack_pool.rs:15-45` `trimmed(...)`, "an empty `budget_profile` means `default`"; `keep_corpse_on_spawn` uses `raw.trim()`).

Actual: a spurious "unknown key" warning on every blank-keyed entity. A padded key silently changes the selection, from a keyed set to a draw.

Proposed fix: normalize once at `npc_equipment.rs:50`: `.map(|v| v.trim()).filter(|v| !v.is_empty()).map(str::to_owned)`. Spawner keys reach this line through the synthetic `MapEntity`, and the normalized value is what `NpcEquipmentSpawn.key` stores, so `plan_equipment`'s reload re-derivation (`refresh_plan/equipment.rs:51-58, 102`) inherits it with no second edit. Add a placement test for blank and padded keys. This aligns code with the shipped FGD wording and does not change a Decision or Acceptance row.

### 🟢 Nits
**S26-CT-02** — `crates/sim/src/scripting/builtins/npc_equipment/tests.rs:281-308`, `npc_equipment_spawner_bad_key_warns_once_per_owner_and_resets_next_level`. Each loop iteration calls `spawner(&mut registry, ...)` after `clear_for_level_unload()`. `clear_for_level_unload` despawns every live entity and keeps the bumped generations (`crates/entities/src/registry.rs:1856-1888`). So the second spawner has a new generational `EntityId`, and the `warned_keys` tuple `(subject, archetype, key, declared)` differs anyway.

Expected: the "resets next level" half fails if `NpcEquipmentTable::clear_level` stops clearing `warned_keys` (`crates/entities/src/registry/npc_equipment.rs:87`). Actual: the test still passes with that line removed. The once-per-owner half is genuine; it fires twice per spawner.

Proposed fix: after `clear_for_level_unload`, assert `registry.mark_npc_equipment_key_warning(old_spawner_id, "grunt", "missingKit", true)` returns `true`. Or rename the test so it doesn't claim the reset.

## Comment drift
🟢 **S26-CD-01** — `crates/sim/src/scripting/builtins/data_archetype/materialize.rs:287-300`. The doc "Materialize the descriptor-owned mesh presentation shared by local spawns and connected-client remote enemies…" sits on `descriptor_mesh_component`, the `None` wrapper. Local spawns now call `descriptor_mesh_component_with_equipment` (`:128`) with canonical items, and the `_with_equipment` function (`:302`) has no doc.

With `None`, `compose_carried_attachments` composes the old every-attack-weapon mounts (`npc_mounts.rs:61-88`), even for a descriptor that declares `equipment`. A new local NPC caller following this doc would mount the wrong items. Proposed fix: move the doc to `_with_equipment`, and state that `None` means absent instance metadata (old mounts), for client materialize and non-NPC callers only.

The uncommitted overlay at `npc_equipment.rs:24-28` matches the code. That includes "Spawn installs empty items when a declared list draws nothing; reload leaves the items alone" (`:106-108` vs `refresh_plan/equipment.rs:63-65`). No other drift.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/sim/src/scripting/builtins/data_archetype.rs` | +47/−349 | 0/0 | 1-80, 560-820. All diff hunks, including the removed import, extraction and test-literal hunks. Baseline `cfbcaad14` 455-830 (the moved block), compared against `materialize.rs`. |
| `crates/sim/src/scripting/builtins/data_archetype/materialize.rs` | +415/0 | 0/0 | 1-416 (whole file) |
| `crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs` | +22/0 | 0/0 | All diff hunks (99-117, 235-257) |
| `crates/sim/src/scripting/builtins/host_replicated.rs` | +2/0 | 0/0 | Diff hunks 151-155, 204-209 |
| `crates/sim/src/scripting/builtins/mod.rs` | +1/0 | 0/0 | Diff hunk 17-23 |
| `crates/sim/src/scripting/builtins/net_descriptor.rs` | +9/0 | 0/0 | All diff hunks; 700-830 (client mesh materialize consumers) |
| `crates/sim/src/scripting/builtins/npc_equipment.rs` | +157/0 | **+5/0 uncommitted** (doc at 24-28) | 1-163 (whole live file, including overlay) |
| `crates/sim/src/scripting/builtins/npc_equipment/tests.rs` | +395/0 | 0/0 | 1-396 (whole file) |

**Required context read in full:** `context/lib/index.md`, `development_guide.md`, `testing_guide.md`; the E10 `index.md` (1-425), `research.md` (1-265), `plan.md` (1-626) and `proof-map.md` (1-169).

**Routed sections read:**
- `entity_model.md` 1-185 (§1, §2 including Weapon vocabulary, Weapon mounts, Equipment sets, Defense layers; §3; §4 including Equipment selection) and 321-436 (§7c including Equipment and switching).
- `scripting.md` §2 (33-136), §11 744-762 (brain scope, equipment facts, defense layers, set-capacity exception), §12 805-874 (entity addressing, equipment steps, spawned NPCs).
- `networking.md` 370-378 (metadata gates, NPC carried equipment) and 1480-1495 (randomness, set draw).
- `resource_management.md` 505-540 (§7 Sockets).

**Producers and consumers read outside scope:**
- `crates/sim/src/spawner.rs` 40-239, 330-483, plus its uncommitted overlay diff (S24's fix).
- `crates/sim/src/scripting/builtins/npc_mounts.rs` 1-140, 173-300.
- `crates/scripting-core/src/refresh_plan/equipment.rs` 1-293.
- `crates/entities/src/registry/npc_equipment.rs` 1-205.
- `crates/sim/src/sim/defense_parameters.rs` 295-482.
- `crates/entities/src/components/defense_layers.rs` 85-160.
- `crates/foundation/src/behavior_draws/equipment.rs` 1-60.
- `crates/entities/src/components/brain.rs` 684-700.
- `crates/entities/src/data_descriptors/types/entity.rs` 440-489.
- `crates/netcode/src/snapshot_apply.rs` 190-259, 355-404.
- `crates/postretro/src/startup/lifecycle_world_cpu.rs` 430-489.
- `crates/sim/src/scripting/builtins/wieldable_inventory.rs` 170-200.
- `crates/sim/src/scripting/builtins/attack_pool.rs` 15-45.
- `crates/level-compiler/src/parse.rs` 330-365; `crates/level-compiler/src/format/quake_map.rs` 100-116.
- `crates/entities/src/registry.rs` 1207-1210, 1856-1899.
- `crates/sim/src/scripting/map_entity.rs` 34-39.
- `sdk/TrenchBroom/postretro.fgd` 75-90, 390-402.
- `docs/level_design.md` 803-832.
- Caller sweeps for `attach_descriptor_components`, `spawn_descriptor_instance`, `descriptor_mesh_component*`, `apply_data_archetype_dispatch`, `DefenseLayersComponent::from_descriptor`.

## Reading gaps
- `resource_management.md` 505-540: each line was cut at 900 characters during the read. The tail of the Sockets, Clip events and Weapon mounts paragraphs was not seen.
- `networking.md` §Snapshot apply ordering and §Version gates: not read. This flow writes nothing to the wire. `net_descriptor.rs` changes only pass `known_weapons`.
- `scripting.md` §11 690-743 and §12 765-804, 875-935: not read. These sections cover IR adopters and dispatch outside the spawn flow.
- `data_archetype.rs` unchanged regions (81-559, 821-3629) and `data_archetype_test_fixtures.rs` unchanged regions: not read beyond the diff hunks.
- Open question for the verifier lens: I found no test for the *placement* unknown-key warning (naming `diagnostic_origin`, archetype and name, then drawing). The A061/A062 mappings cover the spawner and reload paths only.

## What's done well
- One salt (`materialize.rs:67`) feeds both `equip_at_spawn` and `brain.seed_identity`, so equipment and behavior draws cannot diverge. The spawner supplies its final `Spawned{spawner,count}` salt before attach and claims the count only after a Brain lands, preserving the old reseed semantics without a second reseed.
- Override capacities apply after `from_descriptor`'s range clamp and before `evaluate` and `fill`. Every expression-evaluation path skips an overridden capacity, so the spawn-tick first hit drains the override.
- Spawn and reload re-derivation match rule for rule (`npc_equipment.rs:55-108` vs `refresh_plan/equipment.rs:50-120`), and the warn-once scope is keyed to the authored key owner on both sides.
- The extraction into `materialize.rs` preserves the moved body. The only differences are the equipment insertions, the salt plumbing and the visibility of `keep_corpse_on_spawn`.

## Self-check
Every finding cites live file:line and quoted text, with a concrete input sequence and expected-vs-actual behavior. I checked S26-CT-01's reachability against compiler source: empty values survive `parse.rs:336-348`, and the FGD's blank-means-draw wording is at `:83` and `:397`. I checked S26-CT-02 against `clear_for_level_unload`'s generation handling. I did not re-report any already-resolved finding. I edited no files, ran no Cargo or build, and executed no tests, so there is no runtime evidence. The live tree's uncommitted overlay on `npc_equipment.rs` is disclosed and reviewed.
