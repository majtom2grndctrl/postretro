# S07 — Tracer
Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none: the overlay diff on these paths is empty).

## Verdict
approve. I traced `compute::evaluate → behavior_step::evaluate → select_transitions / first_enabled_target / RowSelection::skips → availability` end to end, and it meets the S07 contract:
- Direct, wildcard and queued rows are skipped before their guard, turn request or token when the target's whole initial descent, or the row's queued attack, is unavailable. A `wield` target uses `can_enter_wield`, which includes the step-tick no-op.
- An unavailable active level is checked only on a decide. It leaves through its first enabled row; the release-time and after-moment gates are bypassed while leaving. Otherwise it reseats to the root initial with no queued request.
- Selectors never evict their activity. `activity_available` ignores selector layers, and `selector_action` filters by availability before `record_row` on a decide and on a recalled row.

The extraction into `behavior_step` matches the old body line for line: one `prior_choices` read replaces two reads of `selector_memo`, which is not mutated in between. The `Wield` arms are no-ops (`standoff_distance_for_action(Some(Wield)) == (None)`, recursive.rs:525). A reseat loop at an unavailable initial descent cannot happen, because the load checks reject an unavailable initial descent or a `wield` initial (scripting-core attack_availability.rs:109-143, 202).

## Code findings
### 🟡 Should fix
**S07-CT-01 — owner decision on intent.** An unavailable stance release, left on the next decide, starts its attack's whiff cooldown when its moment resolved before that decide. The test that claims otherwise cannot observe it.
- Where:
  - compute.rs:444 `let whiffed_release = clip_clock::whiffed_release(&brain);`
  - compute.rs:693-712 `...brain.attack_cooldown_remaining_ms.insert(name, cooldown_ms);`
  - transitions.rs:219 `if !self.leaving_unavailable && row.after_moment && !self.moment_resolved`
- Sequence:
  1. A set carries the rifle and the plasma rifle, with the rifle wielded. The NPC is in stance release `strike` (`action: rifleShot at "hit"`, own `afterMoment` rows).
  2. At T1 start, a `wield(plasma)` step makes the rifle lower. `switching` becomes true and `attack_available("rifleShot")` false.
  3. The turn ends at once (lifecycle.rs:155).
  4. On non-decide T2, the moment is reached. compute still proposes, because `action_for_path` returns the leaf's own action unfiltered. The hard gate or `advance_actor`'s `ready` filter (weapon_controller.rs:162-164) drops the proposal. The strike count stays 0 and `release_resolved` turns true.
  5. On decide T4, `whiffed_release` returns `Some`, `strike` is left (unavailable), `entry_depth ≤ depth`, and the cooldown is inserted. The rifle still resolves, so the cooldown is found.
  6. An equip that drops the rifle does the same.
- Expected: depends on intent.
  - `unavailable_active_mark_hold_and_release_exit_only_on_next_decide_and_free_turn` asserts "no whiff on cancellation" (npc_availability_tests.rs:292-295).
  - entity_model.md:422 Release exit says a release ending unstruck starts its cooldown.
  - entity_model.md:426 and Decisions › Gated attacks speak only of rows: "no whiff".
- Actual: a cooldown is set or not depending on whether the moment resolved before the decide, which depends on decide phase and tier. Descriptor invalidation sets none, because the cooldown lookup fails.
- The proof is vacuous here:
  - It clears descriptors, which defeats the lookup.
  - The moment sits at 0.8 s and the test runs about four 16 ms ticks.
  - The wildcard and initial exits have no own `afterMoment` row, so `release_gate` is `None`.
- Fix options:
  - (a) If no whiff is intended: have `TransitionPass` report an unavailability exit, or check `bound.attack_available` in compute's whiff block, and skip the cooldown.
  - (b) If the whiff is intended: correct the test's claim and prove that path with a switch or equip.

### 🟢 Nits
**S07-CT-02** — transitions.rs:198-209. `skips` runs `initial_descent_available`, a nested descent walk with weapon and equipment lookups, before the trivial `row.to == self.current_name` check. It also looks up `envelope.activities.get(&row.to)` twice: again at lines 222-226. Check the current-name and pose cases first. This is decide-path cost only; it allocates nothing.

## Comment drift
- 🟢 transitions.rs:192-197. The `skips` doc lists only the current, pose, release and moment skips. It omits the unavailable descent or queue skip and the `leaving_unavailable` bypass.
- 🟢 transitions.rs:90-94. "A release row also waits out the pose's drawn release time ... a release's own rows its moment" does not mention that leaving an unavailable activity lifts both gates.
- 🟢 transitions.rs:38-41. The `select_transitions` doc does not state the fallback: an unavailable active level with no enabled row reseats to the root initial and queues nothing.
- 🟢 availability.rs:1. The header "Entry eligibility" does not fit `activity_available`, which is the stay check: it uses `keeps_wield_activity`, not `can_enter_wield`.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/compute.rs | +42/−207 | 0 | 1–800 (full) and the full baseline diff |
| crates/ai/src/compute/behavior_step.rs | +269/−0 | 0 | 1–269 (full) |
| crates/ai/src/graph_eval.rs | +21/−347 | 0 | 1–402 (full non-test) and the full baseline diff, including the removed bodies compared against transitions.rs |
| crates/ai/src/graph_eval/availability.rs | +56/−0 | 0 | 1–56 (full) |
| crates/ai/src/graph_eval/transitions.rs | +375/−0 | 0 | 1–375 (full) |

**Required context read:**
- In full: context/lib/index.md, development_guide.md, testing_guide.md, and the E10 index.md.
- entity_model.md: 417–436 only.

**Producers and consumers read outside scope:**
- brain_programs/equipment.rs 1–207
- brain_programs/projectile_attacks.rs 60–149
- attack_turns/lifecycle.rs 120–179, 355–394
- weapon_controller.rs 140–279
- weapon_controller/lifecycle.rs 130–173
- apply.rs 405–549, 725–764
- clip_clock.rs 228–268, 370–514
- entities brain.rs 813–853, 983–1117, 1241–1272, 1314–1319
- scripting-core runtime/attack_availability.rs 95–235
- npc_availability_tests.rs 1–415
- foundation recursive.rs 518–527

## Reading gaps
- graph_eval.rs 403–1285, the test module: only the changed hunks were read through the diff (`rest_exits: Default::default()` fixture additions).
- Not read:
  - scripting.md §2/§11/§12 and hot reload
  - networking.md
  - resource_management.md §7
  - entity_model.md §2, §4 and the rest of §7c
- research.md, plan.md and proof-map.md: grep hits only.
- clip_clock.rs outside the ranges listed.
- The A026 dormant first-run-fire proof (netcode).

## Open questions
- `leaving_unavailable` also lifts the `releaseAfter` gate (transitions.rs:213-218). Lowering always pairs a hold's mark with its release attack, so this only matters for a hand-written release row into a different, available attack. Such a row would be entered without its draw or turn. Is that intended?
- Recall ticks filter a recorded offense row whose attack became unavailable to `None` and do not fall through. A built-in row in the same selector therefore waits for the next decide; for a dormant NPC that can be several runs. Is that acceptable for A019/A027 ("cannon fires during a switch")?

## What's done well
- Availability is one bound-time predicate shared by rows, selectors and the active-path check, with no allocation and no per-tick descriptor resolution.
- The whole-initial-descent skip mirrors the descent that row entry seats, through the same `layers` Graph walk as `nested_graph`.
- The extraction is mechanical and keeps the ordering.

## Self-check
- Every cited line and quote was re-read in the live tree at e9f3cdbd3.
- CT-01 is traced through compute, transitions, clip_clock, arbitration and the controller source. I have no runtime evidence for it.
- No tests, Cargo, builds or edits were run, and no file was written.

---
**Findings:**
- S07-CT-01 · 🟡 (owner decision) · compute.rs:693 / transitions.rs:219 · an unavailable release left on decide starts its whiff cooldown, depending on decide phase; the test's "no whiff" claim is vacuous.
- S07-CT-02 · 🟢 · transitions.rs:198 · costly descent check runs before the cheap current-name skip, and the activity is looked up twice.
- Comment drift: 🟢 ×4 (transitions.rs:192, :90, :38; availability.rs:1).

**Reading gaps:** graph_eval.rs test module (changed hunks only); the scripting, networking and resource_management contracts; entity_model outside 417–436.

**Memory:** nothing new to save.
