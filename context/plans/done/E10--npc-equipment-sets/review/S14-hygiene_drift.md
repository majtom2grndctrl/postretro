# S14 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
approve_after_fixes. Neither file has a comment that is wrong now, a TODO, or a stale cross-reference. All 11 proof-map and plan line anchors resolve to the live `fn` lines. The npc_equipment_tests.rs anchors are L160, L200, L223, L243 and L281. The reload_tests.rs anchors are L276, L320, L369, L404, L447 and L504. The test logic matches the brief contract and the producers and consumers I read.

The one real weakness is a post-reload assertion that cannot fail (HD-01). The rest are header, "why" and tidiness items.

## Code findings

### 🟡 Should fix
**S14-HD-01 — `crates/netcode/src/npc_equipment_reload_tests.rs:376-388`.** The test is `npc_equipment_staged_set_edit_keeps_live_items_but_next_spawn_and_prequeued_equip_use_new_body`.
```
s.reload(Spec { rifle_only: true, ..Default::default() });
assert_eq!(s.sim.net.host.npc_equipment(id).unwrap().items(), &before, "set edit never re-equips live actor");
assert_eq!(
    s.sim.net.mounts(id),
    pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)])
);
```
- **What happens:** `Session::mounts` (npc_equipment_tests.rs:153-156) reads `self.client`.
  - `reload()` does only a write, a staged commit and `bind()`. It never packets or receives.
  - The client registry therefore still holds what the earlier `s.receive()` at L373 gave it.
  - The assert passes whether or not the reload changed the host's mounted list.
- **Expected:** a check that the set edit leaves worn mounts as worn. That is the A081 clause "mounts … as worn".
- **Fix:** replace it with `assert_eq!(mounted(&s.sim.net.host, id), pairs(&[...]))`, as L298 and L338 do. The client is already checked after the real `s.receive()` at L393-399.

### 🟢 Nits
**S14-HD-02 — headers.** Each file is a single line with no second line naming a governing context file.
- reload_tests.rs:1: `// Real staged manifests commit before host capture and client-local mount composition.`
- npc_equipment_tests.rs:1: `// Current carried identities cross the actual host capture/codec/client presentation seams.`
- Dev guide §5.2 wants two lines: what the file owns, then the governing context file.
- Siblings follow it: `weapon_mounts_tests.rs:3` has `See: context/lib/networking.md §Weapon placement is content`, and `sim/tests/life_state_reload.rs:2` has a `See:` line.
- Fix: add a `See:` line to each, for example `context/lib/networking.md §Weapon placement is content` plus `scripting.md` for the reload file.
- The reload file gives no hint that `FullSession`, `Session`, `pairs`, `mounted` and `EntityRegistry` come from the lifecycle and npc_equipment_tests.rs modules through chained `use super::*`.
- It also says nothing about being debug-only. The gate is `#[cfg(debug_assertions)]` on the include at npc_equipment_lifecycle_tests.rs:623-625. The only trace in this file is `.expect("debug staged lane")` at L205. That string matches `enqueue_staged_manifest_build` returning `None` in release (`scripting-core/src/runtime/core.rs:152-176`).
- Fix: one line naming the shared harness and the debug-only dependency.

**S14-HD-03 — npc_equipment_tests.rs:206.** Quoted live text: `// Equip happens between the cadence's snapshots, with several game ticks before capture.`
- The test never equips and never ticks. It calls `s.change(...)`, a direct `replace_npc_equipment_items`, and stamps the packets 4 and 8. The tick numbers are only stamps.
- The comment omits what the test actually exercises: `lost` (packet 4) is never passed to `s.receive`, and packet 8 must still carry the change.
- Real multi-tick coverage is in lifecycle `npc_equipment_full_tick_apply_survives_snapshot_cadence_multitick_frames_and_lost_first_change`.
- Fix: "The change lands between snapshots; the packet stamped 4 is dropped (never received) and the packet stamped 8 must still carry it."

**S14-HD-04 — npc_equipment_tests.rs:137-143, used at :216-218.** `receive_with` always calls `self.server.apply_ack(1, …)`, but the late-join leg receives `join`, encoded for client 2. `net/src/replication.rs:391-431` shows the ack advances client 1's `last_acked_sequence` and `acked_baselines` from ids client 2 was sent. No later assertion depends on this, so it is harmless today. Fix: pass the recipient id, or skip the ack in the join leg.

**S14-HD-05 — reload_tests.rs:391-392.**
```
s.sim.step(false, false, None);
s.bind();
```
`FullSession::step` already ends with `drain_equipment_changes` (npc_equipment_lifecycle_tests.rs:328-333). The call is idempotent and harmless, but it implies `step` does not drain. Fix: drop it. `bind` is also a vague name for what is `drain_equipment_changes`.

**S14-HD-06 — missing "why" in harness code (reload_tests.rs).**
- L199 and L233: `*self.ctx.registry.borrow_mut() = std::mem::take(&mut self.sim.net.host);`, then the reverse. The reader is not told that the staged commit applies the refresh plan to `ctx.registry`.
- L232: `DefenseParameters::install(&self.ctx)` mirrors production at `postretro/src/startup/staged_manifest_lifecycle.rs:303-308`.
- L361: `let _ = s.sim.packet();` exists to ingest current host state into the server tracker before `encode_for_client(2, …)`.
- Fix: one-line comments, per dev guide §5.1 and §3.2 (document clones that are not obvious).

**S14-HD-07 — tidiness.**
- npc_equipment_tests.rs:45 is a single long `npc.equipment=Some(serde_json::from_value(serde_json::json!([...])).unwrap());` that rustfmt left unformatted (no spaces around `=`). A named `let sets: Vec<_> = …` would read better.
- `ReloadSession::spawn` (reload_tests.rs:165-193) duplicates `Session::spawn` (npc_equipment_tests.rs:79-100) apart from the KV bag. Extract `spawn_with(class, kvps)`.
- reload_tests.rs:515 writes `postretro_test_log_capture::LogCapture::start()`, although `LogCapture` is already in scope through the glob chain (npc_equipment_tests.rs:15).

## Comment drift
No comment is wrong now (no 🔴). Each live comment and assert message checked against code and contract:
- reload_tests.rs:277-278 (stale equipment-bearing client descriptor, explicit absence wins): accurate. `client_descriptors` is never refreshed in that test.
- reload_tests.rs:341-342 and :356-357: accurate. They match the retained-mesh substitution at L343-355, and absent metadata carries no names.
- reload_tests.rs:429-430: accurate for both `visual` cases.
- reload_tests.rs:445: accurate. It matches the plan's Task 10 worn-expression fix, scripting.md:754 ("a hot reload … evaluates nothing itself") and entity_model.md:112.
- npc_equipment_tests.rs:254 (a changed record retries the missing body from cached identities): accurate against `client/attachments.rs:27-44` and `:151-188`.
- Assert messages at reload_tests.rs L205, L216, L259, L381, L426 and L490 match their code.
- Only HD-02, HD-03 and HD-06 are drift or "why" gaps.
- Out of scope, for information only: the durable library (`entity_model.md` L71/L175/L426, `networking.md` L375/L1456, `scripting.md` L844, `index.md` L104) still says "decided, not yet built". The plan defers library updates to "land the plane".

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/npc_equipment_tests.rs | +330/-0 | +0/-0 | 1-330 (all) |
| crates/netcode/src/npc_equipment_reload_tests.rs | +529/-0 | +0/-0 | 1-529 (all) |

**Required context read in full:**
- `context/lib/index.md` 1-216
- `development_guide.md` 1-454
- `testing_guide.md` 1-272
- `context_style_guide.md` 1-214
- E10 `index.md` 1-425, `research.md` 1-265, `plan.md` 1-625, `proof-map.md` 1-168

**Routed contracts read:**
- `networking.md` 353-381, 701-751 and 1313-1457
- `entity_model.md` 60-119 and 159-187
- `resource_management.md` 496-541 (§7)
- `scripting.md` 89, 108-134, 754 and 844

**Producers and consumers read outside scope:**
- `crates/netcode/src/client/attachments.rs` 1-291
- `crates/netcode/src/replication/capture.rs` 1-296
- `crates/netcode/src/snapshot_apply.rs` 77-269
- `crates/netcode/src/npc_equipment_lifecycle_tests.rs` 1-40, 100-360 and 618-628
- `crates/netcode/src/npc_equipment_reload_combat_tests.rs` 1-140
- `crates/netcode/src/weapon_mounts_tests.rs` (const and fn signatures only)
- `crates/netcode/src/weapon_mounts.rs` 1-12 and 270-300
- `crates/sim/src/scripting/builtins/npc_mounts.rs` 100-220
- `crates/scripting-core/src/runtime/core.rs` 152-178
- `crates/postretro/src/startup/staged_manifest_lifecycle.rs` 90-330
- `crates/net/src/replication.rs` 391-431
- `crates/netcode/src/client.rs` 820-835
- spot reads of `sim/tests/life_state_reload.rs` and `sim/src/npc_lifecycle/tests.rs` (staged-test gating precedent)

## Reading gaps
- `entity_model.md` §7c was read only at L426. `scripting.md` §11 and §12 were not read as complete sections; only the lines listed above. The brief's Decisions and Acceptance cover their equipment content, and I read those in full. The scoped files assert nothing about §11/§12 beyond what the brief states.
- `index.md`'s router was read in full, but `networking.md` sections other than those listed were not.
- `npc_equipment_lifecycle_tests.rs` 40-100 and 360-618 were not read. Other than the `use`/glob chain and the `FullSession` API the scoped files consume, they are out of scope.
- `snapshot_apply.rs` 1-76 and 270 onwards were not read.

## What's done well
- The tests use real producers and consumers end to end: `produce_owned_snapshots`, then `encode_for_client`, wire encode and decode, `apply_snapshot` and `materialize_remote_entities`. The reload tests use the real mod-init, `enqueue_staged_manifest_build`, poll and `commit_staged_manifest_result` lane.
- Log assertions go through `postretro_test_log_capture` with exactly-once checks; there are no private loggers.
- Float asserts use an epsilon.
- The test names state the behavior under test.
- `Spec::default()` plus struct-update keeps each reload scenario to its single changed field.
- The empty versus absent distinction and the stale-local-descriptor case (reload_tests.rs:276-317 and npc_equipment_tests.rs:223-240) are covered precisely.

## Self-check
- Every finding quotes live text from the current files. HD-01 was confirmed by tracing `reload`, `commit_written_source`, `bind`, `Session::mounts` and `copy`, and by grepping for any intervening receive.
- I withdrew an earlier suspicion that the reload tests lack a debug gate: the `#[cfg(debug_assertions)]` is on the include at npc_equipment_lifecycle_tests.rs:623, which my first grep missed. It is kept only as a "why" note in HD-02.
- All 11 line anchors in `plan.md` and `proof-map.md` were re-checked against live `fn` lines.
- Proof-map's N24 count (24 = 7 + 5 + 12) is consistent with the live test counts. The 7 = the 5 tests in npc_equipment_tests.rs plus the 2 in `client/attachments.rs`. The 12 = 6 reload_tests.rs + 6 reload_combat_tests.rs. The 5 are the lifecycle tests.
- Not verified: compilation, clippy and runtime behavior. No Cargo, build or test command was run, and I claim no runtime evidence.
- Nothing was written to disk.
