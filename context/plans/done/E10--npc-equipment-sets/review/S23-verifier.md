# S23 — Verifier

Reviewer: independent verifier lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths; `git diff 26a1227f8 HEAD` on the four paths is empty).

Contract surface (from triage): Unknown references omit/warn, layer declaration and capacity limits, gear/weapon name collision, built-in and holstered shapes, overlap/unused warning identity and dedup.

## Verdict
approve_after_fixes — For load via `ScriptRuntime::run_mod_init` (`mod_init.rs:174`) and the staged-reload active union, the scoped checks agree layer by layer with the brief, the runtime consumers and the docs:
- Same first-descriptor weapon lookup as sim `resolved_weapon_names` and the AI `EquipmentSnapshot::bind`.
- Same fireability resolver (`resolve_projectile_attack_mode`).
- Same built-in predicate.
- Gear `holstered` is ignored by both the warning and the composer.
- The per-set holstered and gear socket rules match what `compose_carried_attachments` draws.
- Every rejection and warning names what Load rules requires.

There are two should-fix disagreements:
- The A107 file-backed test claims mod-graph validation it never runs.
- The mod-wide mount load rules are never applied to the mesh snapshot that a hot reload defers and the next level install promotes.

## Code findings

### 🟡 Should fix

**S23-CV-01** — `crates/scripting-core/src/runtime/equipment_surface_tests.rs:10`, `:41`, `:55`
- Quoted live text: `fn npc_equipment_file_backed_surface_has_equal_twin_ir_and_valid_mod_graphs()`, `.expect("TS full descriptor union validates")`, `.expect("Luau full descriptor union validates")`.
- The two layers that disagree:
  - The test declaration and its messages claim the descriptor union and mod graphs are validated. The plan echoes this: `plan.md:449` says the test "validates the entire descriptor union"; `:468` calls it an "equality/preflight proof".
  - What the test runs: `run_mod_init_quickjs` (`mod_init_exec.rs:40`) and `run_mod_init_luau` (`:665`) call only `check_entity_defense_references` (`mod_init_exec.rs:342`, `:855`). `check_attack_availability` is called only by the method `ScriptRuntime::run_mod_init` (`mod_init.rs:174`) and by staged preflight (`staged_preflight.rs:16`).
- So the test runs none of these on the A107 fixture (`content/dev/scripts/equipment-surface.{ts,luau}`):
  - `check_equipment_declarations`: same-name set bodies, gear learning, gear/weapon collision, gear mount roles, unused and overlap warnings, gear socket conflicts.
  - The per-set and per-wielded-weapon rest and initial-descent checks.
  - The `wield` and guard reference checks (`attack_availability/references.rs`).
- Sequence: break the fixture's rest or initial availability, or its set identity. For example, give `disarmedKit` an initial attack activity that needs a weapon. The test still passes, because no check runs and the twin IR stays equal.
- Expected vs actual: the test is expected to prove the fixture loads as `content/dev` content. Actually it proves only twin IR equality plus the reader-level local rules.
- By my manual trace, the current fixture does pass `check_attack_availability` under rifleKit, plasmaKit and disarmedKit. Its only other coverage is the `content/dev` `run_mod_init` engine tests in `crates/postretro/src/main.rs` (about lines 10380–10850), which run TypeScript only and skip when `scripts-build` cannot be installed.
- Proposed fix:
  - After both VMs return, assert `crate::runtime::attack_availability::check_attack_availability(&js.entities).is_ok()`, and the same for `luau.entities`. The function is `pub(super)` in `runtime`, so this descendant test can reach it.
  - Alternatively, rename the test so it claims IR equality only. Either way, correct `plan.md:449` and `:468`.

**S23-CV-02** — `crates/scripting-core/src/runtime/staged_preflight.rs:11-17` and `crates/scripting-core/src/runtime/core.rs:219-230` vs the producer rules in `equipment_checks.rs:105-127` and `equipment_checks/mounts.rs:19-113`
- Quoted live text:
  - `validate_life_state_snapshots(incoming, active)?; super::attack_availability::check_attack_availability(active)`
  - `data.replace_entity_types(descriptors);` (`install_deferred_mesh_descriptors`)
- The two layers that disagree:
  - Brief, Load rules (`index.md:77-90`) says "Each of these rejects load": gear `muzzleSocket`, gear `holstered` without `attachments`, per-set different `holstered` models on a socket, two gear items with different models on a socket. The brief (`index.md:72`) also says mount edits, gear's included, "apply at the next level load".
  - Runtime: `defer_visual_asset_descriptor_refreshes` (`visual_deferral.rs:22-31`) restores the old `mesh` into the active union. Only that union reaches these rules. The raw incoming snapshot is stored (`staged_commit.rs:305`, `:388`) and promoted unchecked at the next level install (`lifecycle_install.rs:301-311` → `core.rs:219-230`). Readers apply only local `validate_mounts` and `validate_across_components`, which hold none of these mod-wide role rules.
- Sequence (debug or hot-reload build):
  1. Boot: grunt set `kit` lists gear `[visor, helmet]`. The mesh has `visor → {head: visor.gltf}` and `helmet → {hat: helmet.gltf}`. Mod init passes.
  2. Hot reload edits only the helmet entry to `{head: helmet.gltf}`. The local readers pass. The deferral restores the old mesh, so `check_attack_availability(active)` passes and the reload commits.
  3. The next level load installs the incoming descriptors. A kit-equipped grunt composes visor, then helmet, on `head` (`npc_mounts.rs:127-133`). Helmet silently wins. No rejection naming set, archetype and socket ever happens.
- Expected: the rejection. A fresh boot with the same content rejects at `mod_init.rs:174`, so the session runs content the next boot refuses.
- The same path lets through a gear `{item: visor, muzzleSocket: "head"}` entry (it draws nothing), a gear entry with only `holstered`, and a per-set holstered-model conflict. The unused-entry, gear-overlap and gear-`holstered`-ignored warnings for the new mesh never print either.
- Proposed fix: when the deferral fired, also run the descriptor-only mount and role rules (`check_equipment_declarations` / `mounts::check`) over `incoming_descriptors`, and reject the staged reload on error. Keep the brief's active-union graph judgment unchanged.
- Whether the per-set rest and initial graph checks should also judge the next-level snapshot is listed under Open questions as an owner decision, not part of this fix.

### 🟢 Nits

**S23-CV-03** — `equipment_checks/mounts.rs:43-56` and `:57-113` vs `equipment_checks.rs:36-60` and `:76-78`
- Quoted live text: `if let Some(sets) = descriptor.equipment.as_ref()` and `for entry in descriptor.equipment.iter().flatten()` (no `behavior` filter), vs `.filter(|descriptor| descriptor.behavior.is_some())` and `let Some(graph) = descriptor.behavior.as_ref() else { continue; };`.
- The disagreement: on a descriptor that carries `equipment` without `behavior`, the module behaves inconsistently:
  - It skips set-body identity, gear learning, missing and unfireable warnings, and the gear socket rejection.
  - It still emits unused and overlap warnings and can reject a per-set holstered conflict.
- The brief says such a block "drops". Both readers do drop it (`data_descriptors/js/entity.rs:149-153`, `lua/entity.rs:191-195`), so only natively constructed descriptors reach this case.
- Fix: add the same `behavior.is_some()` guard to both loops in `mounts::check`.

## Comment drift

- 🟢 `docs/weapon-mounts.md:337` and `docs/scripting-reference.md:443-444`, `:463-466` (S01-owned docs, but they are this contract's doc layer)
  - Quoted live text: "Each warning prints once per level load", which covers the table row "An entry no set lists, on an NPC with equipment sets | Warns; never mounts."; and "None repeats within one level load:", which covers "Under `equipment`, a table entry no set lists warns once…" and "Gear covering one of its set's weapon sockets warns once per set, gear, weapon and socket…".
  - Runtime: these warnings come from `mounts.rs:49-55` and `:97-110` inside `check_attack_availability`. That runs at mod init (`mod_init.rs:174`, boot only, from `splash_lifecycle.rs:446`) and on every staged commit attempt (`staged_preflight.rs:16`). A level install runs only `check_weapon_mount_tables` (`lifecycle_world_cpu.rs:589-594`).
  - So they print once per mod load rather than once per level load. Any hot reload mid-level repeats them, even one that only edits weapon damage.
  - The `equipment_checks.rs:83-86` unresolved-weapon and `:99-102` unfireable warnings behave the same way.
  - Fix: say "once per mod load and on each hot reload", or note the exception.
- 🟢 `crates/entities/src/data_descriptors/types/mounts.rs:57-58` (consumer this flow crosses)
  - Quoted live text: "The table entry for `item` (a canonical weapon name), if this character declares one."
  - The scoped checks call `mesh.mount(gear_item)` (`equipment_checks.rs:110`; `mounts.rs:81`).
  - In `validate_mounts`, `:131` "must be a non-empty weapon name", `:138` "repeats weapon `{}`; each weapon takes one entry" and `:179` "for weapon `{}` is empty" call a gear item a weapon. That is an error naming the wrong kind.
  - Fix: use "item" in the doc comment and messages.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/scripting-core/src/runtime/equipment_checks.rs` | +134/−0 | +0/−0 | 1–134 (complete) |
| `crates/scripting-core/src/runtime/equipment_checks/mounts.rs` | +117/−0 | +0/−0 | 1–117 (complete) |
| `crates/scripting-core/src/runtime/equipment_checks/tests.rs` | +554/−0 | +0/−0 | 1–554 (complete) |
| `crates/scripting-core/src/runtime/equipment_surface_tests.rs` | +79/−0 | +0/−0 | 1–79 (complete) |

**Required context read, complete:**
- `context/lib/index.md` 1–216, `development_guide.md` 1–454, `testing_guide.md` 1–272.
- E10 `index.md` 1–425, `research.md` 1–265, `plan.md` 1–625 (four chunks), `proof-map.md` 1–168.
- `entity_model.md` 21–185 (§2–§4) and 321–436 (§7c).
- `scripting.md` §2 33–136; §11 and §12 only the equipment lines 750, 754–755 and 844.
- `resource_management.md` §7 Sockets line 514; `networking.md` equipment lines 375, 1456, 1491 (my surface does not cross the wire).

**Producers and consumers read outside scope:**
- scripting-core:
  - `runtime/attack_availability.rs` 1–355 and `attack_availability/references.rs` 1–82.
  - `runtime/staged_preflight.rs` 1–60, `runtime/staged_commit.rs` 285–335 and the line-388 hit.
  - `runtime/visual_deferral.rs` 1–50, `runtime/core.rs` 210–254.
  - `runtime/mod_init.rs` 150–290, `runtime/mod_init_exec.rs` 30–140, 325–360 and 840–880, `runtime/entity_checks.rs` 1–176.
  - `data_descriptors/js/entity.rs` 140–170, `data_descriptors/lua/entity.rs` 180–205.
- entities:
  - `data_descriptors/types/equipment.rs` 1–294, `data_descriptors/types/mounts.rs` 1–246, `data_descriptors/types/entity.rs` 400–510.
- foundation: `combat/projectile_attack.rs` 1–60.
- sim:
  - `scripting/builtins/npc_equipment.rs` 1–157 (of which 140–150 only partially, inside warn_key) and the `find_descriptor` lines 254–262.
  - `scripting/builtins/npc_mounts.rs` 63–133.
  - `scripting_systems/weapon_mounts.rs` 91–174.
- ai: `brain_programs/equipment.rs` 15–60, `brain_programs/projectile_attacks.rs` 60–140.
- postretro: `startup/splash_lifecycle.rs` 425–460, `startup/lifecycle_world_cpu.rs` 575–600, `startup/lifecycle_install.rs` 290–330, `level_load/inputs.rs` 85–110, plus the `main.rs` dev-mod tests around 10380–10850.
- Content and docs:
  - `content/dev/scripts/equipment-surface.ts` 1–148 and `equipment-surface.luau` 1–154.
  - `docs/weapon-mounts.md` 130–353, `docs/scripting-reference.md` 388–750.

## Reading gaps
None in the scoped files or the required brief, plan, research and proof-map.
- For `scripting.md` §11 and §12, only the equipment lines were read, not the full sections. Those sections govern runtime switching, which this load-check surface does not cross.
- Outside-scope producers and consumers were read only in the ranges listed above.

## Open questions
- **Owner decision.** Should the per-set rest and initial-descent graph checks also judge the next-level (deferred mesh) snapshot? Brief `index.md:51` and A057 deliberately judge only "the descriptors that will run": the active union with kept descriptors and the old `mesh`. So a reload that turns a built-in `muzzleSocket` weapon into a held one can strand an initial descent once the next level installs. A fresh boot would reject the same content.
- The active-union judgment can also reject an edit that is valid on its own. Example: one reload adds `visor` to a set and fixes the old `visor` entry from `muzzleSocket` to `attachments`. `mounts.rs:22-26` rejects against the old mesh. This follows from the owner rule above.
- Under `equipment`, the load-time unfireable warning (`equipment_checks.rs:99-102`) is followed by the AI's own runtime warn-once (`ai/src/brain_programs/projectile_attacks.rs:111-121`, keyed by attack and weapon, not archetype or set). Brief A090 does not say whether the runtime should stay silent when a set warned at load.

## What's done well
- The first-descriptor weapon lookup (`equipment_checks.rs:13-22`) matches sim `resolved_weapon_names` and AI `EquipmentSnapshot::bind` exactly, and has a dedicated test (`tests.rs:157-162`).
- Role recognition (gear name or resolved weapon) cleanly splits the unused warning from the level-install unknown-item warning. The test pins that split: exactly 2 `[Equipment]` warnings, with "unknown" left to the level check.
- Each warning's dedup key matches its brief identity: overlap on archetype, set, gear, weapon and socket; holstered-gear and unused on archetype and item.
- Same-name set bodies are compared before unresolved weapons are omitted, which matches the brief's declaration-vs-effective split.

## Self-check
- Every finding names two disagreeing layers, quotes live text, and gives exact file:line taken from reads in this session.
- S23-CV-02's path was traced from the scoped producer through staged preflight, deferral, storage and install, with each step's code read.
- S23-CV-01's absence of `check_attack_availability` was confirmed by grep over `mod_init_exec.rs` and `types.rs`, plus reading both helper call sites.
- I did not re-report any already-resolved finding.
- No tests or Cargo were run, and I make no runtime claim. No files were edited or written.
