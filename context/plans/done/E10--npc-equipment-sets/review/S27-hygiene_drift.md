# S27 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. The scoped diffs read as sound: composition precedence (base, then holstered, then wielded, then gear) matches the brief, and the legacy `None` fallback matches its comment. No comment is wrong in a way that misleads an agent right now.

The findings are one test-only API with a misleading "fallback" doc, one wasted per-slot allocation, one untested new branch plus an overclaiming doc, a duplicated diagnostic, a gear/holstered diagnostic gap against A092, one stale adjacent doc, and a weak drain assertion. All are fixable without touching a Decision or Acceptance row.

**Uncommitted overlay on my paths (concurrent fix agent):**
- `npc_mounts.rs` has +4/−2 at lines 146-149. It rewrote the `drain_equipment_changes` doc. The old text, "The returned empty allocation is reused by later changes", was ambiguous, because the function returns `()`.
- I verified the new text against the call sites. `frame_loop/mod.rs:1167` sits inside the per-tick block. `staged_manifest_lifecycle.rs:165` sits under `runtime_spawn_authority()`, so it is host-only. The new doc is accurate and is not re-reported.
- `npc_equipment.rs` has +5 for a new `equip_at_spawn` doc, outside my scope.
- The other three scoped files have no overlay.
- Line numbers below are for the live working tree, so the `npc_mounts.rs` lines after 150 are +2 against the baseline.

## Code findings

### 🟡 Should fix

**S27-HD-01 — `npc_mounts.rs:44-56` — `compose_attachments` doc describes a role it does not play.**
- Live text: "Descriptor-only fallback for old archetypes. Equipment-declaring rigs wait for instance identities; a set is never inferred for presentation."
- The only callers are tests:
  - `weapon_mount_content_tests.rs:373,448`
  - `remote_materialize.rs:515` (inside `mod tests`)
  - `npc_mounts_tests.rs`
- The real production descriptor-only path is `descriptor_mesh_component`, which delegates to `descriptor_mesh_component_with_equipment(.., None)` (`data_archetype/materialize.rs:299`). That calls `compose_carried_attachments(.., None)` (`materialize.rs:341`).
- That path yields legacy attack-weapon mounts even for an equipment-declaring descriptor. `compose_attachments` yields base-only for the same descriptor, because line 54 passes `Some(&empty)`.
- The test at `npc_mounts_tests.rs:843-866` pins the divergence: `assert_ne!(compose(..), expected_legacy)`.
- An agent reading the doc could call `compose_attachments` for materialization and get different mounts than production.
- Fix: reword it as a test and content-check helper, or delete it and have the tests call `compose_carried_attachments`. State which `None` semantics production uses.

**S27-HD-02 — `wieldable_inventory.rs:191` — set rebuilt per slot, and the argument is dead for this caller.**
- Live text: `&super::npc_equipment::resolved_weapon_names(descriptors),` inside the `for (slot, canonical_name) in slots` loop (158-210).
- Each call allocates a `BTreeSet<String>` of every weapon descriptor name, up to `WIELDABLE_SLOT_CAPACITY` (10) times per pawn compose.
- The consumer `equip_at_spawn` returns at `npc_equipment.rs:38` (`let Some(graph) = descriptor.behavior.as_ref() else { return; }`). Loadout weapons carry no behavior, so the set is never read.
- The same pattern runs once per placement in the map sweep (`data_archetype.rs:694`, a placement `for` loop at 649; also 799). `net_descriptor.rs:91,380` has it as well. Those are outside my scope and cost O(placements × descriptors) allocations per level load. Route them to the owning slices.
- Fix: build the set once per compose or sweep and pass a reference, or make `known_weapons` optional so a weapon spawn passes none.

**S27-HD-03 — `npc_mounts.rs:343-374` — new `equipment` branch untested; doc overclaims.**
- Live text: "Level-install check of every NPC's mounts against the loaded models…".
- The new branch (359-374) collects the union of set weapons that resolve to weapon descriptors, and falls back to `attack_weapons`.
- Every `check_npc_mount_models` call in `npc_mounts_tests.rs` (249-549) uses `npc(..)`, which has no `equipment`.
- `npc_equipment_mounts_preload_and_missing_entry_checks_include_all_sets_and_known_gear` (807-840) calls only `check_weapon_mount_tables` and `weapon_presentation_models`.
- proof-map rows A080/A097 list that test for "post-sweep" coverage, so the new branch is unproven.
- The function checks only a weapon's `attachments` and `muzzleSocket`. It checks neither `holstered` maps nor gear entries, so "every NPC's mounts" overclaims.
- Fix: add one test with an equipment-bearing descriptor, for example a set weapon whose body lacks its `muzzleSocket` or hand socket. Narrow the doc to "each carried weapon's hand attachments and muzzle".

**S27-HD-04 — `npc_mounts.rs:397-446` — NPC gear and holstered sockets get no diagnostic that names the archetype or item; no scoped test asserts one.**
- Brief acceptance (index.md, "Reload and load rules" row): "A gear mount naming a socket the rig lacks warns once per archetype, gear item and socket, and draws nothing there; the entry's other sockets mount."
- `check_attachment_entry` iterates only `sorted_attachments`, which is the weapon's hand map. Gear entries and `holstered` maps are never socket-checked there.
- The only warning on that path is the generic `[Model] holder model '…' has no socket '…' for attachment model '…'` (`mesh_bindings.rs:109-120`). It is keyed by holder model, socket and bake model, and names neither the archetype nor the gear item.
- The proof-map A092 row cites `npc_equipment_mounts_recompose_binds_changes_…` (655-760). Its `store_with` gives BODY every socket, so it asserts no missing-socket warning.
- The other cited test is the pawn test `an_entry_socket_the_rig_lacks_warns_once_and_the_entry_other_sockets_still_mount` (netcode `weapon_mounts_tests.rs`).
- This is a gap against an Acceptance row, so the coordinator decides whether the generic warning satisfies it (`owner decision` if the row is read loosely). If it does not, the fix is a gear/holstered socket and model check naming the archetype and item, with a test.

**S27-HD-05 — `npc_mounts.rs:267-273` — one cause logs two warnings under two tags.**
- Live text: `log::warn!("[NPC mounts] archetype `{owner}` model `{model}` is not loaded; skipping attachment");`, keyed `npc-mount-model:{owner}:{model}`.
- For an unloaded hand bake, `check_attachment_entry` (426-428) already warns through `warn_weapon_mount_model_missing`: `[Weapon mounts] … the model is not loaded; nothing mounts there`.
- `check_npc_mount_models` runs on host and client (`lifecycle_world_cpu.rs:632-642`). The first recompose or drain then adds the `[NPC mounts]` warning, which has a different key.
- The brief says "a mount model the client has not loaded is skipped with one warning" (index.md, Replication). `npc_equipment_mounts_client_missing_models_and_entries_warn_once_and_skip` (763-804) never calls `check_npc_mount_models`, so it cannot see the duplicate.
- `[NPC mounts]` is also a new tag. Neighbouring diagnostics use `[Weapon mounts]` (`weapon_mounts.rs`) and `[Model]` (this file, lines 385+). Development guide §6.1 asks for a consistent subsystem tag.
- Fix: route the message through a shared helper in `weapon_mounts.rs` with the existing tag, and key it so a hand bake already warned at install stays silent.

**S27-HD-06 — `crates/entities/src/data_descriptors/types/entity.rs:69-77` (adjacent, outside scope; this diff edited the file at 430-488 and left this) — stale `MeshDescriptor.mounts` doc.**
- Live text: "…one entry per weapon: the props fitted to this model's rig (`{ item, attachments }`), or the body socket a built-in weapon's shots leave from (`{ item, muzzleSocket }`). A player mounts its active weapon's entry; an NPC mounts the entry of every weapon its attacks name."
- It is wrong for an archetype with `equipment`:
  - the entry key `holstered` is omitted;
  - gear items are omitted ("one entry per weapon");
  - an NPC with sets mounts the wielded weapon's `attachments`, holstered weapons' `holstered` maps and worn gear.
- Fix: say "per carried item (weapon or gear)", add `holstered`, and say NPCs mount by carried state.
- `entity_model.md:69,71,82` (still "decided, not yet built") is already reported by S12, so I did not repeat it.

**S27-HD-07 — `npc_mounts_tests.rs:738-744` — weak drain assertion; test name over-claims.**
- At 727-737 the test registers `DescriptorProvenance`, then calls `drain_equipment_changes`, then asserts `registry.take_npc_equipment_mount_changes().is_empty()`.
- Before that point `id` is already in the mount-change list (marked at 697). The drain empties the list whether it processed `id` or dropped it, for example when the descriptor lookup fails. The assertion cannot tell the two apart.
- Only the second drain (745-758) proves processing. The name `…_skips_repeated_work` therefore applies to `recompose_attachments` (720-726), not to the drain.
- The name also says `preserves_body`, but only `origin_offset` is asserted (707, 759).
- Fix: assert that the first drain observably consumed `id`, or drop the claim and rename.

### 🟢 Nits

**S27-HD-08 — missing "why" comments in `npc_mounts.rs`.**
- Line 68, `let legacy;`: deferred initialisation so `Some(&legacy)` outlives the `else if` branch is unexplained.
- Lines 221-255, `warn_missing_entries`: no doc. It re-warns at recompose; it shares the `weapon-mount-entry:` key with the install check (`weapon_mounts.rs:14,23`), so only an item the sweep never saw warns, and the gear and weapon namespaces never collide.
- Lines 267-273: the retain also filters base `mesh.attachments`. At spawn an unloaded base model stays `Unresolved` silently (`mesh_bindings.rs:90-93`), but the first recompose drops it and warns. That asymmetry is uncommented.
- Line 297: `let _ = registry.set_component(id, updated);` carries no "stale id only" note, unlike the sibling code at `materialize.rs:88`.
- Line 107 of the tests: `muzzle_entry("pistol", "cannon_tip")` was added without saying it exists to make `pistol` built-in under the one-wieldable rule.

**S27-HD-09 — header and structure.**
- Lines 1-3 still describe composition, muzzle and load diagnostics. They do not mention the registry-writing change drain, recompose and rebind (lines 146-300). The `See:` line also does not point at the "Equipment sets" paragraph of `entity_model.md` §2.
- The file is 452 lines, in the development guide §2.1 yellow band (400-500). This diff added about 260 lines of a second responsibility (a sim-level rebind path beside pure composition and diagnostics), so consider a split at the next addition.
- The test header, lines 1-3 of `npc_mounts_tests.rs`, likewise omits the recompose and drain tests.

**S27-HD-10 — doc precision and duplication in `npc_mounts.rs`.**
- Lines 27-28, `sorted_attachments`: "Empty for a `muzzleSocket` entry or a weapon with no entry." It is also empty for a holstered-only entry, and it returns only the hand map, never `holstered`.
- `recompose_attachments` (173-195) and `recompose_attachments_from_items` (199-219) duplicate about 15 lines, differing only in where `items` come from.
- The "set weapons that resolve to a weapon descriptor" computation appears at `npc_mounts.rs:359-374` and `weapon_mounts.rs:130-135`, and again in `resolved_weapon_names`. One helper would do.
- Line 267 is `desired.retain(|(_,model)| {` with a one-line `if … { return true; }` and a 97-character `log::warn!`. rustfmt tolerates it (`--check` clean), but it reads as unformatted.

**S27-HD-11 — fixture and test readability in `npc_mounts_tests.rs`.**
- Lines 46-47: the `npc()` doc says "attacks name `rifle` and `pistol`". With no `equipment` and two non-built-in weapons, that descriptor fails `validate_across_components` (`entity.rs:455-470`).
- Tests at 211-304 and 843-866 rely on it without saying it is not load-validated.
- Lines 814 and 816 are very long one-line statements with `rifle.weapon=Some(…)`. rustfmt skipped them, so the "unformatted" look is silent.
- Line 113 has a stray trailing comma inside the array literal (`("hand_r", BAKE),])`).
- Assertions such as `assert_eq!(mesh.origin_offset, before)` (707, 759) compare floats exactly. They are preserved values, not computed ones, so this is acceptable.

## Comment drift
- 🟡 S27-HD-01 and S27-HD-06 above.
- 🟢 S27-HD-08, S27-HD-09 and S27-HD-10 above.
- `compose_carried_attachments` doc (58-62, "Explicit absent instance metadata (`None`) means legacy attack-weapon mounts…") matches the code at 69-88 when `descriptor.behavior.is_some()`.
- The `drain_equipment_changes` overlay doc (146-149) is accurate.
- `npc_muzzle_mount` doc (312-320) is still correct: a holstered-only or gear entry gives `None`, which falls under "no usable mount".
- Already reported elsewhere and not repeated:
  - the `remote_materialize.rs:509-511` comment (S12-HD-05);
  - the changelog gap (S06, S07, S15, S17);
  - `entity_model.md` "decided, not yet built" (S12).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/sim/src/scripting/builtins/npc_mounts.rs` | +258/−14 | +4/−2 (uncommitted, drain doc) | 1-452 in full, live; baseline diff in full |
| `crates/sim/src/scripting/builtins/npc_mounts_tests.rs` | +320/−10 | +0/−0 | 1-866 in full (1-450, 450-570, 560-775, 800-866) plus baseline diff in full |
| `crates/sim/src/scripting/builtins/real_dummy_hit_tests.rs` | +8/−3 | +0/−0 | 1-150 and the diff |
| `crates/sim/src/scripting/builtins/wieldable_inventory.rs` | +3/−0 | +0/−0 | diff in full; 120-250 live |

- **Required context read in full:**
  - `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`
  - E10 `index.md`, `research.md`, `plan.md`, `proof-map.md`
- **Routed contracts read:**
  - `entity_model.md` §2 (Components, Weapon vocabulary, Weapon mounts, Equipment sets, Carried mounts), §4 (Equipment selection), and the §7c "Equipment and switching" paragraph
  - `resource_management.md` §7 (Sockets, One bake per weapon)
- **Producers and consumers read outside scope:**
  - `entities/src/data_descriptors/types/mounts.rs:1-130`
  - `sim/src/scripting_systems/weapon_mounts.rs:1-175`
  - `entities/src/registry/npc_equipment/switching.rs:150-220`
  - `data_archetype/materialize.rs:20-100` and `290-369`
  - `scripting/builtins/npc_equipment.rs:1-140`
  - `netcode/src/snapshot_apply.rs:180-250`
  - `frame_loop/mod.rs:1145-1195`
  - `startup/staged_manifest_lifecycle.rs:150-180`
  - `startup/lifecycle_world_cpu.rs:620-650`
  - `sim/src/sim/mesh_bindings.rs:1-140`
  - `net_descriptor.rs:735-800`
  - `data_archetype.rs:625-700` and `785-802`
  - `spawner.rs:100-130`
  - `remote_materialize.rs:505-600`
  - `weapon_mount_content_tests.rs:365-460`
  - `entities/.../entity.rs:55-95` and the `validate_across_components` diff
  - `docs/changelog.md` header
  - the existing review reports, to avoid duplicates

## Reading gaps
- `scripting.md` §2/§11/§12 and hot reload were not read.
- `networking.md` was not read; the snapshot and version-gate sections are consumed only through the wire-less composer, which my scoped code does not touch.
- `entity_model.md` §7c was read only as the single Equipment-and-switching paragraph (line 426), not the full section.
- `resource_management.md` was read only for the §7 Sockets material (lines 505-538).
- `wieldable_inventory.rs` outside 120-250 and the diff (1551 lines in total), and `real_dummy_hit_tests.rs` 150-422, were not read. Their diffs are 3 and 8 lines.
- `npc_equipment_checks`, the AI crate and the netcode lifecycle tests were not read, because they are other slices; I only traced the symbols named above.

## What's done well
- The deferred-init `legacy` trick and the single composer `compose_carried_attachments` serve spawn, drop, host recompose and client recompose without a second precedence implementation.
- The `None` versus `Some(&empty)` distinction is pinned by `npc_equipment_explicit_absence_uses_legacy_mounts_despite_local_declared_equipment`, including the `assert_ne!` that keeps the two semantics apart.
- `apply_attachments` is change-only: it returns early when the desired list equals the current one, and it reuses existing bindings for unchanged pairs. The drain keeps the registry's allocation. There is no per-frame work.
- The new tests derive expected lists from explicit socket/model tables and assert observable outcomes (composition, binding kind, warning counts), not internals.

## Self-check
- I read every scoped path and every changed line of the baseline diffs, and re-read the live working tree after noticing the concurrent overlay on `npc_mounts.rs`.
- I re-derived the line numbers for the post-overlay file.
- I quoted the live text for each finding, and checked the claims against the callers listed under Coverage.
- I walked the six new composition tests by hand against `compose_carried_attachments` and confirmed their expected values.
- S27-HD-04 is the least certain finding, because whether the generic resolver warning satisfies the A092 wording is a judgment call; I flagged it as a gap, not a defect.
- No tests, builds or Cargo commands were executed. No source, doc or status file was edited.
