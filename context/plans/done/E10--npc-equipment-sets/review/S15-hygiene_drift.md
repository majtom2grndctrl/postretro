# S15 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30. No post-baseline overlay on these paths (working tree differs from HEAD only in `context/` files).

## Verdict
approve_after_fixes. All 59 changed lines were read against live source. They are correct and consistent with the brief.
- 52 of 59 lines are mechanical migrations: `equipment: None`, `rest_exits: Default::default()`, `holstered: None`, `npc_equipment: None`, the `&Default::default()` / `&session.mesh_clip_tables` argument, and `replace_level_data(.., &[])`.
- Two hunks carry design weight: the `drain_equipment_changes` insertion in `redraw` (`frame_loop/mod.rs:1167-1172`) and the reload-commit drain (`staged_manifest_lifecycle.rs:159-167`). Both sit at the right point.
  - The frame-loop drain runs inside `for tick_index in 0..ticks` (line 592), after the tick and after the spawned-mesh binding. That is in Game logic, before Render.
  - The staged drain runs at frame tail (`poll_staged_manifest_results`, `frame_loop/mod.rs:3149`), so a reload that lands in a frame with no fixed tick still rebinds before the next presentation.
  - Borrows are disjoint. The `data_registry` `Ref` is dropped at the end of the `if` block before the later `borrow_mut` at line 175.
- `agent_diagnostics.rs:73-75` correctly adds `else { return None; }`. A Wield activity yields no label, and `find_map` continues outward.
- Findings are comment/doc hygiene and coverage. No Decision or Acceptance row is touched.

## Code findings
### 🟡 Should fix
**S15-HD-02 — `frame_loop/mod.rs:1167-1172`, `startup/staged_manifest_lifecycle.rs:162-167` — the production drain placement is untested.**
- A grep of `drain_equipment_changes` finds:
  - sim: `npc_mounts_tests.rs:738,747`, `sim/npc_equipment/impact_mount_tests.rs:214`;
  - netcode harnesses: `npc_equipment_lifecycle_tests.rs:332` and `npc_equipment_reload_tests.rs:237` (inside `bind()`). These call the function by hand.
  - nothing in `crates/postretro`.
- The recorded proofs (A023, A065, A082, A087, A103 in `proof-map.md`) depend on the harness calling the drain at the same point production should. The comment "even in a frame with no fixed tick" (`staged_manifest_lifecycle.rs:160-161`) is also unproven.
- Sequence: delete either production call. Every focused test still passes, and host presentation silently keeps stale mounts after a hand swap or a reload.
- `redraw` needs an `ActiveEventLoop`, so the frame-loop call is hard to unit-test. The staged call is reachable. Existing app tests already drive `rebuild_reactions_after_staged_commit` and `poll_staged_manifest_results` (`lifecycle_reaction_install_tests.rs:139`, `lifecycle_life_state_tests.rs:74`).
- Fix: add one app-level test that marks a mount change (for example a reload that removes `equipment`), runs the commit path with no tick, and asserts the `MeshComponent` attachments changed. State the frame-loop call as covered by inspection only.

**S15-HD-01 — `startup/lifecycle_spawners.rs:21-24,84` — stale doc and undocumented new parameter.**
- Live text: "replace the session's fixed-tick spawn cache. The cache contains only AI descriptors, keyed by canonical name, and carries the nav bake that later runtime spawns must use for their agent capsule."
- Line 84 is now `spawn_context.replace_level_data(resolved_descriptors, agent_params, descriptors);`. The third argument is the full table. It builds a level-wide resolved-weapon-name set (`spawner.rs:101-103`), which is not "only AI descriptors".
- `replace_level_data` (`spawner.rs:91-96`) and the field `weapon_names` (`spawner.rs:50`) have no doc. Two similar-looking descriptor arguments, one filtered and one not, invite a wrong call. Six test callers pass `&[]`.
- Fix: add one sentence to the doc here, and a doc line on `replace_level_data`'s third parameter and on `weapon_names` saying why it takes the unfiltered table.

**S15-HD-06 — `docs/changelog.md` (Unreleased) — no E10 entry (breadth checklist 1).**
- `grep -i "equipment|wield|gear|holster"` finds nothing. No commit in `cfbcaad14..HEAD` touches the file, and `plan.md` and `proof-map.md` never mention it.
- Changes a game developer would notice:
  - `defineEquipment`, `defineGear`, `carries`, `wields`, the `wield` action, `npcs().equip` and `npcs().wield`;
  - the `holstered` mount key and the FGD `equipment` key.
- Behaviour changes that need Upgrading steps for existing mods:
  - an archetype whose attacks name two non-built-in weapons now rejects load;
  - rows to an unfireable attack are now skipped on every archetype, replacing turn-and-whiff;
  - hot reloads can now be rejected by the new graph checks.
- `build_pipeline.md:1394` requires an `## Unreleased` line, with numbered Upgrading steps where action is needed.
- This is feature-wide, not S15-local. The coordinator may dedupe it with other slices.

### 🟢 Nits
**S15-HD-03 — `frame_loop/mod.rs:1167`.**
- The new drain has no comment. It sits under "A runtime-spawned host enemy receives a mesh only after the install-time whole-registry clip resolve. Drain its one-shot queue now: … solely an animation-index fill, never a GPU upload." That comment describes only the spawned-mesh drain.
- The "why" for the equipment drain is only in the `npc_mounts.rs:146-147` doc: switch, equip and reload changes are marked on a worklist, rebound change-only each tick before Render.
- The comment at 1240-1244 says "Repeat them so its spawn resolves its mesh clips and enrolls its dynamic lights this tick". The equipment drain is deliberately not repeated, because apply happens at the next tick start.
- Fix: add two lines at 1167 saying why a drain per tick, and optionally one clause at 1240.

**S15-HD-04 — `staged_manifest_lifecycle.rs:144-145,160-161`.**
- Live text: "Reload exceptions change the canonical hand even in a frame with no fixed tick." The exceptions (adding or removing `equipment`, an implicit attack-weapon repoint) change carried weapons, gear and presence, not only the hand. Suggest "canonical carried items".
- The doc on `rebuild_reactions_after_staged_commit` ("Recompose and validate installed-level reactions after a successful mod commit…") mentions neither the spawn-context refresh nor the mount drain. The staged-lifecycle comment explains the drain; the `drain_equipment_changes` doc at `crates/sim/src/scripting/builtins/npc_mounts.rs:146-147` ("Drain change-only host requests after fixed ticks, beside spawned/dropped mesh binding.") names only the after-tick caller, and its second sentence ("The returned empty allocation is reused…") is unclear.

**S15-HD-05 — `mod_digest.rs:530-611`.**
- `entity_descriptor_edits()` feeds `digest_ignores_declared_entity_descriptor_lanes` (line 917). It lists movement, weapon, inventory, health, behavior, canonical_name and presentation. It has no `equipment` lane.
- The brief's Decision "The compatibility digest stays as it is" has no test. The list already omitted other lanes, so this is non-exhaustive by precedent.
- Fix: add an `equipment` edit (a one-set descriptor with a `behavior`). This is optional.

**S15-HD-07 — `level_load/weapon_mount_content_tests.rs:1-6` and `level_load/model_tests.rs:229-238`.**
- `table_violations` builds its socket list from `entry.attachments.iter().flatten()` only. The module header says "each listed model is a declared (VERIFIED) fit on exo_red's `hand_r`".
- `MountDescriptor::mount_models()` (`crates/entities/src/data_descriptors/types/mounts.rs:68-75`) now includes `holstered` models. A holstered model on the dev player table would skip these checks. That is probably intended, since pawns ignore `holstered`, but it is silent.
- `every_weapon_mount_table_model_is_swept_and_predicted_on_both_roles` is commented "must both carry every model a table lists", yet its fixture uses `holstered: None`. Holstered sweep coverage lives only in the sim test `npc_equipment_mounts_preload_and_missing_entry_checks_include_all_sets_and_known_gear` (`npc_mounts_tests.rs:807-835`).
- Fix: one comment line saying the check is `attachments`-only on purpose, or give one fixture a `holstered` entry.

**S15-HD-08 — `agent_diagnostics.rs:1`.** The file has no two-line header (`development_guide.md` §5.2). This predates the diff and is a nit only.

## Comment drift
Quoted live text for every item is in the findings above (HD-01, HD-03, HD-04, HD-07). Items checked and clean:
- File headers on `frame_loop/mod.rs`, `staged_manifest_lifecycle.rs` and `lifecycle_spawners.rs` still point at governing docs.
- A grep for `refresh_npc_life_states` over `.rs`, `.md`, `.ts` and `.luau` returns nothing. The rename to `refresh_npc_descriptors` left no stale reference.
- No new TODOs, changelog-style comments or restating comments.
- `git diff --check` is clean on the non-test scoped files.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/physics/src/kinematic_mover/blocking_tests.rs` | +1/−0 | +0/−0 | diff hunk only |
| `crates/postretro/src/agent_diagnostics.rs` | +3/−1 | +0/−0 | 1-200 |
| `crates/postretro/src/app/bindings_tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/client_assist/markers_tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/client_weapon/tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/frame_loop/mod.rs` | +6/−0 | +0/−0 | 1-40, 880-1280, 3125-3160 |
| `crates/postretro/src/frame_loop/named_drains_tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/ghost_links/interaction_tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/ghost_links/opt_ins_test_fixtures.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/ghost_links/replication_test_fixtures.rs` | +1/−0 | +0/−0 | 1120-1160 |
| `crates/postretro/src/host_activations/conditioned_tests/life_states.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/host_activations/conditioned_tests/life_states/late_baseline_tests.rs` | +1/−0 | +0/−0 | 268-300 |
| `crates/postretro/src/host_activations/conditioned_tests/receive_alternate.rs` | +1/−0 | +0/−0 | 380-405 |
| `crates/postretro/src/host_activations/conditioned_tests/switch_order.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/host_activations/conditioned_tests/switch_timing_fixture.rs` | +1/−0 | +0/−0 | 335-365 |
| `crates/postretro/src/host_activations/presentation_conditioned_fixture.rs` | +1/−0 | +0/−0 | 255-300 |
| `crates/postretro/src/host_activations/presentation_conditioned_tests.rs` | +1/−0 | +0/−0 | 85-135 |
| `crates/postretro/src/level_load/model_tests.rs` | +1/−0 | +0/−0 | 200-300 |
| `crates/postretro/src/level_load/weapon_mount_content_tests.rs` | +2/−0 | +0/−0 | 1-120 |
| `crates/postretro/src/main.rs` | +5/−0 | +0/−0 | 3940-3975, 4560-4790, 12500-12545, diff hunks |
| `crates/postretro/src/mod_digest.rs` | +2/−0 | +0/−0 | 1-60, 425-645, 905-1035 |
| `crates/postretro/src/observability/mod.rs` | +1/−0 | +0/−0 | 340-400 |
| `crates/postretro/src/respawn_placements/tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/scripting/frame_systems/mesh_render.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/scripting/frame_systems/presentation_capture_tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/sound_events/descriptors.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/spawn_pose/tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/startup/assist_rebind_tests.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/startup/closet_reveal_surface_tests.rs` | +1/−1 | +0/−0 | 425-460 |
| `crates/postretro/src/startup/lifecycle_install_tests.rs` | +1/−1 | +0/−0 | diff hunk |
| `crates/postretro/src/startup/lifecycle_spawners.rs` | +1/−1 | +0/−0 | 1-121 (whole file) |
| `crates/postretro/src/startup/lifecycle_test_fixtures.rs` | +1/−0 | +0/−0 | diff hunk |
| `crates/postretro/src/startup/staged_manifest_lifecycle.rs` | +9/−1 | +0/−0 | 1-445 |

Required context read:
- Fully: `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`, and E10 `index.md`, `research.md`, `plan.md` (1-625), `proof-map.md`.
- Routed docs (partial, see Reading gaps): `entity_model.md` lines 1-255 and 321-436; `scripting.md` lines 33-136 and 690-844; `networking.md` lines 353-382 and 1313-1342; `resource_management.md` §7 (lines 496-541).

Producers and consumers read outside scope:
- `crates/sim/src/scripting/builtins/npc_mounts.rs` 1-330
- `crates/sim/src/spawner.rs` 1-260
- `crates/entities/src/registry/npc_equipment.rs` 1-240 and `npc_equipment/switching.rs` 1-250
- `crates/netcode/src/lib.rs` 990-1170 (`client_receive_and_apply`)
- `crates/entities/src/data_registry.rs` 840-910
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs` 55-125
- `crates/postretro/src/startup/settling.rs` 85-125
- `crates/postretro/src/observability/driver.rs` 330-470
- `crates/postretro/src/level_load/model_prediction.rs` 60-170
- `crates/sim/src/scripting/builtins/data_archetype.rs` 280-345 and 2845-2900
- `crates/entities/src/data_descriptors/types/mounts.rs` 55-90

## Reading gaps
- `entity_model.md` lines 255-320 and 437-497; `scripting.md` lines 1-32, 137-689, 845-963; `networking.md` outside lines 353-382 and 1313-1342; `resource_management.md` outside §7. Reason: not crossed by the flow. The hot-reload clauses elsewhere in `scripting.md` were located by grep (lines 133, 169, 188, 754, 857, 862, 876, 900, 913) and the relevant ones read.
- `frame_loop/mod.rs` outside the ranges above, the `staged_manifest_lifecycle.rs` test module (446-959), `agent_diagnostics.rs` 200-567, and the remainder of `main.rs`. Reason: outside the changed hunks, and only the hunks were scoped.
- Pure test-fixture one-liners were read as diff hunks plus the neighbouring lines noted above, not as whole files.

## What's done well
- A single change-only worklist: the mount-change list is deduped, the `Vec` allocation is reused across drains, and ids are consumed even when the descriptor is missing. Drain cost per tick is a `RefCell` borrow, a `mem::take` and an `append`.
- Placement: drain after the tick and the spawned-mesh binding, before the death-sweep and render. The reload-commit drain closes the zero-tick-frame gap, and its comment explains why.
- The `rebuild_reactions_after_staged_commit` change keeps the descriptor refresh and the drain in the same `runtime_spawn_authority()` guard. This is host-only state, so clients are never touched.
- Fixture migrations are minimal and uniform. Where a real session exists the real `mesh_clip_tables` is passed, and `&Default::default()` is used only where no equipment scenario runs.

## Self-check
- Every finding quotes the live on-disk text at the cited line; I read each line before reporting. Items that looked suspicious but were already correct were not reported: `refresh_npc_descriptors` rename leftovers, the `else { return None; }` semantics, the borrow lifetimes, and holstered-model sweep coverage (covered in sim).
- I did not re-report S01-S04 resolved findings. The brief's Decisions and Acceptance rows were not touched, and none of my findings changes one.
- No Cargo, build or test was run. All statements are from reading source only.
- Completeness limits are the Reading gaps above. HD-02 and HD-06 are coverage and breadth items rather than comment drift; I kept them because the scope's flow and the mandated checklist surface them.
