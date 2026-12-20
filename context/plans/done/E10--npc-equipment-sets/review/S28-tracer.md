# S28 — Tracer

Reviewer: independent tracer lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve_after_fixes.** I traced the flow from end to end: frame-end reaction → `queue_npc_equipment_request` → `begin_tick` (host tick advances) → `recharge_defense_layers` → `apply_requests` (tick.rs:78, before `tick_deferred_effects`, mover crush and every other impact) → `equip`/wield admission → canonical items, the ordered `NpcWeaponOperation`s, the script stamp and the mount worklist → AI `sync` → `begin_tick` replay and switch advance → `refresh_equipment_state` → decide.

The following match the brief and pins E-5, E-8, E-17, E-20, E-25, E-32, E-36 and E-37:
- reaction ordering;
- the silent skips for stale and settled subjects;
- the missing-set warning;
- player-rule wield admission at zero elapsed lower;
- the cancel and keep-hand rules on equip;
- remove/re-add incarnations;
- the script-wins stamp on every applied step, no-ops included;
- one start-tick count.

One should-fix: a reload-reachable layer path where the equip neither fills nor applies the changed capacity on the apply tick. One test-strength nit, and one owner-reading question.

## Code findings

### 🟡 Should fix

**S28-CT-01** — `crates/sim/src/sim/npc_equipment.rs:135-167`

Quoted live text:
```rust
.and_then(|entry| match &entry.capacity {
    NumberOrIr::Literal(capacity) => Some(*capacity),
    NumberOrIr::Ir(_) => None,
});
if let Some(capacity) = capacity
    && layer.capacity != capacity
{ layer.capacity = capacity; layer.value = capacity; layer.refill = Default::default(); }
```

Sequence:
1. An instance wears set S with override `armor: 100` on a literal base layer.
2. A valid hot reload edits S's body to drop that override and changes armor's base capacity to an expression. The live instance keeps its worn 100 by design (plan.md:507; `refresh_plan/equipment.rs:205-243`; `defense_parameters.rs:391-402`).
3. A reaction queues `equip(S)`. On tick N+1:
   - `recharge_defense_layers` runs first (tick_start.rs `begin_tick`, then recharge, then `simulate_started…`). Its `evaluate_at_tick_start` skips the capacity because the canonical override is still present.
   - `apply_requests` → `equip`: `items.layer_capacities` lacks armor and the base is `Ir`, so `capacity = None`. The layer stays at 100 and its value (say 60) is unchanged.
   - `replace_npc_equipment_items` then removes the override.

**Expected** (brief, Runtime equip: "a layer whose capacity the equip changes arrives full at its new capacity"; pin E-2/A079: every hit from the apply tick on drains the post-equip stack): armor moves to the expression's capacity, full, on N+1.

**Actual:** hits on N+1 drain the old 60/100 layer. At N+2 tick start, `evaluate_into` sets the expression capacity and `settle()` applies `value.min(capacity)` with `refill = None`. If the expression gives 150, the layer reads 60/150, never full. The change also lands one tick late.

Only `grant.rs:80` calls `evaluate_capacity`. Nothing re-evaluates at apply.

**Proposed fix:** in `equip`, after `replace_npc_equipment_items`, for each live layer whose old items carried an override that the new items lack and whose base capacity is `Ir`:
1. Evaluate its capacity now through `registry.defense_parameters()` (`evaluate_capacity` now sees no override).
2. Set `value = capacity` (or mark `LayerRefill::Fill` and settle that layer).

Add a regression in `sim/npc_equipment/tests.rs` that pairs the staged reload with a later equip.

### 🟢 Nits

**S28-CT-02** — `crates/sim/src/sim/npc_equipment/tests.rs:188`, `crates/sim/src/sim/npc_equipment/impact_mount_tests.rs:243`

Quoted live text:
- `for groups in [vec![2], vec![1, 1], vec![0, 1, 0, 1, 0]]`
- `for frame_ticks in [&[2usize][..], &[1usize, 1][..]]`
- assertion messages `"…under every frame split"` (tests.rs:290) and `"every frame split preserves old/new hit stacks"` (impact_mount_tests.rs:285)

**Sequence:** every grouping produces the same two sequential `simulate_tick_with_presentation_aim` calls. No frame-boundary work (reaction drain, mount drain, snapshot) runs between groups. The equip is queued inside tick 1, in the post-movement or ingest callback, not by a frame-end reaction.

**Expected:** a frame-split proof varies something at frame boundaries. In production, reactions that queue equips drain after all of a frame's catch-up ticks (entity_model.md §5 Events; §7c notes that frame splits matter for reaction effects).

**Actual:** the loop exercises nothing beyond a single two-tick run. proof-map A079 ("old/new complete stack across frame splits") claims more than the test shows. The netcode lifecycle tests (A075/A102) do cover multi-tick frames.

**Proposed fix:** either queue the equip between groups, standing in for the frame-end drain, or drop the frame-split loops and messages and cite the netcode test for that clause.

### Owner decision / open question (no fix proposed)

**S28-CT-OD01** — `npc_equipment.rs:81` pushes `BeginLower{origin}`. The AI replays it (`ai/src/weapon_controller/switching.rs:50-57`; state.rs:49-55 `cancel_activation`) before `CancelSwitch`.

**Sequence:** the rifle is in hand, mid-burst. One reaction runs `wield(pistol)` then `equip(set carrying the rifle)`.

**Result:** the rifle stays in hand with no switch running, but its burst is cancelled. An equip alone keeps the burst firing (E-7, A071).

A043 says "a wield then an equip ends as the equip alone would, at every lowerMs". E-7 ("unless a switch starts") and A028 support cancellation, and task6-lifecycle-notes.md records cancellation as deliberate. The two contract readings disagree on execution state, so this needs the owner's call, not a code change.

## Comment drift
- 🟢 Folded into S28-CT-02: the assertion messages at tests.rs:290 and impact_mount_tests.rs:285 claim frame-split coverage the loops do not provide.
- Outside this lens's scope, noted only: the npc_equipment.rs:3 header cites `entity_model.md §5`, but the §5 Update Order table has no equipment-drain stage, and entity_model §2/§4/§7c still read "Decided, not yet built". This is the docs-amendment debt the brief assigns to promotion.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/sim/npc_equipment.rs | +174/−0 | +0/−0 | 1-174 (complete) |
| crates/sim/src/sim/npc_equipment/impact_mount_tests.rs | +413/−0 | +0/−0 | 1-413 (complete) |
| crates/sim/src/sim/npc_equipment/priority_tests.rs | +410/−0 | +0/−0 | 1-410 (complete) |
| crates/sim/src/sim/npc_equipment/tests.rs | +461/−0 | +0/−0 | 1-461 (complete) |

I confirmed no overlay on the scoped paths: `git diff` from the baseline to HEAD and from HEAD to the worktree are both empty. Uncommitted overlays sit on consumers:
- `crates/entities/src/registry/npc_equipment/switching.rs`: a comment-only change at 145-146.
- `crates/entities/src/registry/npc_lifecycle.rs`: `clear_npc_death_latch` now resets weapons only when `death_handled`, plus new tests.

I read both. Neither changes `apply_requests` inputs: `npc_death_has_settled` and `reset_npc_equipment_weapons` keep the same semantics for this flow.

**Required context read in full:**
- context/lib/index.md 1-216, development_guide.md 1-454, testing_guide.md 1-272.
- E10 index.md 1-425, research.md 1-265, plan.md 1-625, proof-map.md 1-168, task6-lifecycle-notes.md (all).
- Routed sections:
  - entity_model.md §2 21-117, §4 159-183, §5 186-228, §7c 321-436.
  - scripting.md §12 765-854, plus lines 55 (impact-policy evaluation), 59, 89, 91, 684, 750, 754, 755.
  - networking.md 375, 1456, 1491.
  - resource_management.md 514 (partial).

**Producers and consumers read outside the slice:**
- sim:
  - tick.rs 1-140; tick_start.rs (whole file).
  - defense_layers.rs 22-55; defense_parameters.rs 370-482.
  - weapon_stage/switching.rs 1-76; weapon_stage.rs 31-48; weapon_stage/state.rs BeginLower rows (19-24, 49-56, 84-89, 191-220).
  - scripting/builtins/npc_equipment.rs 1-163; data_archetype.rs 245-261; data_archetype_test_fixtures.rs 205-257.
- entities:
  - registry/npc_equipment.rs 1-347; npc_equipment/switching.rs 1-322; npc_equipment/requests.rs 1-75.
  - registry/npc_lifecycle.rs 1-364 (with overlay); registry.rs 1669-1677.
  - components/defense_layers.rs 1-245, 458-463; data_descriptors/types/mounts.rs 52-64.
- foundation: data_descriptors/types/combat/health.rs 120-179; defense.rs 13, 284-286.
- ai: weapon_controller/switching.rs 1-197; weapon_controller/lifecycle.rs 1-240; brain_programs/equipment.rs 1-207; lib.rs 597-706.
- scripting-core: refresh_plan/equipment.rs 180-292; refresh_plan.rs 175-197, 395-422; runtime/visual_deferral.rs 80-120.
- postretro: frame_loop/mod.rs 830-990; main.rs 5485-5509.

## Reading gaps
- scripting.md §2 and §11 are not read end to end, only their equipment and defense-layer lines (89, 91, 750, 754, 755). The hot-reload contract was taken from the brief's Decisions 72-76 and scripting.md 754.
- networking.md: only the equipment lines; snapshot ordering and version gates were not read. Capture is exit S12, which apply only feeds through canonical items.
- resource_management.md §7: line 514 only.
- data_archetype/materialize.rs, which applies overrides at spawn: grep lines 158-159 only.
- AI attack-turn arbitration, compute, and `programs.sync`: not read. I relied on the controller and snapshot consumers listed above.
- weapon_stage/state.rs: only the BeginLower and Raising rows.

## What's done well
- One FIFO queue, resolved by name against the committed descriptors at apply, gives E-13 and E-5 for free. Generational `is_npc` makes stale subjects fall out silently.
- Accepted requests are kept as ordered operations, replayed before any timer advances. This preserves outgoing cancellation and zero-elapsed lower semantics across several steps, without a second countdown.
- The script stamp is placed exactly where the contract needs it: after the carry check, before the no-op and built-in exits. Every applied step wins the tick and every skipped subject does not.
- The tests use the real fixed tick, real AI (including nested compound descents and the full lower/raise retarget matrix), real mover crush and real mount binding. The no-script control proves the wield row would otherwise enter.

## Self-check
- Every scoped line was read: four files, 1458 lines.
- The sequences in S28-CT-01 were checked against tick_start.rs (recharge before apply), defense_parameters.rs:391-402 and 467-473, defense_layers.rs:165-174 (settle without fill), refresh_plan/equipment.rs:205-243 (worn override kept on an expression base) and plan.md:507 (the state is reachable). A candidate "deleted archetype skips silently" finding was dropped after refresh_plan.rs:190-191 and 395-401 showed that removal strips the descriptor-owned Brain.
- Test expectations in priority_tests were recomputed by hand: lower 50 ms / raise 100 ms at 16.667 ms per tick gives swap at tick 3 or 6 and ready at swap+6.
- No tests or builds were executed; every claim rests on reading the source.
