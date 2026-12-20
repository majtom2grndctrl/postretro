# S12 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30. There is no overlay on these paths: `git diff 26a1227f8..HEAD -- crates/netcode/src` is empty.

I did not write the report file. This harness is read-only and my instructions forbid heredoc writes, so the full report is below for the coordinator to save verbatim to `context/plans/in-progress/E10--npc-equipment-sets/review/S12-hygiene_drift.md`. I ran no Cargo, build or test, and claim no runtime evidence.

## Verdict
**approve_after_fixes.** No 🔴 finding. The new `client/attachments.rs` and `replication/capture.rs` are small and clean. The `capture.rs` extraction from `replication.rs` is faithful: the only differences from the removed bodies are the added `set.npc_equipment...remove`, `ghost_link_state_to_wire` and `active_wieldable_for_pawn` moving from `super::` to `crate::`, and the new `capture_npc_equipment`. The other ~30 files are mechanical field additions. I found five 🟡 and six 🟢 items:
- One test fixture claims a guarantee it cannot prove.
- One stale cross-reference was caused by the file move.
- Three comments or docs are missing the new NPC-equipment contract.

## Code findings

### 🟡 Should fix

**S12-HD-01 — `crates/netcode/src/weapon_mounts_tests.rs:366-380` — the pawn-holster fixture cannot discriminate.**
- Live text: "// Both active and inactive pawn entries deliberately name visible holsters. // The shared host/client pawn path must consume only active attachments." The helper sets `entry.holstered = Some([("head".into(), BACKPACK.into())].into());`.
- `store()` (lines 214-220) gives `EXO_RIG` the sockets `["hand_r","back","hand_l"]` and `TROOPER_RIG` `["hand_r","back"]`. No test rig has `head`, and `ModelHitZones::has_socket` (`crates/sim/src/scripting_systems/hit_zones.rs:91`) is `sockets.contains_key`.
- Sequence: suppose the pawn path wrongly drew the active entry's `holstered` map. `compose_mounted_attachments` (`weapon_mounts.rs:143-151`) would warn socket-missing and drop `head`. The mounted pairs in `an_entry_mounts_each_model_at_its_socket_over_the_base_and_binds_through_the_resolver` and `a_switch_removes_the_old_entry_and_returns_each_covered_base_attachment` would be identical.
- Expected: holsters visible and ignored, per the comment. Actual: holsters on a non-existent socket, so the "pawn ignores `holstered`" claim (brief row A094, `proof-map.md` A094) is unproven.
- The word "visible" is false for these rigs. In test 2 `logs` asserts only `PICKUP_MISSING` once, so an extra socket-missing warn would not fail it.
- Fix: use a socket the rig has and the entry does not use, e.g. `hand_l` on `EXO_RIG`, and give `trooper` an equivalent. Optionally assert no `holstered` socket warning.

**S12-HD-02 — `crates/netcode/src/movement_state.rs:31` — stale cross-reference caused by this diff.**
- Live text: "// Called by Task 4's host snapshot production (`replication::collect_payloads`); also".
- This diff moved `collect_payloads` into `replication/capture.rs`; it is private there, so the live path is `replication::capture::collect_payloads`.
- The file is not in scope, but the drift is introduced by the move (dev guide §5.4 and the lens "stale Y cross-refs").
- Fix: write `replication::capture::collect_payloads`. The updated `replication.rs:115` link already uses the `capture::` form.

**S12-HD-03 — `crates/netcode/src/client.rs:633-640` and `:664-665` — `RemoteEntityMaterialize` docs omit the new equipment path.**
- Live text: "Surfaced on the unmapped first-spawn ... and on later records while descriptor presentation is incomplete. ... Active-weapon attachment changes can also request an update."
- It now also requests an update for an NPC equipment identity change (`npc_equipment_changed`, `attachments.rs:174-186`).
- The sibling fields `active_weapon_archetype` and `weapon_attachment_changed` each carry a doc. The new `pub(crate) npc_equipment` and `pub(crate) npc_equipment_changed` (lines 664-665) have none.
- Missing contract: `npc_equipment: None` means "absent: compose as for an NPC without equipment", while `Some(items)` with an empty list means present-and-empty. `changed` also stays true for a recovered or retried presentation even when the identity is unchanged (`attachments.rs:41-43`, `:173-175`).
- Fix: document both fields. Add "and NPC equipment identity changes" to the paragraph at lines 633-640.

**S12-HD-04 — `crates/netcode/src/snapshot_apply.rs:202-225` — new branch with no "why".**
- The branch is `descriptor_entity && descriptor.is_some_and(|d| d.behavior.is_some())`. In it `weapon_attachment_changed` and `active_weapon_archetype` are ignored.
- `npc_equipment: None` becomes `items: None`, which `recompose_attachments_from_items` reads as "legacy mounts".
- `layer_capacities: Default::default()` is dropped on purpose, because layers are host-only.
- `(materialized || remote.npc_equipment_changed)` is the retry rule.
- None of this is commented. The surrounding comment (lines 56-63) still lists only the pawn and projectile paths. An agent reading it cannot tell why NPCs bypass `update_weapon_mount_attachments`.
- Fix: add 2-3 lines stating the NPC test (the behavior block), the absent-versus-empty mapping, and "layers and the gate stay host-only".

**S12-HD-05 — `crates/netcode/src/remote_materialize.rs:509-511` — comment over-generalizes.**
- Live text: "// A connected client composes an NPC's mounted attachments from the same descriptor and function the host spawns with: nothing about the mounts crosses the wire, yet both peers hold the same list."
- For an equipment-bearing NPC the carried identities do cross the wire, and the client composes with `recompose_attachments_from_items` (`snapshot_apply.rs:216`), not the host's spawn composer. The test (lines 513-579) uses `behavior_enemy_descriptor` with no `equipment` and calls only `materialize_armed_remote_enemy`, so it proves the no-equipment case.
- Fix: begin with "An NPC without equipment:". Equipment-bearing parity is the job of `npc_equipment_tests.rs`.

## Nits

### 🟢
**S12-HD-06 — `attachments.rs:140`, `:158` and `capture.rs:266` — prefix literal duplicated.**
- The literal `"descriptor:"` is hard-coded in three places. `descriptor_class.rs:11` owns `DESCRIPTOR_CLASS_PREFIX` as a private const, and its decoder accepts untagged values (`:46-49`), which is why a literal check is needed.
- Fix: add one `pub(crate) fn is_tagged_descriptor_class(&str) -> bool` in `descriptor_class.rs` and call it from the three sites.

**S12-HD-07 — `lib.rs:1085` and `client.rs:1215` — gate duplicated, with no comment or doc.**
- `client_receive_and_apply` gates (`lib.rs:1085`) and then calls `apply_snapshot_with_presentation`, which gates again (`client.rs:1215`). Production does two O(records) scans per snapshot.
- The second is reachable alone only through `cfg(test)` `apply_snapshot`.
- Neither site says why. The `apply_snapshot` doc at `client.rs:1141-1146` ("Apply one validated snapshot") and the module state machine at `client.rs:16-47` do not mention the whole-snapshot class rejection that returns `ApplyOutcome::default()`.
- Fix: one comment saying "registry-blind validate cannot see classes; reject the whole snapshot before the clock rebase". Name the second call site as the direct-caller backstop, or drop it.

**S12-HD-08 — `capture.rs` — three missing-why / ambiguity points.**
- Line 280: `equipment.has_declared_equipment().then(...)` yields `None` (wire-absent, "compose as legacy") for an undeclared block and `Some(default)` for a declared-empty one. The brief distinguishes these (A101) and the code does not say so.
- Line 108: "(M15 Phase 3 Task 7 / E10 Task 4)" is moved verbatim. "E10 Task 4" now collides with this plan's own Task 4 (equipment descriptors and spawn).
- Lines 50-54: the new cache `remove` sits above the comment "A registered-but-vanished entity: skip. ...", which now follows a statement it does not describe.

**S12-HD-09 — `attachments.rs:151` and `client.rs:1559-1564`, `:1680-1685` — no doc on `maybe_surface_npc_equipment`; clone before the change check.**
- Callers pass `npc_equipment.clone()` for every record every snapshot, before the `!=` change check at `attachments.rs:161`. For an equipment-bearing record that clones a `Vec<String>` per snapshot, bounded by item count.
- Fix: take `&Option<WireNpcEquipment>` and clone only on change. The pre-existing `active_weapon_archetype.clone()` has the same shape.
- Also add a one-line doc: "absent versus empty, recovered presentation replays the cache".

**S12-HD-10 — `client.rs:30-34` — header state machine incomplete.**
- Live text: "Re-run the metadata consumers (reconcile capture, arming, materialize retry)". `maybe_surface_npc_equipment` also runs on a metadata-only resend (`client.rs:1680`), and the state machine omits the whole-snapshot class gate.
- Fix: add both to the header.

**S12-HD-11 — `weapon_mounts.rs:124-125` and `:292-294` — pawn-ignores-`holstered` rule stated nowhere in code.**
- Live text: "A `muzzleSocket` entry names a body socket for an NPC's shot origin and mounts nothing; a pawn ignores it". The pawn path also deliberately ignores `holstered`. `entity_model.md` §2 (line 71) states it, but this compose function reads only `entry.attachments`, with no why.
- Also, `#[path = "npc_equipment_tests.rs"] mod npc_equipment_tests;` hangs the NPC equipment client tests under the pawn-only `weapon_mounts` module, whose header says "the one writer of a pawn's mounted attachments". This looks like a fixture-reuse choice and is worth a one-line note.

## Comment drift
All items above quote live text. I checked and found these fine (no action):
- **Headers.** `attachments.rs`, `capture.rs`, `snapshot_apply.rs`, `remote_materialize.rs` and `weapon_mounts.rs` point to `networking.md`; the file exists, so no dead pointers. No new TODO or FIXME in scope (grep clean).
- **`replication.rs:102-116`.** The doc's `[capture::collect_payloads]` intra-doc link is correct.
- **`attachments.rs:21-23`, `:38-40`, `:47-50`.** Moved verbatim, still true. The comment at `:173` ("New/recovered presentation needs the current identities even when unchanged.") matches the code: `remote.npc_equipment_changed = true` is set whenever an outcome entry already exists.
- **`client.rs:469`.** The `npc_equipment` field doc is fine, though "legacy NPCs" means "NPCs without an equipment block".
- **`lib.rs:1024-1037`.** The `client_receive_and_apply` doc is not stale ("corrupt or invalid packet ... dropped" covers the gate).
- **`networking.md:375`, `:1456`, `:1491` and `entity_model.md:69-71`.** They still say "(decided, not yet built)", and `entity_model.md:69` says an NPC "mounts the entry of every weapon its attacks name ... so there is no wire change". Following S11's resolution, these are the sanctioned marker until the landing step (`plan.md:225` defers durable-context updates until "land the plane"). They are not defects now. They must flip at landing, together with `networking.md` §Version gates (48/30), `entity_model.md:69` and `networking.md:726-727`, whose "no wire change" text is false for equipment-bearing NPCs.
- **Cross-slice, still live (not in my paths).** S11's stale version pins remain: `crates/net/src/handshake.rs:1758-1759` asserts `WIRE_VERSION, 47` and `SNAPSHOT_VERSION, 29` against 48/30. `crates/netcode/src/state_slots/defense_slots_test.rs:212` asserts `WIRE_VERSION, 47`. The latter is not in S11 or S12 scope, so route it to the coordinator.

## Coverage
Baseline +/- is as in the packet; overlay is +0/-0 on every path.

| Path | Ranges read |
|---|---|
| `client/attachments.rs` (A) | 1-291, whole file |
| `replication/capture.rs` (A) | 1-296, whole file |
| `replication.rs` | 1-180 plus the full baseline diff, including the removed 251 lines compared against `capture.rs` |
| `snapshot_apply.rs` | 1-340 plus the full diff; the remainder is the test body (only `&Default::default()` added) |
| `client.rs` | 1-125, 440-485, 586-766, 822-915, 1130-1260, 1470-1730, 1935-2010, 2090-2140, 2255-2340, plus the full diff |
| `lib.rs` | 1020-1260, `snapshot_requires_descriptor_table` at 1357-1363, plus the full diff |
| `remote_materialize.rs` | 1-345, 505-605, plus the full diff |
| `weapon_mounts.rs` | 1-295, whole file |
| `weapon_mounts_tests.rs` | 20-106, 150-230, 360-470, plus the full diff |
| Mechanical test and fixture files (the 24 remaining paths, including `lifecycle.rs`) | full diff only: `npc_equipment: None`, `equipment: None`, `holstered: None`, `rest_exits`, and a `mesh_clip_tables` argument |

**Required context read in full:**
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`.
- The E10 `index.md` (the owner contract), `research.md`, `plan.md` (all 625 lines) and `proof-map.md`.
- The prior `S11-hygiene_drift.md` head, for precedent.
- `networking.md` 337-382, 701-751, 1313-1325, 1452-1500, plus the NPC-equipment and version grep hits.
- `entity_model.md` lines 44, 60-71 and 175, and `resource_management.md` §7 Sockets, by targeted grep and read.

**Producers and consumers read outside scope:**
- `descriptor_class.rs:1-140`.
- `movement_state.rs:24-40`.
- `crates/sim/src/scripting_systems/hit_zones.rs:80-95`.
- `postretro/src/main.rs:4630-4665` and `host_activations/presentation_conditioned_fixture.rs:262-285`, for the new `mesh_clip_tables` argument.

## Reading gaps
- `client.rs` is 8309 lines. I read only the ranges listed, the diff-touched ones. I did not read the remainder, which this diff does not change.
- `snapshot_apply.rs` 340-575 and `remote_materialize.rs` 345-505 and 605-1312 are test bodies whose diff is only literal field additions; I read the diff, not the surrounding tests.
- I did not read the full `entity_model.md` §2, §4 and §7c, `scripting.md` §2/§11/§12 or `resource_management.md` beyond §7 Sockets. They sit outside the netcode client/capture flow, and I read only the mount and equipment passages that bear on the comments. I found no drift against them in my scope.
- The out-of-scope bodies of `npc_equipment_tests.rs`, `npc_equipment_lifecycle_tests.rs` and `npc_mounts.rs` (S13/S14/S27 territory) were not read.

## What's done well
- The `capture.rs` extraction keeps every existing comment and doc intact, and the new cache has a `ReplicableSet` field doc ("rebuild only on a canonical revision change") that states the why.
- `snapshot_has_valid_npc_equipment_classes` carries a precise rationale ("Registry-blind wire validation cannot classify descriptor records. Validate the whole snapshot here, before clocks, identities, slots or movers can change.") and a log-asserting regression test with a negative state sweep.
- The identity caches are cleared in every retirement path (`clear_identity_state`, `remove_mapping`, both `insert_mapping` branches, level unload, demotion).

## Self-check
I re-read each quoted line against the on-disk file at HEAD e9f3cdbd3 before reporting. S12-HD-01 depends on the `store()` socket lists (`weapon_mounts_tests.rs:218-220`) and on the `has_socket` definition; both were checked live. The cross-slice stale pins were re-greped live. I distinguish a defect from the sanctioned landing-deferred doc markers, as S11 did. No tests were executed and no files were modified.
