# S28 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. `apply_requests` holds the subtle invariants I was asked to break:
- **Reaction order:** one FIFO queue, applied one subject at a time, each request seeing the state the earlier ones left.
- **Stale subjects:** skipped by generation through `is_npc`.
- **Settled death:** read when the request applies, not when the reaction ran.
- **Apply timing:** after `advance_host_tick` and before `tick_deferred_effects`, mover crush, remote hits, projectiles and AI.
- **Script wins the tick:** marked for every applied step, including steps that start nothing, and never for skipped subjects.
- **Switch requests:** player refusal and retarget rules hold at zero elapsed lower inside one drain.
- **Remove and re-add:** tracked per weapon.

I traced each of these into the AI consumers that replay the queued lower and cancel operations, and found them consistent.

The one should-fix is a narrow layer-capacity gap that only a hot reload can reach (S28-AT-01). The rest are test proof gaps, where a test claims more than it proves.

## Code findings

### 🟡 Should fix

**S28-AT-01** — `crates/sim/src/sim/npc_equipment.rs:140-158` — live text:
```rust
let capacity = items.layer_capacities.get(&layer.name).map(|capacity| layer_capacity(*capacity))
    .or_else(|| { health.layers.iter().find(..).and_then(|entry| match &entry.capacity {
        NumberOrIr::Literal(capacity) => Some(*capacity),
        NumberOrIr::Ir(_) => None,
    })});
if let Some(capacity) = capacity && layer.capacity != capacity { layer.capacity = capacity; layer.value = capacity; layer.refill = Default::default(); }
```
- **How the state arises:**
  - Plan line 507 records that a set edit may drop an override while the archetype's base `armor` capacity becomes an expression.
  - Existing instances keep their old override on purpose: `items.layer_capacities["armor"] = 100`, value 60, and `DefenseParameters::evaluate_with` skips any layer that has a worn override (defense_parameters.rs:391-402).
  - Load rejects any override on an expression-base layer, so after that reload no set can carry an armor override.
- **The sequence:**
  1. Reaction on tick N: `npcs(...).equip(S)` (S as reloaded, no armor override).
  2. Tick N+1 starts. `recharge_defense_layers` (defense_layers.rs:22-54) runs before the apply (tick_start.rs:211-212, tick.rs:78) and still sees the old override.
  3. `equip()` finds no override and an expression base, so `capacity` is None and the layer is untouched at capacity 100, value 60.
  4. `replace_npc_equipment_items` then removes the override from the items.
  5. Every hit on N+1 (crush, remote, projectile, AI) drains the 100-capacity stack.
  6. At N+2 start the expression re-evaluates (say to 5). `settle` clamps the value to min(value, 5) and nothing fills it: a layer at 3 stays at 3 of 5.
- **Expected:** "A layer whose capacity the equip changes arrives full at its new capacity", and "every hit from the next tick on … drains the whole post-equip stack, never a mix" (index.md Runtime equip; E-2; A079).
- **Actual:** the apply tick drains the pre-equip capacity, and the new capacity is not filled.
- **Proposed fix:** after `replace_npc_equipment_items`, mark each layer whose source changed (old items had an override and the new ones do not, or the reverse) as `LayerRefill::Fill`. Then settle it immediately through `postretro_entities::components::defense_layers::settle_layers_now`, as spawn does at materialize.rs:163-166. That evaluates the expression against the new items and fills it before any hit on the apply tick.
- Add a regression beside `npc_equipment_staged_worn_capacity_survives_expression_base_reload_and_tick` (netcode/src/npc_equipment_reload_tests.rs:447) that equips after that reload and hits on the apply tick.

### 🟢 Nits

**S28-AT-02** — `crates/sim/src/sim/npc_equipment/tests.rs:188` `for groups in [vec![2], vec![1, 1], vec![0, 1, 0, 1, 0]]` and `impact_mount_tests.rs:243` `for frame_ticks in [&[2usize][..], &[1usize, 1][..]]`.
- Every grouping makes the identical two back-to-back `simulate_tick_with_presentation_aim` calls. Nothing runs between groups: no frame-tail script drain, no mount drain, no snapshot.
- The "across frame splits" variation is therefore a no-op, and proof-map A079 ("across frame splits") overstates it.
- No production defect follows, because the apply sits inside the sim tick, so frame-split invariance holds by construction.
- **Fix:** queue the equip from a frame-tail reaction or drain between groups, or drop the claim from the test name and proof map.

**S28-AT-03** — `impact_mount_tests.rs:156-157` `shared_set.weapons = vec!["rifle".into()]; shared_set.wield = Some("rifle".into());` with the subjects spawned on set `"rifle"` (`:167`, `:168-177`).
- The equip only adds and removes the visor. The hand weapon never changes.
- The `rifle_a` / `rifle_b` assertion at `:222` is met by the spawn composition, not by the equip's rebind.
- A076/A104 claim "one equip … gives each its own mount for the same weapon".
- **Fix:** spawn on `"pistol"` (or any set without the rifle) so the equip adds the rifle in hand on both rigs.

**S28-AT-04** — `priority_tests.rs:349-410` (`…survives_a_graph_started_switch_and_equip_cancellation`).
- The only assertion is that the state is `"fallback"`. There is no case without the step showing `again` would otherwise be entered.
- If admission wrongly refused `again`'s wield after the retarget or the equip's cancel, the test would still pass.
- **Fix:** add the no-step control, as `npc_equipment_queue_noop_script_wield_skips_graph_row_on_the_apply_tick` (`:9`) does with `script=false`.

**S28-AT-05** — two small gaps:
- `npc_equipment.rs:57-65`: the "mark priority, then start nothing for an unresolved or built-in weapon" branch has no sim queue test. The fixture sets `mesh = None` (`tests.rs:12`), and I found no test, here or in the AI and netcode files I searched, in which a wield step names a built-in weapon. A017/A019 need "a `wield` … naming it starts nothing" for steps too.
- `tests.rs:380-461`: A030 requires "with no warning", but the test installs no `LogCapture`.
- **Fix:** add a built-in mount to one queue fixture with a step naming it (assert the priority mark, no operations, no switch), and assert zero warnings in the named-group test.

## Comment drift
None. The header at `npc_equipment.rs:1-3` ("before deferred effects, mover crush and every other impact on the next fixed tick") matches tick.rs:76-80. Script impacts that `on_impact` evaluates before `begin_tick` still belong to tick N, since the host tick has not advanced.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/sim/npc_equipment.rs | +174/−0 | +0/−0 | 1-174 |
| crates/sim/src/sim/npc_equipment/impact_mount_tests.rs | +413/−0 | +0/−0 | 1-413 |
| crates/sim/src/sim/npc_equipment/priority_tests.rs | +410/−0 | +0/−0 | 1-410 |
| crates/sim/src/sim/npc_equipment/tests.rs | +461/−0 | +0/−0 | 1-461 |

There is no overlay on the scoped paths: `git diff 26a1227f8..HEAD` and `git diff HEAD` are both empty for them. The working tree does have uncommitted edits on other paths my flow touches:
- `crates/entities/src/registry/npc_lifecycle.rs`: `clear_npc_death_latch` now resets weapons only for a settled corpse, with new tests.
- `crates/entities/src/registry/npc_equipment/switching.rs`: a doc comment.

Both agree with the settled-death check at `npc_equipment.rs:23`.

**Required context read in full:**
- context/lib/index.md 1-216
- context/lib/development_guide.md 1-454
- context/lib/testing_guide.md 1-272
- E10 index.md 1-425
- E10 research.md 1-265
- E10 plan.md 1-625
- E10 proof-map.md 1-168

**Routed contracts read:**
- entity_model.md 186-230 (§5) and 321-436 (§7c, whole), plus the equipment lines of §2 and §4 (60-114, 147, 173-175).
- scripting.md 806-855 (§12 groups and equipment steps), plus the equipment lines at 91 (§2) and 750 and 755 (§11).
- networking.md 374-375, 1456 and 1491.
- resource_management.md 514.

**Producers and consumers read outside scope:**
- crates/sim/src/sim/tick.rs:1-200
- crates/sim/src/sim/tick_start.rs:1-294
- crates/sim/src/scripting/builtins/npc_equipment.rs:1-163
- crates/sim/src/scripting/builtins/data_archetype.rs:245-269
- crates/sim/src/scripting/builtins/data_archetype/materialize.rs:140-179
- crates/entities/src/registry/npc_equipment.rs:1-342
- crates/entities/src/registry/npc_equipment/requests.rs:1-75
- crates/entities/src/registry/npc_equipment/switching.rs:1-322
- crates/entities/src/registry/npc_lifecycle.rs:70-76 and 115-145, plus the overlay diff
- crates/sim/src/sim/weapon_stage/switching.rs:1-75
- crates/sim/src/sim/weapon_stage/state.rs:195-370
- crates/sim/src/sim/defense_parameters.rs:280-499
- crates/sim/src/sim/defense_layers.rs:1-55
- crates/entities/src/components/defense_layers.rs:240-280
- crates/foundation/src/data_descriptors/types/combat/health.rs:130-159
- crates/ai/src/weapon_controller/switching.rs:1-197
- crates/ai/src/weapon_controller/lifecycle.rs:1-240
- crates/ai/src/brain_programs/equipment.rs:80-140
- crates/sim/src/impact_effects.rs:320-360

## Reading gaps
- scripting.md: of §2 and §11 I read only the equipment lines. I did not read the hot-reload section or §2 Impact-policy evaluation in full; for the queued-name-across-reload order (E-13) and tick-start script impacts I relied on the brief and on tick_start.rs:203-207.
- entity_model.md: §2 Components (29-119) and §4 (159-185) were read only at their equipment and selection lines.
- networking.md and resource_management.md: read only at their equipment lines. The wire and sockets are not crossed by the S28 flow.
- AI code past the replay, cancel and admission entries (decide-side row skips, clip ownership) is not in this slice (S24/S03 exits) and was not traced.

## Open questions
- **Possible owner decision:** wield→equip in one drain replays `[BeginLower{hand}, CancelSwitch]` (switching.rs:29-30 states this ordering on purpose). That cancels a burst in flight on the outgoing weapon, which an equip alone would keep (E-7, A071). E-32/A030 say "a wield then an equip ends as the equip alone would". If that covers weapon state as well as the hand, the current behaviour diverges. If it means the hand only, it holds. I am not filing this as a finding.

## What's done well
- Subjects are captured by generational id at the reaction, and liveness and descriptors are resolved only at apply. Stale, despawned and settled subjects fall out silently.
- Script priority is stamped exactly where the brief says: every applied step, including no-ops and built-in or unresolved names, and never a skipped subject.
- Request admission reuses the shared player policy over canonical hand and target, so mid-lower and mid-raise retargets match the player's rules at zero elapsed time.
- The ordered BeginLower/CancelSwitch side effects and per-weapon incarnation counts make A→B→A and wield→equip deterministic in a single drain.
- The tests run real fixed ticks, including a real mover crush, a real AI decide with direct and compound initial-descent controls, and a 6-case player retarget-tick matrix.

## Self-check
- Every scoped line was read: four files, 1,458 lines, no overlay.
- Each finding cites live text and a concrete sequence, with what I expected and what the code does.
- S28-AT-01's reachability rests on the plan's recorded worn-expression reload seam (plan.md:507) and on the source at defense_parameters.rs:391-402 and defense_layers.rs:22-54.
- None of the already-resolved findings (S01–S04) is re-reported.
- No owner invariant is weakened, and no Decision or Acceptance change is proposed.
- No tests or builds were run; I claim no runtime evidence. No files were written.
