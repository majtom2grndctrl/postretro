# S15 — Tracer

Reviewer: independent tracer lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on S15 paths).

## Verdict
**approve_after_fixes.** I traced the named flow end to end.

- **Per-tick drain.** `redraw`'s host/single-player tick body calls `drain_equipment_changes` once per fixed tick (frame_loop/mod.rs:1167-1172). That is after the tick's spawned and dropped meshes are bound (1156-1166) and before the frame renders.
- **What produces mount changes.** Three things mark an NPC for a mount rebuild:
  - an equip applied at tick start (`replace_npc_equipment_items`);
  - the AI's hand swap (`finish_npc_equipment_lower`);
  - the declared flag being set at spawn or reload (`set_npc_equipment_declared`).
  The equip and the swap happen inside the tick. The spawn-time mark happens when an NPC is spawned. All are drained in that tick's pass, except legacy spawns released by player-event commands after the drain; those wait one tick and are no-op recomposes (S15-CT-03).
- **Held NPCs and despawns.** A held NPC has no MeshComponent, so `recompose_attachments` returns false and the change is dropped. That is correct: the drop rebuilds the mesh from canonical items (touch.rs:365). Despawn and level unload remove pending entries (registry npc_equipment.rs:81-89).
- **Reload drain.** The reload commit runs at the frame tail or pre-frame (frame_loop/mod.rs:3149; main.rs:3377). It drains immediately against the post-commit `data.entities`, whose mesh blocks reflect the reload's deferral, and `session.mesh_clip_tables`. So a frame with no tick still presents the rebuilt mounts, as the commit comment claims.
- **Clients.** Clients `continue` before the host tick (frame_loop/mod.rs:742-820) and apply metadata through `recompose_attachments_from_items` with the threaded `mesh_clip_tables`. main.rs:4648 binds `session.mesh_clip_tables` (main.rs:3961), matching `client_receive_and_apply`'s signature (netcode/src/lib.rs:1049-1051).

One concrete regression rides the renamed spawn-cache refresh call (S15-CT-01). The remaining items are nits. No finding changes a Decision or Acceptance row.

## Code findings

### 🟡 Should fix

**S15-CT-01** — crates/postretro/src/startup/staged_manifest_lifecycle.rs:159 — `.refresh_npc_descriptors(&data.entities);` (the consumer body is crates/sim/src/spawner.rs:119-125, `if let Some(active) = descriptors.iter().find(...) { *cached = active.clone(); }`).

The baseline replaced `refresh_npc_life_states`, which only rewrote `cached.life_states` (cfbcaad14 spawner.rs:107-115). The new refresh replaces the whole cached spawn descriptor with the committed one and does not re-apply the install-time admission. That admission is crates/postretro/src/startup/lifecycle_spawners.rs:63-71: `if !descriptor_materializes_ai_enemy(descriptor) { … "is not an AI enemy; it will spawn nothing" … spawner.resolved = false;`. The same file documents the cache invariant at :22-23: "The cache contains only AI descriptors".

Concrete sequence:
1. A level installs with an `entity_spawner` naming archetype `grunt`, which has `behavior`. The cache holds `grunt` and the spawner has `resolved = true`.
2. No grunt is live yet (a closet that has not fired). The author hot-reloads `grunt` with `behavior` removed but `mesh` and `health` kept. No graph check has anything to judge, so the reload commits.
3. `rebuild_reactions_after_staged_commit` runs `refresh_npc_descriptors`. The cache entry becomes the brainless descriptor.
4. A reaction fires `spawnFromSpawner`. `spawn_resolved_spawners` (spawner.rs:347-433) clones the brainless descriptor and calls `attach_descriptor_components`. `equip_at_spawn` returns early with no graph (npc_equipment.rs:33-35). Mesh, health and `spawned_tags` attach. No Brain attaches, so `next_spawn_count` is not claimed (spawner.rs:454). `queue_spawn_join` still runs (:468).

- **Expected:** the spawner spawns nothing, per the install rule and the cache invariant, or keeps its level-resolved AI entry until the next level load, as the baseline did.
- **Actual:** the spawner releases brainless props. After the next level install the same content spawns nothing, so a hot reload and a reinstall disagree.

**Proposed fix (crates/sim/src/spawner.rs:115-131):** replace a cached entry only when `descriptor_materializes_ai_enemy(active)`. Otherwise keep the level-resolved entry, treated like the not-found branch that clears `life_states`. Add a spawner refresh test that removes `behavior` from a cached archetype and fires the spawner. This changes no owner contract; the brief needs set edits to reach the next spawn, not non-AI admission.

### 🟢 Nits

**S15-CT-02** — crates/postretro/src/frame_loop/mod.rs:1167 (also staged_manifest_lifecycle.rs:162).
- **Path:** `drain_equipment_changes` → `apply_attachments` → `crate::sim::resolve_mesh_entity_bindings_for_entities(registry, tables, store, [id])` (crates/sim/src/scripting/builtins/npc_mounts.rs:296). That re-runs `resolve_state_clips` and the un-deduplicated warning at crates/sim/src/sim/mesh_bindings.rs:67-75: `log::warn!("[Model] animation state '{}' on model '{}' names clip '{}' absent from the model …")`.
- **Sequence:** an archetype has a mesh state naming a clip its model lacks; install warns once. It carries a two-weapon set, and a `wield` step re-fires every 2 s (the A108 fixture shape). Each swap's `finish_npc_equipment_lower` marks a mount change, the per-tick drain recomposes, and the warning repeats for every NPC on every swap or equip.
- **Expected:** warn once, as mesh_anim.rs:110 documents ("so the caller can warn once at level load"). **Actual:** one warning per recompose.
- **Fix:** give the mount path an attachment-only rebind that leaves animation `clip_index` alone, or key the warning through `HitZoneStore::mark_attachment_resolution_warning`.

**S15-CT-03** — crates/sim/src/scripting/builtins/npc_equipment.rs:104-113 feeding the drain at frame_loop/mod.rs:1167.
- **Cause:** `install_npc_equipment` always sets `has_declared_equipment: true` (registry npc_equipment.rs:140). `equip_at_spawn` then calls `set_npc_equipment_declared(id, false)` for every archetype without `equipment`, which bumps the revision and marks a mount change (registry npc_equipment.rs:161-166).
- **Why it is wasted work:** host composition never reads the flag. `recompose_attachments` passes `Some(items)` whenever an entry exists (npc_mounts.rs:187-191). So the first drain after each such spawn (level install, or every runtime spawner copy) composes and compares for nothing.
- **Asymmetry:** `apply_attachments` strips attachments whose model is not loaded and warns (npc_mounts.rs:265-271), so only these legacy NPCs lose unloaded-model attachments. Equipment NPCs spawn unmarked and keep them for the binding resolver to leave unresolved.
- **Fix:** pass the declared flag into `install_npc_equipment`, or stop marking mount changes in `set_npc_equipment_declared`. Item changes already mark through `replace_npc_equipment_items`, and clients learn presence from the wire.

## Comment drift
- 🟢 crates/postretro/src/startup/staged_manifest_lifecycle.rs:160-161 — "Reload exceptions change the canonical hand even in a frame with no fixed tick." The reload's `apply_equipment` changes carried weapons, worn gear and the declared flag as well as the hand (crates/scripting-core/src/refresh_plan/equipment.rs:145-147; A082's gear removal). Suggest "change carried items".
- 🟢 Outside S15's paths (exit S27): crates/sim/src/scripting/builtins/npc_mounts.rs:146 — "Drain change-only host requests after fixed ticks, beside spawned/dropped mesh binding." It is now also called at reload commit (staged_manifest_lifecycle.rs:162).
- 🟢 crates/postretro/src/startup/lifecycle_spawners.rs:22-23 — "The cache contains only AI descriptors". This is true at install and false after S15-CT-01's reload path; fixing CT-01 restores it.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/physics/src/kinematic_mover/blocking_tests.rs | +1/−0 | 0 | diff hunk 2686-2698 |
| crates/postretro/src/agent_diagnostics.rs | +3/−1 | 0 | 1-110 |
| crates/postretro/src/app/bindings_tests.rs | +1/−0 | 0 | diff hunk 46-58 |
| crates/postretro/src/client_assist/markers_tests.rs | +1/−0 | 0 | diff hunk 78-90 |
| crates/postretro/src/client_weapon/tests.rs | +1/−0 | 0 | diff hunk 1682-1694 |
| crates/postretro/src/frame_loop/mod.rs | +6/−0 | 0 | 560-1299, 3125-3164 |
| crates/postretro/src/frame_loop/named_drains_tests.rs | +1/−0 | 0 | diff hunk 189-201 |
| crates/postretro/src/ghost_links/interaction_tests.rs | +1/−0 | 0 | diff hunk 276-288 |
| crates/postretro/src/ghost_links/opt_ins_test_fixtures.rs | +1/−0 | 0 | diff hunk 21-33 |
| crates/postretro/src/ghost_links/replication_test_fixtures.rs | +1/−0 | 0 | diff hunk 1133-1145 |
| crates/postretro/src/host_activations/conditioned_tests/life_states.rs | +1/−0 | 0 | diff hunk 40-52 |
| crates/postretro/src/host_activations/conditioned_tests/life_states/late_baseline_tests.rs | +1/−0 | 0 | diff hunk 276-288 |
| crates/postretro/src/host_activations/conditioned_tests/receive_alternate.rs | +1/−0 | 0 | diff hunk 387-399 |
| crates/postretro/src/host_activations/conditioned_tests/switch_order.rs | +1/−0 | 0 | diff hunk 240-252 |
| crates/postretro/src/host_activations/conditioned_tests/switch_timing_fixture.rs | +1/−0 | 0 | diff hunk 344-356 |
| crates/postretro/src/host_activations/presentation_conditioned_fixture.rs | +1/−0 | 0 | diff hunk 273-285 |
| crates/postretro/src/host_activations/presentation_conditioned_tests.rs | +1/−0 | 0 | diff hunk 115-127; grep "equipment" (none) |
| crates/postretro/src/level_load/model_tests.rs | +1/−0 | 0 | diff hunk 231-243 |
| crates/postretro/src/level_load/weapon_mount_content_tests.rs | +2/−0 | 0 | diff hunks 260-272, 331-343 |
| crates/postretro/src/main.rs | +5/−0 | 0 | 3355-3394, 3952-3961 (grep), 4380-4469, 4560-4729, 7846-7858, 9377-9389, 12490-12530, 12692-12704 |
| crates/postretro/src/mod_digest.rs | +2/−0 | 0 | diff hunks 438-450, 493-505 (test module) |
| crates/postretro/src/observability/mod.rs | +1/−0 | 0 | diff hunk 360-372 (tests) |
| crates/postretro/src/respawn_placements/tests.rs | +1/−0 | 0 | diff hunk 60-72 |
| crates/postretro/src/scripting/frame_systems/mesh_render.rs | +1/−0 | 0 | diff hunk 2899-2911 (tests) |
| crates/postretro/src/scripting/frame_systems/presentation_capture_tests.rs | +1/−0 | 0 | diff hunk 106-118 |
| crates/postretro/src/sound_events/descriptors.rs | +1/−0 | 0 | diff hunk 472-484 (tests) |
| crates/postretro/src/spawn_pose/tests.rs | +1/−0 | 0 | diff hunk 68-80 |
| crates/postretro/src/startup/assist_rebind_tests.rs | +1/−0 | 0 | diff hunk 39-51 |
| crates/postretro/src/startup/closet_reveal_surface_tests.rs | +1/−1 | 0 | diff hunk 441-453; grep "equipment" (none) |
| crates/postretro/src/startup/lifecycle_install_tests.rs | +1/−1 | 0 | diff hunk 46-58 |
| crates/postretro/src/startup/lifecycle_spawners.rs | +1/−1 | 0 | 1-121 (whole) |
| crates/postretro/src/startup/lifecycle_test_fixtures.rs | +1/−0 | 0 | diff hunk 341-353 |
| crates/postretro/src/startup/staged_manifest_lifecycle.rs | +9/−1 | 0 | 1-459 |

Every one of the 59 changed lines was reviewed. There is no post-baseline overlay on these paths: HEAD changes since the baseline touch only the AI crate.

**Required context read completely:**
- context/lib/index.md (1-216)
- context/lib/development_guide.md (1-454)
- context/lib/testing_guide.md (1-272)
- the E10 brief index.md (1-425), research.md (1-265), plan.md (1-625) and proof-map.md (1-168)

**Routed contracts read:**
- entity_model.md §2 (21-117), §3-§5 (120-229) and §7c (321-436)
- resource_management.md §7 (496-535)
- networking.md 355-384 (metadata gates, including NPC carried equipment)
- scripting.md lines 89, 91, 120-139, 750-755, 821, 844 and 900-913 (equipment, reload and NPC lifetime passages)

**Producers and consumers read outside scope:**
- crates/sim/src/scripting/builtins/npc_mounts.rs 1-319
- crates/entities/src/registry/npc_equipment.rs 1-225
- crates/entities/src/registry/npc_equipment/switching.rs 1-200
- crates/sim/src/scripting/builtins/npc_equipment.rs 1-158
- crates/sim/src/scripting/builtins/data_archetype/materialize.rs 40-149, 290-349
- crates/sim/src/scripting/builtins/data_archetype.rs 540-699
- crates/sim/src/spawner.rs 1-200, 330-489
- cfbcaad14:crates/sim/src/spawner.rs 107-132
- crates/scripting-core/src/refresh_plan/equipment.rs 1-227
- crates/sim/src/sim/mesh_bindings.rs 44-121
- crates/sim/src/scripting_systems/mesh_anim.rs 105-144
- crates/sim/src/scripting/builtins/net_descriptor.rs 55-104, 720-790
- crates/sim/src/scripting/builtins/host_replicated.rs 30-41
- crates/netcode/src/snapshot_apply.rs 180-240
- crates/netcode/src/lib.rs 1038-1070
- crates/netcode/src/npc_equipment_lifecycle_tests.rs 300-345
- crates/netcode/src/npc_equipment_reload_tests.rs 215-250, 320-366
- grep-located caller lists for `drain_equipment_changes`, mount-change markers, `refresh_npc_descriptors`, `poll_staged_manifest_results`, `runtime_spawn_authority` and `known_weapons`

## Reading gaps
- For the one-line fixture-migration files listed above, I read each diff hunk with 6 lines of context, not the whole file. The changes are mechanical field or argument additions, and the full files are fixtures outside the flow.
- main.rs (13,382 lines) and frame_loop/mod.rs (3,238 lines): I read only the ranges listed.
- scripting.md §2, §11 and §12 and its hot-reload material: I read only the equipment and reload passages listed, not the full sections.
- networking.md: I did not read the snapshot-ordering or version-gate sections beyond 355-384. My flow crosses no wire code; the client call site only threads `mesh_clip_tables`.

**Open questions (not findings):**
- (a) On a connected client, the reload drain is gated on `runtime_spawn_authority()`, and the client registry has no canonical equipment entries. Client recompose runs only on materialize or `npc_equipment_changed` (snapshot_apply.rs:202-205). So after a host reload that repoints a no-`equipment` archetype's weapon (E-31), a live client NPC keeps its old hand until it is re-materialized. `npc_equipment_staged_implicit_attack_repoint_uses_retained_mesh_table_on_host_and_locally_reloaded_client` proves only a freshly materialized peer (npc_equipment_reload_tests.rs:358-365). This is a known limitation ("No client path updates an NPC's attachments after materialize"); it belongs to the S12 exit or the owner.
- (b) The two App call sites (frame_loop/mod.rs:1167 and staged_manifest_lifecycle.rs:162) have no direct App-level test. The netcode and sim harnesses call the drain themselves, without the App's `has_installed_level()` and `runtime_spawn_authority()` gates.

## What's done well
- The per-tick drain sits right after the spawned and dropped mesh bind and before the dynamic-light enrolment and render. Multi-tick frames therefore present every tick's swap or equip, and pickup, drop and despawn cases fall out correctly without special handling.
- The reload drain runs immediately after commit against the post-deferral descriptors, so mount edits still wait for the next level load while reload exceptions present in a frame with no tick.
- Client clip tables are threaded from the session, not defaulted, and the client branch never reaches the host drain.
- The mount-change list is taken and restored, so steady-state ticks do not reallocate it, and it is cleared on despawn and level unload.
- The `agent_diagnostics` let-else keeps the previous semantics: a non-Attack action at a depth behaves like no action, so Wield never shows as a firing attack.

## Self-check
- Every changed line in the 33 scoped paths was reviewed against the traced flow.
- All line numbers come from tool output at HEAD da085b01a. Each finding cites quoted live text, gives a concrete sequence, and states expected versus actual behaviour.
- CT-01 is source-grounded: the old body comes from `git show cfbcaad14`, and the new body, the install gate and the spawn loop were read directly. Its precondition that such a reload commits assumes no live instance of the archetype, as for an unfired closet.
- I ran no tests and no Cargo commands, and I claim no runtime evidence. I made no edits; I wrote no report file because the harness is read-only.
- Memory: I found nothing relevant in memory and used nothing from it.
