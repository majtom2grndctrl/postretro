# S05 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. I traced all three files through the real AI tick in this order:
1. `weapons.sync`
2. `weapons.begin_tick` (operation replay, then passive regen and recovery for the hand and built-ins, then the switch advance)
3. compute
4. `npc_equipment::apply_switches` (clearing the old owner, the graph request, the clip-event settle)
5. `advance_actor`

I also traced the real fixed-tick boundary, where `npc_equipment::apply_requests` runs at `tick.rs:78`, before the trigger stage and before `run_ai`. Almost every test checks what its name claims, and several are well designed:
- The FIRST recovery value of 950 fixes the skipped-tier swap tick.
- The `executing_attack` check in the wield-then-equip test catches a lost cancel.
- The overlay retarget test fails for both lower durations if the S04-CT-01 bug comes back.

Two 🟡 gaps:
- The queue harness cannot prove that the reaction-tick shot fires against a same-tick early drain.
- The held/down timing test never checks that the swap or raise end did not come early.

## Code findings

### 🟡 Should fix

**S05-CT-01** — `crates/ai/src/clip_clock/queue_resource_tests.rs:81-88`

Quoted text:
- `let result = crate::run_ai_tick_with_host(registry, &mut scene.runtime, dt, inputs, host); for request in after_ai.drain(..) { registry.queue_npc_equipment_request(request); }`
- In `npc_equipment_queue_resources_dropped_burst_fires_reaction_tick_but_never_apply_tick_onward` (:248-252): `"a shot due on the reaction's own tick still fires"`
- Header (:1-2): `"Requests emitted after AI stand for the reaction's own tick, never an early equip."`

Sequence:
1. Reaction tick N = `control[1]`. The 2nd burst shot is due at N's AI stage.
2. Real trigger reactions dispatch inside the trigger stage (`crates/sim/src/sim/tick.rs:270-349`). That is before `apply_attack_pool_requests` and `run_ai` (`tick.rs:553-557`). `research.md:247` relies on exactly this: "Reactions and the AI stage both run inside tick N".
3. The harness pushes the request only after `run_ai_tick_with_host` returns.

Expected: the test models a request queued before the AI stage of tick N. It should fail if any drain is added between the trigger stage and AI. `apply_attack_pool_requests` at `tick.rs:553` is exactly such a drain site, for a sibling queue.

Actual: on tick N, AI has already proposed and fired the shot before the request exists. The `len() == 1` and `hand == FIRST` assertions at tick N therefore hold whatever the drain order is. The reaction-tick half of A065 (pin E-40) is self-fulfilling. The apply-tick half is still covered by the later assertions.

Two more weaknesses:
- In both burst tests, no control shot falls due on the apply tick N+1. Shots are 3 ticks apart and the apply is at `control[1]+1`, so the "never apply tick" assertion at N+1 itself sees no due shot.
- The header comment wrongly implies that after-AI is where reactions emit.

Proposed fix:
- Queue the request ahead of the AI stage on tick N: through a real trigger reaction, or at least before the attack-pool drain.
- Choose a reaction tick that puts a control shot on the apply tick.
- Correct the header comment.

**S05-CT-02** — `crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs:573-590`

Quoted text: `for _ in 0..3 { scene.tick(); } assert_eq!(hand(&scene, enemy), NEXT, "the lower completes while held and living at zero HP");` and later `for _ in 0..3 { scene.tick(); } assert_eq!(phase(&scene, enemy), None, "the raise completes while down and held");`

Sequence:
1. lower = raise = 50 ms, which is 3 ticks each. The NPC is at zero health and held.
2. Switch begins → tick ×3 → enter `down` → tick ×3.

Expected, per A032 and A033 (pin E-35, "swaps and raises on the same ticks as the same switch run uninterrupted"): the hand is still FIRST after tick 2 and Raising until tick 5.

Actual: only the endpoints are checked. A double advance, or a swap at tick 1 or 2 for a held or quiescent NPC, would pass. The proof map cites this test as A033's sole proof (`proof-map.md:82`).

Proposed fix: assert hand FIRST after 2 ticks and phase Raising after 5. Alternatively, pin it as the skipped-tier test does (:499): FIRST recovery equal to 1000 − 3·DT·1000, which only holds if the swap is on tick 3.

### 🟢 Nits

**S05-CT-03** — `npc_equipment_runtime_tests.rs:228-265`, `npc_equipment_runtime_missing_swap_graph_and_timer_requests_count_start_tick_once`

The test pins absolute ticks only for (0,0), where counting the start tick twice is invisible. For (50,100) and (100,50) it compares graph against timer only. A shared double count would pass, for example if `settle_switch`'s `advance_switch(registry, id, 0.0, …)` (`weapon_controller/switching.rs:151`) advanced by dt; both scenes go through that path. The absolute count is pinned elsewhere: `npc_equipment_reload_tests.rs:333-338` ("captured 50ms lower still ends on its third tick").

Fix: assert the expected swap and ready tick per pair, so the name holds on its own.

**S05-CT-04** — vacuous assertions in graphs without attacks
- `npc_equipment_runtime_tests.rs:207-212`: `assert!(brain.attack_turns.request.is_none(), "a switch requests no turn/token")`. `switch_graph` declares no attack or token, so no request can exist. This does not prove the A027 claim, which is proven elsewhere (`brain_programs/equipment/tests.rs`).
- The same applies to `npc_equipment_reload_tests.rs:62` (`projectile_spawns.is_empty()`) and :81 (`!holds_any()`).

Fix: drop these assertions, or add an attack and token so they discriminate.

**S05-CT-05** — `npc_equipment_reload_tests.rs:445-455`: `"no unavailable activation survives to apply"`

Trace: generation 0→1 makes `AiWeaponControllers::sync` rebuild every descriptor `Arc` (`weapon_controller/lifecycle.rs:16-31`). Every carried weapon then refreshes with `refresh_from_descriptor` (:117-121), which calls `self.cancel_activation()` unconditionally (`entities/src/components/weapon.rs:415`, behavior that predates E10). So the burst cancels on any reload, available or not. The availability cancel at `lifecycle.rs:149-157` is never reached here, because `attack_name` was already cleared at :120.

The contract outcome (A100) is still proven. The message overstates what the test isolates.

Fix: reword the message, or add a reload without a generation bump, so the availability path is what decides.

## Comment drift
- 🟡 `queue_resource_tests.rs:1-2` "Requests emitted after AI stand for the reaction's own tick". Trigger-stage reactions emit before AI. Covered under S05-CT-01.
- 🟢 Outside scope, but caused by this slice's overlay: `proof-map.md` links the runtime tests by stale line numbers. Examples:
  - :66 and :67 link `npc_equipment_runtime_tests.rs#L321` for the built-in test; live L321 is the retarget regression comment, and the built-in test is at L447.
  - `#L361` (skipped tier) is now L488.
  - `#L430` (held/down) is now L557.
  - The same stale anchors appear at :76, :81-83 and :97.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/ai/src/clip_clock/npc_equipment_reload_tests.rs` | +482/−0 | +0/−0 | 1-482 (complete) |
| `crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs` | +502/−0 | +127/−0 | 1-629 (complete, live file) |
| `crates/ai/src/clip_clock/queue_resource_tests.rs` | +433/−0 | +0/−0 | 1-433 (complete) |

Required context read: `context/lib/index.md` (complete), `development_guide.md` (complete), `testing_guide.md` (complete), E10 `index.md` (complete), and `entity_model.md` §7c "Equipment and switching" paragraph (:426).

Producers and consumers read outside scope:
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
- `crates/sim/src/sim/weapon_stage/switching.rs` 1-75
- `crates/sim/src/sim/weapon_stage.rs` 25-60
- `crates/sim/src/sim/reload.rs` 89-111
- `crates/sim/src/sim/tick.rs` 60-100, 255-300, 486-500, 545-575
- Grep-level only: `state.rs` Expired rows, `proof-map.md` rows for this slice, `research.md` lines 131, 161, 247.

## Reading gaps
- `research.md` and `plan.md` were not read whole; I only grepped for E-40, after-AI and the test names. Later dated plan entries were not checked.
- These governing sections were not read: `entity_model.md` §2, §4 and §7c beyond line 426; `scripting.md` §2, §11, §12 and hot reload; `networking.md` snapshot ordering and version gates; `resource_management.md` §7. My trace relies on the E10 brief's Decisions and Acceptance instead.
- Not read: `tick.rs` outside the ranges above, the `graph_eval` and `compute` decide and row-skip code, `attack_turns` arbitration, `queue_stage_timing_tests.rs`, and `npc_equipment.rs` (the registry) outside the `switching` submodule.

I took these on trust: that the fixture's first tick seats the idle→draw row on tick 0, the clip-clock entry window (time = k·DT after entry), and `reaches_millisecond_boundary(0, 0)` returning true for a parked lower.

## What's done well
- `npc_equipment_runtime_graph_retarget_keeps_new_clip_owner_and_captured_lower` fails with either lower duration if old-owner clearing happens after the new request. It also checks single advance and no restart of the captured lower, plus a full unadvanced raise at the swap.
- The skipped-tier test uses recovery values to fix exact swap ticks and to exclude span catch-up (`apply.rs:251` scales dt by span; the test proves recovery does not).
- The wield-then-equip test catches a lost BeginLower replay through `executing_attack` and magazine checks.
- The ordered remove/re-add test checks incarnation-based freshness against a kept peer.
- The corpse-raise case exercises a settle and a raise with no AI call in between, through `life_revision`.

## Self-check
- Every finding cites live file:line text I read.
- The sequences come from reading code, not from execution. I ran no tests or Cargo, and claim no runtime evidence.
- Findings already resolved upstream (S04-CT-01 and others) are not re-reported; the overlay test now covers S04-CT-01.
- This report was not written to the brief's path, because this session is strictly read-only. The coordinator must save it there.

**Memory:** none used. The memory snapshot was empty and nothing in memory bore on this review.
