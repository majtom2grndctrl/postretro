# S04 — Review Panel Summary

Panel: correctness tracer and adversarial tester (gpt-6.1-sol/xhigh), hygiene+drift (gpt-6.1-sol/medium), retained independent same-lens context. Target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30; reports inspected live76f7f7553. Each read full exact packet, sole197-line switching.rs diff and necessary producers/consumers, retained complete required context and checked changed context. No reading gaps. Reports: S04-tracer.md, S04-adversarial.md, S04-hygiene_drift.md.

Verdict: request changes for one substantiated executable ownership mismatch. Independent breadth/adversarial no-findings outcomes remain recorded; they do not overrule a concrete tracer sequence by majority vote. S05–S28 and three seams remain required.

## 🟡 S04-CT-01 — stale old-entry invalidation clears accepted retarget clip owner (tracer,1x)

Primary producer: crates/ai/src/npc_equipment.rs:104, setup44–57, accepted replacement74–85. Scoped consumer: crates/ai/src/weapon_controller/switching.rs:143–151; accepted graph retarget184–193.

Concrete valid sequence: living/unheld NPC carries resolved non-built-in A/B/C, A in hand. Clip-owned drawB is lowering A toward B with100ms left, swap pending. Later decide enters drawC, whose own Wield(C) has pending swap500ms after entry; no script applies. C differs from hand A and target B, so shared identity/entry admission accepts it. Old drawB ownership invalidation is true and clears old source. request_graph_switch installs C with fresh drawC source while preserving captured A lower/counting no extra tick. Caller then passes its old invalidated boolean at104 into settle_switch, which clears the now-current drawC source at switching.rs143–145. Timer-only fallback swaps after remaining100ms (or immediately if already parked), before C's event.

Expected: fresh accepted drawC entry owns the retarget swap while current/living/unheld. Captured lower continues but pending valid clip event delays swap until C's event; incoming full raise starts there. Tracer anchors this to immutable brief index36 and research235, whose ownership rule includes accepted retarget entry. No Decision/Acceptance change is proposed.

Proposed correction: old-source invalidation must not apply to a newly accepted source. Old source is already cleared before request. Remove stale invalidation from final fallback or qualify it on no accepted replacement; retain fallback for an unavailable new clip/event, left entries, held/down state and timer-only script switches. Fix scope includes actual producer caller, not only scoped consumer. No test execution was claimed; source-grounded finding requires focused regression during fix.

## Independent outcomes and reconciliation

- Tracer: one yellow code finding above, no comment drift.
- Adversarial: no code/drift finding; traced retarget timer retention and source assignment, and separately invalidated-entry fallback, but did not ground the combined old-invalidated→accepted-new-source→settle boolean sequence in its no-finding claim. Its component-level timer conclusions are compatible with the producer caller bug. Preserve report; do not infer approval of this unexamined composition.
- Breadth: no code/drift finding; extraction/allocation/comment and boundary checks clean within lens.

No duplicate finding or severity disagreement to merge. Keep tracer's yellow classification rather than inventing a stronger grade.

## Bounded fix brief — Sol high, edit only

Scope production edits to crates/ai/src/npc_equipment.rs::apply_switches (and switching.rs only if a demonstrated interface correction requires it); add a meaningful actual graph/AI regression beside current npc_equipment runtime clip tests. Read relevant current caller/source/settle code and retained owner rule before editing. Reproduce accepted graph retarget B→C during captured lower, with new C event later than lower expiry. Prevent stale old-entry invalidation from clearing fresh accepted C ownership. Preserve captured timer, one start-tick charge, full unadvanced incoming raise, refused same-target re-entry timer fallback, script/no-op priority, held/down/left/unavailable-event fallback. No redesign, new countdown, public API or owner-contract edit. No plan/status/commits/Cargo by edit-only worker. Return exact change, regression names, source-grounded behavior and accuracy/completeness self-check; root owns test execution.

## Focused validation recommendation

First run new real graph-path regression through existing AI harness: enter drawB, transition to different accepted drawC mid-lower; assert C target/new source survives retarget, hand A remains past captured lower expiry, swap exactly at C clip event, full raise begins there and readiness follows raise completion. Include parked-at-zero variant if same harness permits. Existing same-target re-entry and timer/script retarget controls must still pass; those are distinct because same-target request is refused and correctly falls back. Retest existing npc_equipment runtime clip/start-tick/fallback filter with nonzero matched counts plus new regression, then focused fmt/diff check. No full suite/preflight at this stage. Root chooses exact Cargo filter from actual added test names; no unverified command/count promised.

## Limits and self-check

Coordinator read all3reports once available and aggregated only, without source code review, Cargo, child dispatch or whole-context rereads. Verified all reports declare full197-line/context coverage/no gaps, concrete producer/consumer path and exact input distinction. Finding affects swap/mount/readiness timing, not just wording. No requirement ambiguity identified; implementation choice between clearing old invalidation or qualifying accepted-new-source remains worker judgment after source proof. M01–M03 manual proof, remaining panels/seams, final preflight and explicit landing gate stay outstanding. No new test pass claimed.

## Post-fix closure

S04-CT-01 is resolved. Sol high corrected the caller and added a real graph regression for 200 ms and zero lower cases. The single runner reproduced the expected ownership failure with the old caller, restored fixed source by verified hash, then passed AI check, 20 runtime module tests, one fallback test, fmt and diff checks. Original tracer independently confirmed fix and regression adequacy without a residual mismatch. Details: S04-fix-validation.md and S04-tracer.md addendum. No full suite/preflight/manual pass claimed.
