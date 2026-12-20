# S10 — Verifier

Reviewer: independent verifier lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths). Revision 2: context gaps closed, open question resolved, weapon-stage firing path traced.

## Verdict
approve. I checked each contract surface named in triage across every layer. The layers were: the Rust type, serde validation, error text, doc comments, the generated TS and Luau types, both SDK lowerings, load checks, the AI runtime binding and the sim weapon stage. The surfaces were:
- the serialized action schema: exactly one of `attack` or `wield`, an optional `at`, and `atDefault` allowed only on an attack;
- the `at` event-name check;
- selector-row and position-goal rejection of `wield`;
- per-mode projectile fireability, from load through to the launched projectile;
- the `@carries.`/`@wields.` input vocabulary.

On the main paths the layers agree with each other, and the runtime fires in the same mode that load judges. The earlier open question about `attackTurn` marks is resolved as fine (below). The four findings are nits about wording or exports. S10-HD-01 is wrong; the breadth lens has already withdrawn it.

## Code findings
### 🟢 Nits

**S10-CV-01** — crates/foundation/src/data_descriptors/types/behavior/recursive.rs:896-901
- Live text: `"`{path}.action` belongs to a leaf; composites author an `offense` layer"`.
- The two layers that disagree: this error message, and the selector-row validation at clip_timed_actions.rs:33-39 (`"`{path}.wield` belongs only to an activity's own action; a selector row cannot start a switch"`).
- Sequence: an author writes `{ layers: {...}, action: { wield: rifle } }` on a composite. The error tells them to move the action into an `offense` layer. If they do, the offense row rejects with the selector-row message.
- This line did not change in the diff. The new verb made it stale.
- Fix: when the action is `ActionVerb::Wield`, say that `wield` belongs only to a leaf activity's own action.

**S10-CV-02** — docs/scripting-reference.md:669-670
- Live text: "it is forbidden in offense selectors or beside a position-goal motion."
- The other layer: validation rejects `wield` in every selector layer, through `reject_row_at` from `validate_offense_selector` (recursive.rs:1197) and from `validate_unconsumed_selector` (recursive.rs:1127). The test at clip_timed_actions.rs:418-428 checks `offense`, `presentation` and `custom`.
- Two other layers agree with validation: the generated types ("Wield belongs only to an activity's own action", sdk/types/postretro.d.luau:861) and the brief ("Load rejects `wield` anywhere else", index.md:33).
- Fix: "forbidden in any selector row or beside a position-goal motion."

**S10-CV-03** — crates/foundation/src/data_descriptors/types/behavior/recursive.rs:86-89 adds `restExits` to `BehaviorGraphEnvelope`.
- Validation side: lowering rejects an authored copy (behavior_lowering/lowering_only.rs:12; test behavior_lowering/tests.rs:311; plan.md:269 "authoring rejects the reserved key").
- The authored-field lists do not name it:
  - docs/scripting-reference.md:3634-3635: "the engine-only fields `pose`, `queue`, `afterMoment`, `atDefault`, `releaseAfter`, `staggerTo` and `passes`".
  - entity_model.md:417: "(`pose`, `queue`, … `staggerTo`)".
  - scripting.md:85 ("Lowering rejects any authored lowering-only field (`entity_model.md` §7c, Stances and attacks)") points to that incomplete list.
- Fix: add `restExits` to both lists.

**S10-CV-04** — crates/foundation/src/lib.rs:47 newly exports `equipment_input` (defined at brain.rs:274-278, with a filter that drops empty names).
- No production code calls it; only its own test at brain.rs:680 and 690 uses it.
- The consumer that does need this rule, crates/scripting-core/src/runtime/attack_availability/references.rs:54-58, repeats `strip_prefix(CARRIES_INPUT_PREFIX).or_else(|| strip_prefix(WIELDS_INPUT_PREFIX))` without the empty-name filter.
- The behavior does not diverge today, because `resolve_brain_input` (brain.rs:305-310) rejects an empty name at guard bind first. Still, one vocabulary rule now has two copies.
- Fix: call `equipment_input` in references.rs, or drop the export.

## Comment drift
🟢 crates/foundation/src/data_descriptors/types/behavior/clip_timed_actions.rs:31-32
- Live text: "A selector row selects no animation, so it has no clip to time an attack by, and its implied mark would span its owner's whole life."
- `reject_row_at` now also rejects every selector-row `wield`, at lines 34-40, because a selector row cannot start a switch.
- Add one clause on why. This is separate from S10-HD-03, which covers the module header.

**S10-HD-01 is wrong (already withdrawn).** The comment at behavior.rs:102, "absent `at` uses the default swap event.", matches:
- the runtime, crates/ai/src/npc_equipment.rs:64, `let event = at.unwrap_or("swap");`, with a timer fallback when the clip lacks the event (clip_clock/wield.rs:43-46);
- the brief (index.md:36, 38);
- the generated SDK types (sdk/types/postretro.d.luau:861).

## Resolved: attackTurn mark on or above a wield activity (fine; not a finding, not an owner item)

**Source search.** Neither index.md, research.md, plan.md, proof-map.md nor scripting.md §2, §11 or §12 mentions an `attackTurn` mark on a `wield` activity or above one. The brief's turn statements are:
- index.md:41: "From switch start to raise end no wieldable weapon's attack is available … A switch holds no attack turn and requests no token."
- index.md:275 (Acceptance): "A switch requests no turn and holds none, so a squad member switching never blocks another's turn."
- index.md:46: the active-path gate ends the turn of a mark whose attack becomes unavailable.

**Concrete authored graph.** `draw: { animation: "draw_rifle", motion: "hold", action: { wield: rifle }, attackTurn: jab }`, where `jab` is a contact attack:
- Load accepts it. `reject_foreign_action` returns `Ok` for `Wield` (attack_turn_marks.rs:132-134), `imply_attack_turn` ignores a `wield` (clip_timed_actions.rs:57-66), and the mod-wide pass counts the activity as available (attack_availability.rs:114-120).
- At runtime the NPC holds `jab`'s turn and token through the lower and the raise. `path_mark` (crates/ai/src/attack_turns/mod.rs:293-298) takes the turn from `attackTurn` on the active path and never reads the action.

**Why this is not a contract disagreement:**
1. The brief sentence is about the switch. A `wield` neither requests nor holds a turn, and `unavailable_wield_row_never_borrows_an_attack_turn_or_clip_moment` (crates/ai/src/npc_availability_tests.rs:389-415) pins that. The turn here comes from an explicit mark, under the mark contract the brief leaves unchanged: entity_model.md §7c:398, "An activity marked for an attack holds one turn across a windup–commit–recover chain; load rejects marks that disagree."
2. The mark rule's purpose is that a marked chain fires only the attack it holds. A `wield` fires no attack, so it disagrees with no mark.
3. A legitimate graph needs this. A composite marked for a built-in cannon attack can switch the hand weapon in a nested leaf while keeping its cannon turn, and `reject_foreign_action` still rejects any rifle attack under that mark. Forbidding marks around a `wield` would add a load rejection, which extends the Decisions' Load rules, and would break that graph.
4. A mark for the attack of a weapon in hand does no harm. Once the switch starts, that attack is unavailable, so the gate (index.md:46) leaves the activity and frees the turn on the next decide. The switch still completes on its timer, so no state gets stuck.

Classification: fine.

## Confirmed: weapon-stage firing honors the load-checked mode

**Load side.** `WeaponDescriptor::resolve_projectile_attack_mode` (combat/projectile_attack.rs:17-36) works as follows:
- The index is `mode_index(name)`, a position in `desc.modes`, or else `default_mode_index()`.
- The resolution is `mode.resolution_over(weapon.resolution)`, which is `Projectile` when the mode sets a projectile (attack_mode.rs:90-96).
- The projectile is the mode's projectile, else the weapon's.
- Both the mod-wide load pass (attack_availability.rs:30-38, equipment_checks.rs:95-97) and AI binding (crates/ai/src/brain_programs/projectile_attacks.rs:98) call it.

**Runtime chain:**
1. The resolved index is stored as `ResolvedProjectileAttack.mode`.
2. compute.rs:645-649 copies it into `WeaponAttackRequest.mode`.
3. weapon_controller.rs:250 writes it to `weapon.component.applied_mode = request.mode` on start (and on the dry run at :190).
4. The activation start captures it: crates/sim/src/weapon/execution.rs:299 and 313, `cursor.mode = start_mode`.
5. The shot carries it as `ResolvedActivationShot.mode` (execution.rs:441).
6. `freeze_weapon_shot` reads stats through `weapon.effective_in(activation.mode)` (crates/sim/src/weapon/shot.rs:41).
7. That calls `attack_modes::resolve` (crates/entities/src/components/weapon/attack_modes.rs:33-77), which picks `projectile = mode.projectile.or(weapon.projectile)` and `resolution = Projectile if mode.projectile else weapon.resolution`.
8. `ProjectileLaunch` takes that projectile's speed and radius and `projectile_mode_name(shot.activation.mode)` (weapon_controller.rs:339-371).

**Index alignment.** The runtime table is `InstalledAttackMode::table(desc) = desc.modes.iter().map(..)` (foundation weapon_activation/modes.rs:75-77), in the same order `mode_index` searches. An attack with no mode resolves to the default index, and the runtime fires that default. So the runtime projectile and resolution follow the same mode-then-weapon rule as the load check, and the `expect("AI sync admits projectile weapons")` at weapon_controller.rs:302 cannot fire for an attack the resolver admitted. No finding.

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

**Required context read in full:**
- context/lib/index.md, development_guide.md, testing_guide.md
- the E10 brief index.md, research.md (1-265), plan.md (1-625) and proof-map.md (1-169)
- entity_model.md §7c (321-436)
- scripting.md §2 (33-135), §11 (690-762) and §12 (765-933)

**Required context read in part:** entity_model.md §2 and §4 (the equipment paragraphs at lines 71, 114 and 175).

**Producers and consumers read outside scope:**
- crates/ai/src/brain_programs/projectile_attacks.rs, 1-150
- crates/ai/src/compute.rs, 625-665
- crates/ai/src/weapon_controller.rs, 150-379
- crates/ai/src/attack_turns/mod.rs, 270-298
- crates/ai/src/npc_availability_tests.rs, 380-415
- crates/ai/src/graph_eval/availability.rs, 1-40
- crates/ai/src/brain_programs/equipment.rs, 127-174
- crates/ai/src/clip_clock/wield.rs, 1-120
- crates/ai/src/npc_equipment.rs, 40-84
- crates/sim/src/weapon/shot.rs, 1-120
- crates/sim/src/weapon/execution.rs, 290-320 and 415-445
- crates/entities/src/components/weapon/attack_modes.rs, 1-160
- crates/foundation/src/weapon_activation/modes.rs, 75-86
- foundation combat/attack_mode.rs, 90-96
- foundation brain.rs, 160-329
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
- sdk/types/postretro.d.ts and postretro.d.luau, ActionVerb lines
- docs/scripting-reference.md, 655-700 and 3628-3640
- review/S10-hygiene_drift.md

## Reading gaps
- networking.md (snapshot ordering and version gates) and resource_management.md §7 are unread. No flow in this slice's contract surface crosses them: actions, fireability and input names never reach the wire.
- recursive.rs lines 1-59, 200-339, 540-779 and 1240-2695 are unread. Every changed line falls in a range I read, except line 16 (the import) and line 1480 (a test fixture), which I checked from the diff.
- attack_turn_marks.rs lines 171-290 (tests, unchanged) are unread.
- behavior_lints.rs and lib.rs were read from the diff only. I did not review `equipment_draw_index` beyond its export.
- I did not re-trace the hot-reload order between `WeaponComponent::refresh` (weapon.rs:433-435 rebuilds the mode table) and `AiWeaponControllers::sync` re-resolving attacks on a new descriptor generation. A reload that removes a named mode is rejected at load (index.md:356, proof-map A100), so the index cannot go stale that way. I did not check a reload that reorders modes.

## Open questions
None. The attackTurn question is resolved above as fine.

## What's done well
- `action_name` and `action_marker` refuse a supplied `null`, so `{"wield":"rifle","attack":null}` cannot get around the one-of-`attack`-or-`wield` rule. A test covers it.
- `TryFrom<RawActionVerb>` keeps `atDefault` on attacks only. Both SDKs reject non-`wield`/`at` keys on a wield action before the bridge, so all three layers reject the same shapes.
- One foundation resolver, `resolve_projectile_attack_mode`, serves both load checks and AI binding. The runtime weapon stage's per-mode stats follow the same rule over a mode table built in the same order, so a mode admitted at load fires as that mode.
- Every `ActionVerb` match across the crates handles `Wield` explicitly. That includes leap, passes, the turn-mark implication, engagement radius and standoff, the runtime availability gate and the load-time availability gate.

## Self-check
- Every finding quotes on-disk text I read in this session, and each names the two layers that disagree.
- The attackTurn resolution cites the brief sentences it tests and the runtime code that settles it.
- The weapon-stage trace cites each hop by file and line.
- I did not repeat the S10-hygiene_drift findings.
- No tests, builds or Cargo commands were run, so this report makes no claims based on runtime results.
- This report was not written to disk by this reviewer, because the session's tooling is read-only. The coordinator saves it verbatim.
