# S16 — Verifier

Reviewer: independent verifier lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths: `git diff 26a1227f8 HEAD` over the scoped paths is empty; the working-tree change to `crates/scripting-core/src/runtime/attack_availability/references.rs` is outside scope).

Contract under review: binding-name forms, handle-kind rejection, `defineEquipment`/`defineGear`, the `carries`/`wields`/`equip`/`wield` signatures, and the FGD `equipment` string. Layers checked: the compiler sugar, the TS and Luau SDK builders, the runtime and build-side Luau prelude bridges, the typedef templates, the generated `.d.ts`/`.d.luau` and snapshots, the native lowering/readers (producer/consumer), and the FGD.

## Verdict
request_changes. The SDK builders, generated declarations, runtime Luau bridge, virtual-module exports and compiler sugar agree with each other and with the brief's Boundary inventory. One layer was left behind: the build-side Luau SDK mirror that `scripts-build` evaluates for prl-build's light-membership pass. The new `data_script.luau` now dereferences a part that mirror never publishes, so every Luau map data script fails to compile (🔴). Separately, native `wield` lowering accepts a bare canonical string. That contradicts the typedef, the SDK builders and acceptance row A098. Both runtimes reach it through bare `defineMod` entities (🟡). Hover documentation for the new surface is incomplete in the Luau twin and at key level in both twins (🟡). The rest are nits.

## Code findings

### 🔴 Must fix

**S16-CV-01 — crates/script-compiler/src/light_membership.rs:111-152 (also :626-634, :727-769).**

The two layers that disagree:
- Runtime bridge `crates/scripting-core/src/luau_prelude.rs:102-112` now publishes two more parts, in this order: `("equipment", include_str!("../../../sdk/lib/data_script/equipment.luau"), …)` and `("entityReferences", include_str!(".../entity_references.luau"), …)`. It also lifts `"defineGear"`, `"defineEquipment"` (:265-266, :511-512) and `"carries"`, `"wields"` (:393-394, :535-536).
- The build-side mirror `light_membership.rs:107-111` says it is "mirroring scripting-core's `evaluate_data_script_sdk`". Its `DATA_SCRIPT_PART_LUAU` lists only `impactEvents, attackBudget, attacks, playerEvents, npcEvents, commands, reactions, triggerEvents`. Its `BRAIN_LUAU_FIELDS` (:626-634) ends at `"attackTurnFree"`, and its `DATA_SCRIPT_FIELDS` (:727-769) has no `defineGear`/`defineEquipment`.
- `scripting.md` §7 makes this mirror part of the contract: parts are published by "`luau_prelude::evaluate_data_script_sdk`, mirrored in `script-compiler`'s `light_membership.rs`".

Concrete sequence:
1. `prl-build content/dev/maps/teleporters-luau.map` reaches level-compiler `main.rs:1236-1246`, which spawns `scripts-build --light-table … --manifest-out …`.
2. `script-compiler/src/main.rs:124` calls `emit_light_membership_manifest`, which goes to `evaluate_luau`, then `install_lua_prelude` (`light_membership.rs:817-820`).
3. That evaluates `sdk/lib/data_script.luau`, whose top level now runs `local lowerLoadoutReferences = dataScriptParts.entityReferences.lowerLoadoutReferences` (data_script.luau:698).
4. `entityReferences` is nil there, so Luau raises "attempt to index nil". The result is `failed to assemble Luau SDK prelude`, scripts-build exits non-zero, and level-compiler `main.rs:1255-1271` bails.

Expected: Luau data scripts bake as they did at cfbcaad14. Actual: every map with a `.luau` data_script fails. That includes `coop-activation-test-luau`, `ghost-links-luau`, `seam-pair-a`, `teleporters-luau` and `trap-wave-luau`, and any modder Luau map built from an SDK bundle.

The drift guard `luau_build_prelude_exports_match_runtime_prelude` (`light_membership.rs:3709-3751`) panics at `install_lua_prelude(...).expect("prelude")` (:3715). It would also fail the `require("postretro")` key comparison against `POSTRETRO_ROOT_MODULE_EXPORTS`. Every Luau light-membership test (e.g. :3753) fails the same way. None of the focused filters recorded in plan/proof-map ran these tests, and preflight is still pending.

Even with the part added, a level Luau script calling `npcs():equip(kit)` would hit the same nil part: `commands.luau` binds `__postretroDataScriptParts.equipment` at load.

Proposed fix: add `equipment` then `entityReferences` to `DATA_SCRIPT_PART_LUAU` before `commands`, mirroring the runtime order. Add `defineGear`/`defineEquipment` to `DATA_SCRIPT_FIELDS` and `carries`/`wields` to `BRAIN_LUAU_FIELDS`. Then run the script-compiler lib tests and one Luau map bake.

### 🟡 Should fix

**S16-CV-02 — crates/scripting-core/src/data_descriptors/behavior_lowering/mod.rs:275-291: native lowering accepts a bare string for `action.wield`.**

The layers that disagree:
- Native lowering: `if action.contains_key("wield") { if let Some(weapon) = action.get_mut("wield") && let Some(object) = weapon.as_object() { … *weapon = Value::String(name); } // Canonical strings also serve the normalized native descriptor seam.` A string falls straight through to `Ok(())`.
- Declared type: `sdk/types/postretro.d.ts:863` / `.d.luau:862` `{ wield: WeaponEntityDescriptor; attack?: never; at?: string }`.
- SDK: `entity_references.ts:165` / `.luau:180` call `weaponName(...)` "pass the weapon's defineEntity value, never a string".
- Brief Acceptance (A098): "the `wield` action … accept a weapon handle and reject a string, in both runtimes."
- Sibling references hold the line natively. Attack references reject strings (`resolve_reference` → `attack_handle`, mod.rs:164-165). Set weapons reject strings (`equipment_lowering.rs:23-27` "pass the weapon's defineEntity value").

Concrete sequence: a Luau start-script returns `defineMod({ …, entities = { { canonicalName = "grunt", components = { equipment = {{ set = kit }}, behavior = { …, activities = { draw = { animation = "draw", motion = "hold", action = { wield = "squad_rifle" } } } } } } } })`. This is a bare entity table without `defineEntity`, a path scripting.md §2 says lowering serves "for `defineEntity` and bare `defineMod` entities alike".
- Expected: rejection naming `….action.wield`, as `action = { attack = "slam" }` is rejected.
- Actual: `lua/behavior.rs:51-57` only runs `reject_vm_values_lua`, and lowering keeps the string, so it loads. The same happens in TS (no `defineEntity`, no type-check in scripts-build per scripting.md §8).
- The reader tests pin the acceptance: `data_descriptors/tests/equipment.rs:340-353` parses `{wield: "rifle"}` successfully in both readers.

Root cause: the twins hand native different shapes. TS `validateWieldReferences` lowers the handle to a string in place (`entity_references.ts:163-173`, then `loweredWieldActions`). Luau only validates and leaves the table (`entity_references.luau:176-181`). Native therefore had to accept strings.

Proposed fix: make TS validate without lowering (as Luau does), so both VMs deliver the handle object. Then have `resolve_action` require an object via `weapon_entity`, as `attack` and set weapons do. If a Rust-constructed descriptor path genuinely needs canonical strings, accept them only off the VM-reader path. Update the reader tests to use handles.

**S16-CV-03 — crates/scripting-core/src/typedef/templates/sdk_lib.luau:1157-1158, 2474-2484 (generated `sdk/types/postretro.d.luau:3275-3276, 4324-4334`); sdk_lib.d.ts:1687-1695 (generated `postretro.d.ts:3615-3623`); generated `ActionVerb`/`MountDescriptor` (`postretro.d.ts:78, 863`; `.d.luau:77, 862`).**

The layers that disagree: the doc-comment layer versus the contract in scripting.md §7, which says "Every author-facing scripting API addition or change includes short hover documentation in both SDK type surfaces … Descriptor builders preserve that context so hovering an individual key shows its description."
- Luau `NpcGroup.equip`/`wield` carry no `---` line, though every sibling verb has one. The TS twin has "Queue a declared set for the next authoritative tick." and "Queue an explicit carried-weapon switch." (`postretro.d.ts:2884-2887`).
- Luau `declare function defineEquipment`, `carries` and `wields` (d.luau:4332-4334) have no docs; TS has them (d.ts:3629-3632). Virtual-module `carries`/`wields` (`virtual_module.luau:273-274`) lack the `---` that `attackTurnHeld`/`attackTurnFree` carry.
- In both surfaces, the keys of `EquipmentOptions` (`weapons`, `wield` and its first-non-built-in default, `gear`, literal-only `layers`) and `EquipmentEntry.weight` (default 1, 0 explicit-only) have no per-key hover.
- The `ActionVerb` and `MountDescriptor` rewrites dropped per-key docs that existed at cfbcaad14. Examples: the attack `at` "matching `[A-Za-z_][A-Za-z0-9_]*` … a selector row's rejects at load. It implies the attack's turn mark", and the `muzzleSocket`/`item` descriptions. The union now has only a type-level sentence.

Proposed fix: add `---`/`/** */` docs to the Luau template entries and per-key docs in both templates. Restore per-key docs on the `ActionVerb`/`MountDescriptor` variants at their generator (primitives action/mesh type builders, outside this slice).

### 🟢 Nits

**S16-CV-04 — sdk_lib.d.ts:1696 (`postretro.d.ts:3624`).** The doc says "Direct TypeScript bindings derive names; explicit names work in both VMs." Sugar (`binding_name_sugar.rs:35-38`) qualifies only zero arguments or one object-literal argument at top level. So `const opts = { weapons: [rifle] }; export const kit = defineEquipment(opts);` type-checks against `defineEquipment(options?)`, is not sugared, and throws at runtime: "defineEquipment needs a nonempty name: use a direct binding with literal options …" (equipment.ts:54). The established wording for sibling definers says "Omit `name` only in a TypeScript direct top-level binding declaration whose first argument is an object literal" (d.ts:3075). Fix: use that wording.

**S16-CV-05 — sdk/TrenchBroom/postretro.fgd:83 `equipment(string) : "Equipment set (blank = weighted draw)" : ""` and :397.** A cleared field written as `"equipment" ""` is retained by the compiler (`level-compiler/src/parse.rs:1971-1983`, no empty-value filter). `npc_equipment.rs:45-55` then reads it as `Some("")`, so it warns as an unknown set name before drawing. On an archetype without sets it warns "key on archetype without equipment". The FGD promises a silent draw for blank. Fix: treat an empty value as absent at both key reads (`npc_equipment.rs:45`, `spawner.rs:382`), or reword the FGD.

**S16-CV-06 — sdk/types/postretro.d.ts:78 / .d.luau:77.** `MountDescriptor = { item: WeaponEntityDescriptor | Gear } & (… | { holstered: …; attachments?: … } | { muzzleSocket: string … })` type-checks `{ item: visor, muzzleSocket: "x" }` and `{ item: visor, holstered: {…} }`. Load rejects both, per Load rules and the doc's own "Gear requires attachments". Fix: discriminate the union on the item kind (gear → `attachments` required, no `muzzleSocket`).

**S16-CV-07 — sdk/lib/data_script/equipment.ts:39, equipment.luau:61, equipment.ts:14/16, equipment.luau:26.**
- `EquipmentLayerOverride.layer` is typed `DefenseLayer`, whose `current`/`capacity` read player slots (d.ts:3056-3057). The builder replaces it with a bare `{ kind: "defenseLayer", name }`, so `kit.layers![0].layer.current` type-checks but is `undefined` at runtime.
- The identity error reads "pass a equipment handle" (`npcs().equip("kit")` in both twins); it should say "an".

## Comment drift
- 🟢 binding_name_sugar.rs:23-27 — "The defense, attack-token, attack, stance and attack-mode definers end in an object, so arity cannot tell `(matrix, options)` from `(name, matrix)`". The match arm at :35 now also covers `defineGear`/`defineEquipment`, and `defineGear` never ends in an object.
- 🟢 Header pointers name `scripting.md` §2 subsections that do not exist:
  - binding_name_sugar.rs:2 "§2 (Binding-name sugar)".
  - equipment.ts:2 "§2 (Equipment sets and gear)"; the paragraph is "Equipment set and gear declarations".
  - entity_references.ts:2 and entity_references.luau:3 "§2 (Identity handles)"; the handle rule lives in §1 "Authoring API style".
- 🟢 entity_references.ts:13 and entity_references.luau:13-16 — the orphaned "Identity builder for entity type descriptors returned from `ModManifest.entities` …" doc now sits above `lowerLoadoutReferences` / `hasNumericKey`. It describes neither. It moved verbatim from data_script; the drift is pre-existing but now lives in a new file.
- 🟢 sdk/types/postretro.d.ts:3320 (unchanged line, behavior changed) — the `defineEntity` doc "Lowers `components.inventory.loadout` and `components.mesh.mounts[].item` weapon descriptor references …". `defineEntity` now also validates and lowers `action.wield` (TS) and lowers gear `item` handles.
- Out of this slice, for the docs owner: `context/lib/scripting.md` still marks equipment "decided, not yet built" (§2 line 91, §11 lines 750 and 755, §12 lines 821 and 844). Its §7 part list (lines 365-370) omits `equipment` and `entity_references`.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/script-compiler/src/binding_name_sugar.rs | +65/−0 | 0 | 1-65 (whole file) |
| crates/script-compiler/src/lib.rs | +35/−62 | 0 | full diff; context 15-35, 470-520, 624 |
| crates/scripting-core/src/luau_prelude.rs | +18/−0 | 0 | full diff; 102-112, 238-268, 385-395, 476-536, 1050-1099 |
| crates/scripting-core/src/luau_require.rs | +4/−0 | 0 | full diff |
| crates/scripting-core/src/luau_virtual_modules.rs | +75/−7 | 0 | full diff (incl. new test) |
| crates/scripting-core/src/typedef/common.rs | +6/−0 | 0 | full diff |
| crates/scripting-core/src/typedef/templates/sdk_lib.d.ts | +27/−0 | 0 | full diff |
| crates/scripting-core/src/typedef/templates/sdk_lib.luau | +17/−0 | 0 | full diff |
| crates/scripting-core/src/typedef/templates/virtual_module.luau | +4/−0 | 0 | full diff |
| crates/sim/src/scripting/typedef/tests/fixtures/expected.d.luau | +28/−17 | 0 | full diff; byte-compared ± lines equal to sdk/types/postretro.d.luau diff |
| crates/sim/src/scripting/typedef/tests/fixtures/expected.d.ts | +34/−17 | 0 | full diff; byte-compared ± lines equal to sdk/types/postretro.d.ts diff |
| crates/sim/src/scripting/typedef/tests/surface.rs | +1/−5 | 0 | full diff |
| sdk/TrenchBroom/postretro.fgd | +2/−0 | 0 | full diff |
| sdk/lib/brain.luau | +22/−0 | 0 | full diff |
| sdk/lib/brain.ts | +10/−0 | 0 | full diff |
| sdk/lib/data_script.luau | +8/−153 | 0 | full diff; 678-712, 1070-1095 |
| sdk/lib/data_script.ts | +3/−128 | 0 | full diff; 380-430 |
| sdk/lib/data_script/commands.luau | +3/−0 | 0 | full diff |
| sdk/lib/data_script/commands.ts | +5/−0 | 0 | full diff |
| sdk/lib/data_script/entity_references.luau | +195/−0 | 0 | 1-195 (whole) |
| sdk/lib/data_script/entity_references.ts | +192/−0 | 0 | 1-192 (whole) |
| sdk/lib/data_script/equipment.luau | +111/−0 | 0 | 1-111 (whole) |
| sdk/lib/data_script/equipment.ts | +71/−0 | 0 | 1-71 (whole) |
| sdk/lib/index.ts | +3/−1 | 0 | full diff |
| sdk/type-tests/e10-equipment.ts | +54/−0 | 0 | whole file |
| sdk/type-tests/e10-typed-attacks.ts | +2/−2 | 0 | full diff |
| sdk/types/postretro.d.luau | +28/−17 | 0 | full diff; line anchors re-checked |
| sdk/types/postretro.d.ts | +34/−17 | 0 | full diff; line anchors re-checked |

Required context read in full: context/lib/index.md, development_guide.md, testing_guide.md; E10 index.md 1-425, research.md 1-265, plan.md 1-625, proof-map.md 1-168.

Routed sections read:
- scripting.md 1-445 (§1–§9 incl. §2 and §7/§8 SDK types and compilation) and 690-935 (§11, §12).
- entity_model.md 21-185 (§2, §3, §4) and 321-436 (§7c).
- resource_management.md 496-535 (§7 sockets/mounts/clip events).

Producers/consumers read outside scope:
- crates/script-compiler/src/light_membership.rs 96-165, 185-215, 335-365, 620-634, 700-900, 3690-3770.
- crates/script-compiler/src/main.rs 105-150.
- crates/level-compiler/src/main.rs 1225-1290.
- crates/level-compiler/src/parse.rs 1960-1990; map_data.rs 150-175.
- crates/scripting-core/src/data_descriptors/behavior_lowering/mod.rs 164-174, 250-297.
- crates/scripting-core/src/data_descriptors/lua/behavior.rs 30-80.
- crates/scripting-core/src/data_descriptors/attack_mode_lowering.rs 254-285.
- crates/scripting-core/src/data_descriptors/equipment_lowering.rs 1-120.
- crates/scripting-core/src/data_descriptors/tests/equipment_sdk.rs 1-312; tests/equipment.rs 320-418.
- crates/sim/src/scripting/builtins/npc_equipment.rs 30-140.
- sdk/lib/data_script.luau 1019-1048; sdk/lib/data_script.ts 680-707.
- sdk/lib/prelude.ts 1-40; sdk/lib/data_script/impact_events.ts 419.
- sdk/types/postretro.d.ts DefenseLayer 3055-3060, WeaponEntityDescriptor/defineEntity 3319-3322, sibling definer docs 3072-3132.

## Reading gaps
- context/lib/networking.md was not read. This lens's surface (SDK identities, typedefs, FGD) does not cross snapshot ordering or version gates; the wire is another slice's contract.
- resource_management.md §7, lines 536-601 (clip and model details beyond sockets and clip events), were not read. The surface does not cross them.
- entity_model.md §5–§7b (186-320) and §7d onward were not read; not crossed.
- Native JS/Luau equipment raw adapters (`data_descriptors/js/equipment.rs`, `lua/equipment.rs`) were read only by grep. They are S17 exits; their behavior is taken from the twin SDK tests read above.

## What's done well
- Twin SDK builders mirror each other closely. Weapon, gear and equipment identity checks produce the same messages with the same 0-based paths. Raw unknown keys and VM values are preserved for the strict native adapter rather than laundered through spread or JSON.
- Mount and wield lowering now copy instead of mutating shared authored graphs (proved by the shared-graph test).
- The runtime Luau virtual-module copy correctly retains fluent metatables and aliases while staying read-only, with a focused regression.
- The generated declarations and both snapshot fixtures are identical in their changed lines. The type-tests pin string, wrong-kind and mixed-variant rejections.

## Self-check
Every scoped changed line was read; new files were read whole. Every finding cites a live file:line, quotes both disagreeing layers, and gives a concrete input sequence. S16-CV-01 was traced from data_script.luau:698 through the build-side prelude to the prl-build bail and the drift-guard panic. S16-CV-02 was traced through the reader tests that pin string acceptance. No already-resolved finding (S01–S04) is re-reported. No Decision or Acceptance row needs to change, so no finding is an owner decision. No tests, Cargo or builds were run; runtime outcomes are derived from source reading, and no runtime evidence is claimed. No files were written.
