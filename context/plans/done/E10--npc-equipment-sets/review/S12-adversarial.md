# S12 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none; `git diff 26a1227f8 HEAD -- crates/netcode/src crates/net/src` is empty).

## Verdict
**approve_after_fixes.** I traced the S12 flow end to end and every adversarial input I built held the invariants:
- **Host side:** `capture_npc_equipment` → `EntitySnapshot` → net ingest dirty check → encode.
- **Client side:** whole-snapshot class gate → apply → `ClientReplication.npc_equipment` cache → `materialize_remote_entities` → `recompose_attachments_from_items`.

The inputs covered:
- same-frame A→B→A equips;
- a hand swap and a cancel in one capture window;
- losing the first snapshot that carries a change, late join, and relevance re-entry;
- class flips while an NPC is held;
- a hot reload toggling the equipment presence flag;
- a stale or missing local descriptor;
- overtaken late baselines;
- deltas rejected for lack of a baseline;
- metadata-only resends;
- slot reuse (16-bit generations, and level unload keeps generations).

Every source of carried state establishes "wielded name is in the carried list" by construction, so capture never emits a record the net validator would reject:
- spawn: `sim/scripting/builtins/npc_equipment.rs:67-73`
- equip: `sim/sim/npc_equipment.rs:113-124,168-169`
- reload: `scripting-core/src/refresh_plan/equipment.rs:64-70,145-146`
- switch start: `ai/src/weapon_controller/switching.rs:170-172`
- swap: `entities/src/registry/npc_equipment/switching.rs:118-131`

The one finding is a proof gap on an ordering contract the plan relies on (contract 7: "rejects the whole snapshot … before mutation"; plan line 452: "before direct apply mutation and production receive clock preparation").

## Code findings

### 🟡 Should fix
**S12-AT-01** — `crates/netcode/src/lib.rs:1085-1087`

```rust
if !client::attachments::snapshot_has_valid_npc_equipment_classes(&snapshot) {
    continue;
}
```

- **The sequence:** this production gate is what keeps `client_clock::prepare_snapshot_apply` (`lib.rs:1092-1093`) from mutating state for a snapshot that will be rejected. That function calls `prediction.clock_mut().rebase_on_newest(snapshot.server_tick, …)` and `replication.set_movers_land_whole(…)` whenever `would_accept_as_newest` is true (`client_clock.rs:244-254`).
- **What the test covers:** the only test of the class gate is `npc_equipment_wrong_class_rejects_whole_snapshot_before_identity_clock_or_emergence_changes` (`client/attachments.rs:217-251`). It calls `client.apply_snapshot` (`attachments.rs:238`), which reaches only the inner duplicate gate at `client.rs:1215-1217`.
- **Expected:** removing the `lib.rs` gate fails some test.
- **Actual:** with `lib.rs:1085-1087` deleted, a newest snapshot carrying a `pawn:` record with `npc_equipment` would rebase the predicted-tick clock to its `server_tick`, and flip movers-land-whole, before the inner gate rejects it. The suite stays green.
- **Proof claim affected:** A106's proof row ("netcode whole-snapshot atomic rejection", `proof-map.md:155`) therefore covers the replication-local clocks but not the receive-pass clock.
- **Proposed fix:** add one `client_receive_and_apply`-level regression, for example in the `timed_slot_receive_test.rs` `Receiver` harness or the netcode `FullSession`. Feed a newest-sequence snapshot whose non-`descriptor:` record carries `WireNpcEquipment`. Assert that `prediction.predicted_server_tick()`, the clock rebase state and the mover-landing flag are unchanged, and that no ack is produced. No production change is needed.

## Comment drift
None found in scope. The `attachments.rs:123-124` comment ("Validate the whole snapshot here, before clocks, identities, slots or movers can change") is accurate for the production caller at `lib.rs:1085`, and also accurate for the duplicate check at `client.rs:1215`.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/attack_mode_convergence_harness_test.rs | +1/−0 | +0/−0 | full diff (one field-init line) |
| crates/netcode/src/client.rs | +47/−110 | +0/−0 | full diff; live 1190-1489, 1482-1741, 1780-2080, 2213-2305 |
| crates/netcode/src/client/assist_facts_tests.rs | +3/−0 | +0/−0 | full diff |
| crates/netcode/src/client/assist_retention_tests.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/client/attachments.rs (A) | +291/−0 | +0/−0 | 1-291 (whole file); compared with removed `client.rs` bodies |
| crates/netcode/src/client/deferred_mover_sample_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/client/emergence_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/client/ghost_link_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/client/late_baseline_tests.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/client/presentation_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/client/teleporter_tests.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/client_tuning_install_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/e18_timed_reaction_replication_harness_test.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/enemy_replication_harness_test.rs | +7/−0 | +0/−0 | full diff; live 1245-1265 |
| crates/netcode/src/enemy_walk_rate_loopback_tests.rs | +3/−0 | +0/−0 | full diff |
| crates/netcode/src/ingest_hit_harness_test.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/lib.rs | +15/−0 | +0/−0 | full diff; live 1030-1270 |
| crates/netcode/src/lifecycle.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/loadout_wire_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/predict_reconcile_harness.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/predict_reconcile_harness_teleport_join.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/predict_reconcile_harness_test_fixtures.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/predict_reconcile_relay_test_fixtures.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/presentation/overlay_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/projectile_presentation.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/remote_materialize.rs | +24/−0 | +0/−0 | full diff; live 246-310 |
| crates/netcode/src/replication.rs | +10/−251 | +0/−0 | full diff (extraction compared with `capture.rs`); live 40-110, 255-340 |
| crates/netcode/src/replication/capture.rs (A) | +296/−0 | +0/−0 | 1-296 (whole file) |
| crates/netcode/src/replication/status_presence_tests.rs | +2/−0 | +0/−0 | full diff |
| crates/netcode/src/snapshot_apply.rs | +39/−9 | +0/−0 | full diff; live 1-250 |
| crates/netcode/src/timed_slot_receive_crossing_test.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/timed_slot_receive_test.rs | +3/−0 | +0/−0 | full diff |
| crates/netcode/src/trigger_state_channel_harness_test.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/weapon_mounts.rs | +4/−0 | +0/−0 | 1-295 (whole file) |
| crates/netcode/src/weapon_mounts_path_tests.rs | +1/−0 | +0/−0 | full diff |
| crates/netcode/src/weapon_mounts_tests.rs | +21/−2 | +0/−0 | full diff |

**Required context read:**
- `context/lib/index.md` 1-216
- `context/lib/development_guide.md` 1-454
- `context/lib/testing_guide.md` 1-272
- E10 `index.md` 1-425
- E10 `research.md` 1-265
- E10 `plan.md` 1-625
- E10 `proof-map.md` 1-168
- `networking.md` 51-120 (Wire/codec invariants), 337-382 (apply invariant, Snapshot apply ordering, metadata validity gates including NPC carried equipment), 701-751 (Weapon placement is content), 1313-1330 plus a grep of version-gate lines 1330-1450
- `entity_model.md` lines 44, 60, 64, 66, 69 (Weapon mounts), 71 (Equipment sets), 114, 175 (Equipment selection), 426 (Equipment and switching), each read whole
- `resource_management.md` §7 Sockets (line 514, whole)
- `scripting.md` lines 89, 754, 900, 913 (hot-reload and defense-layer rules touching presence and override)

**Producers and consumers read outside scope:**
- `crates/net/src/wire/npc_equipment.rs` 1-76
- `crates/net/src/wire/records.rs` 1-146, 201-226
- `crates/net/src/replication/encode.rs` 270-400
- `crates/net/src/replication/ingest.rs` 1-90
- `crates/netcode/src/descriptor_class.rs` 1-125
- `crates/entities/src/registry/npc_equipment.rs` 1-225
- `crates/entities/src/registry/npc_equipment/switching.rs` 1-321
- `crates/entities/src/registry.rs` 62-75, 1455-1480, 1840-1910
- `crates/entities/src/registry/npc_lifecycle.rs` 60-80
- `crates/entities/src/registry/inventory_ownership.rs` 16-18
- `crates/sim/src/scripting/builtins/npc_mounts.rs` 1-300
- `crates/sim/src/scripting/builtins/npc_equipment.rs` 30-140
- `crates/sim/src/sim/npc_equipment.rs` 1-172
- `crates/sim/src/scripting/builtins/net_descriptor.rs` 700-818
- `crates/scripting-core/src/refresh_plan/equipment.rs` 1-228
- `crates/ai/src/weapon_controller/switching.rs` 60-110, 160-200
- `crates/netcode/src/client/enemy_presentation.rs` 109-232
- `crates/netcode/src/client/remote_presentation.rs` 316-372
- `crates/netcode/src/client/assist_retention.rs` 190-240
- `crates/netcode/src/client_clock.rs` 239-259
- `crates/netcode/src/npc_equipment_tests.rs` 1-330
- `crates/netcode/src/npc_equipment_lifecycle_tests.rs` 482-545
- `crates/postretro/src/main.rs` 3895-3935, 4600-4700

## Reading gaps
- `networking.md` §Version gates (1313-1457) read only in part. The `WIRE_VERSION` 48 / `SNAPSHOT_VERSION` 30 entries are S11's exit, not this flow.
- `entity_model.md` §2/§4/§7c, `scripting.md` §2/§11/§12 and its hot-reload paragraphs: I read every paragraph this flow crosses whole, but not each section end to end.
- `client.rs` unchanged lines outside the ranges above (mostly the in-file test module, roughly 3200-8309) not read. All 157 changed lines were reviewed.
- `npc_equipment_lifecycle_tests.rs` outside 482-545 not read. Those end-to-end proofs belong to S13/S14.

## Open questions (not findings; reachability not shown)
1. **Gate mismatch for a descriptor that has both behavior and movement.**
   - The client routes any `descriptor:` record whose local descriptor has `behavior` into NPC composition (`snapshot_apply.rs:202-203`). The host treats such entities as non-NPCs: `registry.is_npc` excludes `PlayerMovement` (`npc_lifecycle.rs:70-76`), and spawn skips equipment for them (`sim/scripting/builtins/npc_equipment.rs:36-38`).
   - Before this change, such a record carrying `active_weapon_archetype` mounted its active weapon through `update_weapon_mount_attachments`. Now it composes legacy attack-weapon mounts and ignores the active weapon.
   - Reaching this needs a descriptor with behavior, movement and inventory. I found no content or test that does. If one is valid, mirror the host guard with `&& descriptor.movement.is_none()`.
2. **No defence in depth at capture.** `capture.rs:280-293` sorts and dedups but does not enforce "wielded is in carried". I verified every current source of carried state holds this by construction. A future source that broke it would make every client reject every snapshot holding that NPC on every resend, effectively freezing replication. A cheap filter at capture would contain that.

## What's done well
- Capture caches the sorted wire mirror by `(EntityId, revision)`. Every items change bumps the revision: replace, swap, presence flip and reinstall. Cache entries are dropped when an entity vanishes, is unregistered, loses its `descriptor:` class, or has no equipment entry, so a stale mirror cannot be served.
- Equipment is part of the net dirty check. Lost first changes, multi-tick frames and late joins therefore always carry the latest state, and a record never runs ahead of the tick it was captured on.
- The client cache updates only from records that actually applied (an applied full baseline, or an applied or metadata-refresh delta), never from rejected deltas or overtaken snapshots. Absent and empty stay distinct (`Option<Option<_>>`), and a recovered or new presentation re-applies even unchanged identities.
- Identity retirement clears the cache on every path: despawn, stale mapping, remapping, level unload, participation reset.
- The extraction of `maybe_surface_remote_entity_materialize` and `maybe_surface_active_weapon_attachment` into `attachments.rs` matches the removed `client.rs` bodies, apart from the new fields and `pub(super)` visibility.

## Self-check
- Every changed line in the 36 scoped paths was reviewed through the baseline diff or a whole-file read for the two added files. HEAD equals the baseline on these paths, so there is no overlay.
- The finding cites exact live lines and quoted code. The open questions are labelled as unproven.
- I did not re-report any already-resolved finding.
- No tests, Cargo or builds were executed and no runtime evidence is claimed. No files were written.
