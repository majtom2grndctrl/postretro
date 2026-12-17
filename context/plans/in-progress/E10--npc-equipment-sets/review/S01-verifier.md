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
