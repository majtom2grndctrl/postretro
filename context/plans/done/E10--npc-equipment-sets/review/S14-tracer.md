# S14 — Tracer

Reviewer: independent tracer lens (opus); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
**approve_after_fixes.** I mentally executed both named flows end to end:
- **Reload flow:** `ReloadSession` (from_root → spawn → reload/commit_written_source → bind → receive). Through `produce_owned_snapshots`/`capture_npc_equipment` (revision-keyed cache, byte-sorted lists, presence by `has_declared_equipment`), `ServerReplication`, `decode_snapshot`, `ClientReplication::apply_snapshot` (whole-snapshot class gate; `maybe_surface_npc_equipment` for FullBaseline and Delta), `materialize_remote_entities`, and `recompose_attachments_from_items` / `compose_carried_attachments`.
- **Session flow:** `npc_equipment_tests::Session` (spawn/change/packet/receive_with/copy/mounts).

Producer and consumer shapes agree at every step:
- Capture sorts and dedups; the client caches `Option<WireNpcEquipment>` per NetworkId, with explicit absence distinct from empty.
- Presence toggles bump the revision (`set_npc_equipment_declared`), so the capture cache rebuilds.
- Every emitted record carries the latest metadata, so loss and late join converge.
- Despawn clears the client cache (`clear_identity_state`), and re-entry rebuilds it from a full baseline.

The harness's reload ordering (commit → `DefenseParameters::install` → move the registry back → `drain_equipment_changes`) matches production (staged_manifest_lifecycle.rs:156–167, 306–308).

The findings are about proof strength and harness hygiene, not production behavior. One concrete gap in client redraw after an implicit repoint is left to the owner, because the brief's wire contract ("Absent, a client composes as for an NPC without equipment") defines it.

## Code findings

### 🟡 Should fix

**S14-CT-01 — crates/netcode/src/npc_equipment_reload_tests.rs:319–366** (test `npc_equipment_staged_implicit_attack_repoint_uses_retained_mesh_table_on_host_and_locally_reloaded_client`).

Quoted live text (:341–342):
`// Implicit records carry no item names. Matching local behavior reload is`
`// required here; the original mesh/table remains retained on both peers.`

*Retained-table claim.* The mesh literal in `TempRoot::write` (:104–108, `mesh:{{model:'{EXO_RIG}',...mounts:[ ... ]}}`) depends on no Spec field. The reload at :328–332 therefore changes no mount entry, and the visual deferral has nothing to retain.
- Expected per E-31: recompose "from the mount table loaded with the level".
- Actual: the host assertion `mounted(..) == [("hand_r", PISTOL_EXO)]` (:337–340) would pass whether the host composed from the retained or from the incoming mesh. Similarly, the client's `retained_mesh` swap (:343–355) copies content identical to the new mesh.

*Client claim.* Executed sequence:
1. Client 1 receives the NPC with `rifle` (:327).
2. The host repoints to `pistol` (:328).
3. The test resets the client and late-joins a new client 2 (:358–363) with refreshed local descriptors.

The connected client is never re-checked, so "locally_reloaded_client" really means a client that joins fresh with refreshed descriptors.

Proposed fix:
- Make the reload also change one mount model (for example the pistol's `hand_r` bake) and assert that both host and client still draw the level-loaded model.
- Rename the client part to a late-joining client, or add the connected-client case per the open question below.

**S14-CT-02 — crates/netcode/src/npc_equipment_tests.rs:19–33.**

Quoted: `rifle_entry.holstered = Some([("back".into(), SLING.into())].into());` (:24) and `entry("visor", &[("back", BACKPACK)]),` (:32), inside the loop over `("grunt", EXO_RIG, …)` / `("trooper", TROOPER_RIG, …)`.

Both rigs map the visor to BACKPACK and the holstered rifle to SLING. Only the weapon hand models differ.
- Sequence: test `npc_equipment_host_capture_materializes_each_rigs_models_and_updates_current_items` (:160–197) asserts `("back", BACKPACK)` for both rigs.
- Expected per A104 ("each show their own rig's models"), and A002's gear clause, on a connected client: per-rig gear models.
- Actual: a client composer that resolved gear or holster entries from the wrong archetype's table would pass. Only the host half is discriminated, in the sim test `npc_equipment_queue_mixed_rigs_bind_their_own_models_and_remove_old_gear` (visor_a/visor_b). The proof map lists this netcode test as A104's only client proof.

Proposed fix: give the trooper distinct loaded visor and holster props (for example GRIP_TAPE or TRIMMER on `back`), add them to `store()` if needed, and assert them.

### 🟢 Nits

**S14-CT-03 — crates/netcode/src/npc_equipment_tests.rs:136–143.**

Quoted: `self.server.apply_ack(\n                1,` (always client 1).

The late-join flows encode for client 2 (`s.server.encode_for_client(2, 10)` at :217; the reload test's `encode_for_client(2, s.sim.tick)` at :362) and then call `receive`/`receive_with`. Client 2's ack (its sequence and baselines) is applied to client 1's ack state, and client 2 is never acked.
- Expected: the ack goes to the stream that was decoded.
- Actual: producer/consumer mismatch in the harness. It is latent today because both tests end right after the join.

Proposed fix: pass the client id through `receive_with`, or store the "current client" on the Session.

**S14-CT-04 — crates/netcode/src/npc_equipment_reload_tests.rs:385–388.**

Quoted: `assert_eq!(\n        s.sim.net.mounts(id),\n        pairs(&[("back", SLING), ("hand_r", PISTOL_EXO), ("head", BACKPACK)])`.

Between the last `s.receive()` (:373) and this assertion only `s.equip(id)` and `s.reload(..)` run; no snapshot is received. `Session::mounts` reads the client copy, which still holds the pre-reload composition, so the assertion cannot fail. The host recomposition done by `bind()` is never observed.

Proposed fix: assert `mounted(&s.sim.net.host, id)`, or receive first.

**S14-CT-05 — crates/netcode/src/npc_equipment_reload_tests.rs:165–182 (spawn), 389–390, 493–500.**

`ReloadSession::spawn` calls `apply_data_archetype_dispatch(&[placement("grunt", &kv)], &self.sim.net.descriptors, …)` with the freshly committed list. The "next spawn uses the new body" assertions therefore prove only that the dispatcher reads the list it is handed.

Production's hot-reload spawn seam is `spawn_context.refresh_npc_descriptors(&data.entities)` (crates/postretro/src/startup/staged_manifest_lifecycle.rs:156–159). The harness bypasses it, and it is covered only by the sim spawner tests (SR3).

Proposed fix: drop the "next_spawn" claim from this test's name or comment, or note that SR3 owns that seam.

## Comment drift
- 🟢 crates/netcode/src/npc_equipment_tests.rs:206 — `// Equip happens between the cadence's snapshots, with several game ticks before capture.` No equip and no game tick runs. `s.change` replaces the items directly, and only the stamped tick jumps from 0 to 4. Suggest "Items change between cadence snapshots (stamped several ticks apart)".
- 🟢 crates/netcode/src/npc_equipment_reload_tests.rs:341–342 — "the original mesh/table remains retained on both peers" is vacuous; see S14-CT-01.

## Open questions (owner decision)
- **OQ-1: an implicit repoint never reaches an already-connected client.** Sequence:
  1. The archetype has no `equipment` and its attack names `rifle`.
  2. Client 1 materializes the NPC with the field absent. Its cache holds `None`, and it composes `hand_r RIFLE_EXO` from its own descriptor.
  3. A host reload repoints the attack to `pistol`. The host's carried weapons become `[pistol]` and its mounts `hand_r PISTOL_EXO`, while the record stays `has_npc_equipment == false`.
  4. On the next snapshot, crates/netcode/src/client/attachments.rs:161 (`let changed = self.npc_equipment.get(&network_id) != Some(&equipment);`) computes `false`, since absent == absent. No remote entry is pushed, and crates/netcode/src/snapshot_apply.rs:205 (`(materialized || remote.npc_equipment_changed)`) skips recomposition. The client keeps drawing the rifle until it rematerializes the NPC, even if it reloaded its own descriptors.

  The networking doc (§Current contract, NPC carried equipment: "Absent, a client composes as for an NPC without equipment") and the brief's wire format make this consistent with the current contract. No client path recomposes a remote NPC copy on a local reload (the only `recompose_attachments_from_items` caller is snapshot_apply.rs:216). Closing the gap would mean either carrying identities for archetypes without `equipment` or signalling a presentation refresh, which changes a Decision. The owner should decide whether to accept it and document it beside A087.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/netcode/src/npc_equipment_reload_tests.rs | +529/−0 | +0/−0 | 1–529 (complete) |
| crates/netcode/src/npc_equipment_tests.rs | +330/−0 | +0/−0 | 1–331 (complete) |

**Required context read completely:**
- context/lib/index.md (1–217)
- context/lib/development_guide.md (1–455)
- context/lib/testing_guide.md (1–273)
- the brief context/plans/in-progress/E10--npc-equipment-sets/index.md (1–426), research.md (1–266), plan.md (1–626) and proof-map.md (1–169)

**Routed contracts (the equipment paragraphs the flow crosses):**
- networking.md 355–395 (metadata gates, including NPC carried equipment) and 1440–1460 (version gates)
- entity_model.md lines 44, 60–71 (weapon vocabulary, weapon mounts, equipment sets), 114, 175, 426
- resource_management.md 514 (Sockets)
- scripting.md 59, 91, 750, 755, 821, 844

**Producers and consumers read outside scope:**
- crates/netcode/src/npc_equipment_lifecycle_tests.rs 1–629 (FullSession, the parent module of the reload tests)
- crates/netcode/src/npc_equipment_reload_combat_tests.rs 1–300 (child consumer of ReloadSession; harness use)
- crates/netcode/src/weapon_mounts.rs 1–295
- crates/netcode/src/weapon_mounts_tests.rs 1–260 (shared helpers and constants)
- crates/netcode/src/client/attachments.rs 1–292
- crates/netcode/src/client.rs 1206–1300 and 1470–1700
- crates/netcode/src/replication/capture.rs 1–297
- crates/netcode/src/replication.rs 1–110
- crates/netcode/src/snapshot_apply.rs 1–279
- crates/entities/src/registry/npc_equipment.rs 1–225
- crates/sim/src/scripting/builtins/npc_mounts.rs 1–300
- crates/sim/src/scripting/builtins/data_archetype_test_fixtures.rs 18–40 and 195–215
- crates/sim/src/sim/defense_parameters.rs 285–320
- crates/scripting-core/src/runtime/core.rs 215–240, 610–640, 875–895
- crates/scripting-core/src/runtime/staged_commit.rs 340–400
- crates/postretro/src/startup/staged_manifest_lifecycle.rs 135–185 and 280–330
- crates/postretro/src/frame_loop/mod.rs 1150–1180
- crates/sim/src/npc_lifecycle/tests.rs 815–850 (precedent for the staged-poll wall-clock guard)
- crates/sim/src/sim/npc_equipment/impact_mount_tests.rs 133–200 (grep hits only, to check per-rig gear on the host)

## Reading gaps
- npc_equipment_reload_combat_tests.rs 301–561: outside S14's scope (S14 lists only the two files above). I read lines 1–300 only to check how they use the ReloadSession harness.
- weapon_mounts_tests.rs 261–1052, npc_mounts.rs 301–450, and the rest of client.rs, replication.rs and snapshot_apply.rs: not on the traced path.
- In the routed contracts I read the equipment and replication paragraphs the flow crosses, not every full section. In particular I did not read the scripting.md hot-reload section end to end; the brief's hot-reload Decisions were read in full.

## What's done well
- ReloadSession drives the real staged pipeline (enqueue → poll → commit) with the host registry swapped into `ScriptCtx`. It reinstalls `DefenseParameters` and drains CPU mounts in production order, and it carries the committed descriptor generation into the real scheduled tick.
- Test `npc_equipment_staged_add_remove_presence_recomposes_client_with_original_local_descriptor` exercises the hard case: a client holding a stale descriptor that still declares equipment, where explicit absence must win, and back again.
- The set-edit test discriminates the old and new set bodies for an equip queued before the reload, and the removed-set test asserts its warning exactly once with log capture.
- Session tests separate empty from absent on both the wire and the client composition, and cover a missing descriptor, then a retry, then re-entry.

## Self-check
- Every finding cites a live file:line with quoted text. I checked each line number against the reads above.
- I traced both flows across their producer and consumer seams, and confirmed that capture sorts, presence bumps the revision, and the client's change detection and materialize gate behave as described.
- No finding proposes weakening an owner invariant. OQ-1 is routed to the owner because it would change the Replication Decision.
- No overlay exists on the scoped paths. I re-checked the already-resolved S01–S04 findings; none concerns these files.
- I executed no tests, ran no Cargo commands, and wrote no files. The pass status cited from the proof map (N24) is recorded evidence, not runtime evidence of my own.
