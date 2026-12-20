# S27 — Verifier

Reviewer: independent verifier lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on scoped paths; `git diff --stat 26a1227f8 --` on the 4 paths is empty).

Named contract: base → holstered → hand → gear socket precedence; no uncarried props; built-in and missing-muzzle behavior; missing socket and model diagnostics; player active-only behavior.

## Verdict

approve_after_fixes. Composition matches the brief's Decisions and A001/A006/A009/A016/A018/A020/A021/A093/A094/A096, and `entity_model.md` line 71:

- `compose_carried_attachments` (`npc_mounts.rs:63-144`) layers base `mesh.attachments`, then each carried, non-wielded, non-built-in weapon's `holstered` map, then the carried wielded weapon's `attachments`, then each worn gear item's `attachments` (gear `holstered` ignored). Later layers win per socket through a `BTreeMap`, so socket order is deterministic.
- An item that is neither carried nor worn never composes.
- A `holstered`-only entry draws nothing in hand.
- `npc_muzzle_mount` (`:319-339`) stays table-based, so a gear-hidden gun still resolves its posed muzzle.
- The legacy `None` path reproduces spawn's implicit rule (`npc_equipment.rs:95-105`): sorted attack weapons, first non-built-in wielded.
- Pawns never take the NPC composer's weapon layers: no behavior means base only, and `netcode/weapon_mounts.rs:124-130` draws only the active weapon's `attachments`.

The disagreements are in the diagnostics. Gear and holstered maps get no identity-naming socket or model warning (contrary to A092 and `entity_model.md` lines 73-75 and 84). An unloaded hand bake warns twice under two keys (contrary to A105's "one warning"). Recompose re-logs a missing-clip warning that is meant to fire once.

## Code findings

### 🟡 Should fix

**S27-CV-01 — `crates/sim/src/scripting/builtins/npc_mounts.rs:341-446` — the NPC install check never covers gear entries or `holstered` maps, so a gear or slung socket the rig lacks has no archetype/item/socket warning.**

- **Layer A (contract):**
  - Brief A092: "A gear mount naming a socket the rig lacks warns once per archetype, gear item and socket, and draws nothing there; the entry's other sockets mount."
  - `entity_model.md:75`: "a socket the rig lacks, or a mount model missing from the preload, once per character, weapon and socket".
  - `entity_model.md:84`: "The socket and model warnings above apply to NPC entries too."
  - The function's own doc (`npc_mounts.rs:341`): "Level-install check of every NPC's mounts against the loaded models". The file header (`:1-2`) promises "the load-time diagnostics for both".
- **Layer B (code):**
  - `check_npc_mount_models` builds `weapons` only from `entry.set.weapons` (`:357-372`) and runs `check_attachment_entry`.
  - That helper iterates `sorted_attachments(mesh, weapon)` (`:406`), which reads only `entry.attachments` (`:29-42`).
  - Gear names (`entry.set.gear`) are never visited, and no `holstered` map is ever checked.
  - The only remaining diagnostic is the generic resolver warning (`crates/sim/src/sim/mesh_bindings.rs:106-119`): `"[Model] holder model '{}' has no socket '{}' for attachment model '{}' — attachment unresolved"`. It is keyed `attachment-socket:{body}:{socket}:{model}`.
  - The scripting-core equipment checks cannot cover this: `crates/scripting-core/src/runtime` contains no socket/`has_socket` check, and runs before the model sweep.
- **Sequence:**
  1. Archetype `grunt` on `models/limitator/model.gltf` (sockets `hand_l`, `hand_r`, `head`, `spine_upper`) has gear `visor` with entry `{ item: visor, attachments: { face: "models/visor/grunt.gltf" } }`. Its set `plasmaKit` wears `visor`.
  2. Level install: `check_weapon_mount_tables` is silent (the entry exists), and `check_npc_mount_models` is silent (gear is never visited).
  3. Spawn composes `("face", visor)`, and the resolver logs the generic line, which names neither `grunt` nor `visor`.
  4. A second archetype on the same body with the same bake hits the same key and logs nothing.
  5. If only a weight-0 set wears `visor`, nothing logs at all until an equip.
  6. The same holds for a `holstered` map socket the rig lacks.
  7. An unloaded holstered or gear model is silent at spawn (`mesh_bindings.rs:91-93`). It warns only on a later recompose (`npc_mounts.rs:265-271`), naming archetype and model but not item or socket.
- **Expected:** one load-time warning per (archetype, item, socket) naming all three, with the resolver key suppressed, as `check_attachment_entry` does for hand maps (`:418-425`).
- **Proof gap:** proof-map A092 cites `an_entry_socket_the_rig_lacks_warns_once_and_the_entry_other_sockets_still_mount` (`crates/netcode/src/weapon_mounts_tests.rs:878`), which is a pawn weapon test. The cited NPC recompose test supplies every socket.
- **Fix:**
  - Extend `check_npc_mount_models` so that, for each listed set weapon, it also checks the `holstered` map. For each listed gear item (union of `entry.set.gear`, all weights), check its `attachments`.
  - Socket missing: a gear-aware variant of `warn_weapon_mount_socket_missing` that names "gear `visor`", plus the same `attachment-socket:` key pre-marking.
  - Model missing: an identity warning, plus pre-marking the recompose key (see CV-02).
  - Update the doc at `:341-344`.
  - Add a focused NPC test for A092 and re-point proof-map A092.

**S27-CV-02 — `npc_mounts.rs:265-271` vs `npc_mounts.rs:426-428` — an unloaded mounted bake warns twice under two keys, on the host and on every client.**

- **Layer A:**
  - Brief Decisions, Replication: "a mount model the client has not loaded is skipped with one warning (E21)". A105 has the same clause.
  - `entity_model.md:73`: "Each warning fires at most once per level load".
- **Layer B:**
  - The install check (`check_attachment_entry`) calls `warn_weapon_mount_model_missing` with key `weapon-mount-model:{character}:{weapon}:{socket}:{model}` (`crates/sim/src/scripting_systems/weapon_mounts.rs:69-83`).
  - `apply_attachments` (`npc_mounts.rs:265-271`) independently marks `format!("npc-mount-model:{owner}:{model}")` and logs `"[NPC mounts] archetype `{owner}` model `{model}` is not loaded; skipping attachment"`.
  - The two keys never collide.
- **Sequence (client):**
  1. The client's `models/ar_4/grunt.gltf` fails to load.
  2. `check_npc_mount_models` runs on connected clients too (`crates/postretro/src/startup/lifecycle_world_cpu.rs:638-644`) and logs "entity `grunt` mounts model `models/ar_4/grunt.gltf` on socket `hand_r` for weapon `squad_rifle`, but the model is not loaded; nothing mounts there".
  3. The first snapshot materializes the grunt. `snapshot_apply.rs:219-237` calls `recompose_attachments_from_items`, which calls `apply_attachments` and logs a second warning for the same model.
- **Sequence (host):** spawn is silent through the resolver (`mesh_bindings.rs:91-93`), but the first swap or equip to that weapon emits the second line.
- **Expected:** exactly one warning.
- **Why the test misses it:** `npc_equipment_mounts_client_missing_models_and_entries_warn_once_and_skip` (`npc_mounts_tests.rs:762-804`) never runs the install check.
- **Side note:** `apply_attachments` also drops and warns for unloaded base `mesh.attachments` under the "[NPC mounts]" tag. Spawn keeps those as Unresolved and is silent, so spawn and recompose compose different lists for the same items (equal on screen, different in diagnostics).
- **Fix:** when `check_attachment_entry` (and the CV-01 extensions) warns an unloaded model, also mark `npc-mount-model:{character}:{model}`, or give `apply_attachments` the install check's identity key. Add a test that runs `check_npc_mount_models` and then `recompose_attachments_from_items`, and asserts one warning.

### 🟢 Nits

**S27-CV-03 — `npc_mounts.rs:296` — every changed recompose re-runs the whole binding resolver, which re-logs the undeduplicated missing-clip warning.**

- **Layer A:**
  - The `recompose_attachments` doc (`:169-170`): "Existing bindings survive on unchanged socket/model pairs".
  - The `MissingClip` doc (`crates/sim/src/scripting_systems/mesh_anim.rs:135-136`): "so the level-load validation can warn once".
- **Layer B:**
  - `apply_attachments` calls `resolve_mesh_entity_bindings_for_entities(registry, tables, store, [id])`.
  - The resolver re-resolves every attachment and every animation state. For each missing clip it calls `log::warn!` with no dedup key (`mesh_bindings.rs:62-76`; `resolve_state_clips` re-reports every missing state, `mesh_anim.rs:115-133`).
- **Sequence:** an NPC whose mesh state names a clip absent from its model logs "[Model] animation state … names clip … absent" again on every hand swap and equip, on the host and on each client recompose. Before this change the resolver ran once per spawn, drop or install.
- **Fix:** bind only the attachments on that path, or dedupe the clip warning with a store key.

## Comment drift

- **🟢 CD-01 — `npc_mounts.rs:44-45`.** The doc reads: "Descriptor-only fallback for old archetypes. Equipment-declaring rigs wait for instance identities; a set is never inferred for presentation."
  - `compose_attachments` has no production caller; only tests in `npc_mounts_tests.rs`, `netcode/remote_materialize.rs:515` and `postretro/level_load/weapon_mount_content_tests.rs` use it.
  - The production descriptor-only builder is `descriptor_mesh_component` (`data_archetype/materialize.rs:295-300`, used by client materialize at `net_descriptor.rs:757` and `:790`). It calls `compose_carried_attachments(.., None)`, which composes legacy attack-weapon mounts for an equipment-declaring rig (sorted attack weapons, first non-built-in in hand).
  - So the stated "wait" policy is not what any production path does. It is harmless in practice because `snapshot_apply.rs:219-237` recomposes in the same apply.
  - Fix: reword to say it is a descriptor-only test/compare helper and that runtime materialize composes the explicit-absence legacy list until instance identities arrive.
- **🟢 CD-02 — `npc_mounts.rs:341-344` and file header `:1-2`.** "every NPC's mounts" and "the load-time diagnostics for both" overstate coverage; see CV-01, and fix with it.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/sim/src/scripting/builtins/npc_mounts.rs` | +258/−14 | +0/−0 | 1-451 (whole file) plus full baseline diff |
| `crates/sim/src/scripting/builtins/npc_mounts_tests.rs` | +320/−10 | +0/−0 | 1-867 (whole file) plus diff |
| `crates/sim/src/scripting/builtins/real_dummy_hit_tests.rs` | +8/−3 | +0/−0 | diff; 90-145 |
| `crates/sim/src/scripting/builtins/wieldable_inventory.rs` | +3/−0 | +0/−0 | diff; 150-219, 390-479 |

**Required context read:**

- In full: `context/lib/index.md` 1-216, `development_guide.md` 1-454, `testing_guide.md` 1-272.
- E10 brief `index.md` 1-425, `research.md` 1-265, `plan.md` 1-625, `proof-map.md` 1-168.
- `entity_model.md` 55-94 (Weapon vocabulary, Weapon mounts, Equipment sets), 175 (§4 Equipment selection), 420-431 (§7c Equipment and switching).
- `resource_management.md` 496-541 (§7, incl. Sockets).
- `networking.md` 370-377 (NPC carried equipment gate) and 701-731 (Weapon placement is content).
- `scripting.md` lines 91, 668, 684, 754 via targeted read.

**Producers and consumers read outside scope:**

- `crates/entities/src/data_descriptors/types/mounts.rs` 1-246
- `crates/sim/src/scripting_systems/weapon_mounts.rs` 1-175
- `crates/sim/src/sim/mesh_bindings.rs` 1-126
- `crates/sim/src/scripting_systems/mesh_anim.rs` 115-143
- `crates/sim/src/scripting/builtins/data_archetype/materialize.rs` 1-160, 280-369
- `crates/sim/src/scripting/builtins/npc_equipment.rs` 13-163
- `crates/entities/src/registry/npc_equipment.rs` 1-225
- `crates/entities/src/registry/npc_equipment/switching.rs` 1-194, plus its uncommitted comment-only overlay
- `crates/sim/src/scripting/builtins/net_descriptor.rs` 726-818
- `crates/netcode/src/snapshot_apply.rs` 150-259
- `crates/netcode/src/remote_materialize.rs` 160-269, 500-569
- `crates/netcode/src/weapon_mounts.rs` 60-162
- `crates/netcode/src/weapon_mounts_tests.rs` 870-990
- `crates/sim/src/sim/touch.rs` 350-384
- `crates/postretro/src/frame_loop/mod.rs` 1150-1189
- `crates/postretro/src/startup/staged_manifest_lifecycle.rs` 140-179, plus its comment-only overlay
- `crates/postretro/src/startup/lifecycle_world_cpu.rs` 615-654
- `crates/postretro/src/level_load/weapon_mount_content_tests.rs` 365-474
- `crates/sim/src/scripting/primitives/mesh_types.rs` 1-80 (SDK doc agrees with runtime composition)
- `crates/sim/src/scripting/builtins/data_archetype.rs` 567-602

## Reading gaps

- `real_dummy_hit_tests.rs` outside 90-145, and `wieldable_inventory.rs` outside 150-219 and 390-479. Every changed line in both was read; the rest is unchanged context for mechanical call-site and literal migrations.
- `scripting.md` §2/§11/§12 and its hot-reload section were not read end to end. The mount-composition contract does not cross them beyond what the brief restates, and only targeted lines were read.
- `entity_model.md` §4 and §7c were read only at the equipment lines (175, 420-431).
- The renderer's handling of Unresolved attachments ("draws nothing") was not traced; I assumed it from resolver semantics.

## What's done well

- One composer serves spawn, held drop, host recompose and client metadata, with the precedence the owner ruled. Gear correctly ignores its `holstered` map.
- The wielded name is guarded by carried membership.
- Muzzle resolution stays independent of the drawn list, exactly as the Decision requires.
- Explicit absence (`None`) is kept distinct from empty items, and a test proves it against a stale equipment-declaring client descriptor.
- Change-only drain with a reused buffer, and a no-op recompose that returns `false`, keep the hot path off per-frame binding.
- The missing-entry warning shares one key across load, spawn, equip and client (`weapon-mount-entry:`), so the "warns once at load, not again" rule of A097 holds.

## Self-check

Every finding quotes both disagreeing layers with exact file:line and gives a concrete sequence. No finding changes a Decision or Acceptance row; all are fixes to code, diagnostics or comments. Already-resolved findings S01–S04 were checked and none is re-reported. The packet's report path was not written because the harness forbids file creation, so this complete report is returned instead. No Cargo, build or test was run, and no runtime evidence is claimed. Memory was not consulted; nothing in it bears on this review.
