# S04 — correctness tracer

Production target: `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30`. Current HEAD inspected: `76f7f755306a1a173cd71a91514771df87fafd46`, branch `codex/e10-npc-equipment-sets`. Later HEAD includes reviewed source-comment and documentation corrections and review artifacts; it is not metadata-only. Live S04 code and the ownership producer/consumers identified below are unchanged from the production target.

## Correctness-tracer findings

### 🟡 S04-CT-01 — old draw-entry invalidation erases a newly accepted graph retarget's clip owner

**Locations:** primary producer `crates/ai/src/npc_equipment.rs:104` (with setup at 44–57 and accepted replacement at 74–85); scoped consumer `crates/ai/src/weapon_controller/switching.rs:143`–`151` and accepted graph retarget at 184–193. This is a producer/consumer mismatch across the named S04 flow's S03 boundary.

**Concrete valid input/state:** one living, unheld NPC carries three resolved non-built-in weapons A, B and C, with A in hand. Its graph has an idle initial activity, a drawB activity whose own action wields B and whose clip has a late swap event, and a drawC activity whose own action wields C and whose clip has a swap event 500 ms after entry. A row moves from drawB to drawC on a later decide. No script step applies on this tick. At that transition, A is still Lowering with 100 ms left on its captured lower, the canonical target is B, and its source is the current drawB entry. Both clip events remain pending. Such a row is enterable: C is carried/resolved/non-built-in, and C differs from both the current hand A and running target B (`brain_programs/equipment.rs:127–143` and shared identity admission).

**Execution and actual result:**

1. The newly entered drawC sets `outcome.entry_depth` at or above the old drawB source depth. `apply_switches` computes `invalidated = true` for that old source and clears it at lines 44–57.
2. The same pass calls `request_graph_switch(... C, Some(source_drawC))`. The request succeeds: `switching.rs:184–193` recognizes that A is already Lowering, installs target C with the new source, replays BeginLower without restarting the shared lower, and does not charge another start-tick delta. The valid new clip read is Pending.
3. The caller retains the old boolean and passes `invalidated || timing == Unavailable` at `npc_equipment.rs:104`. Although C's new source is valid and its event is pending, this passes true.
4. `settle_switch` unconditionally clears the source now installed in canonical state at `switching.rs:143–145`. Subsequent advances see `timer_only = true` (line 104), so A swaps to C when its remaining 100 ms lower expires (lines 117–120), rather than at drawC's 500 ms event. If A's lower was already parked at zero, C swaps on the retarget tick instead.

**Expected result:** the accepted drawC entry owns this new target's swap while the NPC stays in drawC, alive and unheld. The existing lower countdown remains captured and continues advancing, but a valid pending drawC event delays the swap until that event. This is the explicit Decision at `index.md:36` and the round-4 clarification at `research.md:235`: ownership includes an entry that retargeted the switch to that activity's weapon. The current sequence changes the hand, mounted identities and ready timing before the authored new draw reaches its swap.

**Proposed fix:** do not apply the old source's invalidation to a newly accepted source. The old source is already cleared before requesting C. Remove that stale invalidation from the final fallback decision, or qualify it so it applies only when no new graph request was accepted; continue falling back for an unavailable new clip/event. Preserve the existing source-free fallback for a left activity and script-owned switches.

**Focused regression to add during the fix:** through the actual graph/AI path, enter clip-owned drawB, then enter clip-owned drawC during the same captured lower with C's event later than the lower expiry. Assert that target C and source drawC survive the retarget pass, hand A persists after the lower expires, swap occurs at C's event, and the full incoming raise starts there. This must use a different target, since the existing same-target re-entry regression correctly refuses the new request and exercises timer fallback instead.

This finding is source-grounded mental execution. No test was run or claimed to have failed. Existing read evidence distinguishes same-target re-entry and script retarget controls from the newly accepted graph-owned third-target sequence.

**Other code severity buckets:** no additional substantiated 🔴 must-fix or 🟢 nit code finding in this bounded lens.

## Live comment drift

No separate comment-drift finding in the complete S04 file. The finding above is executable ownership behavior, not a comment-only discrepancy. Prior S03 findings/fixes were not reopened.

## Flow and contract coverage

Read the complete exact S04 dispatch packet and all **197 target changed lines in its one scoped path**, `crates/ai/src/weapon_controller/switching.rs` (new file, 197 added/0 deleted, independently verified by Git numstat). Read every function, not just the finding's branch: ready, release_switch_turns, replay_operations, swap_hand, advance_switch, settle_switch and request_graph_switch.

Retained the previously completed full S03 required-context reads: architecture index (216 lines), development guide (454), testing guide (272), E10 brief (425), research (265), and prior current plan (587), including routed entity-model/scripting weapon, equipment, statechart, tier, turn, clip, switching and life-state contracts. Checked changed paths since that read: these governing documents are unchanged apart from the plan. Read the complete committed nine-line S03 review/usage append and the complete working seven-line compile-closure/S04-continuation append. Read the actual later controller header diff; it changes comments only. Re-read the specific immutable ownership Decision and its round-4 clarification. No unchanged full document was unnecessarily reloaded. No truncated required/context/scope output remains unread.

Followed necessary producers/consumers using retained unchanged reads plus new focused reads:

- Canonical BeginLower/CancelSwitch issue order, target/phase/source and hand-swap projection; private incarnation/life reconciliation.
- Tick ordering: queue before controller begin_tick; script lower advances there; graph lower starts after decision/clip settlement; refresh and turn release precede firing.
- Shared identity policy and local pawn caller, component lower/raise/cancel entry points, captured timer/state arms, parked lower expiry and deploy clamp.
- Graph entry/no-op eligibility, source invalidation and event Pending/Reached/Unavailable production; source clearing for left/down/held/script ownership.
- Readiness and released-turn consumers, plus existing start-tick parity and same-owner re-entry tests (read, not executed).

Mentally executed timer-only switches at zero/one/several ticks, graph versus queued start counting, third-target lower retarget preserving its timer, active/target refusal, raise retarget starting a full lower, swap starting a full unadvanced raise, retained recovery/deploy clamp, missing descriptor handoff, source-free fallback and built-in readiness. No additional mismatch was substantiated. The failing sequence above specifically crosses old-source invalidation → accepted new source → settle fallback; each individual shared-machine operation otherwise has the expected shape.

## Gaps, self-check and gates

No required-context or scoped-diff reading gap remains. No runtime/Cargo/manual execution was performed; these source traces do not constitute new empirical proof. Cross-slice exits were followed only as needed for this named flow, not re-reviewed under other lenses. No source, plan, status, commit or subagent changes were made; only this report was written.

Accuracy/completeness self-check: confirmed C's request is reachable under the actual identity admission; distinguished newly accepted third-target ownership from refused same-target re-entry; checked that the old source is cleared before the new one is installed; followed the stale boolean into the actual current-source clear and timer-only swap; anchored the expectation to unchanged owner Decisions; verified live source matches the target for all implicated executable branches; enumerated every scoped function and disclosed non-execution. The prior S03 no-code-findings outcome does not override this more specific newly traced sequence.

M01–M03 owner manual proofs, final review/fix/preflight and explicit landing approval remain open. No acceptance or landing gate is waived.

Final operating check at report persistence: ordinary usage allowed; primary 47% remaining (53% used), weekly 61% remaining (39% used); no credits redeemed. Last disk check: 17 GiB available. No build or cleanup started.

## Bounded post-fix confirmation — S04-CT-01

**Confirmed fixed; no residual issue in the reported sequence.** Read the complete actual two-file fix diff and all 127 added regression lines, the relevant current caller, test setup and Scene::tick implementation, and the completed S04-fix-validation.md gate report. Preserved completed governing context; performed no broader review.

At current npc_equipment.rs:56–58 the old entry's source is still cleared before a replacement is admitted. The final call at line 105 now falls back only when the current timing is Unavailable. Thus an accepted drawC/Pending source survives, while refused same-target re-entry retains no replacement source and still reaches the source-free lower fallback. Script-owned/source-free switches, unavailable-event fallback, held/down source clearing in begin_tick, captured lower duration and full unadvanced raise remain unchanged. The scoped switch consumer needs no change. The actual fixed caller hash independently read was 58407afa82a1a707838f464597e422f4696750176bbb70e286dddaba0517c84d, matching the gate's restored/final hash.

The new npc_equipment_runtime_graph_retarget_keeps_new_clip_owner_and_captured_lower regression reaches draw_c through the authored draw→draw_c row and the real run_ai_tick_with_navigation_and_impact path. Its third weapon is actually wieldable: the setup removes the builtin mount before the first tick. It checks accepted new target/source/event/depth, retained 200 ms lower and single-tick advance, the parked zero-lower case, A remaining in hand past lower expiry, C's swap at its 500 ms clip event, and C's full unadvanced 100 ms raise followed through readiness. It does not inject a mocked outcome or directly retarget canonical state.

Read and accepted the separate runner's empirical evidence: old caller plus unchanged new regression compiled and failed at the intended source-ownership expect; fixed caller was restored byte-for-byte; AI test-target check passed; the actual clip_timed::npc_equipment_runtime:: filter passed 20 tests; the standalone unavailable-owner/event fallback test passed 1; fmt and diff checks passed. The initial alias filter matching zero tests was explicitly disclosed and is not counted. I ran no Cargo and make no new execution claim beyond that recorded gate.

Accuracy/completeness self-check complete: the original stale old-owner boolean is absent from the final fallback, each requested fallback/captured-timing boundary was checked against the unchanged consumers, and the regression distinguishes accepted third-target ownership from the existing refused same-target control. No source/plan/status edit or commit was made by this confirmation; only this report was appended. M01–M03, full review/preflight and explicit landing approval remain open. Final operating check: ordinary usage allowed; primary 16%, weekly 56% remaining, no credits redeemed; disk 17 GiB available.
