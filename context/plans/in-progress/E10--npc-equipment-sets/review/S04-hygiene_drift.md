# S04 — Hygiene + Drift

## Summary

Approve within the breadth/hygiene-and-drift lens. Read the complete exact S04 dispatch packet and the complete target diff for `crates/ai/src/weapon_controller/switching.rs`: one added file, 197 changed lines, production target `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30`. Current source at `76f7f7553` matches the target file exactly. No substantiated code or comment-drift finding. This bounded review does not constitute whole-feature approval or replace the other S04 lenses or seam tracers.

## Code findings

None at must-fix, should-fix or nit severity. The reviewed flow has explicit absent-state exits, shares request admission and countdown authority with sim, and preserves ordered private side effects. No speculative abstraction, orphan TODO/stub, unsafe/GPU dependency, recoverable panic or clearly avoidable recurring allocation was found in this file. The operation Vec is taken, drained and restored; timer/readiness work borrows retained state. Scope is bounded by current actors/carried instances, without a second NPC countdown.

## Comment drift

None at red, yellow or green severity. Current header reads “Canonical NPC switch projection driven through sim's shared machine.” and points to `context/lib/entity_model.md §2, §7c`; both accurately govern this module. Current `settle_switch` documentation reads “Resolve an owned clip event, or timer fallback after that entry left.” Its fallback clears the source before the zero-delta lower settlement. Adjacent source clearing for held/down actors and invalidated entries agrees with that description. No obsolete importer/consumer or spec pointer was found. Previously corrected S03 comments were checked as current source and are not re-reported.

## Coverage and retained context

Retained the completed S03 full reads of `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`, project model guidance, and E10's complete `index.md`, `research.md`, and prior `plan.md`. Those full mandatory reads had no remaining truncated/unread ranges. Retained routed equipment/weapon state/resources/mounts, life settlement, clip/switching, scripting declarations/facts/group steps/NPC life states and IR-scope contracts. Git confirms no changes to the library, brief or research since the prior context read.

Read the newly committed plan section “S03 review, comment fixes and usage checkpoint” and the current uncommitted “S03 compile closure and S04 continuation” section. Also read all three intervening AI comment-only diffs. The plan records the compile closure without claiming runtime/manual/full-suite proof. No unchanged full document was reread unnecessarily.

New complete scoped reads: all 197 target diff lines and the entire current `weapon_controller/switching.rs`. Independently checked Git numstat (197 added, zero deleted) and target-to-live equality. The file is newly added; there is no old extracted body to assume equivalent.

Necessary producer/consumer reads completed:

- `entities/registry/npc_equipment/switching.rs`: canonical phases, source ownership, ordered BeginLower/CancelSwitch operations, swap/raise revision and mount-dirty boundaries, take/restore storage; complete file read.
- `sim/weapon_stage/switching.rs` and lower/finish entries in `sim/weapon_stage.rs`: shared identity refusal, lower-retarget timer retention, full raise/deploy clamp, expiry and cancellation semantics.
- `ai/weapon_controller/lifecycle.rs::begin_tick` and `ai/lib.rs` tick/apply wiring: operations before timer advance, held/quiescent clip fallback, refresh before released turns, graph starts/settlement before arbitration/firing. Other unchanged lifecycle/controller data and readiness consumers retained from complete S03 reads.
- Complete `ai/npc_equipment.rs` and `ai/clip_clock/wield.rs`: accepted-entry-only graph request, entry-depth/source invalidation, missing event and reached-window behavior.
- `sim/npc_equipment.rs::apply_requests`: FIFO script admission and no-op priority stamp, shared identity predicate and timer-only source.
- `brain_programs/projectile_attacks.rs::attack_available`, with retained equipment snapshot/guard predicate reads: built-ins remain ready and wieldable attacks wait through raising; released turns use the refreshed availability snapshot.
- Existing graph-versus-timer start-tick and same-owner re-entry tests read in `npc_equipment_runtime_tests.rs`; local/NPC duration/refusal/cancel test bodies in `switching_tests.rs` read, with relevant priority test inventory inspected. These are source coverage observations, not executed-test results.

Named clauses covered: `ready` and released turns; operation replay/storage reuse; lower/raise and missing-outgoing branches; swap without advancing the new raise; captured timer authority; refusal/retarget; accepted graph-start tick accounting; script-versus-graph source priority; clip ending and timer fallback. No required-context, scoped-diff or necessary-consumer reading gap remains for this breadth lens.

## What's done well

- Ordered operation replay preserves the outgoing activation cancellation even when later equip restores the same final hand.
- Timer authority stays in sim's shared component machine; canonical equipment stores only phase/identity/source projection.
- Existing tests compare graph and timer requests at zero/asymmetric durations and explicitly assert that a zero-duration raise remains unready on the start tick.

## Self-check and limits

Rechecked scope count/current equality, retained context validity, latest plan additions, live comments and caller ordering before concluding. No source/plan/status edits, Cargo, commit or subagents used; only this report is written. No findings from another lens are adopted. Runtime execution and exhaustive cross-slice correctness remain outside this review; no test execution is claimed. M01–M03 manual proofs, remaining review/fix loops, final preflight and explicit landing approval remain outstanding and unchanged.

Final persistence quota observation: primary 54% remaining, weekly 62% remaining, ordinary usage allowed. Disk 17 GiB. No quota stop or credit redemption.
