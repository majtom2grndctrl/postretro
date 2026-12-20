# SEAM3 — Seam Tracer
Reviewer: independent tracer lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
**approve.** I followed a host NPC's current equipment identity from every entry point:
- equip at spawn or through the queue (S28/S04);
- a clip-owned or timer-owned hand swap (S06);
- the staged reload path (S15 refresh_plan).

From there I traced it through capture (S12), wire equality and dirtiness, Delta full-record resends, the versioned codec and the validator (S11), the client's snapshot-wide class gate, identity cache, materialize retry and relevance recovery (S12), per-rig composition (S27), and finally the host bind drain on fixed ticks and at reload commit (S15). I could not build a sequence in which a client shows a stale, wrong-class or wrong-presence identity that isn't already recorded in the ledger as an owner question or a resolved or queued finding. The overlay's S12-CT-02 fix closes the last retry gap I knew of: an NPC that finishes materializing on a later snapshot is now reported as changed.

## Code findings
None new. (Ledgered and not re-reported: S12-CT-01 receipt-time swap, owner Q9; S12-CT-02, fixed in overlay at crates/netcode/src/snapshot_apply.rs:105-110 and :253-257; S12-AT-01/S12-CT-03, fixed by a test; owner Q3 implicit repoint never redraws on a connected client; S15-CT-02/03 and S27-CT-01/02, warning re-log and legacy-spawn no-op mount change; the S11 version-pin findings; Q10 wield→equip burst.)

Observations below finding threshold. These are pre-existing or intended, and none is a defect:
- crates/sim net_descriptor.rs:766-818. `materialize_net_descriptor_presentation` warns on every retry while a descriptor is missing. This predates E10, and the retries are bounded because they only run when another record for the entity arrives.
- Host `revision` bumps at switch start and at the end of the raise. Each bump makes the capture revision cache re-clone and re-sort the items (capture.rs:261-300), but the wire mirror's equality comparison absorbs the bump, so nothing extra is sent. This costs some CPU and is not a correctness issue.

## Comment drift
None new. networking.md:375 and :1456 ("decided, not yet built") are already queued for the landing doc pass. The overlay's comment-only edits read accurately against the live code: capture.rs, frame_loop/mod.rs:1167-1170 and :1248-1249, lifecycle_spawners.rs, npc_mounts.rs, sim builtins npc_equipment.rs, remote_materialize.rs.

## Trace (stage by stage)
1. **Producers (S28/S04/S06/S15).**
   - Equip/wield requests drain at sim tick start (sim/tick.rs:78), before deferred effects and before AI.
   - Spawn calls `install_npc_equipment` before the mesh is composed (data_archetype/materialize.rs:40-149). It doesn't mark a mount change, but the mesh is built from these items anyway.
   - `set_npc_equipment_declared` bumps the revision and marks a mount change. `replace_npc_equipment_items` marks one only when the lists or the hand change (registry/npc_equipment.rs:1-341).
   - Hand swap: `finish_npc_equipment_lower` changes the hand and marks a mount change (registry/npc_equipment/switching.rs:1-328). It is driven from AI `begin_tick`/`advance_switch` on timer swaps and from `apply_switches` on clip swaps (ai/src/lib.rs:646-651, :829; weapon_controller/switching.rs:1-197).
   - Reload: plan_equipment → apply_equipment (scripting-core refresh_plan/equipment.rs:1-293) cancels any switch, replaces the items and sets declared, so the bind is marked for the staged commit drain.
   - The wielded item is always among the carried items. Every producer path keeps this by construction.
2. **Capture (S12).** `capture_npc_equipment` (replication/capture.rs:261-300) is keyed on the revision cache. It emits `None` for implicit/legacy equipment and `Some(sorted, deduped)` for present equipment, including present-empty. `ReplicableSet::unregister` clears the cache (replication.rs:1-135). Capture runs after the frame's ticks, so the first snapshot carrying a swap is stamped at or after the swap tick.
3. **Wire (S11).**
   - npc_equipment is part of ingest equality (replication/ingest.rs:1-116), so a presence flip or a list change bumps the baseline.
   - A Delta carries the whole record (wire/records.rs:1-262; wire/npc_equipment.rs:1-185).
   - The encoder strips equipment from records with no class (replication/encode.rs:316-323).
   - The validator rejects equipment fields on tombstones and enforces sorted, unique, `descriptor:`-prefixed lists.
   - WIRE_VERSION is 48 (handshake.rs:79) and SNAPSHOT_VERSION is 30 (wire.rs:420), and a refusal test covers the mismatch.
4. **Client (S12).**
   - The snapshot-wide class gate runs before `prepare_snapshot_apply` and the clock rebase (lib.rs:1089 vs :1097), with a backstop in client.rs:1228. The overlay adds a receive-level test for it (client/attachments.rs:272-376).
   - A Rejected delta never reaches the surfacing step (client.rs:1780-2110), so the cache stays untouched.
   - The per-NetworkId cache keeps None and Some apart (client/attachments.rs:125-192). It is cleared on despawn, retire and clear_identity_state (client.rs:2226-2308).
   - Tombstoned enemies go through retiring and then `apply_despawn_now` (enemy_presentation.rs:192-230), which clears the cache.
   - Retry: an incomplete remote presentation replays the cached identities (snapshot_apply.rs:1-270; materialize_snapshot_presentation at lib.rs:1210). `remote_presentation_is_complete` is new in the overlay (client/remote_presentation.rs).
   - Late join and relevance re-entry take the late-baseline path, which only applies to unmapped identities.
5. **Composition (S27).**
   - Order: base → holstered (non-wielded, non-builtin carried items) → wielded attachments → worn gear, with sockets ordered by a BTreeMap.
   - When items are None, the rig falls back to legacy inference from the attack weapons, which matches the host's legacy items.
   - The client's display copy composes with None first and then recomposes with the cached items (materialize.rs:290-349; npc_mounts.rs:1-452). The holstered order differs only when items conflict, and the per-set load rules reject conflicting sets.
6. **Bind drain (S15).** `drain_equipment_changes` runs every fixed tick (frame_loop/mod.rs:1171) and at the staged reload commit when the process holds runtime spawn authority (staged_manifest_lifecycle.rs:140-199). The overlay test `staged_commit_rebinds_marked_npc_mounts_without_a_fixed_tick` covers the reload case. The client resolves across the whole registry after materializing (postretro/src/main.rs:4755-4790).
7. **Held NPC.** While held, the NPC is owned by the inventory, so it has no class and is unregistered from replication. Dropping it rebuilds the mesh from the canonical items.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/entities/src/registry/npc_equipment.rs | E10 new/changed | small (FX6) | 1-341 |
| crates/entities/src/registry/npc_equipment/switching.rs | E10 | small | 1-328 |
| crates/netcode/src/replication/capture.rs | E10 | comment-only | 1-300 |
| crates/netcode/src/replication.rs | E10 | — | 1-135 |
| crates/net/src/wire/npc_equipment.rs | E10 new | — | 1-185 |
| crates/net/src/wire/records.rs | E10 | — | 1-262 |
| crates/net/src/replication/ingest.rs | E10 | — | 1-116 |
| crates/net/src/replication/encode.rs | E10 | — | 1-424 |
| crates/net/src/handshake.rs | version bump + test | — | diff only (:79) |
| crates/netcode/src/client/attachments.rs | E10 | +120 test | 1-416 |
| crates/netcode/src/client.rs | E10 | comments | 182-190, 1444-1743, 1780-2110, 2226-2308 |
| crates/netcode/src/client/enemy_presentation.rs | — | — | 192-232 |
| crates/netcode/src/client/remote_presentation.rs | — | +4 | diff |
| crates/netcode/src/lib.rs | E10 | comments | 1040-1289 |
| crates/netcode/src/snapshot_apply.rs | E10 | S12-CT-02 fix | 1-270 |
| crates/netcode/src/descriptor_class.rs | E10 | — | 1-130 |
| crates/netcode/src/remote_materialize.rs | — | comment | 246-260 |
| crates/sim/.../net_descriptor.rs | — | — | 766-818 |
| crates/sim/src/scripting/builtins/npc_mounts.rs | E10 | doc-only | 1-452 |
| crates/sim/src/scripting/builtins/npc_equipment.rs | E10 | doc-only | 1-162 |
| crates/sim/.../data_archetype/materialize.rs | E10 | — | 40-149, 290-349 |
| crates/sim/src/sim/npc_equipment.rs | E10 | — | 1-174 |
| crates/sim/src/sim/tick.rs / tick_start.rs | E10 | — | 40-140 / 1-80 |
| crates/ai/src/weapon_controller/switching.rs, lifecycle.rs | E10 | — | 1-197, 1-241 |
| crates/ai/src/npc_equipment.rs, clip_clock/wield.rs | E10 | tests | 1-109, 1-149 |
| crates/ai/src/lib.rs | E10 | — | grep: 646, 647, 651, 829 |
| crates/postretro/src/frame_loop/mod.rs | E10 | comments | 1040-1339 |
| crates/postretro/src/startup/staged_manifest_lifecycle.rs | E10 | +77 test | 140-199 + diff |
| crates/postretro/src/main.rs | — | — | 4755-4790 |
| crates/scripting-core/src/refresh_plan/equipment.rs | E10 | — | 1-293 |
| crates/netcode/src/npc_equipment_tests.rs (S13) | E10 | tests | 1-352 |
| crates/netcode/src/npc_equipment_lifecycle_tests.rs (S14) | E10 | FX6 tests | 100-369 |

Required context, read in full: the brief packet; context/lib/index.md, development_guide.md and testing_guide.md; and the E10 index.md, research.md, plan.md (1-625) and proof-map.md (1-168).

Partial context: review/scope.json (the slice entries for S04, S06, S11-S15, S27 and S28); ledger.md (1-121); fix-queue.md (1-28); S12-tracer.md in full; S12-adversarial.md (1-70); and finding headers only for S11, S13, S14, S15 and S27.

Docs: networking.md 51-120, 337-381, 701-751 and 1313-1502; resource_management.md 496-585.

Producers and consumers read outside scope: enemy_presentation.rs, net_descriptor.rs and main.rs.

## Reading gaps
- scripting.md and entity_model.md: read only through grep hits, not as full sections.
- networking.md 121-336, 383-700 and 752-1312: not read. The seam does not cross these ranges.
- S13/S14 reload, reload-combat and capacity test files: not read. Lines 1-99 of npc_equipment_lifecycle_tests.rs: not read.
- client.rs and lib.rs outside the listed ranges: not read.
- The core of wire.rs beyond the SNAPSHOT_VERSION line, and handshake.rs beyond the diff: not read.
- Overlay files were changing concurrently, so line numbers in the overlay files are as I read them and may have shifted since.

## What's done well
- Absent versus present-empty is a single `Option` that stays an `Option` through every layer, and a presence flip bumps the revision.
- The class gate runs over the whole snapshot before any clock or identity mutation, and the client.rs backstop guards the same rule at a second layer.
- A Rejected delta never touches the identity cache, and every identity-retirement path clears it.
- Retries replay cached identities rather than waiting for a fresh wire change, so missing descriptors or models recover without host traffic.
- The host drains bindings at the staged reload commit as well as per tick, so a reload cannot leave stale mounts behind.

## Self-check
I executed no tests, builds or Cargo commands. I edited, created and committed no files. I spawned no agents and used no memory. Every claim above cites a live file and line range that I read. The findings already in the ledger are listed only so the coordinator can see they were not repeated.
