# S13 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. I found no production defect. All three scoped files are new tests, so every changed line was read as the current file. The two 🟡 findings are integration tests that are the cited staged or full-tick proof of an acceptance clause but cannot detect the regression the clause guards against:
- AT-01: the AI-side cancel after an equipment-block removal is never observed.
- AT-02: a drop that rebuilds mounts from anything other than what the NPC currently carries would still pass.

The rest are nits where a variant or comment claims more than its assertions prove. No Decision or Acceptance row needs to change.

## Code findings

### 🟡 Should fix

**S13-AT-01** — `crates/netcode/src/npc_equipment_reload_combat_tests.rs:384–423`

Live text:
- `fn npc_equipment_staged_equipment_removal_cancels_both_controller_phases()`
- `s.sim.step(false, false, None); assert_eq!(s.sim.hand(id), "rifle"); assert_eq!(s.phase(id), None);` (399–401)
- `for _ in 0..20 { ... assert!(s.sim.shots.iter().all(|(_, weapon)| weapon != "pistol")); }` (415–419)

Sequence, raising case:
1. The actor wields the pistol and a wield step switches it to the rifle, which is now raising. The AI's own copy of the rifle is in the `Raising` state.
2. A reload removes the `equipment` block. The refresh calls `cancel_npc_equipment_switch`, which queues a `CancelSwitch` operation, then `replace_npc_equipment_items` (`scripting-core/src/refresh_plan/equipment.rs:145–146`).
3. The rifle is carried before and after, so `AiWeaponControllers::sync` keeps the same AI-side copy (`ai/src/weapon_controller/lifecycle.rs:98–104`).
4. Only replaying the queued `CancelSwitch` (`switching.rs:59–61`) returns that copy to `Idle`.

Expected: the test should show that both the registry switch and the AI's own weapon state are cancelled, as its name says.

Actual: it reads only the registry's switch phase. If the `CancelSwitch` operation were lost:
- the registry would still read "no switch", so the test passes;
- `advance_switch` returns early whenever the registry has no switch (`switching.rs:90–102`), so the AI's rifle would stay in `Raising` forever;
- `ready()` would still report the rifle available (`switching.rs:8–15`), but `allows_fire()` is false for `Raising` (`entities/src/components/wieldable_state.rs:31–39`), which blocks every start at `sim/src/weapon/execution.rs:308`.

The rifle would never fire again, and the test cannot see it. The 20-tick no-pistol loop is empty evidence: this test never makes the pawn hostile (it stays on `DEFAULT_ENEMY_FACTION_INDEX`, lifecycle 186–189), never sets `gun`, and has `pistol_attack: false`. The AI-crate reload tests cover only the missing-incoming-weapon cancel path, not equipment-block removal. `npc_equipment_reload_removal_restores_base_clamps_drops_gear_and_cancels_switch` (`refresh_plan.rs:2246`) checks registry state only. So this is the only staged proof of A084's "Neither leaves a lower or raise running" for block removal.

Proposed fix: after the commit, set up the actor as `combat_actor` does (always active, schedule identity 0, `gun` = 1, pawn hostile). Then call `expect_shot(id, "rifle", N)` in both phases, with N covering two decide intervals. Rename the test or drop the "controller" wording if that is not done.

**S13-AT-02** — `crates/netcode/src/npc_equipment_lifecycle_tests.rs:482–537`

Live text:
- `let before = s.net.host.npc_equipment(id).unwrap().items().clone(); s.step(false, true, None); ... s.step(true, false, None);` (508–520)
- `assert_eq!(s.net.mounts(id), pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)]));` (534–537)

Sequence: spawn on `kit` (wields the pistol, rifle holstered, visor worn), pick up on tick 1, drop on tick 2, then receive. What the NPC carries never changes between spawn and drop, so the expected list is exactly what spawn composition produces.

Expected (pin E-29: "equipped or not while held, mid-switch or not"; A078: "so is a held NPC once released"): the drop rebuilds from the NPC's current carried items.

Actual: a drop that rebuilt from a stale or spawn-time item list would produce the same three pairs and pass. Examples are items cached at pickup, or a set re-derived from the retained spawn key and seed. Production does read current items (`sim/src/sim/touch.rs:365–370`). But no test drives an equip, or a switch that completes, while the NPC is held and then checks the post-drop mounts:
- `npc_equipment_queue_group_skips_only_settled_dead_and_warns_only_for_missing_set` (`sim/src/sim/npc_equipment/tests.rs:299–375`) checks items only;
- the AI held test (`npc_equipment_runtime_tests.rs:557–609`) cannot see mounts;
- `npc_mounts_tests.rs:685` calls the composer directly, not the drop site.

The test also never receives a snapshot while the NPC is held (507 → 526), so a client never goes through the held window.

Proposed fix: while held, queue either `Wield { weapon: "rifle" }` (and step until it is ready) or `Equip { set: "rifleOnly" }`. Then drop and assert a list that differs from the spawn default, for example `[("hand_r", RIFLE_EXO), ("head", BACKPACK)]` for the wield, or `[("hand_r", RIFLE_EXO)]` for the equip. Receive one snapshot during the hold.

### 🟢 Nits

**S13-AT-03** — `reload_combat_tests.rs:311` — `s.request(id, "pistol"); // Resolves after the commit, never against the old table.`

The request applies at the next tick start, before AI sync cancels the switch.
- Lowering case: the pistol is the running switch's target.
- Raising case: the pistol is the weapon in hand, being raised.

The normal switch-request rules refuse both, whatever the descriptor table holds (E-20 / `wieldable_switch_request`). So the line proves nothing, and the comment overstates it. The real proof of "a queued wield toward the removed weapon starts nothing" is `..._removed_holstered_target_request_preserves_an_existing_switch` (333–351), where an ordinary request would start a lower. Drop the line or reword the comment.

**S13-AT-04** — `reload_combat_tests.rs:244` (`self.state(id, "gun", 0.0);`) and `:329`

The survivors phase turns off every gun row. In the mid-lower case the hand returns to the rifle, but nothing shows the rifle firing again after the cancel; only hand and phase are asserted. In the mid-raise case, "fires only built-in and contact attacks" runs with the pistol and rifle rows disabled by the guard. The raising-equivalent state is covered by the missing-hand test (468–483, `gun` = 1). For the lowering case, add `expect_shot(id, "rifle", N)` before the survivors phase.

**S13-AT-05** — `reload_combat_tests.rs:428–457, 500–505`

The `clip_swap = true` leg installs a `draw` clip with `swap` at 0.8 s. Nothing checks that this clip is bound and that a normal switch would honour the event. With an outgoing descriptor present, the swap should come at the event (48 ticks), not at `lowerMs` (12 ticks). If the clip were not wired up, this leg would act like the no-clip leg and still pass. Add a control that runs the same draw before deleting the pistol and asserts the swap at the event tick.

**S13-AT-06** — `crates/netcode/src/npc_equipment_capacity_tests.rs:62–63` ("Both sides have identical one-weapon attack graphs…") and `:131` (`"friendly target keeps both workloads identical"`)

The fixture graph is `idle → shoot` with `const true`, and `shoot` has no exit rows (lifecycle 139–142).
- Baseline: the grunts stay in `shoot` throughout.
- With equipment: every other request window wields the pistol, so `rifleShot` becomes unavailable. `shoot` is left on the next decide to `idle`, and the row back is skipped until the rifle is ready again.

So the equipped two-weapon NPCs spend about half the run in a different activity, and the reported delta (+1.36% in capacity.md) mixes switching overhead with that occupancy difference. A108 does not gate. Either soften the comments and report time-in-`shoot` for each side, or note the confound.

**S13-AT-07** — `npc_equipment_lifecycle_tests.rs:448–455`

`let before = s.receive();` is taken before `queue_npc_equipment_request`. No packet is captured after queueing but before the apply tick, so the negative half of A102 ("No snapshot stamped before the apply tick carries the new lists") is never observed here. Add `let pre = s.packet(); assert_eq!(pre.records[0].npc_equipment.wielded_weapon, "pistol");` (or check that no record changed) right after the queue.

## Comment drift
- 🟢 `reload_combat_tests.rs:194`, `"deleted active attack leaves on the actual identity-zero decide"`. The fixture's `pistolShot:[{to:'idle'}]` (source at 71–75) is an unconditional exit, so leaving happens regardless of whether the attack is available. The assertion only detects re-entry into `pistolShot`. Reword to "never re-enters".
- 🟢 `reload_combat_tests.rs:384`: the test name "…cancels_both_controller_phases" overstates what is asserted (see AT-01).
- 🟢 `reload_combat_tests.rs:311` (AT-03) and `capacity_tests.rs:131` (AT-06), as above.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/npc_equipment_capacity_tests.rs | +215/−0 | +0/−0 | 1–215 (whole file) |
| crates/netcode/src/npc_equipment_lifecycle_tests.rs | +628/−0 | +0/−0 | 1–628 (whole file) |
| crates/netcode/src/npc_equipment_reload_combat_tests.rs | +561/−0 | +0/−0 | 1–561 (whole file) |

I confirmed with `git diff` that baseline tip 26a1227f8 equals HEAD and that the working tree is clean for all three files.

Required context, read in full:
- context/lib/index.md 1–216
- context/lib/development_guide.md 1–454
- context/lib/testing_guide.md 1–272
- E10 index.md 1–425, research.md 1–265, plan.md 1–625, proof-map.md 1–168

Routed sections:
- entity_model.md §2 (21–117), §4 (159–184), §7c (321–434)
- scripting.md §2 (33–135), §11 (690–763), §12 (765–933), plus the hot-reload lines 169, 188, 754, 862, 900, 913, 924 found by grep
- networking.md 337–402 (apply invariant, snapshot apply ordering, metadata validity gates), 701–751 (weapon placement), Version gates 1313–1330 and 1444–1455
- resource_management.md §7 (496–541)
- capacity.md 1–22

Producers and consumers read outside scope:
- crates/netcode/src/npc_equipment_tests.rs 1–330 (Session, the parent module)
- crates/netcode/src/npc_equipment_reload_tests.rs 1–529 (ReloadSession, the parent of reload_combat)
- crates/netcode/src/weapon_mounts_tests.rs 100–260
- crates/netcode/src/replication/capture.rs 1–296
- crates/netcode/src/replication.rs 290–330, 780–800
- crates/ai/src/weapon_controller/lifecycle.rs 1–240
- crates/ai/src/weapon_controller/switching.rs 1–197
- crates/ai/src/lib.rs 597–647
- crates/ai/src/graph_eval/transitions.rs 197–229
- crates/ai/src/clip_clock/npc_equipment_reload_tests.rs 30–90, plus the test list
- crates/ai/src/clip_clock/npc_equipment_runtime_tests.rs 557–609
- crates/sim/src/sim/tick_start.rs 164–224
- crates/sim/src/sim/tick.rs 60–100, 540–620, plus grep of the stage order
- crates/sim/src/sim/touch.rs 340–400
- crates/sim/src/sim/npc_equipment/tests.rs 299–379
- crates/sim/src/scripting/builtins/npc_mounts_tests.rs 682–710
- crates/sim/src/weapon/execution.rs 285–360
- crates/sim/src/npc_lifecycle/tests.rs 827–843 (precedent for the staged-build deadline)
- crates/entities/src/components/wieldable_state.rs 31–46
- crates/entities/src/registry/npc_equipment/switching.rs 96–125
- crates/scripting-core/src/refresh_plan/equipment.rs 100–160
- crates/scripting-core/src/refresh_plan.rs 2246–2268
- crates/postretro/src/frame_loop/mod.rs 1140–1185

## Reading gaps
- networking.md §Version gates 1331–1443: only grep hits were read. None of the S13 tests assert wire or snapshot version constants, so this flow does not cross that history.
- No other gaps. Every scoped line was read.

Open questions (not findings):
- The dormant test (lifecycle 353–440) gives both NPCs `schedule_identity = Some(0)`, so the first dormant run after ready (tick 120) is also a decide run. With this graph the NPC sits in `idle` during the switch, so it can fire only after a decide. "Fires on its first run after the raise ends" (A026) therefore holds only when that run decides. This follows from decide cadence, not from equipment; please confirm the row is meant this way.
- The death test (541–582) checks host mounts against client mounts every tick, not against a fixed expected list. Host and client compose from separate sources (canonical items versus wire identities), so a one-sided error would still fail. Other tests pin the shared composer.

## What's done well
- The death test covers death landing before and after the AI stage, on the switch-start tick, the swap tick and mid-raise. The kill is placed at the real stage boundaries (inside `ingest_ready_remote_hits` versus after `run_ai`), and it asserts death is not settled until the real end-of-tick sweep.
- The dormant test proves the swap lands on a tick the dormant NPC skips (113, with no dormant run between 90 and 120), checks the wire and the client mirror on every tick, and pins tier, run kind and facing.
- The cadence test varies frame grouping and a lost first snapshot through the real ack/resend path.
- The holstered-target reload test (333–351) is a real discriminator: an ordinary request there would start a lower, and the test proves it does not.
- The missing-hand test keeps gun rows enabled while the pistol is deleted, and proves a real built-in shot plus a swap on the start tick with a measured 100 ms raise, with and without a clip.
- Capacity: paired, order-alternated runs; one Rayon thread asserted; accepted switches and warning skips checked exactly; timed span limited to `run_ai_tick_with_host`; real join-budget train measured separately from the logical full encoding.

## Self-check
- Every finding cites live file:line and quoted text. I re-checked each cited production line: `switching.rs:8–15/59–61/90–102`, `wieldable_state.rs:31–39`, `execution.rs:308`, `refresh_plan/equipment.rs:145–146`, `lifecycle.rs:98–104`, `touch.rs:365–370`.
- The AT-03 refusal reasoning follows E-20 and pin E-37 in research.md.
- AT-06's occupancy reasoning rests on the fixture graph (lifecycle 139–142) and the brief's rule for leaving an active activity whose attack is unavailable.
- I did not re-report S04-CT-01 or any other already-resolved finding.
- No test, build or Cargo command was executed, so no claim here rests on runtime evidence. No source, plan or proof file was modified; this run was read-only.
