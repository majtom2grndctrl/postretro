# S16 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30. No overlay on these paths (`git diff HEAD` shows none on the scoped files).

## Verdict
request_changes. One 🔴 is a cross-boundary miss in a consumer outside the slice. The build-side Luau SDK mirror was not updated for the new `data_script` parts and exports, so the Luau SDK mirror prl-build loads would fail on load and its drift test would fail. The rest are 🟡/🟢 documentation and hover-doc drift. The new SDK files, compiler sugar, virtual-module copy and typedef templates are otherwise consistent with the brief.

## Code findings

### 🔴
**S16-HD-01 — `crates/script-compiler/src/light_membership.rs:111-153, 626-634, 727-766` (consumer outside the 28 scoped paths; not touched by the baseline diff or since).**
- Live text: `const DATA_SCRIPT_PART_LUAU` lists only `impactEvents, attackBudget, attacks, playerEvents, npcEvents, commands, reactions, triggerEvents`. `BRAIN_LUAU_FIELDS` ends at `"attackTurnFree"`. `DATA_SCRIPT_FIELDS` has `"defineDefenseLayer"` then `"defineDamageType"`, with no `defineGear` or `defineEquipment`.
- The runtime counterparts were updated in this diff (`luau_prelude.rs:103-112, 265-266, 393-394, 511-512, 535-536`). Line 723 of the mirror says "Mirrors scripting-core's `DATA_SCRIPT_FIELDS`".
- Sequence: build-side `install_lua_prelude` (`light_membership.rs:815-822`) evaluates `sdk/lib/data_script.luau` with only the old parts in `__postretroDataScriptParts`.
  - New `data_script.luau:698-701` reads `dataScriptParts.entityReferences.lowerLoadoutReferences`. `entityReferences` is never published there, so it is nil and the chunk errors with an index-nil error at load.
  - Every Luau level data script compiled through prl-build's light pass would then fail to evaluate.
- Expected: build-side parts, fields and brain exports equal the runtime's. Actual: they do not. Separately, `commands.luau:14` reads `.equipment` and `light_membership.rs`'s part list lacks it.
- The drift guard `luau_build_prelude_exports_match_runtime_prelude` (`light_membership.rs:3709`) would also fail on `defineGear`, `defineEquipment`, `carries` and `wields`.
- Fix: add the `equipment` and `entityReferences` parts to `DATA_SCRIPT_PART_LUAU`, with `equipment` first. Add `defineGear` and `defineEquipment` to `DATA_SCRIPT_FIELDS`. Add `carries` and `wields` to `BRAIN_LUAU_FIELDS`. Run `light_membership` tests; none were recorded for this change.
- Not executed, so this is a source-reading finding only.

### 🟡
**S16-HD-02 — author-facing hover docs lost for the key semantics.** `sdk/types/postretro.d.ts:77-78,863` and `postretro.d.luau:76-77,862`, produced by `crates/sim/src/scripting/primitives/mesh_types.rs:43` and `action_types.rs:7`.
- `MountDescriptor` and `ActionVerb` became single-line aliases, so the per-key docs are gone. Removed text:
  - `muzzleSocket`: "A socket on the character's own body model that this weapon's shots leave from, for a weapon built into the body. The entry mounts nothing."
  - `at`: "The attack fires on the tick the activity's clip reaches it, once per entry, instead of on entry… It implies the attack's turn mark."
  - The attack-handle line: "The behavior has every attack its actions, marks and rows reference, unless its `attacks` list says otherwise."
- The new text says only "A built-in muzzleSocket excludes both maps" and "Optional at names a clip event". Nothing author-facing now says a built-in weapon is always ready and never wielded.
- This conflicts with `scripting.md` §7 hover docs: "hovering an individual key shows its description".
- Fix: fold the dropped semantics into the alias docs at the producers and regenerate `sdk/types` and the fixtures.

**S16-HD-03 — `MountDescriptor` doc misorders precedence.** `postretro.d.ts:77`: "NPCs draw the wielded hand, carried holsters, then worn gear (gear wins)."
- The contract in the brief, `entity_model.md` §2 and the `MeshDescriptor.mounts` doc (`postretro.d.ts:63`) is base, then holstered, then wielded hand, then gear, later winning.
- The sentence reads as if holsters beat the hand on a shared socket.
- Fix: "carried holsters, the wielded hand, then worn gear".

**S16-HD-04 — new author-facing surface lacks hover docs, and the TS and Luau surfaces are uneven.**
- TS `EquipmentOptions`, its keys `weapons`, `wield`, `gear`, `layers`, and `EquipmentEntry` (`.d.ts:3615-3623`) have no docs.
- In the Luau typedefs (`.d.luau:4322-4334`):
  - `EquipmentLayerOverride`, `EquipmentOptions` and `EquipmentEntry` have no docs.
  - `defineEquipment`, `carries` and `wields` have no docs, and the single `---` line documents `defineGear` only.
  - `NpcGroup.equip` and `NpcGroup.wield` (`.d.luau:3275-3276`) have no docs, and `PostretroModule.carries` and `.wields` have none either (`.d.luau:4608-4609`), unlike the neighbouring `attackTurnFree`.
- The TS `carries` and `wields` docs omit the load rules the neighbouring `attackTurnFree` documents: a weapon no set lists fails load, and without `equipment` `carries` reads true for every weapon an attack names (`scripting.md:750`).
- In the TS template, the `defineGear`/`defineEquipment` overload doc ("Direct TypeScript bindings derive names…") attaches only to the first `defineGear` overload.
- Fix: add docs to both templates, then regenerate.

**S16-HD-05 — `sdk/lib/data_script/entity_references.ts:146-147` names a mutator `validate…` and the Luau twin only validates.**
- Live text: "/** Lower only Wield paths, retaining every own raw field before the bridge. */ export function validateWieldReferences".
- The TS version rebuilds `components.behavior` and reassigns `descriptor.components` (lines 186-191). The Luau twin (`entity_references.luau:170-186`) only validates, and the native adapter normalizes the weapon.
- Name, doc and twin behaviour disagree. Rename it (for example `lowerWieldReferences`) or state the twin split in the comment.

## Comment drift

### 🟡
- **Orphaned doc comment on the wrong function.** `entity_references.ts:13-14` has "Identity builder for entity type descriptors returned from `ModManifest.entities`…" directly above the separate `lowerLoadoutReferences` JSDoc. `entity_references.luau:13-17` has the same `---` block above `hasNumericKey`.
  - It was already misplaced at baseline (`data_script.ts:389`, `data_script.luau:702`), but the extraction moved it into new files.
  - It describes `defineEntity`, which now has no doc (`data_script.ts:385`, `data_script.luau:704`).
  - Fix: delete it or move it onto `defineEntity`.
- **Spec pointers to nonexistent headings.**
  - `binding_name_sugar.rs:2` says "scripting.md §2 (Binding-name sugar)", and `entity_references.ts:2` and `entity_references.luau:3` say "§2 (Identity handles)". Neither heading exists.
    - The rule lives in §2 "Damage type and defense layer declarations", and handles in §1 "Handles over strings".
    - The `equipment.ts:2` "(Equipment sets and gear)" pointer is close to the real heading "Equipment set and gear declarations".
  - `sdk/lib/data_script/equipment.luau:1-3` has no `See:` line, while its TS twin has one (file-header rule, `development_guide.md` §5.2).

### 🟢
- **Missing ordering "why".** `luau_prelude.rs:101` says "Both event chunks come before `commands`, which reads their builders at load."
  - `equipment` is now first because `entityReferences.luau:4` and `commands.luau:14` read it at load. A reorder would index nil.
  - The same line is copied at `light_membership.rs:110`.
  - `commands.luau:6-10` also does not list `equipment` among its prerequisites.
- **Stale sugar comment.** `binding_name_sugar.rs:23-27` says "The defense, attack-token, attack, stance and attack-mode definers end in an object…" but `defineGear` and `defineEquipment` now share that arm (line 35). `defineGear` has no object form, so its object-literal branch is unreachable for valid code.
- **Unexplained duplication.** `brain.luau:186-197` duplicates `equipment.luau`'s `weaponName` with no reason given (the data-script part bridge is cleared before `brain.luau` runs, as I read it).
- **Test marker moved.** `sdk/type-tests/e10-typed-attacks.ts:64,78` `@ts-expect-error` markers about `action.attack` and `attackTurn` now sit on the `activities:` line. They would pass on any error there, and the plan only says the diagnostic moved. Verify with `tsc`.
- **Registry doc.** `luau_virtual_modules.rs:14-19` ("deep-copies table values") does not mention that aliases and metatables are now preserved (lines 91-109).
- **FGD help.** `postretro.fgd:83,397`: `equipment(string)` help text does not say the value is the set's TS binding name or Luau explicit name (`build_pipeline.md:242` does).
- **Type vs doc.** The `MountDescriptor` doc says "Gear requires attachments", but the type admits `{ item: Gear, holstered }`, which only rejects at load.
- **Misplaced additions.** The equipment typedefs and `carries`/`wields` were appended after `NavIntent` at the end of both templates, away from `attackTurnFree` (`sdk_lib.d.ts:1661`).

### Adjacent drift outside the scoped paths (route to the coordinator)
- `scripting.md:91,750,755,821,844`, `entity_model.md:71,114,175,426` and `index.md:104` still say "decided, not yet built". `plan.md:225` defers the durable-doc flip to landing.
- The `scripting.md` §7 `data_script/` parts list omits the new `equipment` and `entity_references` parts.
- The `scripting.md:821` NPC group row lists `on(entersLifeState)` under "decided, not yet built", though it is built.

## Coverage
| Path | Baseline +/- | Overlay | Ranges read |
|---|---|---|---|
| binding_name_sugar.rs | +65/−0 | 0 | 1-65 |
| script-compiler/lib.rs | +35/−62 | 0 | full diff; 25-30 and 470-520 |
| luau_prelude.rs | +18/−0 | 0 | diff; 70-310, 366-400, 486-545, 1059-1119 |
| luau_require.rs | +4/−0 | 0 | diff; 223-234, 395-545 |
| luau_virtual_modules.rs | +75/−7 | 0 | 1-162 |
| typedef/common.rs | +6/−0 | 0 | diff only |
| sdk_lib.d.ts, sdk_lib.luau, virtual_module.luau | +27, +17, +4 | 0 | diffs only |
| expected.d.luau, expected.d.ts | +28/−17, +34/−17 | 0 | diff; verified byte-identical to `sdk/types` at 26a1227f8 |
| surface.rs | +1/−5 | 0 | diff |
| postretro.fgd | +2/−0 | 0 | diff; 60-125, 380-420 |
| brain.ts, brain.luau | +10, +22 | 0 | diffs; 1-70, 140-208 and 240-286 |
| data_script.ts, data_script.luau | +3/−128, +8/−153 | 0 | diffs; 1-140, 380-400, 670-730, 1060-1093 |
| commands.ts, commands.luau | +5, +3 | 0 | diffs; luau 1-30 |
| entity_references.ts, .luau | +192, +195 | 0 | complete |
| equipment.ts, .luau | +71, +111 | 0 | complete |
| index.ts | +3/−1 | 0 | diff; 140-211 |
| e10-equipment.ts | +54 | 0 | complete |
| e10-typed-attacks.ts | +2/−2 | 0 | diff; 1-105 |
| sdk/types/postretro.d.ts, .d.luau | +34/−17, +28/−17 | 0 | diffs; the cited lines |

Required context read in full:
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`.
- The E10 `index.md`, `research.md` and `proof-map.md`.
- `plan.md`: lines 1-625, the whole file.
- `scripting.md` §1-§7 (lines 1-165 and 309-443), §11 and §12 (lines 690-934).
- The `entity_model.md` equipment paragraphs (§2 lines 59-71, 114; §4 line 175; §7c line 426) and `resource_management.md` §7 Sockets (line 514), read as single paragraphs.

Producers and consumers read outside scope:
- `light_membership.rs`: 95-175, 615-650, 723-766, 790-880, 3680-3790.
- `mesh_types.rs`: 20-80.
- `action_types.rs`: 1-80.
- `luau_prelude.rs`: 1059-1119.
- `build_pipeline.md`, `emissive_gates/mod.rs` and `networking.md`: only the grepped lines.

## Reading gaps
- `networking.md` (snapshot ordering and version gates) and the rest of `entity_model.md`, `resource_management.md` and `scripting.md` §8-§10 were not read in full. This slice has no wire or runtime flow, so I read only the equipment paragraphs.
- `data_script.luau` and `data_script.ts` were read at the diff plus the touched regions, not end to end.
- The 3,600+ line generated `sdk/types` files and the fixtures were checked by diff and byte comparison, not read end to end.
- I did not read the Rust twin readers in `data_descriptors/{js,lua}/equipment.rs`, which are out of scope.
- Not verified without running `tsc` or Luau:
  - the `e10-typed-attacks.ts` marker behaviour;
  - whether non-exported prelude helpers such as `identity` and `weaponName` become author-visible QuickJS globals (`scripting.md` §7 warns that top-level prelude names collide, and `brain.ts` already has `input`);
  - TS `validateWieldReferences` returns the raw object on a second visit via `seen` (line 150), so a shared action object keeps its weapon object un-lowered at its second path. That is harmless only if the Rust reader accepts weapon objects, as `plan.md` states.

## What's done well
- The binding-name sugar extraction is behaviour-preserving, and its test pins the positive and negative forms, including nested and held-options cases.
- TS and Luau parity checks mirror each other: gear-handle unknown keys, enumerable-versus-hidden layer accessors, and the raw-field-preserving `getOwnPropertyDescriptors` and `table.clone` approach.
- The virtual-module metatable copy has a regression test and an explanatory comment.
- `sdk/types` and the typedef fixtures are byte-identical, and `ActionVerb::all()` was updated in lockstep.

## Self-check
Every finding quotes live on-disk text, read at HEAD da085b01a with no overlay on these paths. The 🔴 was traced through the build-side mirror's part list, field lists and the `data_script.luau` load-time index, but not executed. No tests, builds or Cargo runs were executed.
