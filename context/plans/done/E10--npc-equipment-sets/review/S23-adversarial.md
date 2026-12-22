# S23 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. The four scoped files hold up against the cases I constructed:
- zero, empty and duplicate inputs;
- weight-0 sets and built-in weapons;
- unresolved and first-shadowed weapon names;
- gear holstered beside or without attachments;
- per-set versus cross-set socket conflicts;
- warning dedup keys.

They implement the brief's Load rules as written. Three defects sit where the check meets its callers and installers:
1. Duplicate canonical names are judged first-wins at load but installed last-wins.
2. The new mesh-dependent equipment rules are never applied to the mesh a hot reload defers and the next level installs.
3. The file-backed surface test claims a validation it never runs.

No owner Decision or Acceptance row needs to change for these fixes. One sub-point of AT-02 is marked owner decision.

## Code findings

### 🟡 Should fix

**S23-AT-01 — `crates/scripting-core/src/runtime/equipment_checks.rs:13-22`**

Live text:
- Line 17: `// Match the runtime's first-descriptor lookup, including non-weapons.`
- Line 18: `table.entry(name).or_insert(descriptor);`

The comment's premise is false at boot.
- Boot runs `check_attack_availability(&manifest.entities)` on the raw manifest (`runtime/mod_init.rs:174`).
- It then installs each descriptor with `data_registry.upsert_entity_type(desc)` (`crates/postretro/src/session/mod.rs:1133-1135`). Upsert overwrites an existing same-name entry in place, so the last content wins (`crates/entities/src/data_registry.rs:989-1004`).
- The staged path dedups before validation, with the comment "last-write-wins, matching startup's upsert" (`runtime/staged_commit.rs:195-199`).
- The runtime reads `data_registry.entities` (`crates/postretro/src/frame_loop/mod.rs:933-934`). The AI's "first descriptor" catalog (`crates/ai/src/brain_programs/equipment.rs:30-36`) therefore scans an already-deduped, last-content list.

Sequence:
1. A mod lists `[grunt (set kit {weapons:[rifle]}, initial "shot" on rifle), rifle (projectile weapon), rifle (no weapon component, e.g. a spread prop left with the same canonicalName)]`.
2. Boot load check: the first `rifle` is a weapon, so the initial descent is available and load passes.
3. Upsert: the registry's `rifle` becomes the non-weapon.
4. At spawn the rifle is omitted from carried (`resolved_weapon_names`), so the initial "shot" is unavailable at runtime. This violates the A054 invariant ("the initial descent must stay enterable"), and the NPC's active-path fallback lands on an unavailable initial.
5. In reverse order, boot rejects a mod that runs fine. A no-change hot reload of the accepted mod then rejects it, because the staged path judges the deduped (last) snapshot.

The test `npc_equipment_load_keeps_first_descriptor_lookup_semantics` (`equipment_checks/tests.rs:156-162`) encodes the wrong direction.

Proposed fix: validate the same snapshot the registry installs. Either run `DataRegistry::dedup_entity_type_snapshot` on `manifest.entities` before the `mod_init.rs:174` check, or make `descriptor_table` last-wins. Then flip the test. The AI first-wins catalog is harmless over a deduped list.

**S23-AT-02 — `crates/scripting-core/src/runtime/staged_preflight.rs:11-17`**

Live text: `validate_life_state_snapshots(incoming, active)?; super::attack_availability::check_attack_availability(active)`.

How the mesh escapes the checks:
- The deferral swaps the incoming mesh for the old one: `next.mesh = old_mesh` (`runtime/visual_deferral.rs:21-31`). For a newly added archetype `old_mesh` is `None`, so the active union has no mesh at all.
- `staged_commit.rs:305-312` keeps the un-deferred `incoming_descriptors`. Line 388 stores them as `deferred_mesh_descriptors`.
- At the next level install, `install_deferred_mesh_descriptors` just calls `data.replace_entity_types(descriptors)` (`runtime/core.rs:219-229`, called from `crates/postretro/src/startup/lifecycle_install.rs:301-308`). It runs no equipment check.
- Mod-init reruns only at boot (`startup/splash_lifecycle.rs:446`), so nothing else catches it.

Pre-existing mesh rules such as `validate_shared_attack_sockets` and the one-wieldable rule still run on incoming, because the readers call `validate_across_components` at parse time. E10's new rules live only in the mod-wide pass, which sees only the old mesh. Those rules are:
- gear `muzzleSocket` and holstered-only gear (`equipment_checks/mounts.rs:22-34`);
- per-set holstered collisions (`mounts.rs:64-78`);
- different gear models on one socket (`equipment_checks.rs:105-127`).

Sequence:
1. A live mod has grunt with plasmaKit {plasma, rifle; gear visor}; the rifle mount has `holstered: {spine_upper: ar_4}`.
2. Hot reload adds `holstered: {spine_upper: "models/plasma_back.gltf"}` to the plasma entry. Alternatively it adds `helmet` to plasmaKit's gear plus a mesh entry `helmet → head` with a different model from visor's, or changes visor's entry to `{muzzleSocket: "head"}`.
3. The mesh is deferred, so the active union carries the old mesh. All rules pass (helmet has no old entry and is skipped), and the reload commits.
4. The next level load installs the incoming mesh unvalidated. Two models compose on `spine_upper` (or `head`), which is exactly the state the brief's Load rules reject ("only one could ever draw"). A fresh launch of the same source rejects it at `mod_init.rs:174`.

Proposed fix: before commit, run the mesh-dependent identity and mount rules (`mounts::check` plus the gear-socket loop) against `incoming_descriptors`, or run them in `install_deferred_mesh_descriptors`. A whole-mesh deferral warning already says the edit applies at the next load.

Owner decision: running the full availability graph check on the incoming snapshot would contradict A057 ("…removes that weapon's descriptor while the deferral keeps it, commits"). `attack_availability/integration_tests.rs:205-206` asserts that this pending snapshot fails availability. Limit the fix to the mount and identity rules.

**S23-AT-03 — `crates/scripting-core/src/runtime/equipment_surface_tests.rs:10, 40-55`**

Live text: `fn npc_equipment_file_backed_surface_has_equal_twin_ir_and_valid_mod_graphs()`, `.expect("TS full descriptor union validates")`, `.expect("Luau full descriptor union validates")`.

The test calls `run_mod_init_quickjs` and `run_mod_init_luau` (`runtime/mod_init_exec.rs:40`, `:665`). Those helpers run only `check_entity_defense_references` (`mod_init_exec.rs:342`, `:855`). `check_attack_availability`, which contains `check_equipment_declarations`, the per-set rest and initial checks, and the mount role rules, runs only in `run_mod_init` (`runtime/mod_init.rs:174`) and staged preflight.

So the test never runs this slice's checks on the shipped surface fixture, in either VM. The Luau fixture never goes through a full `run_mod_init`. The TS side is covered only by engine tests that load `content/dev`, and those return early with an `eprintln!` when scripts-build cannot be installed (`crates/postretro/src/main.rs:10385-10388`). The plan (`plan.md:449`) and proof map (A107, `proof-map.md:156`) record the test as validating the descriptor union.

Proposed fix: add `super::super::attack_availability::check_attack_availability(&js.entities).unwrap()` and the Luau equivalent. Equal IR makes them identical, but one call proves it. Also optionally assert the expected omitted/unused warnings are absent.

### 🟢 Nits

**S23-AT-04 — `crates/entities/src/data_descriptors/types/equipment.rs:131-135`**

Live text: `"equipment set `{}` has different bodies on archetypes `{first_owner}` and `{owner}`"`.

Sequence:
1. grunt and ally share set `kit`; grunt has a mesh.
2. One reload deletes grunt and edits kit's body.
3. `visual_deferral.rs:89-120` appends the deleted grunt, with its mesh, to the active union.
4. `validate_equipment_set_bodies` rejects the reload naming `grunt`, an archetype the author deleted. The same happens when new gear collides with a retained weapon name (`equipment_checks.rs:66-71`).

Rejecting is consistent with "checks judge the descriptors that will run". But the life-state precedent tells the author the descriptor is "retained from the previous snapshot until the next level load … reload the level to drop retained descriptors" (`runtime/staged_preflight.rs:38-54`), and this message does not.

Proposed fix: append the retained-provenance hint when either owner is absent from `incoming`.

## Comment drift
- 🟡 `equipment_checks.rs:17`: "Match the runtime's first-descriptor lookup, including non-weapons." This is false at boot (see AT-01): the installed registry is last-wins.
- 🟢 `equipment_surface_tests.rs:10/41/55`: the "valid_mod_graphs" / "full descriptor union validates" wording overclaims (see AT-03).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/scripting-core/src/runtime/equipment_checks.rs` | +134/−0 | +0/−0 | 1–134 |
| `crates/scripting-core/src/runtime/equipment_checks/mounts.rs` | +117/−0 | +0/−0 | 1–117 |
| `crates/scripting-core/src/runtime/equipment_checks/tests.rs` | +554/−0 | +0/−0 | 1–554 |
| `crates/scripting-core/src/runtime/equipment_surface_tests.rs` | +79/−0 | +0/−0 | 1–79 |

I confirmed with `git diff --stat` that no post-baseline overlay touches these paths.

Required context read:
- `context/lib/index.md` 1–216
- `context/lib/development_guide.md` 1–454
- `context/lib/testing_guide.md` 1–272
- E10 brief `index.md` 1–425
- `research.md` 1–265
- `plan.md` 1–626
- `proof-map.md` 1–169

Routed contracts read:
- `entity_model.md` §2 (21–119), §4 (159–185) and §7c (321–436, with the line exceptions under Reading gaps)
- `scripting.md` §2 (33–135) plus §11 lines 750 and 754–755 and §12 line 844
- `resource_management.md` §7 (496–545)

Producers and consumers read outside scope:
- `runtime/attack_availability.rs` 1–355; `attack_availability/references.rs` 1–82; `attack_availability/integration_tests.rs` 160–219
- `entities/.../types/equipment.rs` 1–294; `entities/.../types/mounts.rs` 1–246; `entities/.../types/entity.rs` 430–520
- `runtime/staged_preflight.rs` 1–80; `runtime/visual_deferral.rs` (whole file); `runtime/staged_commit.rs` 185–210 and 280–340; `runtime/core.rs` 210–255; `runtime/mod_init.rs` 45–200
- `runtime/mod_init_exec.rs` 30–140 and 1940–1960, plus grep of its check calls
- `data_descriptors/js/entity.rs` 120–175
- `entities/data_registry.rs` 983–1058
- `sim/.../npc_mounts.rs` 1–150; `sim/scripting_systems/weapon_mounts.rs` 1–175
- `ai/brain_programs/equipment.rs` 15–45
- `postretro/session/mod.rs` 1115–1145; `frame_loop/mod.rs` 925–945; `startup/lifecycle_install.rs` 290–320; `level_load/inputs.rs` 85–110; `main.rs` 10380–10850 (the three dev-mod test heads)
- `content/dev/scripts/equipment-surface.ts` 1–148, plus the import lines of the `.luau` twin and `defenses.ts`

## Reading gaps
- `entity_model.md` §7c lines 71, 102, 106 and 108 were read only to their first 1,200 characters. Line 106 (Equipment and switching) was read in full through a separate grep. Lines 71, 102 and 108 cover stride rate, release exit and clip time, which are not on this flow.
- `networking.md` was not read: load validation never reaches snapshot ordering or version gates.
- Beyond its import lines, `content/dev/scripts/equipment-surface.luau` was not read; the test asserts the two VMs produce equal IR.
- `sim/.../npc_mounts.rs` 150–450 was not read; only the composer was needed.

## What's done well
- Warning dedup keys match the brief exactly: (archetype, set, gear, weapon, socket) for overlaps and (character, item) for unused entries and ignored gear holsters, with tests for each count.
- Socket conflicts are scoped per set, and the tests pin both the inside-a-set rejection and the across-sets acceptance.
- Unresolved weapons are left out consistently across the holstered rule, the overlap warning and the graph checks, while their declared names still count for set-body and reference checks.
- Built-in weapons drop out naturally because their entries carry no prop maps.

## Self-check
Every finding quotes live text at the exact lines I read. Each sequence traces actual callers and installers, the boot upsert and reload dedup paths included. I re-checked the AT-02 scope against the A057 Acceptance row and split off the owner-decision part. No source was modified, and no Cargo build or tests were executed, so this report claims no runtime evidence.

**Memory:** none was used, and nothing new is worth saving.
