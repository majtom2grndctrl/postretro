# S07 — Tracer
Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay. The overlay diff on these paths is empty.

## Verdict
**approve_after_fixes.** Production code in scope is approved; the required fix is confined to one test assertion.

I traced the flow end to end: `compute::evaluate → behavior_step::evaluate → select_transitions / first_enabled_target / RowSelection::skips → availability`. It meets the S07 contract on three points:
- **Rows are skipped before evaluation.** Direct, wildcard and queued rows are skipped before their guard, turn request or token when the target's whole initial descent is unavailable, or the row's queued attack is unavailable. A `wield` target uses `can_enter_wield`, which includes the no-op on a tick a step applied.
- **An unavailable active level is checked only on a decide.** It leaves through its first enabled row. Otherwise it reseats to the root initial activity and requests nothing.
- **Selectors never evict their activity.** `activity_available` ignores selector layers. `selector_action` filters by availability before `record_row` on a decide, and on recall.

The extraction into `behavior_step` is line-for-line equivalent:
- One `prior_choices` read replaces two reads of `selector_memo`, which nothing mutates in between.
- The new `Wield` arms are no-ops: `standoff_distance_for_action(Some(Wield)) == (None)` (recursive.rs:525).

A reseat loop at an unavailable initial descent cannot happen. The load checks reject an unavailable initial descent and any `wield` initial activity (scripting-core attack_availability.rs:109-143, 202).

One proof needs correcting: CT-01. One owner question is open: OD-01.

## Code findings

### 🟡 Should fix
**S07-CT-01 — test finding against entity_model.md:422.**
- **Where:** crates/ai/src/npc_availability_tests.rs:292-295. This file is outside S07's path list; it is the proof for this flow, cited for A015, A028 and A070.
- **Quoted assertion:** `!brain.attack_cooldown_remaining_ms.contains_key(BAD), "no whiff on cancellation"`.

**What the contract says**
- entity_model.md:422 (§7c Release exit): "A release that ends having struck nothing, unless a flinch staggered it, starts its attack's cooldown as a hit would". Flinch is the only exception.
- Nothing grants an exception for an attack that became unavailable:
  - index.md:46 and research.md:152 (owner ruling, 2026-11-23): "reads as left on the next decide, through its first enabled row, else the graph's initial activity, and its attack turn ends, whether a mark, a hold or a release holds it". This sentence is silent on cooldown.
  - entity_model.md:426 is equally silent.
  - index.md:45's "never whiffs" covers only "A row to an unavailable attack". Its "which also set no cooldown" describes today's row behaviour.
- research.md:12 calls an unresolved attack that "whiffs and sets no cooldown" a "Pre-existing defect".
- proof-map A015, A028 and A070 claim only exits and freed turns, not "no whiff".

**What the code does (conforms)**
1. The release's attack becomes unavailable: a `wield` step lowers the rifle, or an equip drops it. The turn ends (lifecycle.rs:155).
2. A non-decide tick reaches the moment. compute proposes the leaf's own action, and the hard gate or `advance_actor`'s `ready` filter (weapon_controller.rs:162-164) drops it. The strike count stays 0 and `release_resolved` becomes true.
3. On the next decide, `whiffed_release` (compute.rs:444, clip_clock.rs:387-401) returns `Some`. The release is left, and compute.rs:693-712 inserts the cooldown. That is what §7c:422 requires.

**What is wrong with the test**
- It asserts the opposite of §7c:422 for the release kind.
- It cannot observe that case at all:
  - The moment sits 0.8 s into a 1.0 s clip, but the test runs about four 16 ms ticks, so `release_resolved` stays false.
  - The wildcard and initial exits carry no own `afterMoment` row, so `release_gate` is `None`.
  - `descriptors.clear()` makes the cooldown lookup fail anyway. That is research.md:12's defect path.
- It therefore pins, as desired behaviour, a claim the contract contradicts.

**Fix**
- Reword the assertion to what the test can observe. A release left before its moment resolved starts no cooldown; that is the existing reading of §7c:429, "Leaving first … fires nothing that entry".
- Add a positive case where a switch or equip leaves the moment to resolve before the decide, and assert the cooldown that §7c:422 requires.
- If the owner instead wants an exception for unavailability, that would amend §7c:422. It is an owner decision; this finding does not propose it.

### 🟢 Nits
**S07-CT-02** — transitions.rs:198-209.
- `skips` runs `initial_descent_available`, a nested descent walk with equipment lookups, before the trivial `row.to == self.current_name` check.
- It also looks up `envelope.activities.get(&row.to)` twice; the second time is at 222-226.
- Check the current-name and pose cases first. This costs time on decide ticks only and allocates nothing.

## Owner decisions
**S07-OD-01 — the contract is not settled.**

**The question (neutral):** when an activity is left on a decide because its attack became unavailable, do the engine gates on the rows it leaves through still apply? Those gates are a hold's release time and its turn on the current target, and a release's moment.
- **(a) Gates still apply.** The exit takes the first row whose gates and guard pass, else the initial activity.
- **(b) Gates lift.** The exit takes the first row whose guard passes.

**What the code does now:** (b). See transitions.rs:213-221: `if !self.leaving_unavailable && row.release_after.is_some() …` and `if !self.leaving_unavailable && row.after_moment …`.

**Text consulted:**
- index.md:46 says "through its first enabled row" and does not say whether engine gates count as part of "enabled".
- entity_model.md:373 lists "engine-gated rows (a hold's release, a release's exit, `animationDone`)".
- entity_model.md:422 says a release's own rows "stay closed until its moment resolves".
- Neither text says the gates lift on an exit forced by unavailability.

**Effect of the answer:**
- **afterMoment:** under (a), a release whose moment has not resolved falls back to the root initial activity instead of its own exit row. Under (b), it can also leave before its moment, through its own row, which is the CT-01 distinction.
- **releaseAfter:** the effect needs a release target whose attack differs from the hold's mark. Lowering writes these fields and authors never do (§7c:417), so this is probably unreachable. I did not verify that lowering always pairs the two.
- **The proof cannot tell (a) from (b).** The A015 test's fixture initial activity is `idle`, which is also the escape row's target, so both readings give the same result.

## Resolved during this check (no finding)
**Recall during a switch (A017 brute row, A027 switch gate).** Settled by entity_model.md:373, "Acting between decides follows the last decide", and :335, "Guards evaluate on every decide tick". Further text agrees:
- index.md A010 (the selector row) speaks of the decide that evaluates the selector.
- A017 and A027 require only that built-in and contact attacks fire during a switch. That holds from the next decide.

So a recalled offense row filtered to `None` (graph_eval.rs:249-253), with no fall-through until the next decide, conforms. My first report cited A019 here by mistake; the correct IDs are A017 and A027.

## Comment drift
- 🟢 transitions.rs:192-197. The `skips` doc omits the skips for an unavailable descent or queued attack, and the `leaving_unavailable` bypass.
- 🟢 transitions.rs:90-94. "…a release's own rows its moment" does not say that both gates lift while leaving an unavailable activity. Update this once OD-01 is answered.
- 🟢 transitions.rs:38-41. The `select_transitions` doc omits the fallback: an unavailable active level with no enabled row reseats to the root initial and queues nothing.
- 🟢 availability.rs:1. The header "Entry eligibility" does not fit `activity_available`, which is the stay check (`keeps_wield_activity`).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/ai/src/compute.rs | +42/−207 | 0 | 1–800 (full) plus the full baseline diff |
| crates/ai/src/compute/behavior_step.rs | +269/−0 | 0 | 1–269 (full) |
| crates/ai/src/graph_eval.rs | +21/−347 | 0 | 1–402 (full non-test) plus the full baseline diff. Removed bodies were compared with transitions.rs. Test-module hunks at 459, 521, 864, 1092 and 1130 add only `rest_exits: Default::default()`. A grep of 403–1285 found no availability or Wield assertions. |
| crates/ai/src/graph_eval/availability.rs | +56/−0 | 0 | 1–56 (full) |
| crates/ai/src/graph_eval/transitions.rs | +375/−0 | 0 | 1–375 (full) |

**Required context read**
- context/lib/index.md, development_guide.md and testing_guide.md: full.
- E10 brief:
  - index.md 1–425: full.
  - research.md 1–265: full.
  - plan.md 1–625: full, in chunks 1–90, 90–219, 220–388, 389–508 and 509–625.
  - proof-map.md 1–169: full.
- entity_model.md: §2 (21–119), §4 (159–185) and §7c (321–436), each in full.

**Producers and consumers read outside scope**
- brain_programs/equipment.rs 1–207
- brain_programs/projectile_attacks.rs 60–149
- attack_turns/lifecycle.rs 120–179 and 355–394
- weapon_controller.rs 140–279
- weapon_controller/lifecycle.rs 130–173
- apply.rs 405–549 and 725–764
- clip_clock.rs 228–268 and 370–514
- entities brain.rs 813–853, 983–1117, 1241–1272 and 1314–1319
- scripting-core runtime/attack_availability.rs 95–235
- npc_availability_tests.rs 1–415
- foundation recursive.rs 518–527 and 690–749

## Reading gaps
- graph_eval.rs 403–1285 (test module): I did not read it line by line. The baseline diff and a keyword grep cover it.
- scripting.md (§2, §11, §12, hot reload), networking.md and resource_management.md §7: not read.
- clip_clock.rs outside the ranges above, and behavior lowering of stances: not read. That leaves OD-01's releaseAfter pairing unverified.
- The netcode A026 dormant proof: not read.

## What's done well
- Rows, selectors and the active-path check share one bind-time availability predicate. It allocates nothing and resolves no descriptor on a tick.
- The skip over a row's whole initial descent mirrors the descent that row entry actually seats, using the same Graph-layer walk as `nested_graph`.
- The extraction is mechanical and preserves ordering.

## Self-check
- Every quote and line cited was re-read in the live tree at e9f3cdbd3 and in the plan documents.
- CT-01's classification rests on entity_model.md:422, plus the absence of any exception for unavailability in index.md, research.md, plan.md, proof-map.md and entity_model.md §2, §4 and §7c, all read in full.
- OD-01 is posed as a question only; nothing in the text settles it.
- No tests, Cargo or builds were run. No edits were made and no file was written: my harness is read-only, so the coordinator saves this report.
- Nothing new needs saving to memory.

---

**Findings**
- S07-CT-01 · 🟡 test · npc_availability_tests.rs:292 · the "no whiff on cancellation" assertion contradicts entity_model.md:422 and cannot be observed in the test; the code conforms.
- S07-CT-02 · 🟢 · transitions.rs:198 · costly descent check runs before the cheap current-name skip, and the activity is looked up twice.
- S07-OD-01 · owner decision · transitions.rs:213-221 · do engine row gates apply on an exit forced by unavailability?
- Comment drift: 🟢 × 4 (transitions.rs:192, :90, :38; availability.rs:1).

**Reading gaps:** graph_eval.rs test module (diff and grep only); the scripting, networking and resource_management contracts; behavior lowering for stances.
