# S13 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (no post-baseline overlay on these paths; `git diff 26a1227f8..HEAD` on the three paths is empty).

## Verdict
**approve_after_fixes.**

I traced the full FullSession tick, then capture and codec, then client composition, through every scoped test. That covers:
- the dormant hand swap;
- equip under cadence and packet loss;
- touch pickup and drop;
- death before and after the AI stage;
- the built-in-only record;
- staged reload deletion and deferral, followed by real firing;
- the paired 256-NPC capacity run.

The flows run in the order production uses:
- `apply_requests` runs at tick start, before `tick_deferred_effects` (sim/tick.rs:76-80).
- `ingest_ready_remote_hits` runs before AI (tick.rs:506-509), so the test's "pre-AI" death really is pre-AI.
- Death settles at the end sweep. Settled-death cancellation and the missing-incoming cancel run in `AiWeaponControllers::sync` (ai/weapon_controller/lifecycle.rs:32-73).
- `CancelSwitch` is pushed by the reload refresh (scripting-core/refresh_plan/equipment.rs:145) and replayed in `begin_tick` (switching.rs:45-68).
- Identity 0 decides on tick%4==0 and on dormant runs at multiples of 30, deciding at 120 (sim/npc_tiers.rs:31-65). That matches the hard-coded ticks 113, 119 and 120 in the dormant test.

I found no ordering, lifecycle or producer/consumer defect in production code. Three tests, however, carry acceptance clauses they never exercise (CT-01..03). These are proof-strength fixes. No Decision or Acceptance row changes.

## Code findings

### 🟡 Should fix

**S13-CT-01 — crates/netcode/src/npc_equipment_reload_combat_tests.rs:384-424**

Quoted:
- line 393: `let id = s.spawn(Some("kit"));`
- line 401: `assert_eq!(s.phase(id), None);`
- line 418: `assert!(s.sim.shots.iter().all(|(_, weapon)| weapon != "pistol"));`
- line 422: `assert_eq!(s.sim.net.mounts(id), pairs(&[("hand_r", RIFLE_EXO)]));`

Sequence:
1. The actor is spawned directly, not through `combat_actor`. The pawn therefore keeps `DEFAULT_ENEMY_FACTION_INDEX` (lifecycle_tests.rs:186-189), so it is friendly and the NPC has no target.
2. `gun` is never set, so the `rifleShot` row guard `state('gun').gt(0)` is false.
3. The spec has `pistol_attack:false`, so the pistol has no attack at all.
4. After `start_switch(rifle, raising)` → staged removal of `equipment` → step, the test checks the canonical `phase()` (209-217) and 20 ticks of "no pistol shot".

Expected: A084's clause ("leaves the NPC wielding the attack weapon with no switch running … no shot of a removed weapon fires") observed through real fire. The implicit rifle should be available after the cancel and the pistol should never fire.

Actual:
- No shot of any kind can occur, so line 418 is vacuous.
- "Both controller phases" is shown only through the canonical projection.
- `ActorWeapons::ready` reads canonical state only (ai/weapon_controller/switching.rs:8-14). Nothing observes the private `CancelSwitch` replay, and nothing shows the rifle is usable after the cancel.
- Line 422 checks only the client against a literal; there is no host mirror.

Proposed fix: after the cancel step:
- make the pawn hostile (`PLAYER_FACTION_INDEX`);
- place the actor as `combat_actor` does (always-active, facing −X);
- set `gun=1`;
- `expect_shot(id, "rifle", N)`, still asserting no pistol shot;
- use `assert_mirror`.

**S13-CT-02 — crates/netcode/src/npc_equipment_lifecycle_tests.rs:507-537**

Quoted:
- 507: `s.receive();`
- 509: `s.step(false, true, None);`
- 520: `s.step(true, false, None);`
- 526: `let raw = s.receive();`
- 533: `s.assert_mirror(id);`

Sequence: receive → pickup tick → drop tick → receive. Nothing is captured, ingested or received while the NPC is held.

Expected (A042 / E-29): the mount list is the same "on the host and on a connected client" across the hold and drop. The held interval's records (no `Mesh`, so no `MeshAnimationState`; metadata gated by `descriptor_entity_class`/`capture_npc_equipment`, netcode/replication/capture.rs:111-113, 260-296) should be shown not to perturb the client.

Actual:
- The client copy still holds its pre-pickup composition.
- `assert_mirror` (347-349) compares that untouched copy with the host's rebuilt mesh.
- The literal at 534-537 therefore proves only the host's drop reconstruction. A held-interval record that dropped metadata or disturbed the client copy would go undetected.

Proposed fix: after the pickup step, call `s.receive()`. Assert that the held record still carries `has_npc_equipment` with `wielded_weapon == "pistol"` and that the client mounts are unchanged. Then drop and assert again.

**S13-CT-03 — crates/netcode/src/npc_equipment_lifecycle_tests.rs:585-621**

Quoted:
- 598: `d.equipment.as_mut().unwrap()[0].set.wield = Some("cannon".into());`
- 618: `assert!(raw.records[0].npc_equipment.wielded_weapon.is_empty());`
- 620: `assert_eq!(s.net.mounts(id), pairs(&[("head", BACKPACK)]));`

Sequence: spawn with a cannon-only set → record → client mounts. The graph's only attack is `rifleShot` on `rifle` (139-142), and no step ever runs.

Expected (A018): "its cannon fires, its record's wielded name is empty, and a connected client draws nothing in hand."

Actual:
- Firing is never exercised. The fixture has no cannon attack and runs no tick.
- The other A018 proofs in proof-map.md:67 fire a built-in only while a hand weapon is wielded and lowering. Example: `npc_equipment_runtime_builtin_fires_while_other_hand_is_lowering`, crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs:448-485, asserts `hand == FIRST`.
- The empty-hand path (`actor_weapons.hand = None`, lifecycle.rs:141-148) is never driven to a shot.

Proposed fix: give this fixture a `cannonShot` attack row. Then make the pawn hostile, place the actor as `combat_actor` does, step, and expect a `cannon` projectile while `wielded_weapon` stays `None`.

### 🟢 Nits

**S13-CT-04 — crates/netcode/src/npc_equipment_reload_combat_tests.rs:244, 297-331**

Quoted:
- 244: `self.state(id, "gun", 0.0);`
- 311: `s.request(id, "pistol"); // Resolves after the commit, never against the old table.`

Sequence (raising=false): the hand is the rifle and the target is the deleted pistol. The cancel step (324-327) runs, then `assert_only_survivors`, which zeroes `gun` before checking the cannon and the jab.

Expected: the outgoing rifle stays in hand `Idle` and available, per Decisions › Hot reload: "the weapon then in hand stays, Idle".

Actual:
- Rifle availability after the cancel is masked by the guard, so the kept rifle is never fired. The AI test only checks private `Idle` (ai npc_equipment_reload_tests.rs:76-81).
- The queued request at line 311 names the running target (lowering) or the hand (raising). The player request policy refuses both under either descriptor table, so it does not test "resolves after the commit". The discriminating case is test 334-351.

Proposed fix: in the lowering variant, `expect_shot(id, "rifle", …)` with `gun=1` before `assert_only_survivors`. Reword the line 311 comment, or drop the request.

**S13-CT-05 — crates/netcode/src/npc_equipment_reload_combat_tests.rs:431-463, 500-505**

Sequence: the `draw` clip with `swap@0.8` is installed into the store and tables after spawn and rebound (446-462). After the reload, the graph `wield` from a deleted hand is asserted to swap on its start tick.

Expected: the clip_swap=true variant should show the event was live and ignored, as the AI counterpart does with `scene.brain(enemy).clip_clock.time < 0.8` (ai npc_equipment_reload_tests.rs:113-117).

Actual: nothing observes that the brain's clip clock tracks `draw`, or that the event binds. If binding silently failed, this variant would collapse into the no-clip variant and still pass.

Proposed fix: on the start tick, assert the brain's clip clock is on `draw` with time < 0.8, or assert the swap event is resolvable for the bound clip.

## Comment drift
- 🟢 **npc_equipment_reload_combat_tests.rs:191-195.** Message: `"deleted active attack leaves on the actual identity-zero decide"`.
  - No caller enters `expect_shot` with the brain in `pistolShot` after the deletion:
    - test 297 zeroes `gun` (244) first;
    - test 426's post-reload ticks (469-479) bypass `expect_shot`;
    - tests 354 and 532 keep the pistol.
  - `pistolShot:[{to:'idle'}]` (line 73) leaves unconditionally anyway.
  - The check really proves "never (re)enters `pistolShot`". Reword.
- 🟢 **npc_equipment_reload_combat_tests.rs:311.** See CT-04: the comment claims a discrimination the request cannot provide.
- 🟢 **npc_equipment_capacity_tests.rs:2.** `// See context/plans/in-progress/E10--npc-equipment-sets/plan.md (CAP).` The header points at an ephemeral in-progress plan that moves at landing. development_guide §5.2 asks headers to name the governing context file; that is `context/lib/testing_guide.md` §Resource bounds, or the done plan after landing.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/npc_equipment_capacity_tests.rs | +215/−0 | +0/−0 | 1-215 (all) |
| crates/netcode/src/npc_equipment_lifecycle_tests.rs | +628/−0 | +0/−0 | 1-628 (all) |
| crates/netcode/src/npc_equipment_reload_combat_tests.rs | +561/−0 | +0/−0 | 1-561 (all) |

**Required context read completely:**
- context/lib/index.md 1-216
- development_guide.md 1-454
- testing_guide.md 1-272
- E10 index.md 1-425
- research.md 1-265
- plan.md 1-626, in three chunks
- proof-map.md 1-168
- capacity.md, task6-lifecycle-notes.md
- review/triage.md 1-60 (S13 entry and preamble taken from the packet)

**Routed contracts (sections crossed):**
- entity_model.md 56-115 (§2 weapon vocabulary, mounts, equipment sets, weapon state, layers), 116-225 (§3 lifecycle and held ownership, §4 equipment selection, §5 update order), 321-436 (§7c complete, including tick tiers, life states, equipment and switching).
- networking.md 337-381 (apply invariant, snapshot apply ordering, metadata validity gates including NPC carried equipment), plus the §Version gates line 1456.
- scripting.md lines 91, 755, 844 (equipment declarations, capacity exception, equip and wield steps), plus a hot-reload grep.
- resource_management.md 496-545 (§7).

**Producers and consumers read outside scope:**
- crates/netcode/src/npc_equipment_tests.rs 1-331 (parent `Session`)
- crates/netcode/src/npc_equipment_reload_tests.rs 1-530 (`ReloadSession`, parent of the combat tests)
- crates/netcode/src/weapon_mounts_tests.rs 36-260 (fixtures, `mounted`, `pairs`, `store`)
- crates/netcode/src/weapon_mounts.rs 280-296 (module gating)
- crates/netcode/src/replication/capture.rs 1-200, 260-296
- crates/netcode/src/replication.rs 290-330
- crates/sim/src/sim/tick.rs 40-149, 440-689
- crates/sim/src/sim/tick_start.rs 164-224
- crates/sim/src/npc_tiers.rs 20-80, 180-215
- crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs 21-34
- crates/ai/src/weapon_controller/lifecycle.rs 1-240
- crates/ai/src/weapon_controller/switching.rs 1-197
- crates/ai/src/clip_clock/npc_equipment_reload_tests.rs 1-130
- crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs 448-485
- crates/entities/src/registry/npc_equipment/switching.rs 96-160
- crates/scripting-core/src/refresh_plan/equipment.rs 120-160

## Reading gaps
- entity_model.md: 1-55, 226-320 and 437-497 not read (§1, §6, §7 collision and environment, §7d, §7e, §8, §9). This flow does not cross them.
- networking.md: everything except 337-381 and the version-gate headings. That includes §Combat authority, §Time sync and §Host input command queue. This flow does not depend on them.
- scripting.md: only the equipment lines and greps. §2, §11 and §12 were not read end to end. The flow's step semantics were taken from the brief, which mirrors them.
- resource_management.md outside §7.
- Production AI internals beyond the controller lifecycle and switching: `advance_actor`, apply, graph_eval, and sim `npc_equipment::apply_requests`. Behavior there was inferred from the brief and plan, not traced line by line.

## What's done well
- The tests drive the real fixed tick (`simulate_tick_scheduled`), the real NPC scheduler, TouchSystem and the end-of-tick death sweep, then production capture, codec and client materialize. They pin exact swap and ready ticks (113/119) and include positive controls: facing check, `RunDormant{decide:true}`, and a real first shot.
- The death matrix covers before/after the AI stage at mid-lower, lower-ending and mid-raise, and asserts that settlement happens only at the real sweep (`settle_death`'s negative assert).
- The cadence test varies 1/2/3-tick groupings plus a lost first carrier.
- The reload combat fixture uses mode-only projectiles, so deletion is genuinely immediate. Test 334-351 is a properly discriminating removed-holstered-target request. The missing-hand test indirectly proves the holstered rifle is unavailable, because cannon fire requires the rifle row to be skipped.
- The capacity test runs paired, order-alternated samples with workload controls (exact switches and skips, no shots, 1,200 samples) and keeps queue apply outside the timed span.

## Self-check
- Every scoped line in all three files was read in full. No overlay exists.
- Each finding cites live file:line and quoted text, and names the step, the expectation and the actual behaviour. Two claims were checked against source:
  - CT-01's "friendly target": lifecycle 186-189 vs combat_actor 160-168.
  - CT-03's "no empty-hand built-in fire anywhere": grep plus runtime_tests 448-485.
- I found no production defect. All findings are proof strength or comment drift, and none would change a Decision or Acceptance row.
- No tests or Cargo commands were run, and no runtime evidence is claimed. No files were written.

No memory content was used.
