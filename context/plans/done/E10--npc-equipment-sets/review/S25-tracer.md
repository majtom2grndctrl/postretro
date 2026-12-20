# S25 — Tracer

Reviewer: independent tracer lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve_after_fixes.** I traced the named flow by execution and it is correct:

1. **Bind.** `command_binding.rs:449-451` routes `equipNpc`/`wieldNpc` to `bind_npc_equipment` (`trigger_bindings/npc_commands.rs:28-44`). That accepts only `Tag` or `Group` targets and parses closed args (`reactions/npc_equipment.rs:9-38`, `deny_unknown_fields`). Names stay unresolved at bind, as E-13 requires.
2. **Partition.** Both primitives are consequential (`partition.rs:45-46`), so they bind in-tick in authored order.
3. **Execute.** Production reaches the command through `frame_loop/mod.rs:1058` (`script_ctx: Some`) → `tick.rs:295` → `trigger_bindings/mod.rs:265` → `execute_with_script_ctx`. A client returns silently at `trigger_commands.rs:279-281`. The host falls through `:416` to `execute_non_store` `:545-552`. Targets resolve at fire time (`:668-681`), so subjects are captured at the reaction, not at bind.
4. **Queue.** `queue_request` (`reactions/npc_equipment.rs:40-54`) keeps only NPCs that are not player pawns. This also covers the kindless `Transform` scan a raw `Tag` target does. The FIFO push is at `requests.rs:15-17`.
5. **Apply.** The only consumer drains at the next tick's start, before `tick_deferred_effects` (`tick.rs:76-80`). The Triggers stage runs later in the tick (`tick.rs:219`+). So a step queued on tick N applies at N+1 for every in-tick source (teleport, trigger, seam, player event) and for frame-end named dispatch. Apply re-checks liveness and settled death by generation (`sim/npc_equipment.rs:23`), so despawned and settled subjects are skipped silently (E-8, E-25).

Two other checks:
- The `UpdateNpcState` extraction into `trigger_commands/npc_commands.rs:6-37` is byte-equivalent to the removed body; only `*aggro` became a by-value `aggro`.
- The `&[]` and `rest_exits` additions in the three other test files are mechanical. None of those tests asserts carried weapons.

The one should-fix is that the flow's production entry has no positive test.

## Code findings

### 🟡 Should fix
**S25-CT-01 — `crates/sim/src/trigger_bindings/tests.rs:2060`, `:2068` (positive cases) and `:2093` (only `execute_with_script_ctx` call)**
- **What the test does.** It proves fire-time capture with `equip.execute(` and `wield.execute(`. Those use the non-script path `BoundTriggerCommand::execute` (`trigger_commands.rs:226-268`). In the sim tick that path runs only in the fixtures-only "Literal fixtures only" branch (`tick.rs:327-357`). The test's only `execute_with_script_ctx` call is the client-negative case: `owner_slot_writes_enabled.set(false)`, then it asserts the queue is empty.
- **What production does.** Every bound command goes through `execute_with_script_ctx` (`trigger_bindings/mod.rs:265`).
- **The sequence the tests miss.** Host, owner writes enabled, trigger fires: `trigger_commands.rs:279` sees the host → `match` at `:294` → `_ =>` at `:416` → `:545` queues. I expected a test to observe a non-empty queue at that step. None does:
  - The other equipment tests queue through named dispatch (`group_command_tests.rs:992`, `sim/npc_equipment/tests.rs:381`) or push directly with `queue_npc_equipment_request` (netcode and AI tests).
  - No bound test runs a `BoundTarget::Group` target (`trigger_commands.rs:681`), even though both SDKs emit only group targets (`commands.ts:246-247`, `commands.luau:160-161`).
  - No bound test covers a same-tagged non-NPC under a raw `Tag` (prop or pawn). For that case, `queue_request`'s filter is the only guard.
- **Regressions that would pass every automated test.** An inverted `!` at `:279`, or a future arm in `execute_with_script_ctx` that swallows `NpcEquipment` before `_ =>`. Either would silently drop every trigger-bound equip or wield on the host, including the dev map's three switches (`npc-equipment-test.map` `on_fire` `equipment.rearm`/`sling`/`disarm`). Only manual row M01 would catch it.
- **Proposed fix.** In this test, or a sibling:
  - Run both bound commands through `execute_with_script_ctx` on a host `ScriptCtx` (`owner_slot_writes_enabled` true), following the ghost-link precedent at `tests.rs:1975-1986`.
  - Use a `Group(GroupTarget{kind: Npc, tag: Some("squad")})` target alongside the raw `Tag`.
  - Add a same-tagged non-brain prop and a seat-bound brained pawn, and assert they are excluded.
  - Assert ordered subjects, then the client negative.
  - Ideally also drive one real trigger tick → next tick and observe the apply.

### 🟢 Nits
**S25-CT-02 — `crates/sim/src/trigger_bindings/tests.rs:2089`** — `assert!(registry.npc_equipment(first).is_none());`
- `spawn_brain` (`:58-96`) installs no canonical equipment and no `DescriptorProvenance`. Even a synchronous apply would skip this entity: `sim/npc_equipment.rs:26-32` continues without a descriptor, and `:48` and `:98` return without an entry. So the assertion cannot fail.
- The test name claims "without item writes". The real proof of deferral is `queued.len() == 2` at `:2076` (the requests were not consumed).
- Fix: spawn the subject through the real materialize path with a descriptor and equipment, then assert its items are unchanged until `apply_requests`. Otherwise, drop the assertion and the name clause.

**S25-CT-03 — `crates/sim/src/trigger_commands.rs:112-115`** — `NpcEquipment { target, request }` has no doc comment.
- The sibling queued host-only variants document their host-only rule and when the queue applies: `SeamArmed` `:83-84`, `GhostLink` `:89-90`, `Trap` `:119-120`, `AttackPool` `:125-126`.
- Suggest one line: host-only; queues a request that applies at the next tick's start, in reaction order, whatever source issued it. This one differs from `Trap`, whose trigger-issued step acts on the same tick.

## Comment drift
None. The new headers (`trigger_commands/npc_commands.rs:1-2`, `trigger_bindings/npc_commands.rs:1-2`) and the retained comments at `trigger_commands.rs:24-27`, `:143-149` and `:285-287` match the live behavior.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/sim/src/trigger_bindings/tests.rs` | +95/−0 | +0/−0 | 1–200, 1940–2102 (all changed lines: 65 and 2009–2102) |
| `crates/sim/src/trigger_commands.rs` | +21/−26 | +0/−0 | 1–709 (whole file) |
| `crates/sim/src/trigger_commands/npc_commands.rs` | +37/−0 | +0/−0 | 1–37 (whole file) |
| `crates/sim/src/trigger_direct_commands/tests.rs` | +1/−0 | +0/−0 | 20–75 |
| `crates/sim/src/trigger_system/tests.rs` | +2/−0 | +0/−0 | 1020–1060, 1215–1320 |
| `crates/sim/tests/e10_enemy_death_horde.rs` | +1/−0 | +0/−0 | 120–240 |

No overlay: `git diff 26a1227f8 --` on these six paths is empty. The working tree has unrelated edits elsewhere, none on these paths.

**Required context read completely:**
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`
- E10 `index.md`, `research.md`, `plan.md` (1–626), `proof-map.md`
- `scripting.md` §12 (765–935)
- `entity_model.md` §5 (186–224), plus its equipment paragraphs at 71, 114, 175 and 426

**Producers and consumers read outside scope:**
- `crates/sim/src/trigger_bindings/npc_commands.rs` 1–44
- `trigger_bindings/command_binding.rs` 1–598
- `trigger_bindings/mod.rs` 1–303
- `trigger_bindings/partition.rs` 1–300
- `crates/sim/src/scripting/reactions/npc_equipment.rs` 1–63
- `crates/entities/src/registry/npc_equipment/requests.rs` 1–75
- `crates/sim/src/sim/npc_equipment.rs` 1–174
- `crates/sim/src/sim/tick.rs` 30–430
- `crates/scripting-core/src/group_resolution.rs` 1–74
- `crates/scripting-core/src/reaction_dispatch/primitive_dispatch.rs` 30–70
- `crates/scripting-core/src/reaction_dispatch/mod.rs` 390–415
- `crates/entities/src/registry/npc_lifecycle.rs` 70–76
- `crates/sim/src/spawner.rs` 98–140 and 232–332
- `crates/sim/src/scripting/builtins/npc_equipment.rs` 1–80
- `crates/sim/src/scripting_systems/group_command_tests.rs` 985–1090
- `crates/sim/src/sim/npc_equipment/tests.rs` 370–461
- `crates/postretro/src/frame_loop/mod.rs` 1040–1075
- `sdk/lib/data_script/commands.ts:246-247`, `commands.luau:160-161`
- `content/dev/scripts/equipment-surface.ts:144-146` and the dev map's `on_fire` lines
- Grep only: callers of `execute`/`execute_with_script_ctx`; all producers and consumers of `queue_npc_equipment_request`/`take_npc_equipment_requests`/`apply_requests`

## Reading gaps
- `crates/sim/src/trigger_bindings/tests.rs` 201–1939: unchanged tests outside this flow. A grep confirmed no other equipment reference.
- `context/lib/networking.md` and `resource_management.md` §7: not read, because bind → queue crosses neither wire nor mounts. The wire and mount exits belong to other slices.
- `entity_model.md` §2, §4 and §7c: read only at their equipment paragraphs; the rest of those sections was not read.
- `scripting.md` §2 and §11: read only at the equipment grep hits, since the flow uses neither declarations nor guards.
- Apply internals past the queue boundary (S28) were read for consumption semantics only, not reviewed.

## What's done well
- Fire-time capture is real and the test pins it. Binding happens before any NPC exists, and the second execution picks up the NPC spawned between the two fires.
- Host-only is gated on the shared role predicate in both bound and named paths, so the role rule has one source.
- Names resolve only at apply, so a hot reload between queue and apply resolves against committed descriptors.
- The queue reuses its storage, has one producer and one consumer, and drains at the top of the tick, ahead of every impact phase.
- The `UpdateNpcState` extraction is behavior-preserving.

## Self-check
I re-verified every file:line citation against the live tree at HEAD efc8661f7. The one 🟡 finding is a test gap at the flow's production entry, grounded in:
- the engine's `script_ctx: Some` construction (`frame_loop/mod.rs:1058`);
- the dispatch chain `tick.rs:295` → `trigger_bindings/mod.rs:265`;
- the absence of any positive `execute_with_script_ctx` equipment assertion, checked by grepping test producers.

None of the findings would change a Decision or Acceptance row. I did not run Cargo or any tests, so I make no runtime claim. I wrote no files: the harness forbids it, so this complete report is returned instead.
