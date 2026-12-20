# S05 — Hygiene + Drift

## Summary

Complete breadth/hygiene-and-drift pass; no substantiated code or comment-drift findings. Reviewed production baseline `cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30` plus current S04 regression overlay at HEAD `9e7c2663b`. This is one completed lens in a partial S05 panel; independent depth remains pending and no S05/feature approval is inferred.

## Code findings

None at must-fix, should-fix or nit severity. The tests exercise Postretro state, physical projectile proposals, retained resources, real AI ticks, and the actual fixed-tick queue boundary. Control bursts prove later shots exist before cancellation is tested. Reload tests distinguish direct descriptor-generation/controller tests from staged-removal/visual-deferral proof elsewhere. No vacuous branch assertion, orphan TODO/stub, GPU dependency, unsafe block, wall-clock dependence or recoverable production panic was substantiated within this breadth scope.

## Comment drift

None at red, yellow or green severity. The live reload header explicitly says “Descriptor-generation changes through actual AI ticks. Staged-commit tests separately prove which removed descriptors survive visual deferral.” It accurately limits these direct-descriptor tests. Queue header reads “Queue application crosses the real fixed-tick start and AI callback. Requests emitted after AI stand for the reaction's own tick, never an early equip.” The full_tick helper matches that ordering: it runs real AI, then queues the supplied requests, and the next sim tick applies them before deferred effects. The new live regression comment names the actual old-entry/new-owner bug and its assertions observe a real graph transition and retained source. No current misleading cross-reference or obsolete consumer claim found.

## Exact scope and coverage

Read the complete exact `/private/tmp/e10-review-briefs/S05-hygiene_drift.md`, including full code-review checklist and hygiene/drift instructions. Retained the previously completed full S03/S04 reads of the mandatory architecture index, development/testing/comment/context-style guides, model guidance, complete E10 brief/research/plan and routed weapon/equipment/clip/life/scripting contracts. Git confirms no intervening changes to the durable library, E10 brief or research. Read the added plan S04 finding/repair/closure and prior S03 compile-closure handoff sections; owner Decisions and Acceptance remain unchanged.

All scoped baseline changes are new files, so reading their complete current bodies covers every baseline added line as well as the verified insertion-only overlay:

| Path under `crates/ai/src/clip_clock/` | Baseline additions/deletions | Overlay additions/deletions | Complete live range read |
|---|---:|---:|---|
| `npc_equipment_reload_tests.rs` | 482 / 0 | 0 / 0 | 1–482 |
| `npc_equipment_runtime_tests.rs` | 502 / 0 | 127 / 0 | 1–629 |
| `queue_resource_tests.rs` | 433 / 0 | 0 / 0 | 1–433 |

Git numstat independently verified 1,417 baseline changed lines plus 127 current overlay lines, total 1,544 live lines. No truncated output counted as read. Complete runtime overlay was read as current source, including actual draw→draw_c transition, third weapon changed from built-in to handheld on this rig, both lower durations, captured timer, delayed event ownership, swap and unadvanced full raise assertions. The overlay does not replace baseline proof review.

Necessary adjacent producer/consumer coverage: read the exact current `ai/npc_equipment.rs` caller diff against baseline, confirming source invalidation precedes accepted entry and final fallback depends on current unavailable timing. Retained complete S03/S04 caller/controller/snapshot/shared-machine/registry-operation reads remain applicable. Newly read clip fixture `rig`/event/state construction and `Scene::{new,spawn,tick,tick_with_impact,enter,brain}` confirm synthetic authored inputs feed the real AI entry and generation/tier seams. Read sim tick's equipment-apply/deferred-effect ordering and AI callback location. Complete scoped helpers `tick_reload_run`, `tick_run`, `full_tick_with_after_ai_effect`, switch/queue builders and control traces were read.

Clauses covered: clip/timer start and ready ticks; accepted retarget/source and captured lower; built-in availability; skipped tier passive/recovery behavior; held/down/delayed-down/settled-death reset; missing incoming/outgoing identity retention; live alias/mode repoint and retained graph; captured lower/raise/recovery across generation change; mode projectile removal during a real pending burst; kept/dropped queue bursts and reaction/apply timing; remove/re-add freshness; wield→equip cancellation; retained modal state/recovery across switches. No required-context, scoped-line or necessary-consumer read gap remains for this lens.

## What's done well

- The dropped-burst test derives its reaction tick from a successful three-shot control and proves both the allowed reaction-tick shot and later absence.
- The live-alias reload test establishes an unspent new-entry control outside the old gun's range before asserting immediate new weapon/mode use.
- The new retarget regression observes actual graph entry, new source retention, expiry parking and the incoming full raise, including a zero-lower case.

## Self-check and limits

Checked complete per-file ranges/counts, baseline-versus-overlay distinction, live comment accuracy, helper/caller semantics and the limits of direct native fixtures before concluding. No invented findings, source/plan/status edits, Cargo, commits or subagents. Only this report is written. Tests were read, not executed; plan-recorded passes are not new reviewer execution. No staged-load, rendered/co-op or whole-feature inference. Independent depth review, remaining slices/seam tracers, fix/preflight work, M01–M03 manual proof and explicit landing approval remain open.

Latest pre-report observation: primary 10% remaining, weekly 55% remaining, ordinary usage allowed; disk 17 GiB. No quota stop or credit redemption.
