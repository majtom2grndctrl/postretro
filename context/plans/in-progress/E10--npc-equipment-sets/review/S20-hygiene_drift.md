# S20 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

No report file was written. The harness is read-only and the coordinator said to return the report in the final message, so the coordinator saves this verbatim. I did not run Cargo or any test. No runtime evidence is claimed.

## Verdict
approve_after_fixes. The three scoped files have no red (misleading-now) drift. Their load-bearing comments check out against the live code and the lowering source:
- the `breakOn` comment at attack_availability.rs:208-209 matches `expand.rs:146` and `:154`;
- the `restExits` doc at recursive.rs:85-89 matches `check_envelope`;
- the plan.md and proof-map.md anchors for these files (`#L124`, `#L169`, `#L241`, `#L293`, `#L310`, `#L489`, `#L531`, `#L556`, `#L578`, `#L648`) land on the named test functions;
- the proof-map CA9 count of 9 matches what I found: 5 unit tests, 3 integration tests, 1 lowering test.

There are two yellow findings: a test name that overclaims, and a misleading test-helper parameter name. There are five green items: missing headers and "why" comments, naming, and function size.

## Code findings

### 🟡 Should fix

**S20-HD-01 · attack_availability.rs:323-332 · test name claims coverage its assertions cannot give**
- Live text: `fn npc_availability_load_ignores_break_rows_and_same_pose_wildcards()`. Line 329 sets `source["transitions"]["*"] = json!([{"to": "hold"}]);` and line 330 asserts `.contains("rest \`rest\`")`.
- In `graph()`, `hold` carries `"attackTurn": "shot"` and `shot` is unfireable (mode `semi` has no projectile). `activity_available(hold)` is therefore false and `row_exit` returns false at line 153, before the same-pose branch at lines 156-170 is reached.
- Line 331 (`"*"` to `idle`) passes with or without the same-pose rule, because `idle` has no pose.
- No test in scope tests the same-pose branch, and none tests the `source == target` early return. I grepped `"*"` in attack_availability.rs, `equipment_checks/tests.rs` and `integration_tests.rs`; the only other `"*"` hits are lowering tests in `stance_tests.rs`, which do not call `row_exit`.
- Expected: deleting lines 156-170 fails the test named for that behavior. Actual: it still passes.
- The same test does not say that inserting `{"to":"idle"}` at index 0 of `transitions.rest` (lines 324-328, absent from `restExits`) stands in for a generated `breakOn` row.
- Fix: give the same-pose case its own target. Use an available activity that shares `pose: "rest"` as the `"*"` target and assert rejection. Add one line saying a transitions row missing from `restExits` models a generated break row.

**S20-HD-02 · integration_tests.rs:29 · `Fixture::write` parameter `health` is not health**
- Live text: `fn write(&self, lua: bool, manifest: Value, health: u32)`. The parameter is used only as `defineStore('reload{health}', …)` / `reload{health}.score`.
- The manifest's health comes separately from `manifest(.., health)`.
- `assert_equipment_reload_rejected` passes `store_marker` here, and `npc_equipment_staged_named_mode_removal_fails_build_without_live_mutation` (lines 556-575) passes 250 with an incoming manifest whose health is still 100. The name misleads a reader about what the argument controls.
- Fix: rename it to `store_marker`, matching the helper at line 356. Add one line saying the marker names a fresh store so rejected attempts can be shown not to have mutated the slot table.

## Comment drift
No 🔴. Items by severity:

- 🟢 **S20-HD-03 · headers.** integration_tests.rs:1 reads `// Exercise initial-load and staged-commit boundaries, including visual deferral.` and has no `See:` line. references.rs:1-2 reads `// Declaration identity checks stay separate from effective availability: // unresolved but listed weapons remain legitimate authored references.` The second line is rationale, not a governing context pointer. development_guide §5.2 asks for two lines: what the file owns, then the governing context file. Siblings follow it: `weapon_mount_reload_tests.rs` and `equipment_surface_tests.rs` both carry a `See:` line. Fix: add `// See: context/lib/entity_model.md §7c (Equipment and switching)` to both.

- 🟢 **S20-HD-04 · attack_availability.rs · missing "why" and header scope.** The header (lines 1-2) says only "Mod-wide attack availability checks over the descriptors that will run". `check_attack_availability` also runs the following, none of which is mentioned:
  - set-body, gear and mount declaration checks (line 14);
  - `validate_across_components` (lines 19-21);
  - the reference check (line 22).

  There is no `///` on the entry function. Several rules are non-obvious and unexplained:
  - the `once(None).filter(|_| held.is_empty()).chain(held.map(Some))` trick at lines 53-56: a set with no hand-held weapon is still checked once, with no wielded weapon;
  - `is_none_or` at lines 31 and 62: contact attacks carry no weapon and are always available;
  - the same-pose and `source == target` skips in `row_exit` (lines 153-170): the engine skips a `"*"` row into the pose the NPC already holds (entity_model §7c, Pose);
  - the `Some(&envelope.initial)` fallback in `unavailable_descent` (lines 131-133), which names the initial when a target activity is missing.

  Fix: a short `///` on the entry function stating what it judges and what the error names, plus one-line whys at those spots. Comments elsewhere in the file are accurate, including 123-124, 208-209 and 222-223.

- 🟢 **S20-HD-05 · integration_tests.rs / attack_availability.rs:354-355.**
  - `#[cfg(all(test, debug_assertions))] mod integration_tests;` carries no reason. The gate matches `staged_preflight` and `visual_deferral`, which are `#[cfg(debug_assertions)]` in mod.rs, and mod-init `start-script` compilation, which is debug-only. A one-line why would stop someone from "fixing" the gate.
  - `manifest(mode_projectile, base_projectile, health)` (line 73) and `equipment_manifest(two, builtin, opening_shot, health)` (line 210) take bare positional bools. Call sites such as `equipment_manifest(true, true, true, 250)` and `manifest(false, true, 100)` cannot be read without opening the helper. A one-line doc on each stating what each flag toggles is enough.

## Code findings (green)

- 🟢 **S20-HD-06 · attack_availability.rs:41-72, 109-121 · vocabulary clash with the brief and the library.**
  - `held` (carried, not built-in) collides with "held enemy" (entity_model §7c, Held enemies).
  - `wieldable` here means "carried, not built-in, not the current hand", i.e. a legal `wield` target. In the brief and plan, "wieldable weapon" means any carried non-built-in weapon (the "one wieldable weapon" rule).
  - Fix: rename `wieldable` to `switch_targets` (or add a doc line). Rename `held` to `hand_candidates`.

- 🟢 **S20-HD-07 · attack_availability.rs:12-107 · length and nesting.**
  - `check_attack_availability` is about 95 lines with 5-6 nesting levels (for, `if let`, for, for, closures).
  - Dev guide §3.1 prefers early returns and small functions. The per-set hand loop (lines 39-84) is a natural extraction.
  - Also, `postretro_foundation::AttackParams` is written as a full path at line 30 while the other foundation types are imported at lines 5-7.
  - Both are optional.

## Adjacent, informational (not on scoped lines)
- context/lib/entity_model.md:426 reads `Decided, not yet built (\`ready/E10--npc-equipment-sets/\`)`. The same marker appears at entity_model.md:71, 175, networking.md:375 and index.md:104. The text is stale against the shipped code, and the `ready/` path no longer exists because the plan is `in-progress/`. `git diff --stat cfbcaad14..26a1227f8 -- context/lib` is empty. plan.md says durable context is updated at "land the plane", so I treat this as deferred by design. A landing checklist should cover it.
- No orphan TODOs, restating comments, or dead code in the three files.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/runtime/attack_availability.rs | +355/−0 | +0/−0 | 1-355 (complete) |
| crates/scripting-core/src/runtime/attack_availability/integration_tests.rs | +667/−0 | +0/−0 | 1-667 (complete) |
| crates/scripting-core/src/runtime/attack_availability/references.rs | +80/−0 (read file is 78 lines) | +0/−0 | 1-78 (complete) |

Required context read completely:
- context/lib/index.md (1-216)
- development_guide.md (1-454)
- testing_guide.md (1-272)
- context_style_guide.md (1-214)
- E10 index.md (1-425), research.md (1-265), plan.md (1-625), proof-map.md (1-168)

Routed contracts read:
- entity_model.md 56-117 (§2 Weapon vocabulary, Weapon mounts, Equipment sets, Defense layers), 159-187 (§4), 321-436 (§7c)
- scripting.md: sections located by grep only. Hot-reload and defense-layer lines 89, 188, 754 and 900-913 were seen as grep output, not read as sections.

Producers and consumers read outside scope:
- equipment_checks.rs 1-134
- equipment_checks/tests.rs 1-76 plus grep
- staged_preflight.rs 1-155
- mod_init.rs 90-219
- mod.rs 1-50
- recursive.rs 60-140 and 214-223
- behavior_lowering/expand.rs 100-200
- stance_tests.rs 1254-1266
- mounts.rs 52-75
- brain.rs 274-278
- projectile_attack.rs 17-37
- core.rs 15-25 and 1905-1915 (cfg gates)

## Reading gaps
- scripting.md §2, §11 and §12 and the hot-reload section were not read end to end. The grep output I saw has nothing that bears on these three files' comments.
- networking.md and resource_management.md §7 were not read. The scoped files touch neither beyond the plan's pointers.
- I did not read the full bodies of `equipment_checks/mounts.rs`, `equipment_checks/tests.rs` (after line 76), or the lowering code beyond `expand_level`. They are not on this slice's flow, and I did not assess their comments.

## What's done well
- Rationale comments sit at the right spots: lines 123-124 (selectors do not own their enclosing activity), 208-209 (generated `breakOn` never counts as a way out) and 222-223 (unavailable-ancestor fallback). Each is confirmed by `expand.rs:146`.
- Integration tests state their fixture choices in comments: 310-311 (raw incoming rig vs. retained held-rifle mount), 523-524 (descriptor-read vs. post-deferral rejection path), 534-536 and 538-539 (why a pistol or a bolt mode would change which rejection fires), 582-583.
- The proof anchors in plan.md and proof-map.md for this slice are accurate.

## Self-check
- Every finding quotes live on-disk text I read this session.
- HD-01's claim that removing the same-pose branch leaves the test green rests on static reading plus a grep of `"*"` rows in scope and in `equipment_checks/tests.rs`. It is not confirmed by a mutation run.
- No tests, Cargo or builds were executed.
- No Decision or Acceptance row is touched by any finding. All fixes are mechanical.
