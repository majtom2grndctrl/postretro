# SEAM1 — Seam Tracer
Reviewer: independent tracer lens (opus); HEAD efc8661f7 per brief, but live HEAD is 568105a (the overlay is committed there; working tree clean on all traced paths); target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve.** I traced the ordered command flow end to end and found no source-grounded defect. The source orders the steps as follows:

1. **Queueing.** A reaction or bound trigger on tick N queues requests whose subjects are captured as generational `EntityId`s. They go through `crates/sim/src/scripting/reactions/npc_equipment.rs` and are filtered by `is_npc` and `!is_player_pawn`. A client's dispatch is refused by role at `trigger_commands.rs:279` and `group_dispatch.rs`.
2. **Apply at tick N+1.** `tick_start::begin_tick` advances the host tick (`tick_start.rs:32`) before `simulate`. `simulate` drains the queue at `tick.rs:78`, before `tick_deferred_effects` at `tick.rs:79`, so every impact phase on N+1, mover crush included, sees the post-equip stack. Hits during tick N's projectile and remote-hit stages (`tick.rs:500-521`) still see the pre-equip stack.
3. **Apply rules** (`crates/sim/src/sim/npc_equipment.rs:17-89`):
   - settled-dead subjects are skipped silently (line 23);
   - an uncarried weapon or missing set warns and does not mark priority (lines 38-44 and 51-56);
   - a carried no-op (the hand, the running target, unresolved, built-in) marks `script_applied_tick` and starts nothing (lines 57-65);
   - an admitted request goes through the shared `wieldable_switch_request` (`weapon_stage/switching.rs:17-27`), which gives zero-elapsed retarget semantics and player-equivalent refusals;
   - `equip` cancels any switch and keeps the outgoing or incoming hand when the new set carries it (lines 113-124 and 168-170).
4. **AI replay.** The AI `begin_tick` replays the ordered `BeginLower`/`CancelSwitch` operations before advancing any timer (`weapon_controller/lifecycle.rs:187-199`). So a dropped weapon's burst is cancelled before `advance_actor` on the apply tick, and a zero `lowerMs` swaps on the start tick with the raise not advanced. The graph `wield` that tick is refused by `script_applied_tick == host_tick`, in both `brain_programs/equipment.rs` (`can_enter_wield`) and `weapon_controller/switching.rs` (`request_graph_switch`).
5. **Availability gating** makes an unavailable weapon's rows skip with no turn and no whiff:
   - row skip and active-path exit: `graph_eval/transitions.rs`;
   - turn release and the hard gate: `attack_turns/lifecycle.rs`;
   - the per-weapon `ready` filter: `weapon_controller.rs` (`advance_actor`).
6. **Down, held and death.**
   - Down and held NPCs clear the clip source and run on their timers (`lifecycle.rs:196-199`).
   - A settled death drops the controller and cancels the registry switch on the next `sync` (`lifecycle.rs:32-50`). This leaves the incoming weapon in hand when the lower ended on the death tick, as pin E-34 (`index.md:286`) requires.
   - Revive resets weapons only from a settled death, through the committed change at `npc_lifecycle.rs:232-246`.
7. **Presentation and capture.** The hand swap marks a mount change. That change is drained after each fixed tick (`frame_loop/mod.rs:1171`, `npc_mounts.rs:150-169`) and on staged commit (`staged_manifest_lifecycle.rs:165`). Snapshot capture is revision-cached and reads only current items (`replication/capture.rs:261-300`).

## Code findings
None.

Candidates I examined and discarded, with the reason each one cannot occur:
- **Wield skips a subject with no equipment entry or descriptor without warning** (`sim/npc_equipment.rs:30-32, 48-50`). It is unreachable for live NPCs: `equip_at_spawn` (`builtins/npc_equipment.rs:29-119`) installs an entry on every brain NPC without movement, and `is_npc` (`npc_lifecycle.rs:70-76`) requires Brain and no PlayerMovement.
- **A carried, non-built-in, resolved target with `wielded_weapon == None` never starts** (`sim/npc_equipment.rs:66-79`). It is unreachable: both spawn and `equip` wield the first carried non-built-in weapon (`builtins/npc_equipment.rs:73-79`, `sim/npc_equipment.rs:113-124`). Built-in status changes only through mesh edits, which reload defers.
- **A removed override on an expression-capacity layer leaves a stale capacity** (`sim/npc_equipment.rs:154-157`). Load rejects overrides of expression-capacity layers (`index.md:339`), so the stale path cannot occur.
- **A legacy archetype wields a host hand the client cannot see.** The wire sends absent items when there is no equipment block (`capture.rs:284`), but such an archetype carries at most one non-built-in weapon (`index.md:30`). Any wield is therefore a no-op or a built-in, and client composition matches.
- **A pre-tick script impact precedes `apply_requests`** (`frame_loop/mod.rs:825` before `853`/`78`). Those impacts belong to the reaction tick, which pin E-2 says drains the pre-equip stack, so the order is consistent.
- **The registry keeps a `CancelSwitch` operation after its controller retires on a settled death** (`lifecycle.rs:42-48`). The NPC never fires again until revive, and revive clears the operations through `reset_npc_equipment_weapons`, so the leftover is harmless.

## Comment drift
None. The flow comments match the code: `tick.rs:72-75`, `sim/npc_equipment.rs:1-3`, `npc_mounts.rs:146-149`, `lifecycle.rs:8` and `lifecycle.rs:174`, and `frame_loop/mod.rs:1167-1170`.

## Coverage
Baseline is cfbcaad14..26a1227f8; Overlay is 26a1227f8..568105a (now committed; working tree clean). Overlay "—" means no change.

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| sdk/lib/data_script/commands.ts | +5/-0 | — | 1-80, 220-260 |
| sdk/lib/data_script/equipment.ts | +71/-0 | +4/-3 | full |
| crates/sim/src/scripting/reactions/npc_equipment.rs | +63/-0 | — | 1-63 |
| crates/sim/src/trigger_bindings/npc_commands.rs | +44/-0 | — | 1-44 |
| crates/sim/src/trigger_commands/npc_commands.rs | +37/-0 | — | 1-37 |
| crates/sim/src/trigger_commands.rs | +21/-26 | — | 95-130, 183-300, 520-670, baseline diff |
| crates/sim/src/sim/tick.rs | +1/-0 | — | 1-854 |
| crates/sim/src/sim/npc_equipment.rs | +174/-0 | — | 1-175 |
| crates/entities/src/registry/npc_equipment.rs | +347/-0 | +7/-13 | 1-341 |
| crates/entities/src/registry/npc_equipment/switching.rs | +321/-0 | +13/-6 | 1-328 |
| crates/entities/src/registry/npc_equipment/requests.rs | +75/-0 | +2/-2 | 1-75 |
| crates/entities/src/registry/npc_lifecycle.rs | +12/-0 | +163/-1 | 1-200, 232-272, overlay diff |
| crates/sim/src/sim/weapon_stage/switching.rs | +75/-0 | — | 1-75 |
| crates/ai/src/weapon_controller.rs | +29/-135 | +3/-2 | 1-463 |
| crates/ai/src/weapon_controller/lifecycle.rs | +240/-0 | — | 1-240 |
| crates/ai/src/weapon_controller/switching.rs | +197/-0 | — | 1-197 |
| crates/ai/src/npc_equipment.rs | +108/-0 | +2/-1 | 1-109 |
| crates/ai/src/clip_clock/wield.rs | +129/-0 | +29/-9 | 1-149 |
| crates/ai/src/brain_programs/equipment.rs | +207/-0 | — | 1-207 |
| crates/ai/src/brain_scope/equipment.rs | +47/-0 | — | 1-47 |
| crates/ai/src/graph_eval/availability.rs | +56/-0 | — | 1-56 |
| crates/ai/src/graph_eval/transitions.rs | +375/-0 | — | 1-375 |
| crates/ai/src/brain_programs/projectile_attacks.rs | +29/-20 | +2/-2 | 1-149 |
| crates/ai/src/brain_programs.rs | +20/-4 | +3/-3 | 40-349 |
| crates/ai/src/compute/behavior_step.rs | +269/-0 | — | 1-269 |
| crates/ai/src/compute.rs | +42/-207 | — | 540-799 |
| crates/ai/src/attack_turns/lifecycle.rs | +37/-17 | +5/-3 | 1-447 |
| crates/ai/src/apply.rs | +9/-1 | — | 255-654 |
| crates/ai/src/lib.rs | +8/-2 | — | 500-848 |
| crates/sim/src/scripting/builtins/npc_equipment.rs | +157/-0 | +5/-0 | 1-162 |
| crates/sim/src/scripting/builtins/npc_mounts.rs | +258/-14 | +4/-2 | 1-453 |
| crates/netcode/src/replication/capture.rs | +296/-0 | +13/-9 | 1-300 |
| crates/sim/src/scripting_systems/health.rs | +127/-0 | — | 100-244 |
| crates/postretro/src/frame_loop/mod.rs | +6/-0 | +6/-1 | 820-929, 1160-1185 |
| crates/sim/src/sim/npc_equipment/priority_tests.rs | (test) | — | 160-249, test names |

Required context read:
- `context/lib/index.md`, `development_guide.md` and `testing_guide.md`, in full;
- E10 `index.md`, `research.md`, `plan.md` and `proof-map.md`, in full;
- `entity_model.md` 21-230 and 321-437;
- `scripting.md` 690-939 and line 91;
- `networking.md` 353-381;
- `resource_management.md` 496-540;
- `triage.md` 630-664;
- `scope.json` slice lists for S03-S09, S12, S13, S16, S24, S25, S27 and S28.

Producers and consumers read outside the scope list:
- `crates/scripting-core/src/reaction_dispatch/primitive_dispatch.rs` 30-80 and `group_dispatch.rs` 18-68;
- `crates/sim/src/trigger_bindings/mod.rs` 120-215 and `partition.rs` 30-70;
- `crates/sim/src/sim/tick_start.rs` 1-80 and 195-240;
- `crates/entities/src/registry.rs` 62-68 and 1660-1685;
- `crates/sim/src/sim/defense_layers.rs` 1-60;
- `crates/sim/src/sim/weapon_stage.rs` 31-48, `state.rs` 18-237 and 337-369, and `reload.rs` 55-117.

## Reading gaps
- `crates/ai/src/lib.rs` 1-499
- `crates/ai/src/compute.rs` 1-539 and 800-end
- `crates/ai/src/apply.rs` 1-254 and 655-end
- `crates/sim/src/scripting_systems/health.rs` 1-99 and 245-1072
- `crates/sim/src/trigger_commands.rs` outside the ranges listed above
- `crates/postretro/src/frame_loop/mod.rs` outside 820-929 and 1160-1185
- `crates/entities/src/registry/npc_lifecycle.rs` 201-231 and 273-end
- `sdk/lib/data_script/commands.ts` 81-219 and 261-end
- Test bodies not read:
  - `crates/sim/src/sim/npc_equipment/tests.rs` and `impact_mount_tests.rs`, plus `priority_tests.rs` outside 160-249;
  - S05 `clip_clock/npc_equipment_runtime_tests.rs` and `queue_resource_tests.rs`;
  - S06 `queue_stage_timing_tests`;
  - S08 `npc_availability_tests`;
  - S13 netcode `npc_equipment_lifecycle_tests.rs`;
  - S24 `group_command_tests`.

  The FullSession and queue proofs therefore corroborate this flow by test name only.
- S16 `brain.ts` and `entity_references`
- `weapon_mounts.rs` and `defense_parameters.rs`
- Context-doc sections not read: `entity_model.md` sections outside 21-230 and 321-437, `scripting.md` §1-§10 (apart from line 91), and `networking.md` outside 353-381.

## What's done well
- One shared, identity-based policy, `wieldable_switch_request`, serves both script steps and graph switches, so retarget and refusal behavior matches the player by construction.
- Ordered `NpcWeaponOperation` replay in `begin_tick`, ahead of the timers and `advance_actor`, gives deterministic burst cancellation on the apply tick under any frame split.
- Placing `apply_requests` right before `tick_deferred_effects` makes the pre-equip and post-equip hit boundary a single line in `tick.rs`.
- Settled death has one definition, `npc_death_has_settled`, shared by apply, `sync` and the lifecycle reset. The committed `npc_lifecycle.rs:232-246` change keeps an unsettled down-to-living revive from wiping weapon state.
- Capture is revision-cached and emits only current items, never set identity.

## Self-check
- No tests, Cargo or builds were run; every statement is from reading source.
- No file was written: the harness is strictly read-only, so I am returning this report instead of writing `review/SEAM1-tracer.md`.
- I did not re-report any already-resolved finding (S01-CV-01, S02-HD-01/02/03, S03-HD-01/02, S03-CT-CD01, S04-CT-01). For S04-CT-01, the live code at `ai/src/npc_equipment.rs` invalidates the source only for the entry or interruption and `settle_switch` clears it as a fallback, so that issue no longer occurs.
- No owner decision is proposed.
- Memory: nothing I used came from user memory, and I have nothing new to propose saving.
