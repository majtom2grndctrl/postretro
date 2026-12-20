# S22 — Tracer

Reviewer: independent tracer lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none: `git diff --stat 26a1227f8..HEAD` on the three paths is empty).

## Verdict
**approve_after_fixes.** Every changed line in scope is correct.
- `types.rs` drops 170 lines: `check_entity_defense_references`, `check_attack_mode_declarations`, `check_guard_layer_reads` and `check_guard_attack_turn_reads`. Their bodies are byte-identical in `entity_checks.rs:7-175`.
- The new `pub(crate) use super::entity_checks::check_entity_defense_references` (`types.rs:13`) keeps working for all callers: `mod.rs:33` → `mod_init_exec.rs:36,342,855` and `staged_manifest.rs:795,1219`.
- The `#[cfg(test)]` import (`types.rs:15`) feeds the retained tests at `types.rs:860,909`, which reach it through `super::`.
- `visual_deferral.rs:4-141` matches baseline `core.rs:29-174` exactly apart from the visibility change. It is gated `cfg(debug_assertions)` both at the module (`mod.rs:19-20`) and on each item. It has one production consumer (`staged_commit.rs:20,306-307`) and test consumers (`core.rs:21-22` under `cfg(all(test, debug_assertions))`, and `weapon_mount_reload_tests.rs:182` via `use super::*`).
- The two test-fixture additions are correct defaults.

Tracing the deferral output on into its E10 consumers, `validate_descriptor_snapshots` → `check_attack_availability(active)` (`staged_preflight.rs:11-17`), turned up two places where E10 rejects a reload. In both, the reason comes from the retained or deferred part of the union, not from what the author wrote, and the diagnostic does not say so. The fixes belong in S20 files. One of them may need an owner ruling on scope.

## Code findings

### 🟡 Should fix

**S22-CT-01 — `crates/scripting-core/src/runtime/equipment_checks.rs:36-48`.** Live text: `validate_equipment_set_bodies(entities.iter().filter(|descriptor| descriptor.behavior.is_some()).flat_map(...)`. The error comes from `crates/entities/src/data_descriptors/types/equipment.rs:133`: `"equipment set `{}` has different bodies on archetypes `{first_owner}` and `{owner}`"`.
- Producer: `visual_deferral.rs:95-118`. A removed descriptor with `old.mesh.is_some()` is put back whole by `next_descriptors.push(old.clone())`, including its old `equipment` and `behavior`.
- Sequence:
  1. The level is loaded with `grunt` and `officer`. Both have a mesh and behavior, and both list `rifleKit { weapons: [rifle] }`.
  2. A hot reload deletes `officer` from `entities` and edits `rifleKit` to `{ weapons: [rifle], gear: [visor] }`. Only `grunt` lists it now, so the incoming snapshot has one body and is valid.
  3. `staged_commit.rs:306-307` runs the deferral, which appends `officer` with the old `rifleKit` body.
  4. `staged_commit.rs:311` → `staged_preflight.rs:16` → `attack_availability.rs:14` → `equipment_checks.rs:36` finds two bodies named `rifleKit` (grunt new, officer old) and returns an error.
  5. `staged_commit.rs:322-329` returns `Rejected`.
- Expected: the reload commits.
  - Sets are inlined per archetype and resolved per subject's own archetype at apply (`crates/sim/src/sim/npc_equipment.rs:26-37`) and at spawn (`crates/sim/src/scripting/builtins/npc_equipment.rs:52`). A kept `officer` running its old body next to `grunt`'s new body is therefore unambiguous at runtime.
  - The brief's load rule covers "two sets of one name whose bodies differ, anywhere in the mod". The kept descriptor is no longer in the mod.
  - The brief says reload checks judge kept descriptors only under "Graph checks read availability", not for the set-name rule.
- Actual: the reload is rejected, naming an archetype the author just deleted. Unlike the life-state precedent at `staged_preflight.rs:47-53` ("retained from the previous snapshot until the next level load … reload the level to drop retained descriptors"), the message does not mention retention.
- No test covers this. `npc_equipment_load_checks_shared_set_bodies_in_the_effective_union` (`equipment_checks/tests.rs:208`) uses no kept descriptor.
- Proposed fix: run the same-name body comparison over the authored `incoming` snapshot, which `validate_descriptor_snapshots` already receives. Alternatively, skip it or label it for descriptors kept only by deferral, using the life-state wording. If the intent is that kept archetypes always count, that is an owner decision on the load rule's scope.
- The gear/weapon name collision check (`equipment_checks.rs:61-72`) can fail the same way: a kept removed weapon collides with a gear item of the same name added in the same reload.

**S22-CT-02 — `crates/scripting-core/src/runtime/attack_availability.rs:19-21`.** Live text: `descriptor.validate_across_components().map_err(|error| error.to_string())?;`, run on the post-deferral union. In that union `mesh` is the deferred **old** block (`visual_deferral.rs:23-32`, `next.mesh = old_mesh`), while `behavior` and `equipment` are **new**.
- Sequence:
  1. Archetype `brute` has the mesh state `slam` with `loop: false`.
  2. A reload sets `passes: 3` on the `slam` release and also sets `mesh.animations.slam.loop: true`.
  3. The incoming per-entity reader passes, because its mesh and behavior agree.
  4. The deferral restores the old mesh because the mesh changed.
  5. `validate_across_components` → `repeating_releases_loop` (`crates/entities/src/data_descriptors/types/entity.rs:476,487-505`) fails with "...does not loop; ... set `loop: true` on `components.mesh.animations.slam`".
  6. The reload is `Rejected` at `staged_commit.rs:322-329`.
- Expected:
  - Baseline `cfbcaad14` `core.rs:686-697` ran only the life-state checks on the union, so this reload committed.
  - `entity_model.md:422` says "a reload that adds or removes `repeat` takes effect on the next spawn".
  - The brief only makes graph checks (availability) judge deferred `mesh` blocks.
- Actual: a cross-component rule that is not part of E10 now rejects on the mixed union, and its message tells the author to make an edit they already made.
- `equipment_checks/mounts.rs:64-77` behaves the same way. Example: a reload adds `pistol` to a set and moves pistol's `holstered` map off a shared socket in the same mesh edit. It is rejected as "put different holstered models on socket" against the old table, with no mention of deferral.
- Proposed fix: on the staged union, run only the availability rules the brief names (one-wieldable/built-in and per-set/per-hand availability). Keep `repeating_releases_loop` and the other mesh-vs-behavior rules on incoming only. Otherwise, add deferral context to these diagnostics. Whether rules outside E10 judge the union at all is a scope question for the owner.

### 🟢 Nits

**S22-CT-03 — `visual_deferral.rs:62-65`:** `} else if let Some(next_weapon) = next.weapon.as_mut() { next_weapon.resolution = ...Hitscan; next_weapon.projectile = None; }`.
- The deferral turns a weapon newly added in a reload (`old_descriptor` is `None`) into hitscan with no projectile. This is existing, contracted behavior (`resource_management.md` §8.2, Debug descriptor reload).
- With E10, if that weapon is listed in a set:
  - `equipment_checks.rs:99-102` warns "is unfireable by AI in its selected mode; unavailable".
  - If its attack is a rest's only exit, `attack_availability.rs:216-218` rejects with "rest … has no available way out while wielding `<weapon>`".
- Neither message says the projectile is deferred to the next level load. The only clue is the separate deferral warning at `visual_deferral.rs:39-41`.
- Suggest naming the deferral in the E10 messages for kept or deferred weapons.

## Comment drift
- 🟢 `crates/scripting-core/src/runtime/visual_deferral.rs:2`: "See: context/lib/scripting.md (Hot reload)." scripting.md has no Hot reload section (headings §1–§14). The deferral contract lives in `resource_management.md` §8.2 (Debug descriptor reload).
- 🟢 `crates/scripting-core/src/runtime/weapon_mount_reload_tests.rs:1-3`: "The load rules check the incoming descriptors, not the deferred active set (E21 row L4)". Since E10, `staged_preflight.rs:16` runs mount-related load rules on the deferred active set: `validate_across_components`'s one-wieldable/shared-socket rule, per-set holstered collisions and the gear-socket rules (`equipment_checks/mounts.rs`). Narrow the comment to the E21 table rename it actually covers.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/runtime/types.rs | +4/−170 | +0/−0 | 1–969 (whole file) plus the full baseline diff |
| crates/scripting-core/src/runtime/visual_deferral.rs | +141/−0 | +0/−0 | 1–141 (whole file); `diff` against baseline core.rs:29–174 |
| crates/scripting-core/src/runtime/weapon_mount_reload_tests.rs | +2/−0 | +0/−0 | 1–189 (whole file) |

**Required context read in full:**
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md`.
- E10 `index.md` (1–425), `research.md` (1–265), `plan.md` (1–625), `proof-map.md` (1–168).

**Routed contracts, partial reads:**
- `entity_model.md` 55–56, 60–104, 112, 116, 414, 422, 426 (weapon vocabulary and mounts, equipment sets, defense-layer reload, §7c release `repeat` reload and equipment).
- `resource_management.md` §7 (496–541) and §8.2 (545–565).
- `scripting.md` 120–140 and the hot-reload lines 133, 188, 900, 913, plus the heading inventory.

**Producers and consumers read outside scope:**
- `runtime/entity_checks.rs` 1–175.
- `runtime/staged_commit.rs` 1–499.
- `runtime/staged_preflight.rs` 1–154.
- `runtime/core.rs` 1–60.
- `runtime/mod.rs` 1–39.
- `runtime/attack_availability.rs` 1–270.
- `runtime/attack_availability/references.rs` 1–83.
- `runtime/equipment_checks.rs` 1–135.
- `runtime/equipment_checks/mounts.rs` 1–117.
- `runtime/equipment_checks/tests.rs` 1–76 and 200–225.
- `runtime/mod_init.rs` 140–200.
- `entities/.../types/entity.rs` 430–520.
- `entities/.../types/equipment.rs` 100–200.
- `sim/src/sim/npc_equipment.rs` 20–50.
- `foundation/.../combat/weapon_validation.rs`, grep for resolution/projectile rules (84–112).
- Baseline `cfbcaad14:runtime/core.rs` 1–175 and 676–712.
- Grep inventories of every caller of the moved symbols, and of `pellet_count`.

## Reading gaps
- `runtime/core.rs` 61–1913 was not read. The deferral unit tests at 1380–1540 consume the moved function but are outside scope, and they are not part of the production flow.
- `attack_availability.rs` 271–355 (unit tests) was not read.
- `networking.md` was not read: the deferral is host-local scripting and crosses no snapshot or version gate.
- The remaining sections of `scripting.md` §2/§11/§12 and `entity_model.md` §4/§7c were not read beyond the lines listed, because the flow does not cross them.

## What's done well
- Both moves are exact, so the commit preserves behavior.
- Ordering in the staged commit is sound. Interning runs before the deferral, so kept and restored weapons carry stable mode numbers. The deferral runs before every preflight, so judgment happens on the post-deferral union before any live write. Raw-incoming availability is never checked, so A057's "turned hitscan commits" holds.
- The incoming snapshot is captured before the deferral, which keeps the next-level snapshot authored.
- The removed-descriptor rule (`mesh` or weapon `viewmodel`/`projectile`) matches the brief's reload Decision word for word.
- Hitscan forbids `projectile` (`weapon_validation.rs:107-111`), so every change to hitscan goes through the projectile-restore branch, as A100 needs.

## Self-check
- Each finding cites live file:line, quoted text, a concrete input sequence, the expected result and the actual result.
- The scoped-line verdicts rest on a mechanical `diff` against the baseline and on reading every call site.
- CT-01 and CT-02 are traced from source. Neither was reproduced by running anything.
- No tests or Cargo were run. No files were written.
- A pre-existing deferral quirk outside E10 is not reported as a finding: a player hitscan weapon with `pelletCount > 1` turned back to projectile keeps `pelletCount`. AI uses 1 (`ai/src/brain_programs.rs:654`).
- No memory was used.
