# S09 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths). Revision 2: the contract is now read in full and AT-01/AT-02 are re-examined.

## Verdict
**approve.** The canonical descriptors and carried storage pass every ordering probe I ran:
- **Stale subjects:** generational subjects drop cleanly on despawn, slot reuse and level unload.
- **Late resolution:** queued requests resolve names against the live descriptors at apply time.
- **Script beats graph:** the script-step tick is stamped after `advance_host_tick`, so the step wins its tick (`crates/sim/src/sim/tick_start.rs:32`, `crates/sim/src/sim/tick.rs:78`).
- **Retarget:** retargeting mid-lower keeps the running lower; the machine's `BeginLower` while Lowering is a no-op.
- **Instance freshness:** per-weapon instance numbers make a removed-then-re-added weapon arrive fresh.
- **Draw:** the weighted draw is overflow-safe and never picks a weight-0 set.

The two 🟡 findings in revision 1 do not survive the full contract:
- **AT-01:** the brief's research already resolves the wield-then-equip burst question, and a proof (A028) asserts it.
- **AT-02:** sweep-time settlement is exactly what `entity_model.md` §7c specifies.

What remains is two latent or edge nits, one dead check, one nit in another slice's code, and stale comments.

## Code findings

### 🟢 Nits

**S09-AT-03 — `crates/entities/src/registry/npc_equipment.rs:124-150`**

The install path half-supports reinstalling over a live entry:
- It carries the revision forward: `map_or(1, |old| old.revision.wrapping_add(1))`.
- It restarts weapon instance numbers from 1: `(name.clone(), index as u64 + 1)` and `next_incarnation = items.carried_weapons.len() as u64`.
- It sets `switch: None, operations: Vec::new()` without queueing a cancel.

What would go wrong if it ran on a live actor mid-switch:
- The AI weapon would stay Lowering while the registry switch is None. `advance_switch` would then return early (`crates/ai/src/weapon_controller/switching.rs:97-102`), so that weapon would never fire again.
- Reused instance numbers could match stored ones (`crates/ai/src/weapon_controller/lifecycle.rs:98-104`). Old ammo, heat and recovery would then survive what should be a fresh install.

The only production caller is spawn, on a freshly created id (`crates/sim/src/scripting/builtins/npc_equipment.rs:104`, reached through `materialize.rs:72`, `data_archetype.rs:595` and `spawner.rs:420`). The hazard is latent.

Fix: refuse install over an existing entry, or continue numbering from the old counter and queue a cancel.

**S09-AT-04 — in another slice's code (S26/S16) — `crates/sim/src/scripting/builtins/npc_equipment.rs:45`, `crates/sim/src/spawner.rs:382`**

Both key reads keep a blank value: `entity.key_values.get("equipment").cloned()` and `registry.get_map_kvp(spawner_id, "equipment")`. The FGD advertises "Equipment set (blank = weighted draw)" (`sdk/TrenchBroom/postretro.fgd:83`, `:397`). The compiler's record documents no blank filtering (`crates/level-compiler/src/map_data.rs:158-168`). Other readers filter blanks themselves (e.g. `crates/level-compiler/src/format/quake_map/light.rs:560`).

What happens with `"equipment" ""` on an entity:
- Spawn warns "equipment key `` is unknown on archetype `X`; drawing a declared set", or the no-equipment variant.
- Storage keeps `Some("")` (`npc_equipment.rs:33`).
- A reload that adds or removes `equipment` warns again (`crates/scripting-core/src/refresh_plan/equipment.rs:39-41`, `:83`).

Expected: a blank key draws silently. `entity_model.md` §4 also says a malformed value should fall back to its default. Fix: treat a blank key as absent at both reads.

**S09-AT-05 — `crates/entities/src/data_descriptors/types/entity.rs:481-486`**

This call can no longer reject anything:
```rust
if self.equipment.is_none() {
    super::mounts::validate_shared_attack_sockets(
```

Why: the one-wieldable rule above it (`entity.rs:453-475`) admits at most one non-built-in attack weapon. A built-in entry has no `attachments` (`mounts.rs:52-55`; `validate_mounts` rejects `muzzleSocket` beside a prop map, `mounts.rs:143-152`). `validate_shared_attack_sockets` reads only `attachments` (`mounts.rs:219-222`), so at most one weapon ever claims a socket.

The brief re-purposes the old two-weapon test as the one-weapon rejection's proof (`index.md` Path, `research.md`). Fix: drop the call and the function, or keep it with a comment saying it is a defensive invariant. No behavior change either way.

### Withdrawn after full-context check

**S09-AT-01 (was 🟡 owner decision) — `crates/entities/src/registry/npc_equipment/switching.rs:29-35`.** The research and proof map already resolve this.

The finding: a wield step followed by an equip in one reaction cancels the kept weapon's burst, which an equip alone does not. That behavior is intended:
- **Research pin E-7** (`research.md:98`) says the kept weapon's burst continues "as it would without the equip: it fires its remaining shots in the mode it started in, **unless a switch starts, which cancels it at switch start**".
- **Research pin E-32** (`research.md:123`) scopes its "so" clause to the hand: "an equip after a wield keeps the outgoing weapon in hand when its set carries it, so a wield then an equip ends as the equip alone would at every `lowerMs`". E-21 (`research.md:112`) repeats this.
- **The A-row at `index.md:278`** (A030) is about hand and switch state. It does not mention a burst in flight. Its proofs (`plan.md:112`, `proof-map.md:79`) are three tests: `npc_equipment_named_group_equip_then_wield_reaches_actual_apply_in_order`, `npc_equipment_queue_two_steps_zero_lower_never_swap_before_later_step` and `npc_equipment_queue_script_priority_survives_a_graph_started_switch_and_equip_cancellation`. The proof map describes their scope as "Real reaction issue order, zero-elapsed lower and step-over-graph priority".
- **The burst case is proved under A028** (`index.md:276`, pin E-16: "A switch started while the outgoing weapon's burst is in flight cancels it…"). Its proof is `npc_equipment_queue_resources_wield_then_equip_keeps_cancellation_and_owed_recovery` (`crates/ai/src/clip_clock/queue_resource_tests.rs:333-371`). It runs `full_tick(&mut scene, vec![wield(enemy, NEXT), equip(enemy, "both")])`, then for ticks 1..12 asserts:
  - no projectile spawns ("the earlier lower cancels a running burst even when equip cancels the switch");
  - the hand stays FIRST, with no switch phase;
  - the magazine stays 9 and no attack is executing;
  - recovery is still owed, and the weapon is Idle on tick 1;
  - plus a control asserting the cancelled activation owed later shots.
  It is also listed under A049 (`proof-map.md:98`).
- **The plan records the choice.** `plan.md:396`: "Reusable ordered BeginLower/CancelSwitch operations preserve outgoing cancellation across wield→equip". `plan.md:420`: new full-sim tests "keep outgoing cancellation and owed recovery across wield→equip".

The owner texts do not conflict, so this is not an owner decision.

**S09-AT-02 (was 🟡) — `crates/entities/src/registry/npc_lifecycle.rs:115-121`.** The code implements the contract.

The finding: a corpse entered outside a tick is equipped at the next tick's start, because settlement waits for the death sweep. The contract says that is correct:
- **The definition.** `entity_model.md:409` (§7c, Settling): "A death settles at the death sweep (§5, stage 12), not when health reaches zero, so effects that land earlier in the tick can cancel it… A body with states is dead in a corpse state, at any health". `entity_model.md:208` (stage 12) and `:361` say the same. `scripting.md:866` and `:912` define counting and stateless revive against the sweep the same way.
- **The brief points there.** `index.md:29` defines a settled death by pointing at §7c ("`entity_model.md` §7c, Life states and corpses").
- **E-8 assumes in-tick deaths.** Research pin E-8's parenthetical "(the death sweep settles a death on its own tick, before the next tick's start)" (`research.md:99`) presumes the death happened inside a tick. Neither E-8 nor the brief defines an out-of-tick corpse entry as settled before its sweep.
- **The plan records the choice.** `plan.md:38` and `:292` align the predicate with the sweep latch, deliberately.

Outside-tick dispatch sources that can run `npcs(...).damage` (which can lead to an NPC's `target.setLifeState` impact policy) and then queue an equip or wield before the next sweep:
- **By-address dispatch: UI presses, `levelLoad`, `fire` targets, crossings.** Damage and queued commands apply at dispatch (`scripting.md:928`). The frame loop names UI presses, `levelLoad` and the previous tick's player events as impact sources evaluated before the next tick (`crates/postretro/src/frame_loop/mod.rs:822-825`).
- **Player-event fire lists.** They run after the tick's sweep and the remote-hit sweep (`frame_loop/mod.rs:1212-1238`; `scripting.md:883-884`).
- **NPC life-state entry events and `progress` thresholds.** Both dispatch after the sweep (`frame_loop/mod.rs:1220-1225`; `scripting.md:908`).
- **Script impacts landing after the frame's last tick.** Evaluated at frame end with no sweep after them (`frame_loop/mod.rs:1785`; `session/mod.rs:1068-1075`).

The path I traced end to end in code:
1. The reaction primitive registry runs `applyDamage` at dispatch (`crates/sim/src/health/reactions.rs:19-27`, `:117-131`). It uses `DamageProducer::AppDrain` and documents "death is resolved by the next death-sweep pass".
2. In the same body, `equipNpc` queues through `crates/sim/src/scripting/reactions/npc_equipment.rs:40-62`.
3. Pending script impacts are evaluated (`frame_loop/mod.rs:825`). The policy's `target.setLifeState` enters the state immediately (`crates/sim/src/impact_effects.rs:221`), which records death order without the latch (`npc_lifecycle.rs:216-217`).
4. `begin_tick` runs (`frame_loop/mod.rs:853`), then `apply_requests` (`tick.rs:78`).
5. `npc_death_has_settled` is false until that tick's sweep (`tick.rs:760-761`), so the equip applies.

I did not trace a specific UI-press call site into the registry. The by-address claim rests on `scripting.md:928` and the shared primitive registry. Because the result conforms to §7c, there is no finding.

## Comment drift
- 🟢 `crates/entities/src/registry/npc_equipment.rs:18`: "Weapon order is authored order." Instances without `equipment` store `attack_weapons()`, which is sorted and deduplicated (`crates/foundation/src/data_descriptors/types/behavior/recursive.rs:212-220`), not authored order.
- 🟢 `crates/entities/src/registry/npc_equipment/switching.rs:116-117`: "change the hand now, then begin a full raise in the private component without advancing it on this tick." This function only changes the hand and the registry phase. The AI caller begins the raise (`crates/ai/src/weapon_controller/switching.rs:84-86`).
- 🟢 `crates/entities/src/data_descriptors/types/entity.rs:437-444`: the doc omits the equipment validation and the one-wieldable rejection. "The weapons its attacks name may also share a mount socket only with one model" now holds only without `equipment`, and that check cannot fail (AT-05).
- 🟢 `crates/entities/src/data_descriptors/types/mounts.rs`: a mount item can now be a gear item too (`:34-35`), but several comments and messages still say "weapon":
  - `:57` doc: "(a canonical weapon name)".
  - `:131`: "`{path}.item` must be a non-empty weapon name".
  - `:138`: "repeats weapon `{}`; each weapon takes one entry".
  - `:179`: "for weapon `{}` is empty".
- 🟢 `crates/entities/src/data_descriptors/types/mounts.rs:208-210`: "the weapons its attacks name mount together, so two of them may put the same model on a socket but never different models". Under the one-wieldable rule this situation cannot arise (AT-05).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/entities/src/attack_mode_numbers.rs | +1/−0 | 0 | diff hunk |
| crates/entities/src/components/brain.rs | +1/−0 | 0 | diff hunk; 425-445, 2955-2985 |
| crates/entities/src/data_descriptors/mod.rs | +2/−0 | 0 | diff hunk |
| crates/entities/src/data_descriptors/types/entity.rs | +40/−2 | 0 | diff hunks; 405-536 |
| crates/entities/src/data_descriptors/types/equipment.rs (A) | +293/−0 | 0 | 1-293 (full) |
| crates/entities/src/data_descriptors/types/mounts.rs | +67/−58 | 0 | 1-245 (full) |
| crates/entities/src/data_registry.rs | +1/−0 | 0 | diff hunk |
| crates/entities/src/lib.rs | +3/−1 | 0 | diff hunk |
| crates/entities/src/life_state_table.rs | +1/−0 | 0 | diff hunk |
| crates/entities/src/registry.rs | +12/−0 | 0 | diff hunks; 1207-1210, 1669-1677 |
| crates/entities/src/registry/npc_equipment.rs (A) | +347/−0 | 0 | 1-347 (full) |
| crates/entities/src/registry/npc_equipment/requests.rs (A) | +75/−0 | 0 | 1-75 (full) |
| crates/entities/src/registry/npc_equipment/switching.rs (A) | +321/−0 | 0 | 1-321 (full) |
| crates/entities/src/registry/npc_lifecycle.rs | +12/−0 | 0 | 1-355 (full) |
| crates/foundation/src/behavior_draws.rs | +20/−2 | 0 | diff hunks; 155-161 |
| crates/foundation/src/behavior_draws/equipment.rs (A) | +109/−0 | 0 | 1-109 (full) |
| crates/foundation/src/brain.rs | +51/−5 | 0 | diff hunks |

Required context read in full:
- `context/lib/index.md`: 1-216.
- `development_guide.md`: 1-453.
- `testing_guide.md`: 1-272.
- `entity_model.md`: §2 21-118, §4 159-184, §5 186-227, §7c 321-435.
- `scripting.md`: §2 33-135, §11 690-763, §12 765-934. §12 includes the hot-reload rules at 857/862/876/900/913.
- E10 `index.md`: 1-425.
- `research.md`: 1-265.
- `plan.md`: 1-626.
- `proof-map.md`: 1-169.

Producers and consumers read outside scope:
- `crates/sim/src/sim/npc_equipment.rs`: 1-175.
- `crates/sim/src/scripting/builtins/npc_equipment.rs`: 1-157.
- `crates/sim/src/scripting/builtins/data_archetype/materialize.rs`: 30-110.
- `crates/sim/src/scripting/builtins/data_archetype.rs`: 560-610.
- `crates/sim/src/spawner.rs`: 375-415.
- `crates/sim/src/scripting/reactions/npc_equipment.rs`: 1-63.
- `crates/sim/src/health/reactions.rs`: 1-140.
- `crates/scripting-core/src/refresh_plan/equipment.rs`: 1-228.
- `crates/scripting-core/src/reaction_dispatch/mod.rs`: 380-430.
- `crates/ai/src/weapon_controller/switching.rs`: 1-197.
- `crates/ai/src/weapon_controller/lifecycle.rs`: 1-240.
- `crates/ai/src/npc_equipment.rs`: 1-109.
- `crates/ai/src/clip_clock/queue_resource_tests.rs`: 325-374.
- `crates/sim/src/sim/weapon_stage.rs`: 31-48.
- `crates/sim/src/sim/weapon_stage/switching.rs`: 17-75.
- `crates/sim/src/sim/weapon_stage/state.rs`: 43-100, 200-222.
- `crates/sim/src/sim/tick.rs`: 1-140; search hits at 557 and 760.
- `crates/sim/src/sim/tick_start.rs`: 1-80.
- `crates/sim/src/scripting_systems/health.rs`: 120-215.
- `crates/postretro/src/frame_loop/mod.rs`: 800-860, 1195-1264, 1775-1790.
- `crates/postretro/src/session/mod.rs`: 1060-1110.
- `crates/postretro/src/main.rs`: 5925-5965.
- `crates/entities/src/components/wieldable_state.rs`: 12-32.
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs`: 212-221.
- `sdk/lib/data_script/commands.ts`: `damage` lines.
- `sdk/TrenchBroom/postretro.fgd`: `equipment` lines.

## Reading gaps
- `networking.md` (snapshot ordering, version gates): not read. None of S09's paths touches wire code; that belongs to S11.
- `resource_management.md` §7: not read. S09 changes no socket or clip-event consumer.
- `scripting.md` §3–§10 and §13–§14: not read, beyond the required §2/§11/§12 and the hot-reload lines.
- AT-02 (withdrawn): I did not trace a concrete UI-press dispatch call site.
- AT-04: I did not trace the map parser's handling of blank values.
- The three A030 proof bodies were not read; only their proof-map descriptions. The A028/A049 proof body was read.

## What's done well
- **Settled death** is one named predicate tied to the sweep latch, matching `entity_model.md` §7c. AI retention, the queue skip and corpse raise share it.
- **Ordered lower and cancel operations**, plus per-weapon instance numbers, keep the burst-cancel decision (research pin E-7) and remove-then-re-add freshness exact across one drain. A real full-tick test proves it.
- **The draw** scales weights by their largest value, handles subnormal and very large weights, and decides weight 0 on the raw value. Older brain saves load with the new counter at zero.
- **Request lifetime:** subjects carry generations, apply re-checks liveness, and level unload clears queue, storage and the warn-once scope.

## Self-check
Every remaining finding and drift item cites code I read, with the line ranges above.
- AT-01 and AT-02 are withdrawn, with quoted research, plan, proof-map, contract and test text showing why.
- AT-03 is latent; no production caller triggers it.
- AT-05 is a provably unreachable check, a nit.
- AT-04 is in another slice's code and depends on blank keys reaching the runtime.
- No resolved finding was re-reported.
- No tests, Cargo or builds were run, and I claim no runtime evidence.
- No source was edited. I did not write this report file myself; the coordinator saves it.
