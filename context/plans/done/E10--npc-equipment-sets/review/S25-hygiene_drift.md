# S25 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay. No Cargo, build or test was run, so this report claims no runtime evidence. The report is returned inline because I may write only via a Bash heredoc and chose not to create files in a read-only review.

## Verdict
approve (no must-fix, no stale or misleading comment found). The slice is small and mechanical outside the new equip/wield command. The `updateNpcState` extraction matches the removed arm line for line, including the warn/debug text and the `*aggro` to `aggro` change. The in-scope code gets one thing right: the equip/wield queue is drained at the top of the tick (`sim/tick.rs:78`), before the Triggers stage (`tick.rs:219`+), so a trigger-bound equip or wield applies on the next tick. That matches `scripting.md` §12 (Equipment steps). I found five 🟢 nits and no 🔴/🟡. All six paths have 0 overlay lines between 26a1227f8 and HEAD (git diff and status clean on them). Uncommitted edits by other agents sit on neighbouring files only (`crates/sim/src/spawner.rs`, `scripting/primitives/{action_types,mesh_types}.rs`).

## Code findings

### 🟢 Nits
S25-HD-01 — `crates/sim/src/trigger_commands.rs:112-115` — live text: `NpcEquipment { target: BoundTarget, request: postretro_entities::NpcEquipmentRequestKind, },` with no doc comment. Every sibling host-only variant explains its timing (`SeamArmed` :83 "queued host-only for the next tick", `GhostLink` :89, `Trap` :119 "host-only; queues a request…", `AttackPool` :125). A reader cannot tell that this variant queues to the next tick, captures its subjects when it executes, or is host-only. Fix: add a doc such as "`equipNpc` / `wieldNpc`: host-only; subjects captured when the command executes, the request applies at the next tick's start."

S25-HD-02 — `trigger_commands.rs:279-281` — live text: `if matches!(self, Self::NpcEquipment { .. }) && !group_commands_apply_here(script_ctx) { return; }`.
- The guard has no "why".
- It duplicates the existing arm at :325-330, which carries the explanation: `Self::Trap { .. } | Self::AttackPool { .. } if !group_commands_apply_here(script_ctx) => { // Every trap and attack-pool step is host-only; a client latches nothing. }`.
- A Group target is already caught by the guard at :282-293.
- Fix: add `| Self::NpcEquipment { .. }` to the :325 arm, extend its comment to "trap, attack-pool and equipment steps", and delete :279-281. By my reading this changes no behaviour: a client skips the command with either form.

S25-HD-03 — `crates/sim/src/trigger_commands/npc_commands.rs:1-2` — live text: `//! NPC commands executed at the fixed-tick seam.`
- The module holds only `apply_npc_state` (`updateNpcState`).
- The other NPC command, the `NpcEquipment` arm (`trigger_commands.rs:545-552`), stays inline, so the header and module name promise more than the file holds.
- `trigger_commands.rs` is still 709 lines (714 before), over the development guide §2.1 600-line mark, so the extraction did not fix the size problem either. Existing files above the mark are not mandatory refactor targets, and the net change here is −5 lines.
- Fix: either narrow the header to "`updateNpcState` execution", or move the `NpcEquipment` arm body into this module so the name is true.

S25-HD-04 — `trigger_commands.rs:213` and `:659` — `BoundTriggerCommandKind::NpcEquipment` exists only to be returned by the test-only `kind()`. Nothing asserts it: grep for `Kind::NpcEquipment` hits only `:659`. The new test at `trigger_bindings/tests.rs:2011-2102` never calls `.kind()`, though sibling tests do (`tests.rs:1977` GhostLink; UpdateNpcState at :378/:426). Nothing in scope shows that `equipNpc` / `wieldNpc` bind through `CONSEQUENTIAL_PRIMITIVES` (`partition.rs:45-46`) as in-tick commands rather than frame-end residual steps. Fix: assert `equip.kind() == BoundTriggerCommandKind::NpcEquipment`, or drop the variant. Treat this as a coverage question for the verifier lens.

S25-HD-05 — `trigger_bindings/tests.rs:2011` — `npc_equipment_bindings_reject_bad_args_and_capture_at_execution_without_item_writes`. The name does not match what the body asserts.
- "bad args": the body rejects only a missing target (:2018), a special target (`Activators`, :2019) and an unknown key (:2029-2040). Wrong-typed or missing `set` / `weapon` values are not exercised.
- Role gate: the last block (:2090-2101) proves a client (`owner_slot_writes_enabled=false`) queues nothing. The name does not mention it, and it covers only a `Tag` target, not a `Group`.
- Intent comment: nothing explains that `later` is spawned between the two executes (:2067) to prove subjects are captured when the command runs. Per `testing_guide.md` §3 names should state the boundary tested. Fix: split or rename to include the client skip, add a one-line comment on the `later` spawn, and optionally add a missing-`set` / non-string case.

## Comment drift
None blocking. Adjacent items, none in scope paths and none wrong because of this diff:
- 🟢 The governing doc both file headers cite still reads "decided, not yet built" for `equip`/`wield`: `context/lib/scripting.md` :821 and :844, `entity_model.md` :71/:175/:426, `index.md` :104. `plan.md` :225 defers the durable-doc update to the landing step, so this is expected and pending.
- 🟢 `entity_model.md` :71 and :426 link `ready/E10--npc-equipment-sets/`, which no longer exists (it is now `in-progress/`). `context_style_guide.md` §Documentation Lifecycle also says the durable library never links to plans, so this fits the same landing fix.
- 🟢 Adjacent producer, outside scope: the `sim/src/scripting/reactions/npc_equipment.rs:2` header cites "scripting.md §12 (NPC equipment)", but §12 has no section by that name (the text is the "Equipment steps" bullet).
- The hunks in `trigger_direct_commands/tests.rs`, `trigger_system/tests.rs` and `e10_enemy_death_horde.rs` (`&[]` third argument to `replace_level_data`, `rest_exits: Default::default()`) are signature and field migrations with no comments. They are consistent with the live doc at `spawner.rs:95-97`.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/sim/src/trigger_bindings/tests.rs` | +95/−0 | +0/−0 | diff in full; 1-130; 1940-2102 (new test and its helpers) |
| `crates/sim/src/trigger_commands.rs` | +21/−26 | +0/−0 | 1-709 (whole file) |
| `crates/sim/src/trigger_commands/npc_commands.rs` | +37/−0 | +0/−0 | whole file (37 lines) |
| `crates/sim/src/trigger_direct_commands/tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/sim/src/trigger_system/tests.rs` | +2/−0 | +0/−0 | diff hunks; 1020-1040 |
| `crates/sim/tests/e10_enemy_death_horde.rs` | +1/−0 | +0/−0 | diff hunk |

Required context read in full: `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`, E10 `index.md` (1-425), `research.md` (1-265) and `plan.md` (1-625). Read in full from `proof-map.md`: lines 1-60 (the clause table through A011). The persisted rest of the table (A011-M03 and the self-check) was viewed through preview/truncation, not line by line.
Routed contracts: `scripting.md` :672-691 and :765-935 (§10.7, §10.8 and §12 whole), plus :91, :750 and :755; `entity_model.md` :71, :114, :175 and :426.
Producers and consumers read outside scope:
- `trigger_bindings/npc_commands.rs` (whole file) and `trigger_bindings/command_binding.rs:420-480`
- `trigger_bindings/partition.rs:1-200` and `trigger_bindings/mod.rs:150-300`
- `scripting/reactions/npc_equipment.rs` (whole file)
- `entities/src/registry/npc_equipment/requests.rs:1-80`
- `scripting-core/src/group_resolution.rs:1-40`, `reaction_dispatch/primitive_dispatch.rs:30-70` and `reaction_dispatch/mod.rs:395-425`
- `sim/src/sim/npc_equipment.rs:1-80`, `sim/tick.rs:60-82` and `spawner.rs:90-125`
- `sim/npc_equipment/tests.rs:375-440`

## Reading gaps
- `networking.md` and `resource_management.md` §7 were not read. The scoped flow is host-only trigger bind and execute into a registry queue, so it crosses neither the wire nor mounts.
- `entity_model.md` §2, §4 and §7c were read only at the equipment paragraphs (:71, :114, :175, :426), not end to end. `scripting.md` §2 and §11 were read only at the equipment paragraphs.
- `proof-map.md` was read in full only to A011, as noted under Coverage.
- The rest of `trigger_bindings/tests.rs` (130-1940) was not read; only the new test is in scope.

## What's done well
- The `updateNpcState` extraction preserves behaviour, log text included, and uses `pub(super)` correctly.
- The equip/wield binding rejects missing, special and unknown-key inputs. Targets are captured on execution and filtered through `is_npc` and `!is_player_pawn` before queueing.
- The new test checks the order and fire-time subject sets (`[first]` vs `[first, later]`), the request kinds, and that nothing is written to carried equipment at queue time.
- The test also proves the client-role skip on the `execute_with_script_ctx` path.

## Self-check
I quoted the live on-disk text for each finding and confirmed that no commit after 26a1227f8 touches the scoped paths. The `Trap`/`AttackPool` arm equivalence in HD-02 is by reading, not execution. No memory facts from the user snapshot were used. No tests or builds were executed.
