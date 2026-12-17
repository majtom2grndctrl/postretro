# S08 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on this path).

## Verdict
**approve_after_fixes.** I traced all 7 tests in `npc_availability_tests.rs` through the production code they exercise:
- the row walk (`graph_eval/transitions.rs`)
- availability (`graph_eval/availability.rs`, `brain_programs/projectile_attacks.rs::attack_available`, `brain_programs/equipment.rs`)
- the selector walk and its recall (`graph_eval.rs::selector_action`)
- the active-path fallback (`transitions.rs:95-153` → `BrainComponent::reseat_to_initial`)

Every producer/consumer step I traced does what the brief's Gated-attacks Decision says. I found no production defect.

One test does not prove a clause that `proof-map.md` cites it for (A015/A028/A070, "through its first enabled row"), so it should be fixed. There are also two minor proof and comment issues.

## Code findings

### 🟡 Should fix

**S08-CT-01 — `crates/ai/src/npc_availability_tests.rs:249-257, 284-288`**

Live text:
- `let mut escape = edge("idle", after_ms(DT * 1500.0));`
- `assert_eq!(scene.state(enemy), "idle", "{kind}/{exit}: closure cannot strand unavailable attack");`
- `fixture_graph()` is `clip_graph("idle", …)`, so `"idle"` is the initial activity (`:34-35`).

The contract (`index.md` Gated attacks; A015, A070): the activity reads as left on the next decide, "through its first enabled row, **else** the graph's initial activity".

Sequence, for kind ∈ {hold, release}, exit ∈ {local, wildcard}:
1. Tick 1 is a decide. The NPC is seated in `"bad"`. The escape row is false (the timer is 0 on the entry tick; `compute.rs:316`).
2. `descriptors.clear()` makes the activity unavailable. Then come a Skip tick and a `RunDormant{decide:false}` tick.
3. The final `RunDormant{decide:true}` runs `select_transitions`. `unavailable` is true, so `RowSelection.leaving_unavailable` is true. This bypasses the `release_after` gate (`transitions.rs:213-218`) and the `after_moment` gate (`:219-221`), and the escape row enters `"idle"`.

Expected: the test fails if the row route or the bypass breaks.

Actual: delete `!self.leaving_unavailable &&` from `transitions.rs:213` or `:219`. The escape row is then skipped (release not due, moment not resolved). `first_enabled_target` returns `None`. `if unavailable { reseat_to_initial() }` (`:148-152`) still lands in `"idle"`, so the test still passes.

For kind = mark with exit ∈ {local, wildcard}, the escape row has no gate. By the final decide its `after_ms(25)` guard is open on time alone: the timer advances by at least one tick on the non-decide run and one on the decide, so it is at least 33.3 ms. That case would therefore pass even if unavailability had no effect on the active path. Only the `exit == "initial"` cases are discriminating, and they prove only the fallback.

Net effect: "through its first enabled row" and the gate bypass for a hold or release are never proven here. In the other AI proofs I spot-checked (`clip_clock/queue_resource_tests.rs`, `npc_equipment_reload_tests.rs:469`), the unavailable-exit destination is also `"idle"`. That spot-check was not exhaustive.

Proposed fix:
- Point the local and wildcard escape rows at a distinct, available, non-initial activity (e.g. `"retreat"`: `act("idle", None)`) and assert that state.
- Keep the `"initial"` exit asserting `"idle"`.
- Optionally add a control: the same graph with descriptors kept stays in `"bad"` for hold/release on that decide.

This is a test-only change; no Decision or Acceptance change.

### 🟢 Nits

**S08-CT-02 — `npc_availability_tests.rs:87-90`**

Live text: `if kind == "queued" { skipped.queue = Some(BAD.to_string()); }`. Here `skipped.to` is `"bad"`, which is already unavailable.

`RowSelection::skips` (`transitions.rs:198-209`) short-circuits on the unavailable target before it reads `row.queue`. Deleting the queue-name clause (`:203-206`) therefore leaves the "queued" case green.

Queue validation (`foundation/.../behavior/recursive.rs:837-865`) does not force `queue` to equal the target's attack. So a queued row into an available target whose `queue` names an unavailable attack is legal content. Without the clause, `TurnGate::state` would return `Waiting(index)` and request a turn for an unavailable attack.

Fix: in the queued case, aim the row at an available activity (e.g. a plain `act("idle", None)` leaf) while `queue` names `BAD`. Assert that the row is skipped, `ready` is entered, and `request.is_none()`.

## Comment drift

🟢 **S08-CT-03 — `npc_availability_tests.rs:181-183`**

Live text: `// The next non-decide recalls the selected available row, not the bad first row.` followed by `assert!(result.projectile_spawns.is_empty(), "one attack per entry");`.

An untimed attack fires once per entry, so no shot fires whichever row is recalled. The recall path also re-filters availability (`graph_eval.rs:249-253`). The assertion therefore cannot detect the behavior the comment claims.

Fix: either reword the comment to match what is asserted ("no second shot on the non-decide: one attack per entry"), or also assert `held_names == fallback` and `!attack_cooldown_remaining_ms.contains_key(BAD)` after that tick.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/ai/src/npc_availability_tests.rs` | +415/−0 | +0/−0 | 1–415 (complete) |

Required context read completely:
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`
- E10 `index.md`, `research.md`, `plan.md` (1–626), `proof-map.md`

Routed contracts: I read only `entity_model.md:426` (the Equipment and switching paragraph), found by grep.

Producers and consumers read outside scope:
- `crates/ai/src/graph_eval/availability.rs`: 1–56
- `crates/ai/src/graph_eval/transitions.rs`: 1–375
- `crates/ai/src/graph_eval.rs`: 80–300
- `crates/ai/src/brain_programs/equipment.rs`: 1–207
- `crates/ai/src/brain_programs/projectile_attacks.rs`: 60–149
- `crates/ai/src/clip_timed_test_fixtures.rs`: 1–463
- `crates/ai/src/clip_timed_tests.rs`: 1–40
- `crates/ai/src/ai_tests.rs`: 425–445, 7160–7180, 11160–11215
- `crates/ai/src/compute.rs`: 290–330
- `crates/entities/src/components/brain.rs`: 980–1010
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs`: 830–880
- `crates/ai/src/lib.rs`: 56–67 (alloc probe)
- grep only: `crates/sim/src/alloc_probe.rs` (thread-local counting confirmed)

## Reading gaps
- Routed contracts not read in full: `entity_model.md` §2, §4, §7c (beyond line 426); `scripting.md` §2, §11, §12 and hot reload; `networking.md` snapshot ordering and version gates; `resource_management.md` §7.
- `crates/ai/src/lib.rs` `run_ai_tick_with_navigation_and_impact` (586+) and the Skip/RunDormant scheduling. Unread: I inferred from the recorded AI686 pass that sync and cancel run on Skip ticks (test 6) and did not trace them.
- The `weapon_controller` sync/lifecycle cancel path (the producer behind `executing_attack(...).is_none()` in test 6). Unread.
- `attack_turns/lifecycle.rs` turn release on the decide. Unread.
- The rest of `compute.rs` and `compute/behavior_step.rs` (recall arming and fire proposal). Unread.
- `brain_scope.rs` `record_row` / `begin_recall`. Unread.

## Open questions (not findings)
- At a nested depth, an unavailable leaf falls back with `brain.reseat_to_initial()` (`transitions.rs:148-152`), which reseats the **root** initial and so also leaves the enclosing ancestor. Whether "the graph's initial activity" means the root or the nested envelope's initial is an S07 implementation and owner-wording question. No test in this file covers an active-path exit at depth > 0.
- Test 1 gives a no-equipment archetype two attack weapons (`"missing"` and the rifle). A012 contemplates this at runtime. I did not verify whether load's one-wieldable rule would count an unresolved name.

## What's done well
- Test 1 builds the entry-skip matrix (direct, wildcard, queued, nested action, nested mark) on one fixture. It asserts the state, a same-tick shot, the held turn, no whiff cooldown and no pending request, which matches the A009 and A066 clauses directly.
- The mode test proves per-attack fireability on one weapon: the default hitscan mode is unavailable, and the `live` projectile mode fires on the next row in the same decide.
- The burst-cancel test checks `executing_attack` on both the Skip tick and the non-decide tick. A burst step shorter than one tick (16 ms) means a missed cancel would fire on the RunDormant tick.
- The allocation test measures the first call with no warm-up, which would catch any allocation made lazily on first use.

## Self-check
- Every finding names the live line, quotes text I re-checked, and gives a concrete mutation or sequence with the expected and actual result.
- CT-01's claim that the mark case passes on timing alone relies on `compute.rs:316`: the timer advances on every non-entry run by at least one tick, so it is at least 33.3 ms against the 25 ms threshold at the final decide. I did not read whether a `RunDormant{decide:false}` run's `dt_ms` spans one or two ticks. The ≥ 25 ms conclusion holds either way.
- I found no finding listed as resolved still present in this scope.
- **No tests were executed and no Cargo was run.** I claim no runtime evidence.
- The report file was not written because of a session read-only constraint. The coordinator should save this text to `context/plans/in-progress/E10--npc-equipment-sets/review/S08-tracer.md`.

---
Memory: nothing new learned about the user; none of these facts came from memory.
