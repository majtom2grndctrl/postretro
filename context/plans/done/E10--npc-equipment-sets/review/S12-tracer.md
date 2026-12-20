# S12 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none: `git diff 26a1227f8..HEAD -- crates/netcode/src` is empty).

## Verdict
**approve_after_fixes.** I traced the named flow end to end:
1. `replication/capture.rs::capture_npc_equipment` → `EntitySnapshot.npc_equipment`
2. net validation (`net/src/wire/npc_equipment.rs`)
3. client prevalidation (`lib.rs:1085`, `client.rs:1215`)
4. the per-record cache and surfacing (`client/attachments.rs`)
5. `snapshot_apply::materialize_remote_entities`
6. `npc_mounts::recompose_attachments_from_items`, i.e. composition local to the client's rig plus per-entity binding

Host capture reads only the current canonical items. It never reads the set or its selection provenance. It sends absent for implicit (legacy) storage and builds lists that are byte-sorted and unique, which matches net's validation. Its cache keys on revision, and every item or presence change bumps the revision. Cache entries are dropped when an entity vanishes, is unregistered, or loses its descriptor class.

Wrong-class rejection runs before the predicted clock, the receive cursor and identities change. The client caches absent and empty as distinct values. It retries materialization with the cached identities and clears the cache on every identity retirement path. It composes from the wire identities even when its local descriptor is stale.

Two concrete client-side issues remain. Both are 🟡 timing and cost defects, not identity errors: the hand swap is applied on receipt instead of on the render tick, and equipment-only updates trigger a full-registry rebind. There is also one 🟢 proof gap.

## Code findings

### 🟡 Should fix

**S12-CT-01 — `crates/netcode/src/snapshot_apply.rs:202-224`, with `crates/netcode/src/client/attachments.rs:168-187`**

Live text: `(materialized || remote.npc_equipment_changed) && descriptor.is_some_and(|descriptor| { … recompose_attachments_from_items(registry, remote.entity_id, descriptor, items.as_ref(), mesh_clip_tables, hit_zone_store) })`

Concrete sequence:
1. A host NPC enters a `wield` activity at tick T0, and its clip's `swap` event lands at T_s.
2. The host canonical hand changes at T_s (`switching.rs:125`).
3. The snapshot stamped ≥ T_s carries the new `wielded_weapon`.
4. On the client, the NPC's animation states are queued with their server tick. They apply only when the render tick reaches that tick (`client/enemy_presentation.rs:1-5, 32-68`; networking.md §Time sync, "Remote entities live on the render tick … Enemy animation … so an attack clip, its fire cue and its projectile share one timeline").

What I expected: the hand and holster models change when the render tick reaches T_s, the same frame the drawn clip reaches `swap`.

What the code does: `maybe_surface_npc_equipment` pushes the change as soon as the record applies. `materialize_remote_entities` then recomposes and binds in the same receive pass (`npc_mounts.rs:197-217, 255-297`). The render tick at receipt trails that snapshot's tick by the interpolation delay: at least one snapshot interval plus the jitter buffer, with a 50 ms floor, and more at 150 ms RTT. For that whole span the drawn arm is still mid-lower while the incoming gun is already in hand and the outgoing gun is already slung.

The owner's M02 rule ("plasma rifle's placeholder leaves the hand at `swap` … no frame showing both or neither in hand") holds on the host, but on a client the swap visibly leads the clip. An equip shows the same lead against the drawn pose.

Note: the pawn `active_weapon_archetype` path has the same receipt-time precedent. Neither the brief nor networking.md explicitly lists mounts under render-tick presentation. The fix changes no Decision or Acceptance row: A098's "first snapshot stamped at or after the swap tick" still holds. If the owner prefers receipt-time, networking.md §Time sync should say so.

Proposed fix: queue each NPC's `npc_equipment` change keyed by the snapshot's server tick, alongside the enemy state queue (newest due wins). Apply it when the render tick reaches that tick, and on arrival before the clock names a tick. Keep applying immediately at first materialize, which is already emergence-gated.

**S12-CT-02 — `crates/netcode/src/snapshot_apply.rs:236`, with `crates/netcode/src/client/attachments.rs:176-186` and consumer `crates/postretro/src/main.rs:4769-4776`**

Live text: `changed |= materialized || attachment_changed;`

Concrete sequence:
1. An already-complete remote NPC changes equipment (any hand swap or equip).
2. `maybe_surface_npc_equipment` pushes an equipment-only `RemoteEntityMaterialize`.
3. `materialize_remote_entities` calls `materialize_armed_remote_enemy` again. That reaches `materialize_net_descriptor_presentation`, which returns `true` whenever the descriptor exists, even when it attaches nothing (`sim/.../net_descriptor.rs:788-817`). So `materialized == true`, and `attachment_changed` is also true.
4. `materialized_remote_entity_presentation` is set (`lib.rs:1206`).
5. `main.rs:4769-4776` then runs `resolve_mesh_entity_bindings` over every mesh entity in the registry. Per entity, that call clones the `MeshComponent`, re-resolves clips, calls `set_component`, and emits `log::warn!` without rate limiting for any missing clip or uncached model (`sim/src/sim/mesh_bindings.rs:25-37, 57-123`).

What I expected: only newly materialized meshes flag the full pass. The equipment entity was already resolved by `apply_attachments` → `resolve_mesh_entity_bindings_for_entities(…, [id])` (`npc_mounts.rs:296`).

What the code does: every frame that applies any NPC equipment change does an O(all meshes) clone-and-write and repeats the clip warnings. In the capacity scenario (128 NPCs switching every 2 s) that is roughly every snapshot frame. This conflicts with plan shared contract #8 (binding only on changes, reusable storage) and the "no per-frame allocation" rule. It also contradicts the doc at `snapshot_apply.rs:15` ("Returns whether any presentation mesh materialized").

The pawn weapon path already has the same pattern, but pawns are few. Magnitude is inferred; nothing was measured.

Proposed fix: in the NPC branch, contribute only a new materialization to `changed`. For example, read `remote_presentation_complete` before the call and use `changed |= materialized && !was_complete`. Rely on `recompose_attachments_from_items`' own per-entity binding for attachment changes.

### 🟢 Nits

**S12-CT-03 — `crates/netcode/src/client/attachments.rs:217-251`**

Live text: test `npc_equipment_wrong_class_rejects_whole_snapshot_before_identity_clock_or_emergence_changes` calls `client.apply_snapshot(...)`.

The production guard that keeps the predicted-tick clock from rebasing on a rejected snapshot is `lib.rs:1085`. It runs before `client_clock::prepare_snapshot_apply` (`client_clock.rs:239-259`, which calls `rebase_on_newest`) and before `on_input_playout`. No test drives `client_receive_and_apply` with a wrong-class record; a grep for the rejection text finds only this file. Removing `lib.rs:1085` would leave the test green while the clock rebases on rejected snapshots. "clock" in the test name refers to `acked_server_tick`, not the predicted clock.

Proposed fix: add a `client_receive_and_apply` case asserting that `predicted_server_tick` and the playout state are unchanged after a rejected snapshot.

## Comment drift
- 🟢 `crates/netcode/src/snapshot_apply.rs:12-16`: "Returns whether any presentation mesh materialized." It also returns true for attachment-only and equipment-only updates (see S12-CT-02). The imprecision predates this change for pawns; the new NPC equipment path makes it common.
- Otherwise none. The comments at `capture.rs:259`, `replication.rs:52`, `client.rs:469` and `attachments.rs:123-124, 173` match the code.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/replication/capture.rs | +296/−0 | 0 | 1–296 (all); the move was diffed against removed `replication.rs` lines: identical except the three equipment additions and the `super::`→`crate::` paths |
| crates/netcode/src/replication.rs | +10/−251 | 0 | full diff; 1–130 |
| crates/netcode/src/client/attachments.rs | +291/−0 | 0 | 1–291 (all) |
| crates/netcode/src/client.rs | +47/−110 | 0 | full diff; 1195–1314, 1431–1730, 1760–2090, 2255–2345 |
| crates/netcode/src/snapshot_apply.rs | +39/−9 | 0 | full diff; 1–250 |
| crates/netcode/src/lib.rs | +15/−0 | 0 | full diff; 1035–1284 |
| crates/netcode/src/remote_materialize.rs | +24/−0 | 0 | full diff (test literals); 1–300 |
| crates/netcode/src/weapon_mounts.rs | +4/−0 | 0 | full diff |
| crates/netcode/src/weapon_mounts_tests.rs | +21/−2 | 0 | full diff |
| crates/netcode/src/lifecycle.rs, projectile_presentation.rs | +2, +1 | 0 | full diffs (test literals) |
| crates/netcode/src/enemy_replication_harness_test.rs, enemy_walk_rate_loopback_tests.rs, timed_slot_receive_test.rs, client/assist_facts_tests.rs, weapon_mounts_path_tests.rs | +7, +3, +3, +3, +1 | 0 | full diffs |
| 20 remaining test paths (attack_mode_convergence…, assist_retention, deferred_mover, emergence, ghost_link, late_baseline, presentation, teleporter, client_tuning_install, e18, ingest_hit, loadout_wire, predict_reconcile ×4, overlay, status_presence, timed_slot_receive_crossing, trigger_state_channel) | 29 lines total | 0 | every +/- line enumerated: all are mechanical `npc_equipment: None`, `equipment: None`, `rest_exits: Default::default()` or `&Default::default()` clip-table arguments |

**Required context read:**
- `context/lib/index.md`, `development_guide.md` and `testing_guide.md`: full.
- E10 `index.md` 1–425, `research.md` 1–265, `plan.md` 1–625 and `proof-map.md` 1–168: full.
- `networking.md`: 51–120, 337–381 (§Snapshot apply ordering, including the NPC carried-equipment gate), 454–469 (§Time sync), 701–751, 1313–1352 and 1430–1457.
- `entity_model.md` §2 Weapon mounts and Equipment sets paragraphs (lines 44, 60, 69, 71); `resource_management.md` §7 Sockets paragraph (line 514).

**Producers and consumers read outside scope:**
- `entities/src/registry/npc_equipment.rs` 1–205; `registry/npc_equipment/switching.rs` 1–180
- `net/src/wire/npc_equipment.rs` 1–103
- `netcode/src/descriptor_class.rs` 11–40, 85–125
- `netcode/src/client/enemy_presentation.rs` 1–153; `client/remote_presentation.rs` 316–372; `client_clock.rs` 239–259
- `sim/src/scripting/builtins/net_descriptor.rs` 715–818; `npc_mounts.rs` 1–330; `sim/src/sim/mesh_bindings.rs` 18–125
- `postretro/src/main.rs` 4600–4669, 4700–4790
- `netcode/src/npc_equipment_tests.rs` 1–160

## Reading gaps
- `networking.md` 1353–1429 (middle of §Version gates). Not read; the wire and snapshot version bumps belong to S11.
- `scripting.md` §2, §11, §12 and hot reload: not read. My flow crosses no scripting surface; reload reaches it only through host canonical state, which was read.
- `entity_model.md` §2 and §4/§7c, and `resource_management.md` §7, outside the mount and equipment paragraphs listed above: not read, because the flow does not cross them.
- Net crate dirty equality, resend and late-join seeding, and the host's per-client resend after a late baseline: not traced. These belong to S11.

## What's done well
- Capture caches the sorted mirror by canonical revision, never reads the set or its provenance, and uses net's exact byte order with deduplication.
- The class gate runs before the clock rebase, the sequence cursor, identities and emergence, at both entry points.
- The client cache keeps absent and empty as distinct values, and every identity retirement path clears it (`clear_identity_state`, `insert_mapping` both directions, `remove_mapping`, both resets).
- Materialization retries replay the cached identities. Composition is local to the client's rig, runs over wire identities, and does not depend on whether the local descriptor declares `equipment`.

## Self-check
- Every changed line in the 36 scoped paths was read (summarized above). There is no post-baseline overlay.
- Each finding cites live code and a concrete sequence. CT-02's cost magnitude is an inference from the code; it was not measured.
- No tests or builds were executed and no runtime evidence is claimed. No files were written.
- No Decision or Acceptance change is proposed. CT-01 may warrant owner confirmation of client presentation timing.
- Memory: none used (the snapshot showed no notes).
