# S18 — Verifier
Reviewer: independent verifier lens (opus); HEAD da085b01a (efc8661 when the review ended); target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (overlay empty, +0/−0 on every scoped path).

## Verdict
approve_after_fixes. The executable twin parity for named bundles, group commands and guard payloads is proven at the full-descriptor level. The holstered-only versus built-in-muzzle matrix covers all 8 masks with identical messages in both runtimes, and its accept/reject rule matches the brief: a muzzle socket with attachments or holstered entries is rejected, and `is_builtin_weapon` equals the muzzle bit. The dispatch surface is correct: `equipNpc`/`wieldNpc` are client-guarded alongside `addSlot`, listed as consequential in scripting-core in the same way as the sim partition, and host-only through group dispatch. One contract gap remains. The SDK rejects a string Wield action only inside `defineEntity`, while the native Wield reader accepts canonical strings, so bare `defineMod` entities can still name a weapon by string. Either fix this or have the owner confirm that strings are intended on that path.

## Code findings
### 🟡 Should fix
S18-CV-01 — crates/scripting-core/src/data_descriptors/behavior_lowering/mod.rs:275–292. The comment reads "Canonical strings also serve the normalized native descriptor seam." The two layers that disagree are the SDK reference validation (sdk/lib/data_script/entity_references.ts:163–173, `weaponName`, and the Luau twin at entity_references.luau:~180, both rejecting a string inside `defineEntity`) and the native action reader (resolve_action accepts either a `{wield: "<name>"}` string or a lowered object).
- Sequence: scripting.md §2 (L85, "for `defineEntity` and bare `defineMod` entities alike") supports bare entity tables. `defineMod` (data_script.ts:408–431; data_script.luau:723–761) never runs validateWieldReferences or lowerMountReferences on entities. A bare mod entity with `behavior … action: { wield: "rifle" }` therefore reaches resolve_action and loads. tests/equipment.rs:340 already pins this: `{wield: "rifle"}` loads in both VMs.
- Expected: A098 ("the `wield` action … reject a string, in both runtimes") and the Decision "Weapons are referenced by identity". Equipment set weapons already reject strings natively (equipment_lowering.rs:23–28 → attack_mode_lowering.rs:254–285 `weapon_entity`, which requires an object with components.weapon and a canonicalName).
- Actual: Wield actions accept strings natively, so the two native readers for the same weapon identity disagree.
- Root cause: the TS validateWieldReferences lowers the descriptor to a string before the native read (entity_references.ts:163–173), while the Luau version only validates. The native seam therefore has to accept strings to keep TS working.
- Fix: make the TS pass validate-only, as the Luau one is. Have resolve_action require an object through `weapon_entity`. Flip tests/equipment.rs:340 to a rejection in both runtimes. If strings on bare entities are intended, raise it as an owner decision against A098. Also, the test name equipment_sdk.rs:149 `rejects_bare_strings_and_wrong_kinds` only proves the defineEntity path.

### 🟢 Nits
S18-CV-02 — crates/entities/src/data_descriptors/types/mounts.rs:131 "must be a non-empty weapon name", :138 "repeats weapon `{}`; each weapon takes one entry", :179 "for weapon `{}` is empty"; js/mesh_mounts.rs:104 and lua/mesh_mounts.rs:127 "`item` must be a weapon name; `defineEntity` lowers a weapon descriptor".
- These mount maps also carry gear items. A repeated `visor` gear entry reports "repeats weapon `visor`".
- Expected: wording that names an item. Actual: wording that names a weapon.
- Fix: say "item" in all five messages and update the pins in mounts.rs tests.

S18-CV-03 — crates/scripting-core/src/data_descriptors/tests/equipment_sdk.rs:284. The Luau half asserts only `lua_entity(lua).unwrap().mesh == descriptor.mesh`, so the shared/defined graph twin does not compare the lowered wield action or the `at` handling against JS. At :287 the JS rejection assertion `contains("at")` would match almost any message.
- Fix: compare the full lowered descriptors across the twins, and pin the exact `at` error text.

## Comment drift
- 🟢 crates/sim/src/scripting/primitives/mesh_types.rs:43, generated into d.ts:77 and d.luau:76. The doc reads "NPCs draw the wielded hand, carried holsters, then worn gear (gear wins)". The runtime composes base → holstered → wielded → gear (sim npc_mounts.rs:89–123, compose_carried_attachments), and the sibling doc at d.ts:63 says "holstered carried weapons, the wielded hand, then worn gear". Reorder the doc to match the runtime.
- 🟢 crates/entities/src/data_descriptors/types/mounts.rs:208–210 and entity.rs:443–444 say attack weapons "mount together" and share sockets. After the one-wieldable rule (entity.rs:453–475), at most one attack weapon carries attachments, so `validate_shared_attack_sockets` can never reject. Update the doc, or remove the check.
- 🟢 d.luau NpcGroup `equip`/`wield` (template sdk_lib.luau:1157–1158) and `carries`/`wields` (sdk_lib.luau:2483–2484) have no per-member doc comments. The d.ts template has them: sdk_lib.d.ts:765–768 "Queue a declared set for the next authoritative tick." / "Queue an explicit carried-weapon switch."; sdk_lib.d.ts:1701–1704 "Current carried identity, wielded or holstered." / "Fully raised hand identity, or a carried built-in." Mirror these into the Luau template.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/data_descriptors/tests/equipment_sdk.rs | +312/−0 | +0/−0 | 1–312 |
| crates/scripting-core/src/data_descriptors/tests/mod.rs | +2/−0 | +0/−0 | diff hunks |
| crates/scripting-core/src/data_descriptors/tests/mounts.rs | +208/−46 | +0/−0 | 1–746 |
| group_resolution.rs | +1 | +0/−0 | diff hunk |
| ir/attack_mode_inputs_tests.rs | +1 | +0/−0 | diff hunk |
| ir/layer_validation.rs | +1 | +0/−0 | diff hunk |
| ir/pair_scope_tests.rs | +1 | +0/−0 | diff hunk |
| life_state_remap/tests.rs | +1 | +0/−0 | diff hunk |
| reaction_dispatch/tests.rs | +2 | +0/−0 | diff hunks |
| staged_manifest/weapon_mount_manifest_tests.rs | +1 | +0/−0 | diff hunk |
| reaction_dispatch/mod.rs | +2/−0 | +0/−0 | 1–430 |
| reaction_dispatch/primitive_dispatch.rs | +5/−1 | +0/−0 | 1–237 |

Required context, read in full: context/lib/index.md, development_guide.md, testing_guide.md; E10 index.md, research.md, plan.md, proof-map.md; scripting.md §2 (33–136), §11 (690–764), §12 (765–935); entity_model.md §2 (21–118), §4 (159–184), §7c (321–436); resource_management.md §7 (496–601).

Producers and consumers read outside scope:
- SDK sources: sdk/lib/data_script/equipment.ts 1–71, equipment.luau 1–111; commands.ts 1–80 and 180–260, commands.luau 1–175; entity_references.ts 1–193, entity_references.luau 1–195; brain.luau 180–208; data_script.ts 370–440; data_script.luau 690–769 and 990–1039.
- SDK types: sdk/types/postretro.d.ts 55–84, 318–326, 2878–2892, 3605–3633, 863; postretro.d.luau 62–77, 318–325, 3266–3290, 4318–4336, 862.
- Entities crate: crates/entities data_descriptors/types/mounts.rs 1–246, types/entity.rs 430–499.
- Scripting-core readers and lowering: js/mesh_mounts.rs 1–148, lua/mesh_mounts.rs 1–165, js/equipment.rs 1–120, lua/equipment.rs 1–98, equipment_lowering.rs 1–208, js/entity.rs 40–222, lua/entity.rs 120–209, lua/behavior.rs 1–120, behavior_lowering/mod.rs 255–300, attack_mode_lowering.rs 254–285, tests/equipment.rs 330–389.
- Scripting-core dispatch: reaction_dispatch/group_dispatch.rs 1–77, sequence_dispatch.rs 1–214.
- Sim: scripting/reactions/npc_equipment.rs 1–63; trigger_bindings/partition.rs 1–300, command_binding.rs 380–497, npc_commands.rs (bind_npc_equipment); group_command_tests.rs 985–1090; npc_mounts.rs 63–123; validate/group_target.rs 240–293.
- Other: postretro startup/reaction_validation.rs 60–109.

## Reading gaps
- networking.md: only lines 375, 1456 and 1491, via grep. This surface does not cross the wire.
- scripting.md §1 and §3–§10 were not read.
- The `MeshDescriptor::build` caller was not read.
- sdk_lib.d.ts and sdk_lib.luau templates, mesh_types.rs, the brain.ts carries/wields region (only 280–285 read) and machine_local.rs keeps: seen only through grep.
- d.ts/d.luau: only the cited ranges were read.
- HEAD moved from da085b01a to efc8661 during the review. I did not check what changed after the pinned target.

## What's done well
- The twin equipment builders match: key checks, handle shapes, and keeping unknown gear keys.
- The raw_json readers reject functions, NaN, Infinity, symbols, coroutines and userdata with a path that names the field.
- The 8-mask mount matrix gives identical messages in both runtimes. Holstered-only maps and built-in muzzle classification match the brief exactly.
- The one-wieldable rule's error names both the archetype and the weapons.
- The consequential-primitive list matches the sim partition.
- The client guard covers raw-tag equip/wield (proven by group_command_tests.rs:1047). Group dispatch is host-only, and client landings drop equip/wield.
- Mount-copy tests keep unknown keys.

## Self-check
I ran no tests, builds or Cargo commands. Every finding cites live source text with the two layers that disagree. No resolved finding is re-reported. No owner invariant is weakened by any proposed fix. S18-CV-01 is marked as a possible owner decision, because it may reopen A098.
