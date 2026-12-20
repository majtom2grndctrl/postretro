# S16 — Tracer

Reviewer: independent tracer lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (no overlay on these paths; `git diff 26a1227f8 HEAD` on the scoped trees is empty).

## Verdict
**request_changes.** The SDK identity flow is consistent from start to finish in the runtime path. That covers compiler binding names, the TS and Luau `defineGear`/`defineEquipment` builders, the twin entity-reference lowering, the `npcs().equip/wield` and `carries/wields` builders, the native lowering (`equipment_lowering.rs`, `behavior_lowering/mod.rs::resolve_action`, the JS raw adapter) and the generated declarations. One consumer of the same Luau SDK sources was missed: the build-side Luau prelude used by `scripts-build --light-table` (`light_membership.rs`). Its hand-mirrored part list still omits the two new part chunks, which `data_script.luau` now dereferences when it loads. Every map whose worldspawn `data_script` is `.luau` therefore fails to compile in `prl-build`. Two 🟢 edge issues and some comment drift remain.

## Code findings

### 🔴 Must fix

**S16-CT-01 — `crates/script-compiler/src/light_membership.rs:111-152` (plus `:626-634`, `:727-769`) against `sdk/lib/data_script.luau:698`**

Live text (data_script.luau:698): `local lowerLoadoutReferences = dataScriptParts.entityReferences.lowerLoadoutReferences`

Live text (light_membership.rs:111-152): `const DATA_SCRIPT_PART_LUAU` lists only `impactEvents`, `attackBudget`, `attacks`, `playerEvents`, `npcEvents`, `commands`, `reactions`, `triggerEvents`.

Runtime list (`luau_prelude.rs:102-112`): `equipment` and `entityReferences` come first.

Sequence:
1. `prl-build` compiles a map whose worldspawn has `"data_script" "../scripts/trap-wave.luau"`. It spawns `scripts-build --in … --light-table … --manifest-out …` (`crates/level-compiler/src/main.rs:1236-1247`).
2. `emit_light_membership_manifest` calls `evaluate_luau`, then `install_lua_prelude` (`light_membership.rs:335-355`).
3. `install_lua_prelude` (`:815-820`) publishes only the eight old parts into `__postretroDataScriptParts`, then evaluates `data_script.luau`.
4. At `data_script.luau:698`, `dataScriptParts.entityReferences` is nil, so Luau raises "attempt to index nil with 'lowerLoadoutReferences'".
5. `install_lua_prelude` returns Err, which becomes "failed to assemble Luau SDK prelude". `scripts-build` exits non-zero and `prl-build` bails (`main.rs:1255-1272`).

**Expected:** the build-side prelude evaluates the same SDK chunks in the same order as `evaluate_data_script_sdk`, and the light pass derives membership. The Path promises "mirrored in `script-compiler`'s `light_membership.rs`" (scripting.md §7, line 370).

**Actual:** prelude assembly fails for every Luau data script. That includes `content/dev/maps/trap-wave-luau.map`, `teleporters-luau.map`, `seam-pair-a.map`, `ghost-links-luau.map` and `coop-activation-test-luau.map`.

Further problems in the same mirror:
- If only `entityReferences` were added, the ipairs merge at `data_script.luau:1077-1087` would hit the nil `dataScriptParts.equipment` at position 4 and stop. That would silently drop the playerEvents, npcEvents, commands, reactions and triggerEvents builders (`npcs`, `defineReaction`, `wait`, `fire`, …).
- `commands.luau:14` captures a nil `equipment`, so `npcs():equip/wield` (`:160-161`) would throw.
- `BRAIN_LUAU_FIELDS` (`:626-634`) lacks `carries` and `wields`.
- The mirrored `DATA_SCRIPT_FIELDS` (`:727-769`) lacks `defineGear` and `defineEquipment`.

Existing tests would fail, but the plan never ran them: SC1 filtered `npc_equipment_sdk`, and Task 12 readiness ran only `check --tests`. Affected tests:
- `empty_luau_reaction_array_is_valid` (`:2567`)
- `luau_and_typescript_derive_identical_membership` (`:3945`)
- the drift guard `luau_build_prelude_exports_match_runtime_prelude` (`:3709`), which `.expect("prelude")`s and compares `require("postretro")` keys with `POSTRETRO_ROOT_MODULE_EXPORTS`

**Fix:**
- Add `("equipment", …equipment.luau)` and `("entityReferences", …entity_references.luau)` at the head of `DATA_SCRIPT_PART_LUAU`, in runtime order.
- Add `carries` and `wields` to the build-side `BRAIN_LUAU_FIELDS`.
- Add `defineGear` and `defineEquipment` to the build-side `DATA_SCRIPT_FIELDS`, at the runtime positions.
- Preferably, make the drift guard also derive the part keys and order from `luau_prelude.rs`'s `DATA_SCRIPT_PART_SOURCES`.
- Verify with `cargo test -p postretro-script-compiler`, then rebake one Luau dev map, for example `trap-wave-luau.map`.

### 🟢 Nits

**S16-CT-02 — `crates/script-compiler/src/binding_name_sugar.rs:35`**

Live text: `"defineDefenseLayer" | "defineAttackToken" | "defineGear" | "defineEquipment" => { call.args.is_empty() || (call.args.len() == 1 && first_arg_is_object_literal(&call.args)) }`

Sequence: `const visor = defineGear({ model: "v.gltf" })` in a `.js` file, or under `@ts-expect-error`, is rewritten to `defineGear("visor", {…})`. Then `equipment.ts:48` throws "defineGear needs a nonempty name: use a direct binding or defineGear(name)", although the author did use a direct binding.

Expected: gear takes no options (type test `e10-equipment.ts:41-42`), so the object form should not be treated as sugar. The explicit-form error would then be the accurate one.

Fix: give `defineGear` its own arm, `call.args.is_empty()`.

**S16-CT-03 — `sdk/TrenchBroom/postretro.fgd:83`, `:397`**

Live text: `equipment(string) : "Equipment set (blank = weighted draw)" : ""`

Sequence: a placement or spawner carries `"equipment" ""`, for example after the editor writes defaults or a value is cleared. The consumer is `npc_equipment.rs:45-55`: `key = Some("")` matches no set, so `warn_key(...)` runs and then it draws. A spawner copies `""` into each copy (`spawner.rs:382,409-410`). On an archetype without `equipment`, the "key on archetype without equipment" warning fires (`:86-88`).

Expected: per the label, blank behaves like no key (entity_model §4: "With no key, each instance draws"), without an unknown-set warning naming `""`.

Fix: treat an empty or whitespace value as absent at both reads. Alternatively, drop the `: ""` default, as `always_active` does at `:94`. I have not verified whether TrenchBroom writes the default; see Open questions.

## Comment drift

- 🟡 `binding_name_sugar.rs:1`, "Insert direct binding identities before TypeScript is stripped." `lib.rs:282-283` runs `resolver` and then `strip`, and only after that (`:293-295`) applies `BindingNameSugar`. The order matters: `as`/`satisfies`/type assertions around the call or options are stripped first, which is what lets those forms qualify. The header states the opposite of a load-bearing order.
- 🟢 `binding_name_sugar.rs:23-27`. The arity comment lists "defense, attack-token, attack, stance and attack-mode definers" but not the gear and equipment definers that now share the object arm.
- 🟢 `sdk/lib/data_script/entity_references.ts:13` and `.luau:13-16`. The JSDoc "Identity builder for entity type descriptors returned from `ModManifest.entities`…" now sits in a module with no `defineEntity`, stacked over another function's doc. This was moved verbatim from a pre-existing orphan.
- 🟢 Non-existent section names in See-references: `binding_name_sugar.rs:2` "§2 (Binding-name sugar)"; `equipment.ts:2` "§2 (Equipment sets and gear)" (the heading is "Equipment set and gear declarations"); `entity_references.ts:2` and `entity_references.luau:3` "§2 (Identity handles)" (the handles rule is §1 "Handles over strings").
- 🟢 Generated `MountDescriptor` doc (`sdk/types/postretro.d.ts:77`, `postretro.d.luau:76`, both fixtures `:77`/`:76`; source `crates/sim/src/scripting/primitives/mesh_types.rs:43`, outside this slice): "NPCs draw the wielded hand, carried holsters, then worn gear (gear wins)". That order inverts the composition order base → holstered → wielded → gear (brief Decisions, "Mounts compose…"). The adjacent `mounts` field doc (`:63`) states the correct order.
- 🟢 `entity_references.ts:146-147`. `validateWieldReferences` lowers Wield to canonical names, while its Luau twin (`entity_references.luau:170-186`) only validates and leaves the object for native `resolve_action`. The behavior is fine, but the shared name hides the asymmetry.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/script-compiler/src/binding_name_sugar.rs | +65/−0 | 0 | 1-65 (full) |
| crates/script-compiler/src/lib.rs | +35/−62 | 0 | full diff; 1-60; 270-530 |
| crates/scripting-core/src/luau_prelude.rs | +18/−0 | 0 | full diff; 95-175; 1040-1140 |
| crates/scripting-core/src/luau_require.rs | +4/−0 | 0 | full diff |
| crates/scripting-core/src/luau_virtual_modules.rs | +75/−7 | 0 | 1-162 (full) |
| crates/scripting-core/src/typedef/common.rs | +6/−0 | 0 | full diff; 120-170 |
| typedef/templates/sdk_lib.d.ts | +27/−0 | 0 | full diff |
| typedef/templates/sdk_lib.luau | +17/−0 | 0 | full diff |
| typedef/templates/virtual_module.luau | +4/−0 | 0 | full diff |
| sim typedef fixtures expected.d.luau / expected.d.ts | +28/−17, +34/−17 | 0 | full diffs; identity with sdk/types verified |
| sim typedef tests surface.rs | +1/−5 | 0 | full diff |
| sdk/TrenchBroom/postretro.fgd | +2/−0 | 0 | full diff; 70-100 |
| sdk/lib/brain.luau / brain.ts | +22/−0, +10/−0 | 0 | full diffs |
| sdk/lib/data_script.luau | +8/−153 | 0 | full diff; 670-720; 1060-1093 |
| sdk/lib/data_script.ts | +3/−128 | 0 | full diff; 370-409; 675-704 |
| sdk/lib/data_script/commands.luau / .ts | +3/−0, +5/−0 | 0 | full diffs; commands.luau 1-175; commands.ts 236-250 |
| sdk/lib/data_script/entity_references.luau / .ts | +195, +192 | 0 | full files |
| sdk/lib/data_script/equipment.luau / .ts | +111, +71 | 0 | full files |
| sdk/lib/index.ts | +3/−1 | 0 | full diff; grep of prelude.ts re-export |
| sdk/type-tests/e10-equipment.ts | +54 | 0 | full file |
| sdk/type-tests/e10-typed-attacks.ts | +2/−2 | 0 | full diff |
| sdk/types/postretro.d.luau / .d.ts | +28/−17, +34/−17 | 0 | diff equals fixtures (verified with `diff`) |

**Required context read in full:**
- context/lib/index.md 1-216, development_guide.md 1-454, testing_guide.md 1-272
- E10 index.md 1-425, research.md 1-265, plan.md 1-625, proof-map.md 1-168

**Routed sections read:**
- scripting.md 1-449 (§1-§8) and 690-935 (§11-§12)
- entity_model.md 60-119 (§2 Weapon vocabulary, Weapon mounts, Equipment sets, Defense layers) and 159-186 (§4); line 426 (§7c Equipment and switching) via grep
- resource_management.md §7 line 514 (Sockets); build_pipeline.md line 242 (Equipment authoring)

**Producers and consumers read outside the scope:**
- script-compiler/src/light_membership.rs 95-360, 580-870, 2545-2570, 3700-3760
- script-compiler/src/main.rs 95-155
- level-compiler/src/main.rs 1180-1290
- scripting-core/src/data_descriptors/equipment_lowering.rs 1-209
- behavior_lowering/mod.rs 255-300
- js/equipment.rs 60-118
- sim/src/scripting/builtins/npc_equipment.rs 30-99
- sim/src/spawner.rs 375-414
- the native `equipNpc`/`wieldNpc` parser sites (grep)
- the Luau data-script map list (grep)

## Reading gaps
- Unchanged ranges of the large generated and template files (`sdk_lib.d.ts`, `sdk_lib.luau`, `virtual_module.luau`, both fixtures, both `sdk/types` files). I read only the changed hunks plus byte identity between `sdk/types` and the fixtures. Reason: the scope is the changed lines, and the identity check covers the generator output.
- Unchanged ranges of modified sources: `lib.rs` 61-269 and 531-1679 (apart from the new test hunk), `luau_prelude.rs` outside the ranges above, `data_script.ts` and `data_script.luau` outside the ranges above.
- `networking.md` (my flow never reaches the wire), scripting.md §9-§10 (437-689) and §13-§14, entity_model §7c beyond the equipment paragraph.
- Whether TrenchBroom writes FGD default values into the map (bears on how often S16-CT-03 occurs).

**Open questions:**
- Native `resolve_action` (`behavior_lowering/mod.rs:283`) accepts a canonical string for `wield` ("Canonical strings also serve the normalized native descriptor seam"). A raw descriptor passed to `defineMod` without going through `defineEntity` could therefore carry a string Wield past A098's handle-only rule. This is the same pre-existing pattern as mount `item`. An owner or verifier should decide whether A098 covers bare-manifest entities.
- Out of my lens, for the breadth lens: scripting.md §7 asks for hover docs in both SDK surfaces. The Luau template adds `equip`/`wield`, `carries`/`wields` and the Equipment types without doc lines (`sdk_lib.luau:1157-1158`, `:2470-2484`). The generated `MountDescriptor` and `ActionVerb` dropped their per-field docs.

## What's done well
- The TS binding sugar is keyed on direct identifier declarations and runs before bundling, so names cannot be renamed by the inliner. The new test covers the positive cases, explicit names, held options and nested non-binding positions.
- The twin identity helpers match: the same `kind`/`name` and closed gear-key checks, zero-based diagnostic paths, and defense-layer accessors excluded by enumerability in TS and by `__index` in Luau.
- `npcs().equip/wield` emit closed `equipNpc{set}`/`wieldNpc{weapon}` payloads that match the native parser and the trigger-partition lists.
- The runtime part order is correct: `equipment` before `entityReferences`, before `commands`. `__postretroExpressionRefs` is set before the parts are evaluated (`luau_prelude.rs:671` before `:684`).
- The virtual-module copy now keeps aliases, cycles and fluent metatables, and it freezes only owned copies.
- The committed `sdk/types` are byte-identical to the generator fixtures.

## Self-check
- I re-verified each finding against live source at HEAD da085b01a; there is no overlay on the scoped paths.
- For S16-CT-01 I confirmed:
  - the build-side list is unchanged since before the branch (last commit touching `light_membership.rs` is 8fc56ec);
  - the runtime list and `data_script.luau:698` both match the baseline;
  - the failure propagates through `scripts-build` to `prl-build`'s bail.
- Line numbers were taken from file reads and greps, not estimated.
- No Decision or Acceptance row would change.
- I did not execute or build any tests, so no runtime evidence is claimed. The failing-test predictions follow from reading the code.
- I wrote no files.

Memory: nothing used or proposed; no memory notes bore on this task.
