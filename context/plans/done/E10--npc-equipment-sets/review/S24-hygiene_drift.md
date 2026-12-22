# S24 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD efc8661f7; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

My harness is read-only (no redirects or file creation), so I wrote nothing. The coordinator should save this report verbatim to `context/plans/in-progress/E10--npc-equipment-sets/review/S24-hygiene_drift.md`. I ran no Cargo and no tests; nothing below is runtime evidence.

## Overlay on scoped paths (the packet says none)

`git status` shows uncommitted edits by another agent on three scoped files:
- `crates/sim/src/scripting/primitives/action_types.rs`: the ActionVerb doc is rewritten.
- `crates/sim/src/scripting/primitives/mesh_types.rs`: the MountDescriptor doc is rewritten.
- `crates/sim/src/spawner.rs`: docs on `weapon_names` and `replace_level_data`, a `descriptor_materializes_ai_enemy` arm in `refresh_npc_descriptors`, and a new regression test.

I reviewed the live tree. The `spawner.rs` overlay is accurate: its "Install admits only AI enemies to this cache" comment matches the install-time admission, and the new test carries a proper Regression comment. It also closes S15-HD-01. The two doc overlays are findings HD-01 and HD-02 below.

## Verdict

**approve_after_fixes.** All 53 scoped baseline diffs were read against live source. About 40 files are mechanical migrations (`equipment: None`, `rest_exits: Default::default()`, `holstered: None`, `replace_level_data(.., &[])`). All are consistent with the brief.

I found no logic defect in the production hunks. The shared request-policy extraction in `local.rs` and `sim/mod.rs` is behavior-equivalent to the old inline predicates. Origin and target bookkeeping, and the deploy clamp, are identical. Every drift item is comment or documentation, plus one overlay artifact hazard (HD-01).

Already reported elsewhere, not repeated: the missing `docs/changelog.md` Unreleased entry (S15-HD-06).

## Code findings

### 🔴 Must fix
**S24-HD-01 — overlay doc edits are not regenerated into the committed SDK types and typedef fixtures.**
- Files: `crates/sim/src/scripting/primitives/action_types.rs:7`, `mesh_types.rs:43`.
- The registry's `.doc(..)` strings are emitted into `sdk/types/postretro.d.ts` and `sdk/types/postretro.d.luau`, and into `crates/sim/src/scripting/typedef/tests/fixtures/expected.d.ts` and `expected.d.luau`.
- Live source `action_types.rs:7` now begins "An attack handle or a carried weapon to wield. `attack` is an attack handle; the behavior has every attack …".
- Live source `mesh_types.rs:43` now begins "One rig-specific weapon or gear mount. `item` is the weapon or gear the entry mounts. …".
- The committed copies still read, for ActionVerb (`expected.d.ts:862`, `sdk/types/postretro.d.ts:862`): "An attack handle or a carried weapon to wield. Wield belongs only to an activity's own action and never implies a turn. Optional at names a clip event; …".
- For MountDescriptor (`sdk/types/postretro.d.ts:77`): "One rig-specific weapon or gear mount. Each supplied attachments/holstered map is nonempty …".
- Sequence: build the live tree. By reading, `committed_sdk_types_match_current_registry` (`typedef/tests/committed.rs:7`) and `typescript_snapshot_matches_full_registry` / `luau_snapshot_matches_full_registry` (`typedef/tests/snapshots.rs:15-35`) compare generator output to those files. They should fail.
- Fix: regenerate with `cargo run -p postretro-sim --bin gen-script-types` and refresh the two fixtures in the same change, or revert the doc edits.

### 🟡 Should fix
**S24-HD-02 — `action_types.rs:7` (overlay): the generalized `at` sentence is wrong for `wield`.**
- Live text: "`at` names a clip event … : the action fires on the tick the activity's clip reaches it, once per entry, instead of on entry; a selector row's `at` rejects at load. On an attack it implies the attack's turn mark; on a `wield` it names the hand-swap event."
- For `wield` the switch still starts on entry (brief line 33: "started once per entry"). `at` only times the hand swap (brief line 36). The foundation doc is correctly attack-scoped: `foundation/.../behavior.rs:90-96`, "`at` names a clip event: the attack fires on the tick …". Its Wield doc reads "Switch to a carried weapon; absent `at` uses the default swap event."
- A modder reading "the action fires … instead of on entry" would expect `wield` to start at the event.
- Fix: scope the sentence to attacks. "On an attack, `at` fires it when the clip reaches the event, once per entry, instead of on entry, and implies its turn mark. On a `wield`, the switch starts on entry and `at` names the clip event that swaps the hand."

**S24-HD-03 — `scripting_systems/weapon_mounts.rs:85-91` and `:10-12`: docs still describe the pre-equipment checks.**
- Live text at 85-91: "a loadout weapon the table lacks warns now, as does a weapon an NPC's attacks name (whether or not it spawns), and an entry naming no weapon descriptor warns that it never mounts."
- Live code at 128-149: on an archetype with `equipment`, the check covers set weapons and set gear, and attack weapons are not checked (`else if let Some(behavior)`).
- Live code at 114-118: the unknown-entry warning is also suppressed for any name some set lists as gear (`&& !gear.contains(..)`).
- Live text at 10-12: "The install-time loadout check, the NPC attack-weapon check and the writer's first wield share this key". The set-weapon and set-gear checks now share it too, through the new `warn_missing_gear_mount_entry` (`:22`), which reuses the `weapon-mount-entry:` key.
- Fix: add a sentence to each doc, and give `warn_missing_gear_mount_entry` a doc line.

## Code findings 🟢 Nits
- **S24-HD-04 — `weapon_mounts.rs:98-102` plus header.**
  - `is_weapon` changed from `any(canonical==name && weapon.is_some())` to first-match `find(..).is_some_and(..)`. That is a semantic change with no "why". The plan records it as matching the first-descriptor lookup.
  - The header still says "See: … §2 (Weapon vocabulary)"; the contract for this file is now Weapon mounts / Equipment sets.
  - `std::collections::BTreeSet` is spelled in full at `:92`, `:131` and `:136`.
- **S24-HD-05 — `scripting/primitives/mesh_types.rs:23` (`mounts?` doc): facts dropped from the author-facing field doc.**
  - Removed text from the baseline: "Mounts draw on every peer, composed from the descriptors. On the host an NPC's shots start at the fired weapon's mounted bake `muzzle` socket, or at the entry's `muzzleSocket` … a player's fire origin ignores mounts, and hit tests ignore them."
  - The live MountDescriptor doc keeps only "Shot origin reads the weapon table even if gear hides the gun" and the `muzzleSocket` sentence.
  - "Presentation-only, never hit tests, and where an NPC's shot starts" is gone from the SDK type docs. `docs/weapon-mounts.md` may still carry it; I did not check.
- **S24-HD-06 — `sim/weapon_stage.rs:42`.**
  - Live text: "End a lower at a named inventory/lane ending."
  - It is now also the NPC hand-swap ending (`switching_tests.rs:38` and the AI crate call it). Say "at its named ending (inventory lane, or an NPC's hand swap)".
- **S24-HD-07 — `sim/weapon_stage/switching.rs:1`.**
  - Live text: "Identity-based switch admission and the shared incoming-weapon deploy clamp."
  - The file also owns the component-level timer advance and `cancel_wieldable_switch`.
- **S24-HD-08 — `sim/touch.rs:365-371`.**
  - Non-obvious new argument: `registry.npc_equipment(item).map(|equipment| equipment.items())`, with no "why".
  - The adjacent comment only covers `note_replaced_mesh`.
  - One line is needed: "A dropped enemy rebuilds its mesh from carried items, not its attack weapons, so a held, equipped NPC keeps its hand and gear."
- **S24-HD-09 — `sim/tick.rs:78`.**
  - `super::npc_equipment::apply_requests(..)` sits above `tick_deferred_effects` with no ordering "why".
  - The comment block above, "This is the fixed-tick queue boundary …", is about deferred effects only.
  - The rationale lives only in the header of `sim/npc_equipment.rs:1-2`. Add a one-line pointer: "equip applies before every impact phase so a hit drains one whole stack".
- **S24-HD-10 — `scripting/reactions/registry.rs:12-15`, test at `:102`.**
  - `register_npc_state_reaction_primitives` now also registers `equipNpc` and `wieldNpc`, and `session/mod.rs:932` reaches them only through this registrar.
  - The test `npc_state_registrar_exposes_update_npc_state` asserts only `updateNpcState`.
  - Fix: assert both new names, or register through a separate registrar.
- **S24-HD-11 — `sim/defense_parameters.rs:392-396` and `:468-471`.**
  - The same `layer_capacities.contains_key` predicate appears twice. Only the first site has the comment "Set edits do not unequip a live instance. Its worn literal override also survives a newly expression-authored base."
  - The second site, in `evaluate_capacity`, has none. Extract a small helper or repeat a pointer.
  - The file header ("a literal binds to a constant and is never evaluated") is still true.
- **S24-HD-12 — new test files.**
  - `spawner/refresh_tests.rs:1-2` is a two-line header, but its second line continues the sentence. It names no governing context file (`development_guide.md` §5.2).
  - Exact float equality, against `testing_guide.md` §3:
    - `refresh_tests.rs:136-139`: `(layer.value, layer.capacity, layer.recharge_rate) == (70.0, 70.0, 7.0)`; `:144-146`: `max == 120.0`; `:317-320`, `:356`.
    - `switching_tests.rs:170`: `state_elapsed_sub_ms == 0.0`; `:172`: `cooldown_remaining_ms == 300.0`.
  - All are literals passed through unchanged, so they are not arithmetic hazards. They still break the letter of the rule.
- **S24-HD-13 — misc.**
  - `scripting_systems/health.rs:945-946`: no blank line between the preceding `}` and the helper `fn equipment_test_life_states`.
  - `scripting/primitives/mod.rs:3-6`: the header says siblings hold per-domain registration and "this file owns shared types". Four type groups (action, entity, mesh) moved to new siblings, so it is now partly untrue.
  - `spawner.rs:417`: `std::collections::HashMap<_, _>` is fully qualified although `HashMap` is imported at `:12`.

## Comment drift

Quoted live text for every item is in the findings above: HD-02, HD-03, HD-05, HD-06, HD-07 and HD-11 are the drift items. Checked and clean:
- `spawner.rs`: "Attach used the final salt for both the brain and equipment. Claim only a copy that actually materialized a brain." and the `weapon_names` / `replace_level_data` docs match the code. No stale "reseed" or `refresh_npc_life_states` reference remains anywhere in `.rs` or `.md`.
- `weapon_stage/switching.rs` docs (`wieldable_switch_request`, `begin_wieldable_raise`, `advance_wieldable_switch`, `cancel_wieldable_switch`) match `state.rs` (the Lowering/Raising `Expired` arms, `transition_to_idle`, `begin_raising`).
- `reactions/npc_equipment.rs`, `trigger_bindings/npc_commands.rs` and the new `partition.rs` entries are consistent. `reaction_dispatch/mod.rs:410` already lists both primitives.
- Headers on `action_types.rs`, `entity_types.rs`, `mesh_types.rs`, `npc_equipment.rs`, `npc_commands.rs` and `switching_tests.rs` point at existing sections. No TODO, FIXME or changelog-style comments in any scoped file.
- Proof-map anchors for in-scope tests resolve: `group_command_tests.rs#L992`, `switching_tests.rs#L127/#L136/#L150`, `refresh_tests.rs#L183`. Counts SW3 = 3 and SR3 = 3 match.

## Coverage

All paths are scoped M/A at baseline. The overlay column is the uncommitted working-tree delta, not on any packet row.

| Path | Baseline +/- | Overlay (uncommitted) | Ranges read |
|---|---|---|---|
| life_state_commands/tests.rs, player_events/attack_mode_slot_tests.rs, respawn_commands/tests.rs, scripting/entity_world_primitives.rs, scripting/player_event_sdk_tests.rs, scripting/reactions/mod.rs, scripting/reactions/npc_state.rs, scripting_systems/spawner_member_tests.rs, scripting_systems/weapon_mounts_tests.rs, sim/*_tests.rs (activity_speed, assist_pairs, assist_pass, attack_mode_lifetime, damage_in_activity, damage_type, defense_parameter, life_state_restore, member_tick_test_fixtures, player_life, respawn, teleport_tick), sim/determinism_tests.rs and its `npc_muzzle_frame_split.rs`, sim/weapon_stage/commands.rs, traps/tests.rs, traps/trap_test_fixtures.rs, trigger_bindings/group_tick_tests.rs, trigger_bindings/mod.rs, npc_lifecycle/tests.rs | all small | none | complete baseline diff (every hunk) |
| scripting/primitives/action_types.rs (A) | +12 | doc rewritten | complete file, live and diff |
| scripting/primitives/entity_types.rs (A) | +38 | none | complete file |
| scripting/primitives/mesh_types.rs (A) | +60 | MountDescriptor doc rewritten | complete file, live and diff |
| scripting/primitives/mod.rs | +9/−81 | none | complete diff, lines 1-30 live |
| scripting/reactions/npc_equipment.rs (A) | +63 | none | complete file |
| scripting/reactions/registry.rs | +1 | none | complete diff, lines 1-125 live |
| scripting_systems/group_command_tests.rs | +101 | none | complete diff (both new tests) |
| scripting_systems/health.rs | +127 | none | complete diff, lines 940-947 live |
| scripting_systems/weapon_mounts.rs | +42/−7 | none | lines 1-175, complete file, plus diff |
| sim/defense_parameters.rs | +17/−7 | none | diff; lines 1-12, 330-500 |
| sim/mod.rs | +13/−7 | none | diff; lines 1-12, 40-60, 240-290 |
| sim/tick.rs | +1 | none | lines 1-110; `npc_equipment.rs` 1-60 as adjacent |
| sim/touch.rs | +11/−2 | none | diff; lines 1-16, 325-400 |
| sim/weapon_stage.rs | +10/−2 | none | diff; lines 1-80, 455-520 |
| sim/weapon_stage/commands/local.rs | +18/−16 | none | diff; lines 1-30, 215-300, 340-395 |
| sim/weapon_stage/switching.rs (A) | +75 | none | complete file |
| sim/weapon_stage/switching_tests.rs (A) | +179 | none | complete file |
| spawner.rs | +64/−31 | docs, `refresh_npc_descriptors` arm, new test | lines 1-215, 300-520, 868-945; full diff |
| spawner/refresh_tests.rs (A) | +365 | none | complete file |
| trigger_bindings/command_binding.rs | +3/−17 | none | diff; lines 1-16 |
| trigger_bindings/npc_commands.rs (A) | +44 | none | complete file |
| trigger_bindings/partition.rs | +2 | none | lines 1-90 |

**Required context read in full:** `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`; the E10 `index.md`, `research.md`, `plan.md` (1-625) and `proof-map.md` (1-168).

**Routed contracts read:**
- `entity_model.md` lines 66-120 (Weapon vocabulary tail, Weapon mounts, Equipment sets, Carried mounts, Weapon state, weapon resources, defense layers), 170-177 (Equipment selection), 186-215 (Update Order table) and 420-436 (Equipment and switching, clip-timed attacks).
- `scripting.md` lines 744-760 and 815-850, and the single bullets at 91, 750, 755, 821, 844.

**Producers and consumers read outside scope:**
- `foundation/.../types/behavior.rs` 70-140 (ActionVerb).
- `sim/scripting/builtins/host_replicated.rs` 30-52.
- `sim/trigger_commands.rs` 100-125, 270-290 and 535-575.
- `scripting-core/reaction_dispatch/mod.rs` 385-420 and `primitive_dispatch.rs` 40-52.
- `weapon_stage/state.rs` 195-235 and 330-380; `reload.rs` 89-115.
- `data_archetype_test_fixtures.rs` 111-257 and `materialize.rs` 195-215.
- `sim/npc_equipment.rs` 1-60.
- `typedef/tests/{mod,committed,snapshots}.rs`.
- The `sdk/types` and fixture doc lines.

## Reading gaps

- Not read in full:
  - `spawner.rs` 215-300, 520-868 and 945-1473. These are production helpers and tests that the diff does not touch beyond the hunks listed.
  - `health.rs` outside the diff hunks and 940-947.
  - `touch.rs` 17-325 and 400-3137.
  - `weapon_stage.rs` 80-455 and 520-end.
  - `local.rs` 30-215 and 395-end.
  - `command_binding.rs` 16-end outside the hunk.
- `entity_model.md` §7c outside lines 420-436 (Life states and corpses and the rest) and §4 beyond line 175 were not read.
- `scripting.md` §2, §11 and §12 were read only at the passages listed. The brief's §12 and §2 equipment text was cross-checked through the brief.
- `networking.md` and `resource_management.md` §7: not crossed by this scope; unread.
- No runtime or test evidence.

## Open questions (outside this scope)

- Durable library still says "Decided, not yet built" and links to `ready/E10--npc-equipment-sets/`. Lines: `entity_model.md:71,114,175,426`, `scripting.md:91,750,755,821,844`. The plan defers the doc update to landing. `context_style_guide.md` says the library never links to plans, so check the landing step clears both the status words and the links.
- `entity_model.md:69` ("two attack weapons may share a socket only with one model") and `:82` still describe the pre-equipment single-table rule. Both are contradicted by the one-wieldable rule.
- `entity_model.md` §5 Update Order has no row for the new start-of-tick equipment apply, so the `tick.rs:1` claim "every stage in `entity_model.md` §5 order" is already loose.

## What's done well

- The request-policy extraction (`wieldable_switch_request` and `begin_wieldable_raise`) is behavior-preserving. The old `slot < len`, `slot != active`, `switch_target != Some(slot)` and `is_some()` predicates map one-to-one, and the local and client-prediction paths share the same call.
- `switching_tests.rs` compares the NPC component holder against the real pawn path across 36 lower/raise duration pairs and retarget traces, with no Inventory on the holder side.
- `SpawnContextState.weapon_names` is an `Arc<BTreeSet>`, so per-copy spawns clone a pointer, not a table.
- The spawner reload tests (`refresh_tests.rs:183`) assert that the owner's later KVP edit never overrides a copy's captured key or seed. The overlay adds a named Regression test.

## Self-check

I read every scoped baseline diff and the live tree for each hunk, and quoted the live text in every finding. The one claim that rests on inference is HD-01's test failure. It follows from the `.doc(..)` strings feeding the generated files and the `committed.rs` and `snapshots.rs` assertions, and I did not run it. The line numbers were grepped against the live files. I did not verify `docs/weapon-mounts.md` for HD-05. No tests, Cargo or builds were executed.
