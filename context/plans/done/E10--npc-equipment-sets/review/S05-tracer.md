# S05 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay. Revision 2: context gaps closed on the coordinator's request, and CT-01 re-verified against stage order and research intent.

## Verdict
approve_after_fixes. I traced all three files through the real AI tick, in this order:
1. `weapons.sync`: settled-death cancel, cancel when the incoming weapon is missing, rebuild on revision or life change.
2. `weapons.begin_tick`: replay of the ordered BeginLower and CancelSwitch operations, passive update for every carried weapon, recovery for the hand and built-ins only, then the switch advance.
3. compute.
4. `npc_equipment::apply_switches`: old-owner invalidation, then the graph request, then the clip-event settle.
5. arbitration, then `advance_actor`.

I also traced the real fixed tick (`crates/sim/src/sim/tick.rs`, read in full):
1. Queue drain at `:78`.
2. Movers and movement, :90-218.
3. Trigger stage with bound commands, :219-391.
4. Seams and touch, :392-490.
5. Projectiles, :500-521.
6. Tiers, :522-547.
7. Attack-pool drain at `:555`, then `run_ai` at `:557`.
8. Traps, steering, weapons, statuses, then the death sweep, :596-761.

Nearly every test asserts what its name claims, and several are strongly discriminating. Two 🟡 gaps remain:
- No test drives a trigger-bound (pre-AI) equip through a real tick that has an AI burst.
- The held/down timing test never checks that the swap or raise end did not come early.

Neither is a production-code defect.

## Code findings

### 🟡 Should fix

**S05-CT-01** — `crates/ai/src/clip_clock/queue_resource_tests.rs:81-88`; assertion at :248-258; header at :1-2

Quoted text:
- `let result = crate::run_ai_tick_with_host(registry, &mut scene.runtime, dt, inputs, host); for request in after_ai.drain(..) { registry.queue_npc_equipment_request(request); }`
- In `npc_equipment_queue_resources_dropped_burst_fires_reaction_tick_but_never_apply_tick_onward`: `"a shot due on the reaction's own tick still fires"`
- Header: `"Requests emitted after AI stand for the reaction's own tick, never an early equip."`

Where a reaction's equip request enters the queue, relative to `run_ai` on tick N:
- **Trigger-bound reactions (before AI).** `equipNpc` and `wieldNpc` are consequential bound commands (`crates/sim/src/trigger_bindings/partition.rs:45-46`). `BoundTriggerCommand::NpcEquipment` executes `npc_equipment::queue_request` (`crates/sim/src/trigger_commands.rs:545-547`) inside `trigger_context.bindings.execute_evaluating_impacts` in the trigger stage (`tick.rs:280-302`), which precedes `run_ai` (`tick.rs:557`).
  - `scripting.md:926` confirms this: "consequential steps become bound commands that run inside the fixed tick".
  - `trigger_bindings/tests.rs:2010-2075` shows the queue is written at execution time.
- **Other reactions (after AI on tick N).** These queue after `run_ai`; the AI tick is the same either way, since none queues before AI.
  - Named or by-address dispatch, crossings and frame-end residuals (`scripting.md:926,932`).
  - Player events, "after the tick settles" (`scripting.md:883-884`).
  - `entersLifeState` NPC events (`scripting.md:908`).

Where the queue is drained: only at the next tick's start, `apply_requests` at `tick.rs:78`, before `tick_deferred_effects`. Nothing in `tick.rs` drains it in between. The pre-AI drain at `tick.rs:555` is `apply_attack_pool_requests`, a sibling queue.

How research and the plan define the model:
- `research.md:131` (E-40): "reaction tick N (AI stage proposes the burst's due shot) → tick N+1 start, equip applies".
- `research.md:247`: "Reactions and the AI stage both run inside tick N".
- `plan.md:74` (EQ harness): "sim tick integration through real reactions/group resolution".
- None of them defines "after-AI" as the model for a request.
- S06's `queue_stage_timing_tests.rs:1-2` uses after-AI for effects. There it is the documented model: E-34 (`research.md:125`) names pre-AI and post-AI causes, and that file runs both variants (`:48`, `:136`).

Expected: E-40's trigger-bound case is the one where a reaction precedes AI on tick N. For it, a test shows the shot due at N still fires and no shot fires from N+1 on.

Actual:
- The only inject points are after AI: `full_tick` here, and also `crates/sim/src/sim/npc_equipment/tests.rs:181`, whose `post_movement` hook also runs after `run_ai`.
- On tick N the AI has already fired before the request exists, so the reaction-tick assertion cannot fail.
- A regression that drains equipment requests before AI (for example beside `apply_attack_pool_requests` at `tick.rs:555`) would apply a trigger-bound equip on tick N and suppress the shot. No test would catch it.
- The after-AI model is still faithful for post-AI reaction sources, and the apply-tick half of the test is sound, so this is a coverage gap, not a defect.
- E-40 maps only to this test (`proof-map.md:114`).

Proposed fix: add a pre-AI variant, preferably a real trigger-bound `equipNpc` through `TriggerTickContext`. At minimum, queue the request inside the AI closure before `run_ai_tick_with_host`; that catches a drain inside the AI but not one at `tick.rs:555`. Run it beside the after-AI variant, as S06 does. Reword the header to say that after-AI injection models post-AI reaction sources.

**S05-CT-02** — `crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs:573-590`

Quoted text: `for _ in 0..3 { scene.tick(); } assert_eq!(hand(&scene, enemy), NEXT, "the lower completes while held and living at zero HP");` and later `for _ in 0..3 { scene.tick(); } assert_eq!(phase(&scene, enemy), None, "the raise completes while down and held");`

Sequence:
1. lower = raise = 50 ms, which is 3 ticks each. The NPC is at zero health, with life states bound, and held.
2. Switch begins → tick ×3 → enter `down` → tick ×3.

Expected, per A032 and A033 (pin E-35, "swaps and raises on the same ticks as the same switch run uninterrupted"; `research.md:114,126`): hand FIRST after tick 2, and Raising through tick 5.

Actual: only the endpoints are checked, so an early swap or raise end passes. A033's sole proof is this test (`proof-map.md:82`).

Fix: assert hand FIRST after 2 ticks and phase Raising after 5. Alternatively, use FIRST's recovery to fix the swap tick, as the skipped-tier test does at `:499`.

### 🟢 Nits

**S05-CT-03** — `npc_equipment_runtime_tests.rs:228-265`

For non-zero (lower, raise) pairs, graph and timer are only compared with each other. A double count on the shared settle path (`weapon_controller/switching.rs:151`) would pass both. Absolute ticks are pinned elsewhere: `npc_equipment_reload_tests.rs:333-338`, plus sim parity (`proof-map.md:73`).

Fix: assert the swap and ready tick for each pair.

**S05-CT-04** — `npc_equipment_runtime_tests.rs:207-212`: `assert!(brain.attack_turns.request.is_none(), "a switch requests no turn/token")`

`switch_graph` declares no attack and no token, so this always passes. A027's turn and token proof lives in `brain_programs/equipment/tests.rs` (`proof-map.md:76`).

The same pattern is in `npc_equipment_reload_tests.rs:62,81`. `plan.md:515` already acknowledges it ("switch_graph contains no attacks, so empty-shot/turn assertions there do not prove firing behavior"), and netcode staged tests cover it (`proof-map.md:133,135`).

Fix: drop the vacuous assertion or add an attack.

### Withdrawn

**S05-CT-05 (withdrawn)** — `npc_equipment_reload_tests.rs:445-455`

The burst cancel comes from `refresh_from_descriptor` (`entities/src/components/weapon.rs:415`, reached through `weapon_controller/lifecycle.rs:117-121` on every generation bump). Research pin E-15 (`research.md:106`) names exactly this path: "controller sync (the descriptor refresh cancels execution, as today)". So the test exercises the designed mechanism and the contract outcome, and the finding does not hold.

## Comment drift
- 🟡 `queue_resource_tests.rs:1-2`: the header implies after-AI is where reactions emit. Trigger-bound reactions emit before AI. Covered under S05-CT-01.
- 🟢 Outside scope: stale anchors into `npc_equipment_runtime_tests.rs`. Live `fn` lines are 185, 228, 269, 322, 448, 488, 557. Old L321, L361 and L430 now land inside the overlay's retarget test (322-445).

| Anchor | Should be | Cited at |
|---|---|---|
| L321, built-in fires | L448 | `proof-map.md:66,67,76`; `plan.md:99,100,109` |
| L361, skipped tier | L488 | `proof-map.md:81,83,97`; `plan.md:114,116,130` |
| L430, held/down | L557 | `proof-map.md:81,82,83,86,127`; `plan.md:114,115,116,119,160` |

All other anchors into the three files match the live code:
- runtime L185, L228, L269
- reload L37, L86, L129, L269, L311, L361
- queue L195, L233, L271, L334, L374

The netcode `npc_equipment_reload_tests.rs` anchors are a different file and were not checked.

- Note, not a finding: `entity_model.md:426` ("Decided, not yet built") and `scripting.md:821,844` still describe equipment as unbuilt. The brief defers doc amendments to promotion.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/ai/src/clip_clock/npc_equipment_reload_tests.rs` | +482/−0 | +0/−0 | 1-482 (complete) |
| `crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs` | +502/−0 | +127/−0 | 1-629 (complete, live file) |
| `crates/ai/src/clip_clock/queue_resource_tests.rs` | +433/−0 | +0/−0 | 1-433 (complete) |

Required context, read completely:
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`.
- E10 `index.md` 1-425, `research.md` 1-265, `plan.md` 1-625 (including every dated entry through "S05 partial panel" :620-625), `proof-map.md` 1-53. Rows 54-168 were read through anchor and row greps plus an earlier full-row grep.
- `entity_model.md` §7c, 321-436.
- `scripting.md` §12 Reaction Dispatch Model, 765-935, which covers trigger-bound, named, player-event and NPC-event dispatch and equip/wield group steps.

Producers and consumers read outside scope:
- `crates/sim/src/sim/tick.rs` 1-854 (complete)
- `crates/ai/src/clip_timed_test_fixtures.rs` 1-463
- `crates/ai/src/clip_timed_tests.rs` 1-40
- `crates/ai/src/npc_equipment.rs` 1-109
- `crates/ai/src/weapon_controller.rs` 1-463
- `crates/ai/src/weapon_controller/switching.rs` 1-197
- `crates/ai/src/weapon_controller/lifecycle.rs` 1-240
- `crates/ai/src/clip_clock/wield.rs` 1-129
- `crates/ai/src/lib.rs` 540-847
- `crates/ai/src/brain_programs.rs` 69-71, 200-316
- `crates/ai/src/apply.rs` 236-295
- `crates/entities/src/registry/npc_equipment/switching.rs` 1-321
- `crates/entities/src/components/weapon.rs` 380-489
- `crates/sim/src/sim/npc_equipment.rs` 1-180
- `crates/sim/src/sim/npc_equipment/tests.rs` 175-300, 380-430
- `crates/sim/src/scripting/reactions/npc_equipment.rs` 1-62
- `crates/sim/src/trigger_bindings/partition.rs` 30-60
- `crates/sim/src/trigger_bindings/tests.rs` 1995-2080
- `crates/sim/src/trigger_commands.rs` (grep: 112, 279, 545-547)
- `crates/scripting-core/src/reaction_dispatch/primitive_dispatch.rs` 40-56
- `crates/scripting-core/src/reaction_dispatch/mod.rs` 400-420
- `crates/sim/src/sim/weapon_stage/switching.rs` 1-75
- `crates/sim/src/sim/weapon_stage.rs` 25-60
- `crates/sim/src/sim/reload.rs` 89-111
- `crates/ai/src/clip_clock/queue_stage_timing_tests.rs` 1-12, 40-100
- Grep-level only: `weapon_stage/state.rs` Expired rows.

## Reading gaps
- Not read: `networking.md` snapshot ordering and version gates; `resource_management.md` §7; `scripting.md` §2, §11 and the hot-reload sections; `entity_model.md` §2 and §4. My trace relies on the brief's Decisions and Acceptance for those.
- `proof-map.md` 54-168 was read by grep, not by a bounded full read.
- Not read: S06's `queue_stage_timing_tests.rs` beyond 1-12 and 40-100, `graph_eval`, compute decide and row-skip code, `attack_turns` arbitration, `npc_equipment.rs` (the registry) outside `switching`, and the netcode lifecycle and reload tests (only cited by the proof map).

I took these on trust: the fixture's first tick seats idle→draw on tick 0, the clip-clock entry window (time = k·DT after entry), and `reaches_millisecond_boundary(0, 0)` returning true for a parked lower.

## What's done well
- The overlay retarget test (`:322-445`) fails for both lower durations if old-owner invalidation runs after the new request. It also pins single advance and no restart of the captured lower, plus a full unadvanced raise at the swap.
- The skipped-tier test uses FIRST and NEXT recovery to fix exact swap ticks and to exclude span catch-up (`apply.rs:251`).
- The wield-then-equip test catches a lost BeginLower replay (operations are replayed in order, `registry/npc_equipment/switching.rs:29-35`) through `executing_attack` and magazine checks.
- The remove/re-add test checks incarnation-based freshness against a kept peer.
- The corpse-raise case drives settle and raise with no AI call between them, through `life_revision`.
- The live-alias reload test has a real out-of-range control before the edit (`plan.md:505`).

## Self-check
- Each finding cites live file:line text I read. Stage order was re-checked by reading `tick.rs` in full and following the trigger-bound `equipNpc` path from the partition table to execution and the queue write.
- CT-01 was narrowed after checking research (E-40, :247) and S06's documented effect model. CT-05 was withdrawn against E-15. CT-04 notes the plan already acknowledges the reload part.
- Every cited anchor into the three files was checked against the live `fn` lines.
- No tests or Cargo were run, and I claim no runtime evidence. Already-resolved findings are not re-reported.
- This report was returned for the coordinator to save; this session is read-only.

**Memory:** none used. The snapshot was empty and nothing in memory bore on this review.
