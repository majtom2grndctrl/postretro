# S01 — Contract verifier

Model: gpt-6.1-sol, xhigh. Target: cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30.

## 🟡 S01-CV-01: Complete equipment examples fail native validation because every leaf omits animation

Locations: docs/scripting-reference.md:561–564 (`idle: { motion: "hold" }`; drawRifle, shootRifle and shootPistol also omit animation); docs/weapon-mounts.md:258 (`activities: { idle: { motion: "hold" } }, transitions: {}`). Weapon-mounts.md:264 promises “This starts with the rifle in hand and the visor worn.”

Concrete input: copy either complete TypeScript equipment example, supply valid project weapon/layer/model references, register the resulting entity and load the mod. Expected: demonstrated equipment initializes. Actual: native behavior validation rejects the descriptor before spawning.

Runtime disagreement: crates/foundation/src/data_descriptors/types/behavior/recursive.rs:981 checks activity.animation.as_ref().is_none_or(String::is_empty), returning “`{path}.animation` must be a non-empty string for a leaf activity”. Both runtimes enforce after lowering: crates/scripting-core/src/data_descriptors/js/entity.rs:143 and lua/entity.rs:181 call descriptor.validate()?. SDK defineEntity, lower_behavior and expansion supply no defaults for these authored leaves.

Fix: valid leaf animation names and corresponding mesh animation states in both examples. Validate complete examples through native mod initialization; TypeScript checking alone misses this. Executable documentation defect, not production-code or comment-only drift. No additional drift substantiated.

## Coverage

Entire exact S01 diff: 950 changed lines across content/dev/maps/npc-equipment-test.README.md, npc-equipment-test.map, content/dev/models/clip_libraries/mixamo_rifle/library.gltf, content/dev/models/limitator/model.gltf, content/dev/scripts/equipment-surface.luau, equipment-surface.ts, content/dev/start-script.ts, docs/level_design.md, docs/scripting-reference.md and docs/weapon-mounts.md.

Required architecture/development/testing/code-review/model guidance and full E10 brief/research/current plan read in bounded chunks, with truncated ranges reread. Traced SDK types/builders, shared equipment lowering and both VM adapters, descriptor validation/diagnostics, spawn key/weighted/default-hand selection, reaction construction/next-tick queue, mount composition and clip swap consumption. Fixture twins agree by inspection, keyed names/three reactions registered, sockets and reloading swap@1s match. No further mismatch substantiated.

## Limits and self-check

No edits/Cargo/build/runtime/commit. Final locations and both native validation calls rechecked live. M01–M03 outstanding; rendering/conditioned co-op not verified. Separate breadth/downstream reviews still required. Worker final quota: primary24%remaining, weekly88%, ordinary allowed.


## Bounded post-fix confirmation — 2026-12-17

Verdict: S01-CV-01 is fixed. No residual mismatch found within this confirmation's scope.

Reviewed only the two live documentation example diffs, their complete example fences, the original leaf-validation/native mod-init path and `S01-native-validation.md`. Every grunt leaf now has a nonempty animation name matching a declared mesh animation state; idle is the mesh default. The trooper idle leaf likewise names its declared idle state/default. The required runtime leaf-animation check remains in force.

Accepted native proof: `complete_documentation_equipment_examples_initialize_natively` passed 1 test, 0 failures, covering two actual complete TypeScript examples bundled through scripts-build and initialized through ScriptRuntime::run_mod_init. The report records manifest/entity/equipment assertions and valid external projectile-weapon/layer stubs. Independently compared both preserved scratch example prefixes and standalone snippet files with the current live documentation fences: exact matches (75 and 26 lines). Both project-root start-script.js files are byte-identical to their respective bundle outputs. The only source additions after each intact example are defineMod registration. Source review confirms skip_identity_enforcement bypasses the store-identity gate, not descriptor or attack-availability validation.

This is adequate full native initialization proof for the original missing-animation finding. It proves neither AI execution nor illustrative model/clip loading/rendering; no Luau execution is claimed by this TypeScript-example confirmation, and M01–M03 remain outstanding owner proof. No Cargo, source/docs edits or commit by this verifier; only this scoped review-artifact addendum. Accuracy/completeness self-check performed against live files and preserved proof inputs.
