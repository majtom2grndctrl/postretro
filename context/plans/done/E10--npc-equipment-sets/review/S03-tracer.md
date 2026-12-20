# S03 — correctness tracer

Target: `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30`. Live source inspected at `0fcf4cf43ae8c03e7d15617ce9d629434ac054cd` on `codex/e10-npc-equipment-sets`. HEAD includes first-wave documentation/example corrections and review artifacts; it is not described as metadata-only. `git diff 26a1227f8..HEAD -- crates/ai/src` is empty.

## Outcome by lens and severity

**Correctness tracer, code:** no substantiated 🔴 must-fix, 🟡 should-fix or 🟢 nit code finding in this assigned flow. This is a bounded tracer outcome, not approval of the whole feature or another lens.

**Live comment drift — 🟢 nit:** one independently observed documentation mismatch below. It does not identify an executable failure.

### S03-CT-CD01 — skipped-holder contract omits switch-driven turn release

- Location: `crates/ai/src/attack_turns/lifecycle.rs:84` (comment through line 86).
- Current text: “A holder the schedule skipped this tick (`skipped`) stays: its turns hold and count against their pools, none ends or starts a refresh, and it requests nothing until it runs again.”
- Concrete sequence: an NPC holds a turn for its wielded rifle, then a valid queued wield of another carried weapon applies on a tick the scheduler skips that NPC. The canonical switch makes the rifle attack unavailable. `lib.rs:647`–`654` advances/reconciles the switch before collecting skipped holders; `weapon_controller/switching.rs:18`–`40` removes unavailable held turns even on that skipped tick. The skipped holder therefore contains fewer turns than the previous roster. `attack_turns/lifecycle.rs:265`–`273` explicitly records the ended turn in the refresh ledger.
- Expected documentation: skipped holders normally retain their turns, with the switch/availability-release exception and its refresh accounting stated. Actual documentation says no skipped turn ends or starts refresh, while this new path does exactly that.
- Proposed fix: qualify the skipped-holder paragraph to distinguish retained turns from turns already released by a switch before the skipped snapshot. Keep the implemented ledger recording.
- Severity: comment/documentation drift only; executable behavior matches the switch-release contract. Coordinator may apply its comment-drift severity rubric separately from code severity.

## Executed state traces (mental execution; no Cargo run)

1. **Canonical facts into guard/row/selector eligibility.** On an NPC carrying rifle, pistol and a built-in cannon, with rifle in hand, `EquipmentSnapshot::bind` captures the first-descriptor weapon catalog and rig-local built-ins; `refresh` copies carried/hand/target only on revision change and refreshes script tick/switching every call. `with_entry_scope` seeds that actor's snapshot into interned `@carries`/`@wields` reads before evaluating its guards. Rifle and cannon are available, pistol is carried but unavailable. A lower makes both hand weapons unavailable while the cannon remains available. `graph_eval/availability.rs` feeds direct rows, complete initial descents and selectors before recording/requesting; active own actions/marks leave only on the next decide. `next_request` rechecks the same per-attack availability. No producer/consumer shape or order mismatch found.

2. **Equip drops or keeps an in-flight weapon.** The real tick-start queue applies names against committed descriptors. Dropping rifle changes current items/incarnations and queues switch cancellation. Programs refresh before controller sync. Controller reconciliation drops its private instance and clears active execution; unavailable graph actions cannot propose or request a replacement shot. A skipped actor fires nothing, with its stale unavailable attack activity/turn disposed on the specified decide boundary. Keeping rifle preserves its incarnation and descriptor Arc, so reconciliation keeps paid resources, recovery and execution. CancelSwitch only cancels lowering/raising through the shared machine, leaving an ordinary kept burst running. Removing and re-adding rifle across two equips changes its incarnation even when the final lists match, so only that private weapon becomes fresh.

3. **Graph/script switch ordering and turn handoff.** All queued steps precede switch timers. BeginLower and CancelSwitch operations replay in issue order; a graph start occurs after complete decision/clip settlement and advances its first lower tick exactly once. The snapshot refresh before compute exposes script priority and current readiness; the refresh after graph switching exposes the new unavailability to arbitration before apply fires. The hand swap begins an unadvanced raise; the next fixed advance finishes even a zero raise. Clip source invalidation, unavailable timing and held/down state fall back to the already-expired lower without another countdown. Outgoing hand execution cancels at BeginLower; built-in readiness stays independent.

4. **Held/down/depleted, settled death and raise.** `npc_death_has_settled` requires the sweep latch for health-bearing NPCs. A held, down or living zero-health actor stays in controller storage. Each fixed begin_tick updates every carried resource and only the hand/built-in recovery, clears ineligible clip ownership, and advances switch timers regardless of decide tier. Quiescence suppresses compute/apply work. A death-tick lower can swap before the sweep; the next sync retires private resources and cancels the projection while retaining canonical identities/hand. Corpse-to-living/down clears the latch through `clear_npc_death_latch`, which increments equipment life revision and clears pending switch operations; sync rebuilds fresh components even if no AI call observed the corpse interval.

5. **Descriptor refresh/loss and no-equipment fallback.** Generation changes rebuild the same first-descriptor catalog used by fireability. Stable retained attack aliases take live weapon/mode references while retained seating remains structural. Reconciliation refreshes kept components with captured countdowns/resources retained and executions cancelled. A genuinely missing incoming descriptor cancels either switch phase before replay; its carried name/current hand survives. A missing outgoing private component makes the next lower advance swap immediately, including clip-owned lower. Native/no-canonical fallback uses effective attack weapon identities and its resolved non-built-in hand; canonical equipment remains authoritative when installed. No mismatch found between snapshot availability, controller admission and projectile request identity.

## Coverage

Read the complete exact dispatch packet. Required full context was read in bounded chunks: `context/lib/index.md` (216 lines), `development_guide.md` (454), `testing_guide.md` (272), and E10 `index.md` (425), `research.md` (265), `plan.md` (587). Truncated tool outputs were treated as unread and their affected ranges were re-read in smaller chunks. Routed context read: entity-model weapon vocabulary/state/resources/equipment and NPC graph/tier/turn/life/clip/switch contracts; scripting IR/equipment facts and NPC life-state rules. Immutable Decisions/Acceptance were not changed. M01–M03 remain outstanding owner manual gates.

All **25 scoped paths and all 1,477 target changed lines** were read, including old/new moved bodies and their wiring. Git numstat independently matched every dispatch per-file added/deleted count, all 25 paths and 1,477 total:

- `crates/ai/src/ai_tests.rs`
- `crates/ai/src/apply.rs`
- `crates/ai/src/attack_turns/lifecycle.rs`
- `crates/ai/src/attack_turns/tests/tick/lifetime.rs`
- `crates/ai/src/attack_turns/tests/tick/mod.rs`
- `crates/ai/src/attack_turns/tests/tick/queued_rows.rs`
- `crates/ai/src/attack_turns/tests/tick/refresh.rs`
- `crates/ai/src/attack_turns/tests/tick/reload.rs`
- `crates/ai/src/brain_programs.rs`
- `crates/ai/src/brain_programs/equipment.rs`
- `crates/ai/src/brain_programs/equipment/tests.rs`
- `crates/ai/src/brain_programs/projectile_attacks.rs`
- `crates/ai/src/brain_scope.rs`
- `crates/ai/src/brain_scope/binding.rs`
- `crates/ai/src/brain_scope/equipment.rs`
- `crates/ai/src/clip_clock.rs`
- `crates/ai/src/clip_timed_tests.rs`
- `crates/ai/src/held_world_participation_tests.rs`
- `crates/ai/src/lib.rs`
- `crates/ai/src/npc_equipment.rs`
- `crates/ai/src/npc_muzzle_tests.rs`
- `crates/ai/src/stance_pose_tests.rs`
- `crates/ai/src/targeting.rs`
- `crates/ai/src/weapon_controller.rs`
- `crates/ai/src/weapon_controller/lifecycle.rs`

Followed adjacent consumers/producers only as needed: graph availability/transitions and compute behavior-step/proposals; controller switching and shared activation timing; canonical registry switch/incarnation/life APIs; real spawn/queue equipment production; NPC settlement/raise; descriptor refresh component semantics. Cross-slice exits S04/S07/S09/S10/S28 were not independently re-reviewed in full.

## Gaps, self-check and operating limits

No required-context or scoped-diff reading gap remains. No Cargo, runtime/render/manual check, source/plan/status edit, commit or subagent was performed. The dynamic outcomes above are source-grounded mental execution, not new empirical test passes. Existing tests were read as behavioral evidence, not claimed executed. The entire feature and unrelated lenses remain outside this report.

Accuracy/completeness self-check completed: rechecked the only reported mismatch against current exact lines and both release/refresh consumers; separated it from executable behavior; checked all 25 counts; checked live AI source equals production target; rejected unproven code concerns instead of promoting them to findings; preserved manual/landing gates.

Final operating check before persistence: ordinary usage allowed; primary 21% remaining (79% used), weekly 72% remaining (28% used). No credits redeemed. Filesystem shows 17 GiB available. No build or cleanup was started.

## Bounded post-fix confirmation — CT-CD01 / AT-CD01

Confirmed fixed in the live comment at `crates/ai/src/attack_turns/lifecycle.rs:84`–`88`. The paragraph now distinguishes retained skipped-snapshot turns (held, counted, no new requests) from turns released by switch/availability reconciliation before that snapshot, whose normal refresh is recorded in the ledger. This matches the already-reviewed producer and skipped-holder ledger consumer. Read the complete current paragraph and its complete comment-only diff; no residual mismatch found in this finding. Accuracy/scope self-check complete: only CT-CD01 was confirmed, with no broader review, Cargo, source change or commit. Operating check: ordinary usage allowed; primary 7%, weekly 70% remaining; no credits redeemed.
