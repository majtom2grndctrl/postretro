# S25 — Verifier

Reviewer: independent verifier lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on scoped paths; `git diff 26a1227f8 --` on all six scoped paths and on the out-of-slice producers is empty).

Contract surface (from triage): trigger-bound equip/wield argument validation, host execution and subject capture, and next-tick queue semantics.

## Verdict
**approve.** I checked each layer of the surface against the others:
- SDK emitters and declared types.
- Bind-time validation and error text.
- Host-only gating.
- Execution-time subject capture and filtering.
- Queue push, and the tick-start drain.
- The named-dispatch twin of the same primitives.
- The owner contract: index.md Decisions "Switching is explicit" and "Runtime equip"; research.md E-8, E-10, E-21, E-25, E-32.
- scripting.md §12.

They agree.

The SDK, in both runtimes, emits `{primitive:"equipNpc"|"wieldNpc", kind:"npc", tag?, args:{set|weapon:<name string>}}` (sdk/lib/data_script/commands.ts:246-247, commands.luau:160-161). These args match the closed `EquipArgs`/`WieldArgs` (`deny_unknown_fields`, String) in crates/sim/src/scripting/reactions/npc_equipment.rs:9-18. Both the trigger binder and the named registry use the same parser (`parse_request`, :20-38) and the same enqueue (`queue_request`, :40-54).

The bind step accepts only Tag or Group targets (trigger_bindings/npc_commands.rs:33-36). Named dispatch drops entity-targeted sequence steps at setupLevel, because `equipNpc` is not in the id-step registry (sequence_dispatch.rs:200-211). Sentinel targets are refused on both paths.

Both paths gate host-only with the same predicate:
- trigger path: trigger_commands.rs:279-281 and 282-293;
- named raw-tag path: primitive_dispatch.rs:46-52;
- named group path: group_dispatch.rs:26-31.

`group_commands_apply_here` reads `owner_slot_writes_enabled` (group_resolution.rs:20-22), as scripting.md:843 requires.

Subjects are resolved when the command executes (trigger_commands.rs:545-551) and filtered to non-pawn NPCs (npc_equipment.rs:45-49). That matches E-8 ("subjects resolve at the reaction") and scripting.md:842 ("resolves against whoever exists when the step runs").

The queue drains at the top of the next fixed tick (tick.rs:72-79), ahead of `tick_deferred_effects`. The trigger stage runs later in the tick (tick.rs:295-302), so a trigger-bound step always applies at the next tick's start, in issue order. Teleport, seam and player-event bind sites behave the same: they share `bind_command_at` and call `execute_with_script_ctx`.

The `updateNpcState` extraction into trigger_commands/npc_commands.rs:6-37 matches the removed baseline arm exactly. The only change is `*aggro` becoming the by-value parameter. The early `return` ends the same arm, so behavior is the same.

The three nits are a doc comment that can be read two ways, a host-side test gap, and one assertion that cannot fail.

## Code findings

### 🟢 Nits

**S25-CV-01 — crates/scripting-core/src/typedef/templates/sdk_lib.d.ts:753 (generated sdk/types/postretro.d.ts:2872), with :765 / :2884**
- Doc layer, quoted: `/** One group command: … the group resolves when the command takes effect, so NPCs spawned or players joined before then are included. */` and, on `NpcGroup.equip`, `/** Queue a declared set for the next authoritative tick. */`.
- Runtime layer: trigger_commands.rs:545-551, `let targets = target.resolve(registry, fire_context); …queue_request(registry, targets.as_slice(), request.clone());`. The subjects are captured when the step runs. The test pins this at trigger_bindings/tests.rs:2067-2078: `later`, spawned after the equip executes, is excluded from `queued[0].subjects == [first]`.
- Sequence: a trigger reaction `[npcs({tag:"squad"}).equip(kit), spawner.fire()]` whose spawner gives copies the `squad` tag.
  - A modder who reads "takes effect" as "applies" (docs/scripting-reference.md:701-702 says steps "apply at the next tick's start") expects the new copies to be equipped at N+1, because they spawned before the command took effect.
  - At runtime the copies keep their spawn set. That runtime behavior is correct under E-8.
- The doc can be read as "the step runs", so this is only a nit.
- Proposed fix: on `equip` and `wield` (both the .d.ts and the .luau templates), add one clause: "Captures the matching NPCs when the step runs; applies at the next authoritative tick."
- Note: this file is outside the S25 paths and is being edited concurrently in the working tree (`git status`: ` M crates/scripting-core/src/typedef/templates/sdk_lib.d.ts`). Route the fix to the SDK slice owner.

**S25-CV-02 — crates/sim/src/trigger_bindings/tests.rs:2060-2074 vs 2090-2101**
- The positive capture assertions drive `equip.execute(...)` and `wield.execute(...)`, the ScriptCtx-less path. In production only test code reaches it:
  - tick.rs:328-334 marks it "Literal fixtures only";
  - the only `script_ctx: None` trigger context is the test at sim/mod.rs:2222.
- The production path, `execute_with_script_ctx` (tick.rs:295 → trigger_bindings/mod.rs:265), is checked only on the client side (`owner_slot_writes_enabled.set(false)` gives an empty queue).
- Sequence: change the guard at trigger_commands.rs:279 to return unconditionally for `NpcEquipment`. Expected: the test fails. Actual: both halves still pass, and no trigger-bound equip or wield ever queues on a host. That would break the dev map's use switches, which today only the manual row M01 would catch.
- I found no other test that sends `BoundTriggerCommandKind::NpcEquipment` through the host path. The only match for that variant is trigger_commands.rs:659.
- Proposed fix: before the client check, run `equip.execute_with_script_ctx` once with a fresh `ScriptCtx::new()`. Its default is `owner_slot_writes_enabled = true` (entities/src/ctx.rs:110). Assert that exactly one request is queued for `[first, later]`, then take it and run the existing client control.

**S25-CV-03 — crates/sim/src/trigger_bindings/tests.rs:2089**
- Quoted: `assert!(registry.npc_equipment(first).is_none());`. The test name promises "without_item_writes".
- `spawn_brain` (tests.rs:58-96) installs no carried equipment, and the test supplies no descriptors. Even a wrong implementation that applied the request at once could not create carried state for `first`: the apply path needs a descriptor and skips without one (sim/npc_equipment.rs:26-31). So this assertion cannot fail.
- The two-request queue assertions show that a request was queued. They do not show that nothing was written.
- Proposed fix: install canonical items on `first` (`install_npc_equipment`) and assert they are unchanged after both executions. Otherwise, take "without_item_writes" out of the test name.

## Comment drift
None found in the scoped lines.
- trigger_commands.rs:24-27 and 142-158 (target docs), 285-287 (client gate rationale) and trigger_commands/npc_commands.rs:1-2 (header) match the code.
- The triage text says equipment execution happens in `trigger_commands/npc_commands.rs`. In the code, that module holds only `updateNpcState`, and `NpcEquipment` runs in trigger_commands.rs:545-552. That is a note about the triage text, not about the code.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/trigger_bindings/tests.rs | +95/−0 | +0/−0 | 1-160 (incl. hunk at 65), 1940-2102 (hunk 2009-2102); full diff |
| crates/sim/src/trigger_commands.rs | +21/−26 | +0/−0 | 1-709 (full) |
| crates/sim/src/trigger_commands/npc_commands.rs | +37/−0 (A) | +0/−0 | 1-37 (full); compared to the removed baseline arm in the diff |
| crates/sim/src/trigger_direct_commands/tests.rs | +1/−0 | +0/−0 | 35-65 |
| crates/sim/src/trigger_system/tests.rs | +2/−0 | +0/−0 | 1025-1045, 1240-1275 |
| crates/sim/tests/e10_enemy_death_horde.rs | +1/−0 | +0/−0 | 150-175 |

The `&[]` call-site migrations pass an empty `descriptors` table to `SpawnContext::replace_level_data` (spawner.rs:95-117). That table only feeds the known-weapon filter for archetypes that declare `equipment` (scripting/builtins/npc_equipment.rs:60-66). The no-equipment path does not filter (:86-100), and none of the three fixtures declares `equipment` (cultist; `e10_horde_enemy` spreads `referenceEnemyEntity`). So these migrations change no behavior.

Required context, read completely: context/lib/index.md 1-216; development_guide.md 1-454; testing_guide.md 1-272; E10 index.md 1-425; research.md 1-265; plan.md 1-625; proof-map.md 1-168.

Routed context:
- scripting.md 660-935 (§10.5-§10.8, §11, the whole §12);
- the equipment paragraphs at scripting.md:91 and :750/:755;
- entity_model.md §5 (186-229) and the equipment paragraphs at :71, :114, :175 and :426.

Producers and consumers read outside the scope:
- crates/sim/src/trigger_bindings/npc_commands.rs 1-44
- command_binding.rs 1-598
- trigger_bindings/mod.rs 1-303
- partition.rs 1-300
- crates/sim/src/scripting/reactions/npc_equipment.rs 1-63
- crates/scripting-core/src/group_resolution.rs 19-74
- reaction_dispatch/primitive_dispatch.rs 1-237
- group_dispatch.rs 1-77
- sequence_dispatch.rs 25-214
- reaction_dispatch/mod.rs 360-430
- reaction_registry.rs 16-46
- crates/entities/src/registry/npc_lifecycle.rs 55-110
- registry/npc_equipment/requests.rs 1-45
- entities/src/ctx.rs (`owner_slot_writes_enabled` declaration and default, grep)
- crates/sim/src/sim/npc_equipment.rs 1-60
- sim/tick.rs 55-100 and 180-379
- sim/mod.rs 2195-2235
- spawner.rs 80-140
- scripting/builtins/npc_equipment.rs 1-140
- sdk/lib/data_script/commands.ts 215-255 and commands.luau 135-175
- sdk/types/postretro.d.ts 2870-2900
- docs/scripting-reference.md 584-600 and 615-720
- tests: sim/npc_equipment/tests.rs 375-470 and scripting_systems/group_command_tests.rs 985-1100

## Reading gaps
- scripting.md §2 (33-136) and §11 (690-764): I read only the equipment-related sentences and lines 690-764. The rest of these sections is not on this flow.
- I did not read the scripting.md hot-reload text outside §12. The only hot-reload clause on this flow is in §12, which I read.
- networking.md and resource_management.md §7: not read. This flow (bind → execute → queue) crosses no wire, version gate or socket contract. The host-only rule it relies on is stated in scripting.md:843, which I read.
- crates/sim/src/trigger_bindings/tests.rs 161-1939: not read. These are unchanged lines outside the hunks.
- Apply-time semantics (S28) and request storage (S09): I read them only up to where they consume this contract.

## What's done well
- One parser and one enqueue serve both the trigger binder and the named registry, so the two paths cannot drift on argument shape or subject filtering.
- Arguments are closed (`deny_unknown_fields`) and checked at bind time. A malformed step warns once when the level installs instead of on every fire.
- The `NpcEquipment` host guard covers raw kindless tags as well as kinded groups, so a raw-tag step on a client also does nothing, as scripting.md:843 and :864 require.
- Every request carries the generational ids captured when the step ran. Queue order is issue order across the trigger, teleport, seam and player-event bind sites, and the single drain point at tick start gives "next tick's start, in reaction order" by construction.
- The `updateNpcState` extraction is an exact move.

## Self-check
- Every finding quotes live text at the cited file:line, which I re-read at HEAD efc8661f7. There is no overlay on the scoped or producer paths.
- I checked each contract claim against the owner contract (index.md Decisions, research.md E-8, E-10, E-21, E-25) and against scripting.md §12. No finding changes a Decision or Acceptance row.
- Severities follow the legend: none of the findings causes a defect in the shipped runtime behavior.
- I made no edits and ran no Cargo, build or test. This report claims no runtime evidence.
