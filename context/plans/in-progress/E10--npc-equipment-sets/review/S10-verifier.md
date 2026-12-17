# S10 — Verifier

Reviewer: independent verifier lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
approve. I checked each contract surface named in triage across every layer. The layers were: the Rust type, serde validation, error text, doc comments, the generated TS and Luau types, both SDK lowerings, load checks and AI runtime binding. The surfaces were:
- the serialized action schema: exactly one of `attack` or `wield`, an optional `at`, and `atDefault` allowed only on an attack;
- the `at` event-name check;
- selector-row and position-goal rejection of `wield`;
- per-mode projectile fireability;
- the `@carries.`/`@wields.` input vocabulary.

On the main paths the layers agree with each other. Load and runtime share one fireability rule. `ResolvedProjectileMode`'s doc comment matches what the code does, and no surface rejects something on one runtime that the other accepts and runs. The four findings are nits about wording or exports. One earlier finding from this slice, S10-HD-01, is wrong, and its fix should not be applied (see Comment drift).

## Code findings
### 🟢 Nits

**S10-CV-01** — crates/foundation/src/data_descriptors/types/behavior/recursive.rs:896-901
- Live text: `"`{path}.action` belongs to a leaf; composites author an `offense` layer"`.
- The two layers that disagree: this error message, and the selector-row validation at clip_timed_actions.rs:33-39 (`"`{path}.wield` belongs only to an activity's own action; a selector row cannot start a switch"`).
- Sequence: an author writes `{ layers: {...}, action: { wield: rifle } }` on a composite. The error tells them to move the action into an `offense` layer. If they do, the offense row rejects with the selector-row message.
- Expected: the message for a wield action should point to a leaf activity only.
- This line did not change in the diff. The new verb made it stale.
- Fix: when the action is `ActionVerb::Wield`, say "`{path}.action` belongs to a leaf; `wield` starts a switch only from a leaf activity's own action".

**S10-CV-02** — docs/scripting-reference.md:669-670
- Live text: "it is forbidden in offense selectors or beside a position-goal motion."
- The other layer: validation rejects `wield` in every selector layer. `reject_row_at` runs from `validate_offense_selector` (recursive.rs:1197) and from `validate_unconsumed_selector` (recursive.rs:1127). The test `npc_equipment_wield_rejects_every_selector_and_position_goal_action` (clip_timed_actions.rs:418-428) checks `offense`, `presentation` and `custom`.
- The generated type docs agree with validation: "Wield belongs only to an activity's own action" (sdk/types/postretro.d.luau:861).
- So the human-facing doc is narrower than the rule that actually ships.
- Fix: "it is forbidden in any selector row (offense or otherwise) or beside a position-goal motion."

**S10-CV-03** — crates/foundation/src/data_descriptors/types/behavior/recursive.rs:86-89 adds `restExits` to `BehaviorGraphEnvelope`.
- Validation side: lowering rejects an authored copy as a lowering-only field (crates/scripting-core/src/data_descriptors/behavior_lowering/lowering_only.rs:12; test behavior_lowering/tests.rs:311).
- The two lists of authored fields do not name it:
  - docs/scripting-reference.md:3634-3635: "the engine-only fields `pose`, `queue`, `afterMoment`, `atDefault`, `releaseAfter`, `staggerTo` and `passes`".
  - context/lib/entity_model.md:417: "sets their lowering-only fields itself (`pose`, `queue`, … `staggerTo`)".
- Sequence: an author who writes `restExits` gets "is written only by load-time lowering", but no doc lists that field.
- Fix: add `restExits` to both lists.

**S10-CV-04** — crates/foundation/src/lib.rs:47 newly exports `equipment_input` (defined at crates/foundation/src/brain.rs:274-278, with a filter that drops empty names).
- No production code calls it; only its own test at brain.rs:680 and 690 uses it.
- The consumer that does need this rule, crates/scripting-core/src/runtime/attack_availability/references.rs:54-58, repeats `input.strip_prefix(CARRIES_INPUT_PREFIX).or_else(|| input.strip_prefix(WIELDS_INPUT_PREFIX))` without the empty-name filter.
- The behavior does not diverge today, because `resolve_brain_input` rejects an empty name at guard bind first. Still, one vocabulary rule now has two copies.
- Fix: call `equipment_input` in references.rs, or drop the export.

## Comment drift
🟢 crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs:31-32
- Live text: "A selector row selects no animation, so it has no clip to time an attack by, and its implied mark would span its owner's whole life."
- `reject_row_at` now also rejects every selector-row `wield`, at lines 34-40, for a different reason: a selector row cannot start a switch.
- Add one clause on why. This is separate from S10-HD-03, which covers the module header.

**S10-HD-01 is not a real defect; do not apply its fix.**
- The live comment at behavior.rs:102, "absent `at` uses the default swap event.", is accurate.
- The runtime uses the event `"swap"` when `at` is absent: crates/ai/src/npc_equipment.rs:64, `let event = at.unwrap_or("swap");`. The lower's timer is only the fallback when the clip lacks that event (clip_clock/wield.rs:43-46).
- This matches the brief ("at the `swap` event, or the event `at` names … else when the lower's timer expires") and the generated types ("Wield defaults to swap (silent timer fallback when absent from the clip)", sdk/types/postretro.d.luau:861).
- HD-01's proposed wording, "swaps on the lower's timer, with no clip event", would make the comment disagree with the runtime and the SDK types.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| types/behavior.rs | +79/−25 | +0/−0 | 1-543 (complete) |
| behavior/attack_turn_marks.rs | +3/−1 | +0/−0 | 1-170; diff |
| behavior/clip_timed_actions.rs | +109/−4 | +0/−0 | 1-434 (complete) |
| behavior/recursive.rs | +11/−26 | +0/−0 | 60-199, 340-539, 780-1239; full diff; every ActionVerb site located by grep |
| behavior_lints.rs | +1/−0 | +0/−0 | diff |
| combat.rs | +2/−0 | +0/−0 | diff; 546-565 |
| combat/projectile_attack.rs | +122/−0 | +0/−0 | 1-122 (complete) |
| lib.rs | +3/−2 | +0/−0 | diff |

Required context read in full: context/lib/index.md, development_guide.md, testing_guide.md, the E10 brief index.md, and entity_model.md §7c (lines 321-436).

Required context read in part: entity_model.md §2 and §4 (the equipment paragraphs at lines 71, 114 and 175), and scripting.md lines 85, 91, 750, 821 and 844 (located by grep). From plan.md, research.md and proof-map.md I read only the entries a grep for this slice's symbols found: plan lines 248, 269 and 378.

Producers and consumers read outside scope:
- crates/ai/src/brain_programs/projectile_attacks.rs, 1-150
- scripting-core runtime/attack_availability.rs, 1-356
- attack_availability/references.rs, 1-80
- runtime/equipment_checks.rs, 60-129
- behavior_lowering/expand.rs, 100-199 and 461-508
- behavior_lowering/lowering_only.rs, 1-80
- behavior_lowering/mod.rs, 255-300
- data_descriptors/lua/behavior.rs, 30-90
- sdk/lib/data_script/entity_references.ts, 135-192
- sdk/lib/data_script/entity_references.luau, 155-195
- sdk/lib/data_script/equipment.luau, 1-80
- sdk/lib/data_script.ts, 375-400
- sdk/lib/data_script.luau, 680-730
- crates/ai/src/clip_clock/wield.rs, 1-120
- crates/ai/src/npc_equipment.rs, 40-84
- crates/ai/src/graph_eval/availability.rs, 1-40
- crates/ai/src/brain_programs/equipment.rs, 127-174
- crates/foundation/src/brain.rs, 160-329
- combat/attack_mode.rs, 90-96
- sdk/types/postretro.d.ts and postretro.d.luau, ActionVerb lines
- docs/scripting-reference.md, 655-700 and 3628-3640
- review/S10-hygiene_drift.md

## Reading gaps
- recursive.rs lines 1-59, 200-339, 540-779 and 1240-2695 are unread. Every changed line falls in a range I read, except line 16 (the import) and line 1480 (a test fixture), which I checked from the diff.
- attack_turn_marks.rs lines 171-290 (tests, unchanged) are unread.
- behavior_lints.rs and lib.rs were read from the diff only. I did not review `equipment_draw_index` beyond its export.
- These required documents were not read in full: plan.md (625 lines), research.md, proof-map.md, scripting.md §2/§11/§12 and hot reload, networking.md (snapshot ordering and version gates), and resource_management.md §7.
- I did not trace the weapon-stage firing path that turns `ResolvedProjectileAttack.mode` into a launched projectile. I read only `ResolvedProjectileAttack::projectile` (test-only), which uses the same mode-then-weapon order.

## Open questions
- Load accepts `attackTurn` on a `wield` leaf, and accepts a `wield` leaf under a composite marked for an attack. `reject_foreign_action` returns `Ok` for `Wield` (attack_turn_marks.rs:132-134).
- If the mark is for a contact attack or a built-in weapon's attack, that attack stays available during a switch. The `wield` activity then requests and holds a turn and a token while switching.
- The brief says a switch requests no turn and holds none. An explicit author mark is arguably outside that rule, so this is a question for the plan or the owner, not a defect.

## What's done well
- `action_name` and `action_marker` refuse a supplied `null`, so `{"wield":"rifle","attack":null}` cannot get around the one-of-`attack`-or-`wield` rule. A test covers it.
- `TryFrom<RawActionVerb>` keeps `atDefault` on attacks only. Both SDKs reject non-`wield`/`at` keys on a wield action before the bridge, so all three layers reject the same shapes.
- `resolve_projectile_attack_mode` is one function that both load (attack_availability.rs:34, equipment_checks.rs:96) and AI binding (projectile_attacks.rs:98) call. Its doc comment ("No mode index means the weapon has no modes") matches `default_mode_index`.
- Every `ActionVerb` match across the crates handles `Wield` explicitly. The wield-capable spots include leap, passes, the turn-mark implication, engagement radius and standoff, and they reject or handle it with clear messages.

## Self-check
- Every finding quotes on-disk text I read in this session, and each names the two layers that disagree.
- I did not repeat the S10-hygiene_drift findings. I added a counter-finding on S10-HD-01, backed by runtime and SDK evidence.
- No tests, builds or Cargo commands were run, so this report makes no claims based on runtime results.
- This report could not be written to disk, because the reviewer session's tooling is read-only. The coordinator should save it at the path above.
