# S26 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. The extraction, spawn selection and layer-capacity code are clean: the moved bodies match the old code apart from the intended equipment edits, and the `placement_draw_salt` doc was correctly updated to the spawner's final-salt behaviour (spawner.rs:387-416). One finding would fail a source gate. `defense_layer_write_gate_tests` still points at the old file for the spawn-time `layers.fill()`, so `layer_value_writes_stay_behind_named_call_sites` should fail. That is static reasoning, since I ran nothing. The remaining findings are comment drift after the move, a load-time allocation pattern, and a likely dead-code warning on a test fixture.

## Code findings

### 🔴 Must fix
**S26-HD-01 — crates/postretro/src/defense_layer_write_gate_tests.rs:24-27 (path outside S26, caused by S26's move of lines 150-168 into materialize.rs)**
- Live text: `("sim/src/scripting/builtins/data_archetype.rs", "attach_descriptor_components"),`.
- `attach_descriptor_components` and its spawn-time `layers.fill();` now live at `crates/sim/src/scripting/builtins/data_archetype/materialize.rs:166`.
- The gate scans every non-test `.rs` file under `crates/*/src` that names a layer type. materialize.rs does (`DefenseLayersComponent`, line 151).
- Sequence: the line `layers.fill();` matches `writes_layer_value`. Its enclosing fn is `attach_descriptor_components`. The lookup `relative.ends_with("sim/src/scripting/builtins/data_archetype.rs")` fails for `.../data_archetype/materialize.rs`, so the line lands in `strays`.
- The final assertion also fires: `named call site (...) no longer writes a layer value; update the gate`.
- Expected: the gate passes. Actual: it should fail on both assertions. `main.rs:23` registers the module, and `defense_layer_write_gate_tests.rs` has no uncommitted change.
- Fix: change the entry's file to `sim/src/scripting/builtins/data_archetype/materialize.rs`.
- The same gate would also flag other new E10 writers outside S26. These need routing to their slices, either by adding named sites on purpose or by documenting why they are exempt:
  - `crates/sim/src/sim/npc_equipment.rs:163`: `layer.value = capacity;`
  - `crates/scripting-core/src/refresh_plan/equipment.rs:240` and `:281`
- The plan records no run of the `postretro` binary tests; only focused filters and `check` runs are recorded.

### 🟡 Should fix
**S26-HD-02 — materialize.rs:287-294 and :302-306; net_descriptor.rs:710-713**
- Live text at materialize.rs:287-288: `/// Materialize the descriptor-owned mesh presentation shared by local spawns and connected-client remote enemies.`
- Local spawns now call `descriptor_mesh_component_with_equipment` (materialize.rs:128-134) with the canonical carried items.
- `descriptor_mesh_component` (:295-300) passes `None`, which means legacy attack-weapon mounts even when the descriptor declares `equipment` (`compose_carried_attachments` None branch, npc_mounts.rs:61-88). Its remaining non-test callers are the client presentation helpers (net_descriptor.rs:757, :790).
- `descriptor_mesh_component_with_equipment` (:302) has no doc at all. The meaning of `None` versus `Some` is the non-obvious contract.
- net_descriptor.rs:710-712 says the client mesh arrives `via the same path attach_descriptor_components uses`. The client gets legacy mounts first. They are replaced when snapshot_apply.rs:218-236 recomposes from the wire identities.
- Fix: reword the doc to say the equipment-less variant serves the client and the descriptor-only fallback. Document the `Option<&NpcEquipmentItems>` contract on `_with_equipment`. Adjust the net_descriptor sentence.

**S26-HD-03 — crates/sim/src/scripting/builtins/data_archetype.rs:694** (`&super::npc_equipment::resolved_weapon_names(descriptors)`)
- It sits inside `for entity in entities` in `apply_data_archetype_dispatch`. It rebuilds a `BTreeSet<String>` of every weapon name per placed entity, which is O(placements × descriptors) String clones at level load.
- The set is only read in `equip_at_spawn` after its early returns (npc_equipment.rs:38-43: no `behavior`, or `movement` present). Props, lights, pickups, player starts (data_archetype.rs:799), net-slot pawns (net_descriptor.rs:91), local wieldables (net_descriptor.rs:380) and loadout weapons (wieldable_inventory.rs:191, outside scope) all build it for nothing.
- The spawner already caches it as an `Arc` (spawner.rs:108, 125).
- Fix: hoist above the loop, or pass `descriptors` and build it lazily after the early returns. This is a load-time cost, not per-frame (dev guide §1.4, build and load time is a budget).

**S26-HD-04 — crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs:239-251**
- Live text: `pub(crate) fn materialize_equipment_fixture(`. The module is `#[cfg(any(test, feature = "test-support"))] pub mod` (mod.rs:31-32). Every other fixture in the file is `pub`.
- Its only callers are `sim/src/sim/npc_equipment/{tests,impact_mount_tests}.rs`, which are `cfg(test)`.
- netcode and sim dev-depend on sim with `test-support`. In a non-test lib build with that feature the function is unused, so I expect a `dead_code` warning (an error under `clippy --all-targets -- -D warnings` with unified features).
- Fix: add `#[cfg(test)]` to the fn, or make it `pub`.
- This is medium confidence from static reading. Please confirm with `cargo clippy -p postretro-netcode --all-targets`.

### 🟢 Nits
**S26-HD-05 — materialize.rs:249-251**
- Live text: `// runs AFTER `descriptor_mesh_component` has attached the mesh.`
- The mesh is attached at :128 via `descriptor_mesh_component_with_equipment`. The old comment became stale when the call changed.
- Fix: write "after the mesh block above".

**S26-HD-06 — stale pointers after the extraction**
- crates/entities/src/components/agent.rs:405-406: `data-archetype attach call (scripting/builtins/data_archetype.rs)`. The `attach_agent` call is at materialize.rs:233.
- crates/entities/src/components/animation/mod.rs:102 and :242: `(data_archetype.rs)` for speedScale threading and `MeshAnimation::new`. Both happen at materialize.rs:325-332.
- Fix: name `data_archetype/materialize.rs`.
- crates/postretro/src/scripting/frame_systems/light_bridge.rs:568 and netcode/src/remote_materialize.rs:21 are still correct (`descriptor_light_component` and `descriptor_body_frame` stayed).

**S26-HD-07 — missing "why" in new non-obvious code**
- npc_equipment.rs:41: `if descriptor.movement.is_some() {` returns early with no reason. It reads as "player pawns carry no NPC equipment".
- npc_equipment.rs:73-79: the `wield` fall-through and built-in exclusion has no note on the rule (brief, One wielded weapon).
- npc_equipment.rs:109: `let _ = registry.install_npc_equipment(...)`. The sibling comment at materialize.rs:87 says "only fails on a stale id".
- materialize.rs:72-80: `equip_at_spawn` must run before the mesh (:128-134) and layer blocks (:156-162), which read `registry.npc_equipment(id)`. This ordering is not stated.
- materialize.rs:156-162: the override loop has no note on why it runs before `source.evaluate` and `fill`, or why it is literal-only. The comment above it (:147-149, "at the capacity their parameters evaluate to now") does not mention overrides.
- materialize.rs:34-41: `DescriptorSpawnInputs` fields `draw_salt` (None means placement-derived), `spawner` and `known_weapons` are undocumented.

**S26-HD-08 — one-way coupling comments**
- refresh_plan/equipment.rs:286-291 points at `layer_capacity` in npc_equipment.rs, but `layer_capacity` (npc_equipment.rs:155-159) does not name the mirror.
- The overlay doc on `equip_at_spawn` names `plan_equipment` but not the third copy of the no-equipment hand rule, which is `compose_carried_attachments`' legacy branch (npc_mounts.rs:71-85, `wielded_weapon = first non-builtin`).
- Fix: add a reciprocal pointer in both places.

**S26-HD-09 — crates/sim/src/scripting/builtins/npc_equipment/tests.rs**
- The helper `guard()` (:19) is brain-guard vocabulary in this repo, but it builds an archetype. The locals `let mut guard = guard(` (:168) and `let descriptors = descriptors(...)` (:101, :206, :243, :283) shadow functions. Suggest `grunt_with_equipment`.
- Exact f32 equality, against testing_guide §3 (Floating-point comparison): :124-127, :138-145, :359, :371-377. The values are exact by construction, so low risk.
- :21 `descriptor.health=Some(` is unformatted. rustfmt skips it because of the long `json!`.
- No file header, unlike the sibling `npc_mounts_tests.rs` and `priority_tests.rs`.

**S26-HD-10 — data_archetype.rs:21-47**
- Twelve single-item `#[cfg(test)] use` lines gate the parent's imports for tests only. The test module could import what it needs.
- materialize.rs:72, 159 and 341 use inline `super::super::…` paths beside the `use super::super::host_replicated::…` at :27.
- materialize.rs:206-211 recomputes `descriptor.canonical_name.as_deref().unwrap_or(&entity.classname)` although `identity` (:68-71) holds it.

## Comment drift
- 🟡 materialize.rs:287-288 and net_descriptor.rs:710-712 (see S26-HD-02).
- 🟢 materialize.rs:251; agent.rs:406; animation/mod.rs:102 and :242 (S26-HD-05, S26-HD-06).
- 🟢 One-way coupling comments (S26-HD-08).
- Checked and accurate:
  - materialize.rs:275-279 (`placement_draw_salt` doc) matches spawner.rs:387-416.
  - The `[Equipment]` log tag is consistent across E10 files.
  - The file headers of materialize.rs and npc_equipment.rs name the right docs.
  - No orphan TODO/FIXME in the scoped files.
  - All eight `npc_equipment/tests.rs#L…` anchors in proof-map.md and plan.md match the live line numbers.
  - The overlay doc on `equip_at_spawn` (now npc_equipment.rs:24-28) matches `plan_equipment`.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| data_archetype.rs | +47/−349 | +0/−0 | Full baseline diff. Live lines 1-130, 380-900, 920-1030, 3560-3629. |
| data_archetype/materialize.rs | +415/−0 | +0/−0 | 1-415, complete. |
| data_archetype_test_fixtures.rs | +22/−0 | +0/−0 | 1-30, plus the diff. |
| host_replicated.rs | +2/−0 | +0/−0 | Diff only. |
| mod.rs | +1/−0 | +0/−0 | 1-60, plus the diff. |
| net_descriptor.rs | +9/−0 | +0/−0 | 1-150, 330-420, 690-830, plus the diff. |
| npc_equipment.rs | +157/−0 | +5/−0 (uncommitted doc) | 1-162, complete. |
| npc_equipment/tests.rs | +395/−0 | +0/−0 | 1-395, complete. |

- Required context read in full: context/lib/index.md, development_guide.md, testing_guide.md, context_style_guide.md; E10 index.md, research.md, plan.md (1-625) and proof-map.md (1-168).
- Routed lib sections read:
  - entity_model.md §2 (21-118), §4 (159-186), §7c Equipment and switching and Clip-timed attacks (421-436).
  - scripting.md lines 89, 91, 750, 754-755, 844.
  - resource_management.md §7 Sockets paragraph.
  - Matched networking.md lines only (375, 1456, 1491).
- Producers and consumers read outside scope:
  - npc_mounts.rs 1-150
  - spawner.rs 85-144, 340-509
  - sim/npc_equipment.rs 1-185
  - scripting-core refresh_plan/equipment.rs 1-135, 236-291
  - netcode snapshot_apply.rs 195-260
  - defense_layer_write_gate_tests.rs 1-176
  - wieldable_inventory.rs 165-215
  - the `compose_attachments` and `descriptor_mesh_component` caller greps

## Reading gaps
- data_archetype.rs 130-380, 900-920 and 1030-3560: tests and helpers. The baseline diff shows only `equipment: None` and `holstered: None` additions there, and it was fully reviewed.
- net_descriptor.rs 150-330, 420-690 and 830-3452: unchanged production and tests. The +9-line diff was fully reviewed.
- host_replicated.rs and mod.rs beyond line 60: diff only, which is trivial.
- scripting.md, networking.md and entity_model.md: read only at the routed sections above, not end to end. The S26 flow does not cross the wire or §11/§12 reaction semantics.
- resource_management.md: only the §7 Sockets paragraph.
- plan.md was read in full.

## What's done well
- The materialize.rs extraction is faithful. The old `placement_draw_salt` doc was rewritten for the final-salt-before-attach behaviour, and `keep_corpse_on_spawn` kept its visibility.
- The equipment key warning is deduplicated per owner (the spawner for copies) through a registry-held warn mark that resets at level unload, so spawner copies do not spam.
- `resolved_weapon_names` documents its first-descriptor-lookup subtlety, and `layer_capacity` explains the f64-to-f32 clamp.
- The tests drive the real spawn path, a reversed spawn-order replay, and a 1000-sample distribution with ±5% bounds.

## Out-of-scope observations (not S26 findings)
- docs/changelog.md has no `## Unreleased` line for equipment sets, `defineEquipment`/`defineGear`, the `equipment` FGD key or the new `mesh.mounts` fields. This is checklist item 1 and no S26 path owns it.
- context/lib still says "Decided, not yet built" for the contracts that these headers cite:
  - entity_model.md §2 lines 71, 114; §4 line 175; §7c line 426
  - scripting.md lines 91, 750, 755, 844
  - networking.md lines 375, 1456, 1491
  - resource_management.md §7
  - index.md line 104
- The plan says docs are amended at landing, so this is only a heads-up.
- plan.md's AC table line anchors for non-S26 tests disagree with proof-map.md, and proof-map is the live one. Example: A015 queue_resource_tests `#L195` and `#L233` in plan.md versus `#L294` and `#L332` in proof-map; A017 `#L321` versus `#L448`; A032 `#L430` versus `#L557`. For S26's own tests both files agree.
- `compose_attachments` (npc_mounts.rs:46) now has only test callers. That is S27's scope.

## Self-check
- Every finding quotes live text read from disk this session. Line numbers for npc_equipment.rs are post-overlay (+5).
- HD-01 is static reasoning from reading the gate's code and the live paths, not an executed result. HD-04 is a lint inference. I did not execute tests, Cargo or clippy, and claim no runtime evidence.
- I read no hunk of the S26 baseline diff from memory.
