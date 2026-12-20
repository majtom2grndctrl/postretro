# S27 — Tracer

Reviewer: independent tracer lens (opus); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. I traced the whole flow and found no ordering, lifecycle or producer/consumer bug that changes what is drawn. The flow runs: canonical item writers, then the mount-change queue, then `drain_equipment_changes` (after every fixed tick, and at the staged commit), then `recompose_attachments`, `compose_carried_attachments`, `apply_attachments`, and finally the binding resolver. It also covers client `recompose_attachments_from_items`, spawn and held-drop construction, and `check_npc_mount_models`.

What holds:
- Precedence is base → holstered → wielded → gear, deterministic by socket, and the same on host and client whatever the list order. Uncarried items never mount. Built-in weapons never holster or draw.
- The muzzle stays table-based. Change-only rebinding preserves animation state and origin offset.
- Despawn and level unload clear the queue. A held NPC (no mesh) drops its pending change, and the drop's fresh mesh composes from current items.

Two 🟡 issues sit on the diagnostic and logging side of the new rebind path (S27-CT-01, S27-CT-02). No finding touches an owner Decision or Acceptance row.

## Code findings

### 🟡 Should fix

**S27-CT-01** — `crates/sim/src/scripting/builtins/npc_mounts.rs:298`
Live text: `crate::sim::resolve_mesh_entity_bindings_for_entities(registry, tables, store, [id]);`

What happens: `apply_attachments` sends every changed NPC through the full mesh resolver, `crates/sim/src/sim/mesh_bindings.rs:44-125`. That resolver re-resolves every animation state's clip index and logs, with no once-only guard:
- `"[Model] animation state '{}' on model '{}' names clip '{}' absent from the model"` (`mesh_bindings.rs:68-74`)
- `"[Model] mesh entity references uncached model ..."` (`mesh_bindings.rs:78-82`)

Before this change, the resolver ran once per spawn, drop or materialize. It now also runs on every hand swap (`finish_npc_equipment_lower`, `switching.rs`), every equip (`replace_npc_equipment_items`) and every client equipment update.

Sequence: an archetype whose mesh declares one state with a clip missing from its model. That warning logs once at spawn, as designed. The NPC carries rifle and plasma rifle, and a wield step re-fires every 2 s, which is the A108 capacity workload.
1. Each swap marks a mount change.
2. The post-tick drain calls `recompose_attachments`. The hand model differs, so `apply_attachments` rebinds and the resolver re-logs the missing-clip warning.
3. The connected client repeats this in `snapshot_apply.rs:230` on each received hand change.

Expected: the warning once, as at spawn (development guide §6.1, no log spam in recurring paths). Actual: one warning per swap per NPC on host and client. 128 switching NPCs give about 64 warnings per second. The doc comment at `npc_mounts.rs:171-172` ("Existing bindings survive on unchanged socket/model pairs") suggests a narrow rebind, but the code re-resolves the whole mesh.

Proposed fix: give `apply_attachments` an attachment-only binding pass. Factor lines 90-122 of the resolver into a helper and call only that, leaving clip indices alone. Alternatively, key the resolver's clip and model warnings through `mark_attachment_resolution_warning`.

**S27-CT-02** — `crates/sim/src/scripting/builtins/npc_mounts.rs:267-273` together with `:359-374` and `:408-429`
Live text:
- `if store.mark_attachment_resolution_warning(format!("npc-mount-model:{owner}:{model}")) { log::warn!("[NPC mounts] archetype `{owner}` model `{model}` is not loaded; skipping attachment"); }`
- and, for the load check, `for (socket, bake) in sorted_attachments(mesh, weapon)`

What happens: two producers report "mount model not loaded", under different keys and over different inputs.
- The load check (`check_npc_mount_models` → `check_attachment_entry`) covers only each set weapon's `attachments` map, via `sorted_attachments`. It warns under `weapon-mount-model:{character}:{weapon}:{socket}:{model}`.
- The runtime filter in `apply_attachments` covers everything the composer now consumes (holstered maps and gear) under `npc-mount-model:{owner}:{model}`.
- Spawn and held-drop construction (`materialize.rs:340-341`, `touch.rs:365-371`) do not filter. The resolver marks an unloaded model Unresolved silently (`mesh_bindings.rs:91-93`).

(a) Duplicate warning. A no-equipment NPC whose hand bake fails to load:
1. The install check logs `weapon-mount-model`.
2. Spawn runs `equip_at_spawn`. `install_npc_equipment` defaults to declared (`registry/npc_equipment.rs:140`), then `set_npc_equipment_declared(id, false)` (`sim/.../npc_equipment.rs:118`) flips it and marks a mount change (`registry/npc_equipment.rs:166`).
3. The first tick's drain recomposes, and `apply_attachments` logs `npc-mount-model` for the same bake.

The same double happens on any connected client: `check_npc_mount_models` runs there too (`lifecycle_world_cpu.rs:638-644`), then materialize recomposes (`snapshot_apply.rs:219-237`). That contradicts A105 ("skipped with one warning") and entity_model §2 ("each warning fires at most once per level load"). The A105 proof test, `npc_equipment_mounts_client_missing_models_and_entries_warn_once_and_skip` (`npc_mounts_tests.rs:763`), never runs the install check, so it cannot see the duplicate.

(b) Missing warning. A set carries a rifle whose `holstered` model (for example `spine_upper` → back bake), or a worn gear model, fails to load:
1. The install check is silent: it covers only `attachments`, and it skips gear.
2. Spawn composes the pair, and the resolver marks it Unresolved silently.
3. Nothing warns until some later equip or swap happens to recompose that NPC.

Expected: entity_model §2 says a mount model missing from the preload warns once per character, item and socket at load. Actual: no warning at load or spawn, and the warning appears only after a runtime change.

Proposed fix: have `check_npc_mount_models` cover set weapons' `holstered` maps and gear `attachments` for equipment archetypes, using the same socket and model keys. Then have `apply_attachments` skip unloaded models without warning when the install check owns the warning, or reuse that key. Either way, one fact produces exactly one warning.

### 🟢 Nits

**S27-CT-03** — `crates/sim/src/scripting/builtins/wieldable_inventory.rs:191`
Live text: `&super::npc_equipment::resolved_weapon_names(descriptors),`
This builds a `BTreeSet` over the whole descriptor table once per loadout slot, inside the slot loop. The result is never read: these are weapon descriptors with no `behavior`, so `equip_at_spawn` returns at `sim/src/scripting/builtins/npc_equipment.rs:38`. Fix: build it once before the loop, or pass an empty set.

## Comment drift
- 🟢 `npc_mounts.rs:44-45`: "Descriptor-only fallback for old archetypes. Equipment-declaring rigs wait for instance identities; a set is never inferred for presentation." No production code calls `compose_attachments`; only netcode and postretro tests do. The real descriptor-only path is `descriptor_mesh_component`, at `materialize.rs:295-299` and `net_descriptor.rs:757,790`. It calls `compose_carried_attachments(.., None)`, which infers legacy attack-weapon mounts for an equipment-declaring rig. The `snapshot_apply.rs:219-237` recompose in the same apply then corrects it, so nothing visible goes wrong. Still, the comment describes a behavior the live client path does not have. Mark the function as a test/oracle helper, or reword it.
- 🟢 `npc_mounts.rs:171-172`: "Existing bindings survive on unchanged socket/model pairs". They are cloned and then fully re-resolved, clip indices included (see S27-CT-01).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/sim/src/scripting/builtins/npc_mounts.rs | +258/−14 | +4/−2 live, comment only, 146-149 (not committed; contradicts the packet's "no overlay") | 1-452 (whole file; lines after 146 re-read live after the overlay appeared) plus the full baseline diff |
| crates/sim/src/scripting/builtins/npc_mounts_tests.rs | +320/−10 | 0 | 1-866 (whole file) plus the full baseline diff |
| crates/sim/src/scripting/builtins/real_dummy_hit_tests.rs | +8/−3 | 0 | 1-139 (hunk at 119-129) plus diff |
| crates/sim/src/scripting/builtins/wieldable_inventory.rs | +3/−0 | 0 | 140-219 (hunk at 191) plus diff hunks 406-410 and 471-475 |

Required context read completely:
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`.
- E10 `index.md`, `research.md`, `plan.md` (1-626), `proof-map.md`.
- `entity_model.md` §2 (21-117), §4 (159-184), §7c (321-433).
- `resource_management.md` §7 (496-538).
- `networking.md` §Weapon placement is content (701-750) and §Snapshot apply ordering and metadata gates (337-380).
- `scripting.md` §2 Luau/staged hot-reload note (125-133), §11 equipment and defense facts (745-755), §12 group-step table (815-825).

Producers and consumers read outside scope:
- `entities/src/registry/npc_equipment.rs` 1-347 and `npc_equipment/switching.rs` 1-322 (live overlay seen).
- `sim/src/scripting/builtins/npc_equipment.rs` 1-162 (live overlay seen).
- `data_archetype/materialize.rs` 1-415.
- `sim/src/sim/mesh_bindings.rs` 1-126.
- `sim/src/scripting_systems/weapon_mounts.rs` 1-174.
- `sim/src/scripting_systems/mesh_anim.rs` 115-143.
- `sim/src/sim/touch.rs` 335-394 and the `remove_component::<MeshComponent>` sites.
- `net_descriptor.rs` 700-818.
- `netcode/src/snapshot_apply.rs` 50-260.
- `netcode/src/remote_materialize.rs` 204-260, 505-579 and the materialize tests to 937.
- `postretro/src/frame_loop/mod.rs` 900-1059 and 1080-1284.
- `startup/staged_manifest_lifecycle.rs` 100-199 plus the overlay diff.
- `startup/lifecycle_world_cpu.rs` 600-759.
- `level_load/weapon_mount_content_tests.rs` 365-464.
- `scripting-core/src/refresh_plan/equipment.rs` 1-292 (live overlay).
- `entities/.../types/mounts.rs` 33-76.
- `ai/src/weapon_controller/switching.rs` 70-88.
- `entities/.../brain/clip_clock.rs` 184-195.
- `entities/src/registry.rs` 1467-1470 and 1896-1899.
- Overlay diffs for `npc_lifecycle.rs`, `spawner.rs` and `lifecycle_spawners.rs`.

## Reading gaps
- `real_dummy_hit_tests.rs` 140-422 and `wieldable_inventory.rs` 1-139, 220-405, 411-470, 476-1551. All are unchanged by the baseline and outside the traced flow.
- The `postretro/src/main.rs` resolver tests were sampled only (12505-12554).
- AI switch internals beyond `swap_hand` (S15 exit) and netcode client cache/recovery (S12 exit) were not traced.

## Open questions / untraceable
- Proof-map A092 cites `npc_equipment_mounts_recompose_binds_changes_preserves_body_and_skips_repeated_work` with "carried gear uses same resolver". That test clears worn gear (`npc_mounts_tests.rs:672`) and has no missing socket, so the gear part rests on inspection, not on what the test asserts.
- Every no-equipment NPC spawn marks a mount change through the presence flip (`sim/.../npc_equipment.rs:118`). It is harmless apart from S27-CT-02(a) and one recompose per NPC on the first tick. The out-of-scope comment at `frame_loop/mod.rs:1248-1249` ("a spawn composes its own mounts") is accurate in effect.

## What's done well
- Hosts and clients share one composer with a deterministic `BTreeMap` socket order and fixed category precedence, so authored host order and byte-sorted wire order give identical results.
- The queue takes the list and restores it (`switching.rs` take/restore with an append), so changes marked during a drain are never lost and the allocation is reused. Despawn and level clear remove entries.
- Change-only `apply_attachments` clones the live mesh, so animation state, `switches` and origin offset survive, which is the property `note_replaced_mesh` relies on.
- The drain runs after every fixed tick and again at the staged commit, so neither multi-tick frames nor tick-less reload frames present a stale hand.
- The muzzle stays read from the table, independent of gear hiding a model.

## Self-check
Every quoted line was re-checked against the live working tree after I noticed the concurrent comment overlay in `npc_mounts.rs`; line numbers after 145 reflect that overlay. Each finding gives a concrete sequence and its expected and actual result. I ran no Cargo, build or test, so this report claims no runtime evidence. I wrote no files; the harness forbids it.
