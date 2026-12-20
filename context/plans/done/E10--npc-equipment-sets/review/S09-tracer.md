# S09 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
approve_after_fixes.

I traced the named flow end to end: load validation, then spawn, the request queue, the switch state, the AI controller, and back. The producers and consumers I traced agree on shape and order. The exception is the life-state reset boundary (S09-CT-01).

**Load validation.** `validate_equipment_entries` and `validate_equipment_set_bodies` feed the mod-wide pass after visual deferral. That pass re-runs `validate_across_components` (`attack_availability.rs:19-21`).

**Spawn selection.** `equip_at_spawn` calls `equipment_draw_index` with the stored seed at counter 0. It touches neither the activity-roll nor the hold-release counter.

**Install and replace.**
- Carried items install before the mesh is composed (`materialize.rs:72` runs before `:128`).
- Replacing items gives each newly carried weapon a fresh incarnation number, so a weapon dropped and re-added comes back fresh.
- The AI's `sync` keeps a weapon's state only while its incarnation matches.

**Request queue.**
- Queued requests drain after the host tick advances (`tick_start.rs:32`) and before deferred effects (`tick.rs:78-79`).
- So the script-step stamp equals the host tick that the AI compares it with (`weapon_controller/switching.rs:169`, `brain_programs/equipment.rs:99,131`).
- That comparison sits outside the revision cache, so a step that changes nothing still beats the graph on that tick.

**Switch state.**
- Queued `BeginLower`/`CancelSwitch` operations replay in order in `begin_tick`, after `sync`. A wield followed by an equip therefore still cancels the outgoing weapon.
- A retarget mid-lower keeps the running lower timer; a request mid-raise starts a full lower.
- When the lower expires, the hand swaps. The new raise does not advance on the swap tick, because the phase is read before the swap (`switching.rs:103`).
- `cancel_wieldable_switch` only touches weapons that are lowering or raising. An equip that changes nothing never cancels a burst in flight.
- Every change to carried weapons, the wielded weapon, the switch target or declared presence bumps `revision`, which is what the AI snapshot cache keys on.

**Lifetime.** Despawn (`registry.rs:1467`) and level clear (`:1896`) remove the entry, its mount changes and its queued requests. A request whose subject id is stale is skipped through `is_npc`.

## Code findings
### 🟡 Should fix
**S09-CT-01** — the weapon reset runs on an unsettled corpse.

`crates/entities/src/registry/npc_lifecycle.rs:228-229`:
```
fn clear_npc_death_latch(&mut self, id: EntityId) {
    self.reset_npc_equipment_weapons(id);
```
It is called on every Corpse→Living or Corpse→Down change: at `:216` from `enter_npc_life_state`, and at `:165` and `:194` from `bind_npc_life_states`. It runs whether or not the death latch was ever set.

**Reachability.**
- An NPC policy's `target.setLifeState` with no `afterMs` applies immediately, inside the hit (`impact_effects.rs:199-216` → `apply_npc_life_state` → `enter_npc_life_state`).
- Each policy's effects apply before the next policy runs (`scripting.md` §2, Impact-policy evaluation).
- `entity_model.md` §7c (Settling) states that effects landing earlier in the tick can cancel a death, naming "a down state".
- Nothing forbids leaving a corpse state before the sweep. `scripting.md` §12 (NPC life states) says "A body with states may be raised from any state; when is author policy."
- With `afterMs`, even 0, the write lands in the next tick's deferred effects, after the sweep. Only immediate writes reach this path.

**Sequence.**
1. An NPC with life states is switching, mid-lower from A to B. A owes recovery or has a drained cell.
2. On tick T, a lethal hit matches two composed policies with different ids. One is a mod-global death policy that calls `target.setLifeState("corpse")`. The other is a level-local last-stand policy that calls `target.setLifeState("down")`. Both apply immediately, in order.
3. Alternatively, the corpse entry and a revive policy land on two hits within the same tick.
4. Either way, the change out of corpse happens before stage 12. `death_handled` is still false and `npc_death_has_settled` was never true.

**Expected.** The death never settled. The owner contract (`index.md` Decisions › One wielded weapon) says "Only a settled death cancels a running switch", "A living NPC at zero health … keeps its weapons, their state and its switch" and "A revive or release does not refresh its weapons". Pins E-35 and E-23 say the same. The switch should run on, and A and B should keep ammo, heat and owed recovery.

**Actual.** `reset_npc_equipment_weapons` (`switching.rs:146-153`) bumps `life_revision`, sets `switch = None` and clears the pending operations. On the next AI sync, `lifecycle.rs:78-82` throws away all of that actor's private weapons. The running switch vanishes with no `CancelSwitch` operation, and every weapon comes back fresh, as if a settled corpse had been raised.

**Coverage.**
- No acceptance row or proof covers this case, and none contradicts the fix.
- A037/A078's corpse-raise proof (`npc_equipment_runtime_held_down_and_delayed_down_keep_resources_raise_resets_after_real_sweep`) always runs `sweep_deaths_for_test` before raising.
- A032–A034 cover the delayed down from living at zero health, which never enters corpse.
- `health.rs:995-1029` checks the settled-death query only, not the equipment reset.

**Fix.**
1. In `clear_npc_death_latch`, read the latch before clearing it.
2. Call `reset_npc_equipment_weapons` only if `death_handled` was true, or if the NPC has no `HealthComponent`.
3. Do not call `npc_death_has_settled` inside `clear_npc_death_latch`. Every caller has already installed the new non-corpse state by then (`:213-215`, `:184-194`; `:163` removes the declared entry), so it would always return false.

This condition equals the pre-transition value of `npc_death_has_settled` at all three call sites:
- Each caller has already established a declared NPC whose old body is Corpse (`is_npc` checked at `:154`; declared entries exist only for NPCs). So `is_npc && npc_is_dead` held before the change.
- `npc_death_has_settled` then reduces to `Health.map_or(true, |h| h.death_handled)`.
- Settled corpses raised later, and explicit corpses with no Health, still reset (E-27 unchanged).

Regression: on one tick, enter corpse then down (or living) with no sweep in between, mid-lower. Assert that `life_revision` is unchanged, the switch is still projected, the pending operations are intact, and on the next AI tick the lower runs on with resources kept.

### 🟢 Nits
**S09-CT-02** — an unneeded revision bump and mount change for every NPC whose archetype has no `equipment`.

- `crates/entities/src/registry/npc_equipment.rs:141` installs with `has_declared_equipment: true,`.
- Then `crates/sim/src/scripting/builtins/npc_equipment.rs:113` calls `registry.set_npc_equipment_declared(id, descriptor.equipment.is_some());`.
- For an archetype without `equipment`, this flips declared from true to false immediately. That bumps the revision to 2 and queues a mount change (`npc_equipment.rs:166`), although nothing changed. The mesh is composed after install (`materialize.rs:128`).
- **Expected:** plan Shared contract 8: "mount recomposition and binding run only on changes".
- **Actual:** each such NPC costs one `drain_equipment_changes` → `recompose_attachments` at the next fixed-tick drain, which covers all of them at level load, plus one AI snapshot refresh.

It is not observable beyond cost:
- Both bumps happen in the same `equip_at_spawn` call, before any snapshot capture. The wire producer caches by id and revision, so a client never sees the intermediate revision 1.
- The drain composes the same list for these NPCs (one wieldable weapon; built-ins carry no `attachments`).
- `apply_attachments` returns without writing when the composed list equals the current one (`npc_mounts.rs:275-282`).
- `warn_missing_entries` uses the same dedupe key as the load-time check (`weapon-mount-entry:{character}:{weapon}`, `weapon_mounts.rs:14`, `:142-166`), so no warning is logged twice.
- One case I did not verify: if the spawn mesh carried an attachment whose model is not loaded, the drain drops it with that model's single warning (`npc_mounts.rs:265-271`). That outcome still matches the documented skip-unloaded rule.

Fix: pass `declared` into `install_npc_equipment`, or set it before the first revision.

## Comment drift
- 🟢 S09-CT-CD01 — `entity.rs:437-444` says "The checks only the mesh and the behavior together can make … The weapons its attacks name may also share a mount socket only with one model". The function now also validates equipment entries against `health` and applies the one-wieldable rule. The shared-socket rule now runs only without `equipment`.
- 🟢 S09-CT-CD02 — `mounts.rs:208-210` says "the weapons its attacks name mount together, so two of them may put the same model on a socket". This check can no longer fail:
  - Its only caller (`entity.rs:481-487`) runs after the one-wieldable rejection (`:453-475`).
  - `validate_mounts` gives built-in entries no `attachments`.
  - So at most one attack weapon contributes a map.

  Delete the check, or document that the one-wieldable rule now covers it.
- 🟢 S09-CT-CD03 — two stale doc comments in `mounts.rs`:
  - `mounts.rs:56-57` says "`item` (a canonical weapon name)"; it can now also be a gear name.
  - `mounts.rs:37-39` says "`None` for a `muzzleSocket` entry"; `attachments` is also None on an entry that names only `holstered`.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| entities/attack_mode_numbers.rs | +1/−0 | 0 | diff hunk |
| entities/components/brain.rs | +1/−0 | 0 | diff hunk |
| entities/data_descriptors/mod.rs | +2/−0 | 0 | diff hunks |
| entities/.../types/entity.rs | +40/−2 | 0 | 415-534 + diff |
| entities/.../types/equipment.rs (A) | +293/−0 | 0 | 1-293 |
| entities/.../types/mounts.rs | +67/−58 | 0 | 1-125, 200-245, full diff (126-199) |
| entities/data_registry.rs | +1/−0 | 0 | diff hunk |
| entities/lib.rs | +3/−1 | 0 | diff hunk |
| entities/life_state_table.rs | +1/−0 | 0 | diff hunk |
| entities/registry.rs | +12/−0 | 0 | diff + 1430-1480, 1880-1902 |
| entities/registry/npc_equipment.rs (A) | +347/−0 | 0 | 1-347 |
| .../npc_equipment/requests.rs (A) | +75/−0 | 0 | 1-75 |
| .../npc_equipment/switching.rs (A) | +321/−0 | 0 | 1-321 |
| entities/registry/npc_lifecycle.rs | +12/−0 | 0 | diff + 60-250 |
| foundation/behavior_draws.rs | +20/−2 | 0 | diff + 20-120 |
| foundation/behavior_draws/equipment.rs (A) | +109/−0 | 0 | 1-109 |
| foundation/brain.rs | +51/−5 | 0 | diff hunks |

**Required context read (all in full unless noted):**
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`.
- `entity_model.md` lines 21-185 (§2–§4) and 321-436 (§7c).
- `scripting.md` §2 (33-136), §11 (690-764) and §12 (765-935).
- `resource_management.md` §7 (496-541).
- The E10 brief `index.md`, `research.md`, `plan.md` (1-625), `proof-map.md` (1-169) and `task6-lifecycle-notes.md`.

**Producers and consumers read outside scope:**

| File | Lines |
|---|---|
| `sim/src/sim/npc_equipment.rs` | 1-174 |
| `sim/src/scripting/builtins/npc_equipment.rs` | 1-157 |
| `scripting-core/src/refresh_plan/equipment.rs` | 1-227 |
| `ai/src/weapon_controller/switching.rs` | 1-197 |
| `ai/src/weapon_controller/lifecycle.rs` | 1-240 |
| `ai/src/brain_programs/equipment.rs` | 1-140 |
| `sim/src/sim/weapon_stage/switching.rs` | 1-90 |
| `sim/src/sim/weapon_stage.rs` | 25-60 |
| `sim/src/sim/tick.rs` | 40-100 |
| `sim/src/sim/tick_start.rs` | 1-60 |
| `sim/src/scripting_systems/health.rs` | 105-215, 995-1030 |
| `sim/src/impact_effects.rs` | 195-230 |
| `sim/src/scripting/builtins/npc_mounts.rs` | 140-295 |
| `sim/src/scripting_systems/weapon_mounts.rs` | 13-25 |
| `sim/src/scripting/builtins/data_archetype.rs` | 540-620 |
| `sim/src/scripting/builtins/data_archetype/materialize.rs` | 20-130 |
| `scripting-core/src/runtime/attack_availability.rs` | 1-110 |
| `scripting-core/src/runtime/equipment_checks.rs` | 1-134 |
| `foundation/.../behavior/recursive.rs` | 212-222 |
| `ai/src/clip_clock/npc_equipment_runtime_tests.rs` | about 425-640, grep-scanned only |

## Reading gaps
- `networking.md` — unread. The flow leaves for S11 before reaching the wire. CT-02's "no client-observable effect" rests on the capture-by-revision note in `plan.md` and on the spawn ordering, not on the wire contract.
- `entity_model.md` 437-497 — outside the governing sections.
- `scripting.md` §1, §3-§10 and §13-§14 — not required.
- Unchanged parts of `foundation/brain.rs`, `behavior_draws.rs` and `registry.rs` — read only as far as each hunk needed.
- `npc_equipment_runtime_tests.rs` — the corpse-raise proof's step sequence was confirmed by grep only, not read line by line.
- Spawn-time mesh composition — not checked for whether it filters unloaded models (the one unverified CT-02 case).

## What's done well
- Ordered weapon operations, instead of reconciling only the final state, keep the outgoing cancellation across wield→equip.
- Per-weapon incarnations make remove-and-re-add freshness exact even within one queue drain.
- `script_applied_tick` sits outside the revision cache, so a step that changes nothing still wins over the graph that tick.
- Settled death is keyed on the sweep latch rather than on `npc_is_dead`, which keeps the death-tick swap (E-34) and the delayed-down rule (E-35) correct.
- The weighted draw normalizes by the maximum weight, never touches stream counters, and keeps older two-stream state loadable.

## Self-check
Each finding quotes live text at the cited lines and gives a concrete sequence, with the expected and actual behavior.

For CT-01 I checked:
- that an immediate NPC `setLifeState` applies inside the hit (`impact_effects.rs:199-226`);
- that one hit's policies apply their effects in turn (`scripting.md` §2);
- that the settling contract names a pre-sweep down (`entity_model.md` §7c);
- the latch write in `sweep_deaths` (`health.rs:170-196`);
- the order of every caller, which installs the new state before `clear_npc_death_latch` runs;
- the AI epoch reset (`lifecycle.rs:78-82`);
- the proof inventory: no row covers this case and none contradicts the fix.

For CT-02 I checked the spawn order, the mount-drain early return and the warning dedupe key.

No tests were executed and no Cargo was run. No file was written by me; the coordinator saves this report. I found nothing to save to memory and nothing in memory that bears on this task.
