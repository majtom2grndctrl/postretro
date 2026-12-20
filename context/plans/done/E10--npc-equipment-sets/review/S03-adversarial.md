# S03 — Adversarial tester

**No substantiated runtime/code finding.** One separate live comment drift is reported below. This is source-traced adversarial review, not an executed test pass or whole-feature approval.

## Scope and context

- Lens: Adversarial Tester only, AI equipment controller and lifecycle.
- Production target: `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30`.
- Live source: HEAD `0fcf4cf43`, branch `codex/e10-npc-equipment-sets`. Git reports no `crates/ai` difference between the target and HEAD. HEAD includes first-wave documentation/example corrections and review artifacts; it is not metadata-only.
- Complete exact dispatch packet and full required `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, E10 `index.md`, `research.md` and current `plan.md` read in bounded chunks. Every initially truncated required read was reread in smaller chunks.
- Routed reads covered entity-model weapon state/resources/equipment/selection, NPC behavior/tiers/turns/life states/clip switching, and scripting equipment declarations/facts/steps/NPC life states.
- All **25 scoped paths / 1,477 target changed lines** read completely, including both deleted and added bodies for extractions. Independent Git numstat check returned `paths 25 changed_lines 1477 exact_path_match True`.
- No Cargo, source/plan/status edits, commits or subagents. Only this report was written.

## Adversarial code findings by severity

🔴 must fix: none substantiated.  
🟡 should fix: none substantiated.  
🟢 nit: no code finding.

## Concrete edge traces

These are concrete source traces; no test execution is claimed.

| Input/state/sequence | Expected versus actual traced behavior |
|---|---|
| Present canonical equipment with no carried weapons; evaluate weapon and contact attacks | Expected weapon unavailable, contact available. Actual `brain_programs/equipment.rs:108` reads the empty canonical list without implicit fallback; `brain_programs/projectile_attacks.rs:141` permits contact and requires resolved wielded identity for a weapon attack. |
| No canonical component, or duplicate canonical name whose first descriptor is a non-weapon | Expected native fallback and first-descriptor lookup remain consistent. Actual `brain_programs/equipment.rs:33` keeps the first descriptor; `weapon_controller/lifecycle.rs:23` matches it. The full added fallback/shadow regression at `brain_programs/equipment/tests.rs:194` was read. |
| A valid script no-op changes no revision; a graph Wield row evaluates on the apply tick and next tick | Expected script wins only its tick. Actual `brain_programs/equipment.rs:79` refreshes host/script tick outside revision-cached identity copying; `:127` rejects matching-tick graph entry. The no-revision priority regression at `brain_programs/equipment/tests.rs:181` was read. |
| Request the hand weapon, running target, built-in, uncarried or removed descriptor; separately retarget mid-lower/mid-raise | Expected no duplicate or invalid start, shared player admission. Actual `brain_programs/equipment.rs:127` and `weapon_controller/switching.rs:155` filter identities and call the shared request predicate at `crates/sim/src/sim/weapon_stage/switching.rs:17`. Active Wield survival is intentionally distinct from entry admission at `equipment.rs:145`. |
| Graph starts a zero-duration switch; alternatively retarget an existing lower after its tick advance | Expected one lower advance on the start tick and no same-tick raise advance. Actual `npc_equipment.rs:30` starts after decision settlement; `weapon_controller/switching.rs:155` skips a duplicate advance for an existing lower. `:90` swaps and begins raise without advancing it. The shared component expiry helper is `crates/sim/src/sim/weapon_stage/switching.rs:42`. |
| Leave/re-enter the same Wield activity while waiting for a late clip event; alternatively down or hold the NPC | Expected the old entry cannot keep clip ownership. Actual `npc_equipment.rs:44` invalidates on entry depth/reseat/flinch/interruption. `weapon_controller/lifecycle.rs:196` clears ownership when held/quiescent, and timer fallback settles the lower. Adjacent `clip_clock/wield.rs:27` reads the reached window without changing attack latches. |
| Outgoing hand burst is in flight when switching starts, with a carried built-in weapon beside it | Expected outgoing cancellation before that tick's shot, built-in eligibility retained. Actual ordered BeginLower replay at `weapon_controller/switching.rs:45` cancels the origin only; `lib.rs:829` switches before arbitration/apply; ready gates at `weapon_controller.rs:161` and `:233` exclude switching hand weapons and permit carried built-ins. |
| Drop then re-add one carried identity before sync, keeping another identity | Expected fresh removed instance, retained peer. Actual producer `crates/entities/src/registry/npc_equipment.rs:172` retires/reassigns per-item incarnations; consumer `weapon_controller/lifecycle.rs:98` rejects old incarnations and constructs fresh components. Ordered lower/cancel operations replay before timers. |
| Down, held or living-zero-HP NPC owes recovery or is switching, then revives/releases | Expected retained resources, every-tick passive/switch/hand recovery and frozen holstered recovery. Actual `weapon_controller/lifecycle.rs:32` retires on settled death, while `:174` advances this work independently of decide tier. `apply.rs:281` retains an unsettled controller while cancelling invalidated execution. |
| Lower expires on a pre-/post-AI killing-hit tick; later corpse raises between AI calls | Expected death-tick advance until sweep, then fresh raised state. Actual settlement helper `crates/entities/src/registry/npc_lifecycle.rs:115` reads the death latch; `weapon_controller/lifecycle.rs:42` cancels settled projection. Raise reset at `npc_lifecycle.rs:229` increments equipment life revision, consumed at `weapon_controller/lifecycle.rs:78` even without an intervening corpse AI call. |
| Genuine incoming descriptor deletion during lower or raise; alternatively outgoing deletion with a future clip swap | Expected retained canonical names/hand, no stuck component switch. Actual `weapon_controller/lifecycle.rs:57` checks lower target versus raising hand and cancels projection; reconciliation drops absent private components. Adjacent `weapon_controller/switching.rs:112` swaps immediately when the outgoing component is absent. Deferral itself belongs to another slice. |
| A turn-holding dormant NPC receives a script switch on a skipped tick | Expected release without waiting for decide. Actual `lib.rs:652` refreshes after timers and releases switch turns before skipped snapshots; `weapon_controller/switching.rs:18` removes unavailable turns; `attack_turns/lifecycle.rs:265` records their refresh. Runtime invariant holds; the comment below does not describe the exception. |

## Live comment drift, separate from code findings

**S03-AT-CD01 — 🟢 nit in this adversarial report: skipped-holder comment omits switch-driven turn endings.**

Location: `crates/ai/src/attack_turns/lifecycle.rs:84–86`. Exact current text:

> A holder the schedule skipped this tick (`skipped`) stays: its turns hold  
> and count against their pools, none ends or starts a refresh, and it  
> requests nothing until it runs again.

Concrete input: an existing turn holder is dormant, a script switch starts at tick start, and the scheduler skips this tick. The pre-snapshot `release_switch_turns` producer removes the unavailable hand-weapon turn, then `attack_turns/lifecycle.rs:265–272` records its refresh. Expected documentation must qualify ordinary schedule retention with this switch-driven release exception. Actual runtime behavior is correct; the explanation is stale.

Proposed fix: qualify the quoted comment. No code change proposed and no runtime defect inferred. Coordinator may reconcile comment severity under its hygiene rubric independently.

## Coverage and gaps

Every dispatched path read:

```
crates/ai/src/ai_tests.rs
crates/ai/src/apply.rs
crates/ai/src/attack_turns/lifecycle.rs
crates/ai/src/attack_turns/tests/tick/lifetime.rs
crates/ai/src/attack_turns/tests/tick/mod.rs
crates/ai/src/attack_turns/tests/tick/queued_rows.rs
crates/ai/src/attack_turns/tests/tick/refresh.rs
crates/ai/src/attack_turns/tests/tick/reload.rs
crates/ai/src/brain_programs.rs
crates/ai/src/brain_programs/equipment.rs
crates/ai/src/brain_programs/equipment/tests.rs
crates/ai/src/brain_programs/projectile_attacks.rs
crates/ai/src/brain_scope.rs
crates/ai/src/brain_scope/binding.rs
crates/ai/src/brain_scope/equipment.rs
crates/ai/src/clip_clock.rs
crates/ai/src/clip_timed_tests.rs
crates/ai/src/held_world_participation_tests.rs
crates/ai/src/lib.rs
crates/ai/src/npc_equipment.rs
crates/ai/src/npc_muzzle_tests.rs
crates/ai/src/stance_pose_tests.rs
crates/ai/src/targeting.rs
crates/ai/src/weapon_controller.rs
crates/ai/src/weapon_controller/lifecycle.rs
```

Adjacent reads were limited to this named flow: AI switching, clip Wield timing, graph availability, canonical switching/incarnation/life reset and shared component switch helpers. This does not replace S09 registry, S10 mode resolution, S04 switching, S07 graph or S28 queue reviews.

No required-context or scoped-diff reading gap remains. Validation gap: no executable adversarial reproduction, Cargo, rendered run or conditioned co-op session was permitted/performed. Scoped tests were read, not rerun. **M01–M03 remain outstanding and unchanged.** No preflight or landing claim.

Self-check completed: exact path/count coverage, current AI source equivalence to target, concrete producer/consumer evidence, independent comment wording/severity separation, and no unauthorized mutations. No unsupported hypothetical was promoted into a code finding.

Final checkpoint: **17% primary remaining**, **72% weekly remaining**, ordinary usage allowed; no credits redeemed. Final disk check **17 GiB free**; no build or cleanup.
