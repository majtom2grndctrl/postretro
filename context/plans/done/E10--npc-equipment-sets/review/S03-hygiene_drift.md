# S03 — Hygiene + Drift

## Summary

Reviewed the AI equipment controller/lifecycle slice at production target `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30`, checking current source at `0fcf4cf43`. All 25 scoped paths and 1,477 changed lines were read. No code finding in this breadth lens. Request two comment corrections: both live comments describe ownership/order that the implementation changed. This is not a whole-feature correctness approval; M01–M03 remain outstanding and blocking, as do the coordinator's remaining review/preflight/landing gates.

## Code findings

No must-fix, should-fix or nit code finding substantiated. No unsafe/GPU boundary violation, orphan TODO/stub, accidental extraction change or unhandled recoverable panic was found in the scoped changes. This read-only review ran no Cargo or runtime checks and makes no new test-pass claim.

## Comment drift findings

Severity below follows the assigned drift rubric: red means the live text would mislead an agent now. These are documentation corrections, not identified runtime failures.

### 🔴 S03-HD-01 — Header incorrectly puts all resource/timing transitions after apply validation

Location: `crates/ai/src/weapon_controller.rs:4`–`5`.

Exact live text:

> Target selection remains in compute. Resource/timing transitions use sim's
> shared executor only after apply rechecks the actor and selected target.

Concrete sequence: an NPC is down or held while a timed weapon switch is running. Expected implementation contract: passive resources, in-hand recovery and the shared switch machine advance every fixed tick, before compute/apply, despite the absent actionable target. Actual code satisfies that contract; the header instead tells the reader those transitions require later actor/target revalidation.

Producer/consumer proof: `crates/ai/src/lib.rs:646`–`651` calls controller sync and `begin_tick` before compute; `weapon_controller/lifecycle.rs:187`–`199` replays operations, advances passive resources/recovery, clears clip ownership for held/quiescent actors and advances the shared switch. `weapon_controller/switching.rs:112`–`114` invokes sim's shared machine advance. The firing call remains separately in `apply.rs:593`, after apply's actor/target checks. The changed lifecycle therefore makes the broad “only after apply” statement materially wrong.

Fix: narrow the header to shot/activation execution after apply validation, and state that resources, recovery and switch timers advance at the fixed-tick boundary. Retain target selection in compute.

### 🔴 S03-HD-02 — Projectile-resolution comment names a controller consumer that was removed

Location: `crates/ai/src/brain_programs/projectile_attacks.rs:80`–`82`.

Exact live text:

> Several named graph attacks may reference one physical weapon. Share
> its retained descriptor identity so controller sync sees replacement
> only when the descriptor generation changes, never when the alias does.

Concrete state: two graph attack aliases resolve the same weapon. Expected documentation: this local Arc sharing deduplicates retained tuning among resolved attacks; controller refresh identity comes from its own generation-scoped catalog. Actual comment instead claims these local Arcs govern controller sync.

Producer/consumer proof: the scoped diff removes `ResolvedProjectileAttack::descriptor()` and the controller's former use of it. Current `weapon_controller/lifecycle.rs:16`–`30` constructs an independent `self.descriptors` map with `Arc::new(weapon.clone())` on generation changes; `:107`–`119` iterates that catalog and uses its Arcs for refresh comparisons. The local map at `projectile_attacks.rs:83`/`:99`–`104` now shares tuning only within the resolved-attack table. An agent following the comment could preserve or change the wrong identity boundary when repairing refresh behavior.

Fix: describe local sharing among bound attacks, removing the controller-sync rationale; describe the generation-scoped controller identity at its actual catalog if needed.

## Coverage and extraction checks

Complete exact dispatch packet, full `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`, project model guidance, and full E10 `index.md`, `research.md`, current `plan.md` were read. Dense/truncated outputs were reread in smaller bounded ranges; truncated text was not counted as read. Routed contracts read include entity equipment/selection, weapon state/resources/mounts, life-state settlement and clip/switching sections, plus scripting equipment declarations/facts/group steps/NPC life states and IR scope rules.

All scoped paths, with their full target diffs:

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

Git numstat independently confirms the packet's exact 25-path set and 1,477 changed-line total. Current AI source has no changes after the production target. Adjacent `weapon_controller/switching.rs`, controller/header/callers, full projectile-resolution module, binding refresh and sim activation timing were read to substantiate findings. Scope clauses covered: carries/wields and attack readiness, implicit fallback, held/down/death retention, binding/guard refresh, turn arbitration and extracted lifecycle wiring.

Compared old/new extraction bodies and wiring rather than assuming purity. Existing BindingScope body is identical modulo whitespace after removing the newly added equipment arms; module registration/import visibility preserves the existing namespace. Lifecycle `remove_actor`, `cancel_actor`, `executing_attack`, `active_weapon` and `cancel_activations` bodies compare identical modulo whitespace against the baseline. Old/new sync and begin_tick were read as intentional behavioral changes; controller module registration, new descriptor/equipment keys and tick/graph-start call sites were reviewed.

## What's done well

- The extraction retains existing read/cancel behavior while making the changed lifecycle responsibility explicit.
- The guard allocation proof arms the real allocation probe after binding and checks observable carries/wields predicates across stable refreshes.
- The two-rifle fixture migration preserves muzzle geometry with an explicit sampled animated-pose equivalence proof instead of silently changing near-cover regressions.

## Self-check and limits

Both drift findings were reread from current on-disk source and backed by live producers/consumers. Neither reports already-fixed first-wave documentation. No other lens was reviewed; no source, plan or status edits, builds, commits or subagents were used. Only this report is written. No required-context or scoped-diff read gap remains. The intentional validation gaps are runtime execution, deeper cross-slice correctness and M01–M03 manual rendered/conditioned-co-op proof, which this review does not replace.

Final observed account state at report persistence: primary 29% remaining, weekly 73% remaining, ordinary usage allowed; no credit redemption. Free disk: 17 GiB. No quota stop.

## Bounded post-fix confirmation — 2026-12-17

Both findings are resolved in current on-disk comments. HD-01 now reads: “Target selection remains in compute. Shot and activation execution follows apply's actor and target validation. Resources, recovery, and switch timers advance at the fixed-tick boundary.” This accurately separates the previously reviewed fixed-tick lifecycle from apply-time execution. HD-02 now reads: “Several named graph attacks may reference one physical weapon. Share one retained descriptor Arc across those bound attacks, so their resolved tuning reuses the same weapon descriptor.” This accurately describes the local sharing and removes the obsolete controller consumer claim.

Read only these two live comments and their diffs for confirmation. Both diffs contain comments only; no residual HD-01/HD-02 issue or new code finding. Accuracy/completeness self-check complete for this bounded confirmation. No Cargo, commit or other edits; central validation belongs to root. M01–M03 remain outstanding. Confirmation quota: 8% primary remaining, 70% weekly remaining, ordinary usage allowed; no credits redeemed.
