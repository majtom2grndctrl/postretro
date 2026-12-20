# S07 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths: `git diff 26a1227f8..HEAD` over the five paths is empty). Revision 2, after coordinator reconciliation against entity_model.md §7c:422/:429 and a full read of research.md, plan.md and proof-map.md.

## Verdict
approve_after_fixes — No production code defect found. The row gate held under every ordering probe I built:
- An unavailable attack, mark, queue, or no-op `wield` is skipped before guards, turn requests or selector recording, across the target's whole initial descent.
- The active-path exit waits for the next decide.
- Selectors never evict their activity.
- Recall cannot replay a row that has gone unavailable.
- The `behavior_step` extraction keeps evaluation order.

The one should-fix is a proof gap. The test assertion `"no whiff on cancellation"` claims a contract the code does not implement and cannot observe in its own fixture. The behavior it would have to observe is the §7c Release exit and one-chance-per-entry rule, which the code follows. Fix the test, not the code. One nit: a leaf's own action is still proposed between a weapon going unavailable and the next decide, a cost-only asymmetry with selector recall; it violates no contract text.

## Code findings

### 🟡 Should fix

**S07-AT-01 — test/proof gap — npc_availability_tests.rs:292-295 (re-framed from revision 1)**

Live text:
- npc_availability_tests.rs:292-295 `assert!(!brain.attack_cooldown_remaining_ms.contains_key(BAD), "no whiff on cancellation");`
- compute.rs:693-712 inserts the whiffed release's cooldown when `whiffed_release` is `Some` and the release was left this tick.

Decisive contract:
- entity_model.md:422 (Release exit): "A release that ends having struck nothing, unless a flinch staggered it, starts its attack's cooldown as a hit would: the enemy committed."
- entity_model.md:429 (One chance per entry): "Every gate applies there; a failed gate is a whiff … Leaving first … fires nothing that entry."
- The brief's "never whiffs" (index.md:45, :255, :258, :275) speaks of rows to an unavailable attack and the switch window's rows. Gated attacks' active-path sentence (index.md:46) and pin E-1 (research.md:92) require only the next-decide exit and the turn ending. Nothing exempts an active release from :422.

Code conformance, traced at source:
1. A stance release on the rifle (`at: "hit"`, `afterMoment` rows) is active. Its weapon goes unavailable at a tick start between decides: a wield step, an equip dropping the rifle, or a `lowerMs`/`raiseMs` 0 switch's start tick (`switching()`, projectile_attacks.rs:141-147, equipment.rs:123-126).
2. If the clip reaches `hit` before the next decide, `settle` closes the latch and sets `release_resolved` (clip_clock.rs:318-333, 440). The controller drops the request (weapon_controller.rs:162-164); nothing strikes. That is :429's failed gate at the moment, a whiff.
3. On the next decide, transitions.rs:95 marks the release unavailable and leaves it (via :219's lifted gate or :148-153's reseat). compute.rs:444/693-712 then charges the cooldown per :422.
4. If the decide comes first, the release is left before its moment: :429 "leaving first … fires nothing that entry", with `release_resolved` false and no charge.

The phase dependence I reported in revision 1 is that existing model, not a new violation. A `"*"` or ancestor row leaving a release before or after its moment already splits the same way. My revision-1 fix ("skip the cooldown on an availability exit") would amend §7c:422 and is withdrawn as a fix; at most it is an owner question.

The defect is the proof:
- The test makes the release unavailable with `scene.descriptors.clear()` (:265), leaving it before its 0.8 s moment.
- Clearing descriptors also empties `resolved_projectile_attack`, so compute.rs:699-705 could never insert a cooldown in that fixture even after a resolved moment (research.md:12 records that lookup gap).
- The assertion therefore proves nothing about cooldown, and its message asserts a "no whiff" rule the contract does not state.
- proof-map.md A015/A028/A070 cite this test for mark, hold and release exits and freed turns. Those clauses hold; only the cooldown claim is unsupported.

Proposed (test-only, no owner decision):
- Reword or remove the cooldown assertion so it claims only what the fixture can observe ("exit before the moment charges nothing").
- Optionally pin both sides of :422/:429 with a resolvable weapon made unavailable by a switch or equip: moment before the exit decide charges the cooldown; exit first charges none.

Same root as tracer S07-CT-01.

### 🟢 Nits

**S07-AT-02 — compute.rs:615-621 / graph_eval.rs:116-120 vs graph_eval.rs:249-254 — cost and consistency, no contract violated**

Live text:
- compute.rs:617-620 `let action = action_for_path(bound, scope, &brain)?; let ActionVerb::Attack { name, .. } = action else { return None; };`
- Selector recall filters with `.filter(|action| availability::action_available(bound, action))`.

Sequence:
- On non-decide ticks after a weapon goes unavailable (at most 3 at full rate, `DECIDE_INTERVAL_TICKS = 4`), the leaf's own unavailable attack still forms a `WeaponAttackRequest`.
- apply.rs:544-572 then treats the NPC as `shooting` and calls `npc_launch::pose_muzzles` for that weapon. `advance_actor` discards the request before any start, cancel or withhold (weapon_controller.rs:162-164).
- No shot, turn, token or whiff accounting changes (attack_turns/lifecycle.rs:375).

Contract check:
- No contract text governs poses or muzzles for unavailable attacks. §7c:354-359 cover poses at a launch, and nothing launches.
- Plan shared contract 3 (plan.md:56) keeps the active path seated until the next decide by design, and its "gate before … clip entry" covers entry, not proposals on the seated path.
- The only text it conflicts with is apply.rs:541-542's code comment ("Only an NPC with a shot to start or a burst in flight poses a muzzle"). Cost is bounded to ≤3 ticks per availability loss (development_guide §1.4).

Optional: return `None` at compute.rs:618-621 when `!bound.attack_available(name)`, mirroring recall.

## Comment drift
- 🟢 transitions.rs:192-196, the `RowSelection::skips` doc. It omits the availability skips (target's initial descent, `queue` attack) and the lifting of release and moment gates while leaving an unavailable activity. Same as S07-HD-01, not re-scored.
- 🟢 transitions.rs:38-47, the `select_transitions` doc. It omits the root-initial reseat when an unavailable activity has no enabled row (:148-153). Same as S07-HD-02.
- 🟢 graph_eval.rs:266-267 "A passing row with no action reads as no match". An unavailable action now also reads as no match.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/compute.rs | +42/−207 | +0/−0 | 1-800 (whole) plus the full baseline diff |
| crates/ai/src/compute/behavior_step.rs | +269/−0 | +0/−0 | 1-269 (whole); compared line by line with the removed compute.rs block |
| crates/ai/src/graph_eval.rs | +21/−347 | +0/−0 | 1-869; the full baseline diff, including the test-only `rest_exits` hunks |
| crates/ai/src/graph_eval/availability.rs | +56/−0 | +0/−0 | 1-56 (whole) |
| crates/ai/src/graph_eval/transitions.rs | +375/−0 | +0/−0 | 1-375 (whole) |

Required context read:
- context/lib/index.md (whole); development_guide.md (whole); testing_guide.md (whole).
- entity_model.md 321-436 (§7c, whole section).
- E10 index.md 1-426 (whole); research.md 1-265 (whole); plan.md 1-625 (whole, bounded chunks); proof-map.md 1-168 (whole).

Producers and consumers read outside scope:
- crates/ai/src/brain_programs/equipment.rs 1-208 (whole)
- brain_programs/projectile_attacks.rs 60-149
- brain_programs.rs 60-119
- weapon_controller.rs 150-264
- weapon_controller/switching.rs 1-197 (whole)
- weapon_controller/lifecycle.rs 1-179
- attack_turns/lifecycle.rs 130-179, 355-394
- apply.rs 30-69, 460-639
- clip_clock.rs 228-337, 387-469
- npc_equipment.rs 1-110 (whole)
- npc_availability_tests.rs 1-415 (whole)
- crates/entities/src/components/brain.rs 975-1144, 1314-1319
- crates/entities/src/registry/npc_equipment/switching.rs 1-160
- crates/sim/src/sim/weapon_stage/switching.rs 1-70
- crates/sim/src/npc_tiers.rs 18-24
- crates/scripting-core/src/runtime/attack_availability.rs 1-240
- crates/foundation/src/data_descriptors/types/behavior/recursive.rs 518-527
- review/S07-tracer.md and S07-hygiene_drift.md (grep only, for overlap)

## Reading gaps
- graph_eval.rs 870-1285: unchanged test code. I saw its two baseline hunks (`rest_exits: Default::default()`) only in the diff.
- scripting.md §2/§11/§12 and hot-reload sections, networking.md, and resource_management.md §7: not read. This slice's decide → transitions → availability flow does not cross them except through the availability snapshot, which I read at source.
- `postretro_sim` equip/wield queue apply code: not read. Step timing (tick start, before the snapshot refresh) rests on index.md:34/:65, research.md E-21/E-32/E-40 and plan.md:57.

## What's done well
- One predicate family (availability.rs) serves rows, nested initial descents, queued rows and selector rows. It keeps "selectors never evict" explicit by checking only an activity's own action and mark. It matches the load-side model (attack_availability.rs:109-143) closely, so the initial-descent and stuck-rest guarantees carry over to runtime. I found no reachable runtime state where the unavailable-exit reseat lands back in an unavailable initial descent.
- Wield entry (`can_enter_wield`, through the shared `wieldable_switch_request`) is kept apart from wield survival (`keeps_wield_activity`). That makes retarget, cancel, step priority and the raise phase come out right. I traced:
  - retarget mid-lower;
  - return mid-raise (target clears at swap: npc_equipment/switching.rs:24);
  - a step tick;
  - a deleted wielded weapon.
- Lifting the release and moment gates only while leaving an unavailable activity delivers "through its first enabled row" (index.md:46, E-1) without weakening them elsewhere.
- Recall filtering stops a non-decide tick firing a selector row that has gone unavailable. The no-allocation test covers the new walk.

## Self-check
- Revision 2 re-classifies AT-01 on the decisive text (§7c:422/:429; brief "no whiff" limited to rows). It withdraws the code-fix recommendation, which would have amended §7c:422.
- AT-02 was re-checked against §7c:354-359, plan contract 3 and the apply.rs:541-542 comment: no contract violation; cost-only nit.
- Every finding quotes live text at cited lines. Resolved findings S01–S04 are not re-reported. Nothing proposed changes a Decision, an Acceptance row or an owner invariant.
- Required context is now read in full, apart from the scripting, networking and resource-management docs and the sim queue-apply code listed under Reading gaps.
- I edited only this report. No Cargo build or test was executed; I claim no runtime evidence.
