# S19 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths; `git diff 26a1227f8..HEAD` on the scoped and cited files is empty).

## Verdict
**approve_after_fixes.** The reload planner keeps its main promises. A surviving declaration is never re-equipped: `plan_equipment` returns early when the entity was declared and still is, at equipment.rs:23-25. Adding or removing `equipment` and repointing an archetype without `equipment` each go through one atomic action, applied before the component replaces. The original spawn provenance (seed, key, spawner) is never written. Overrides are applied before the kept value clamps, by feeding the pending or current items into `effective_health`. Moving the movement, presentation and combat builders into child modules changed no behaviour. Every ordering and boundary probe I ran held, except one: a worn capacity override above 1.0e6 is clamped on every hot reload. Spawn and runtime `equip` deliberately accept such overrides without a ceiling, so the reload path disagrees with them and breaks the owner contract "capacity overrides stay applied".

## Code findings

### 🟡 Should fix

**S19-AT-01** — `crates/scripting-core/src/refresh_plan/equipment.rs:180-182`
```rust
entry.capacity = postretro_foundation::NumberOrIr::Literal(
    capacity.min(f64::from(f32::MAX)) as f32,
);
```
This override is then rebuilt through `DefenseLayersComponent::refreshed` → `from_descriptor`. That calls `literal_or(&entry.capacity, 0.0, LAYER_CAPACITY_RANGE)` (`crates/entities/src/components/defense_layers.rs:98`), and `LAYER_CAPACITY_RANGE = (0.0, 1.0e6)` (`crates/foundation/src/defense.rs:13`). For a kept literal layer, `refreshed` then runs `layer.value = layer.value.min(layer.capacity)` (`defense_layers.rs:207`).

- **Why a large override is legal.** Set overrides are deliberately "finite nonnegative literals without a new ceiling" (`entities/.../types/equipment.rs:232-240` accepts 1.0e300). Spawn applies them through `layer_capacity(v) = v.min(f32::MAX) as f32` with no range clamp (`sim/src/scripting/builtins/npc_equipment.rs:152-154`, `data_archetype/materialize.rs:158-159`). The equip apply does the same (`sim/src/sim/npc_equipment.rs:139-158`). The spawn test pins 1.0e300 → `f32::MAX` (`sim/.../npc_equipment/tests.rs:338`).
- **Input sequence:**
  1. An archetype declares armor at base 0 and a set with `layers: [{ layer: armor, capacity: 2000000 }]`.
  2. A placement keyed to that set spawns with armor 2e6/2e6.
  3. Any staged hot reload commits, even an edit to an unrelated descriptor. `plan_existing_descriptor` re-plans Health, and so the layers, for every live entity on every reload (`refresh_plan.rs:343-350`, `489-491`).
- **Expected** (Decision "Hot reload never re-equips … applies the instance's capacity overrides before kept values clamp"; A081 "their capacity overrides stay applied, and each layer keeps its value"): armor stays 2e6/2e6.
- **Actual:** armor becomes 1e6/1e6, and nothing ever restores it:
  - `defense_parameters` returns early for literal-bound descriptors and skips capacity evaluation for overridden layers (`sim/src/sim/defense_parameters.rs:383-399`, `468-472`).
  - A later `equip` to the same set sees `1e6 != layer_capacity(2e6)` and refills to 2e6. So the value depends on whether a reload happened in between.
- **Same bug on the addition path.** `fill_added_capacities` compares against the clamped capacity (`equipment.rs:219-225`), so adding `equipment` on reload gives 1e6 where spawn gives 2e6. That breaks "equips each live instance as at spawn".
- **Proposed fix.** Apply worn overrides after `refreshed` builds the base stack. For each overridden layer, set `capacity = layer_capacity(override)` (the same unclamped conversion spawn and equip use) and `value = live_value.min(capacity)` from the live layer. Then run `fill_added_capacities`. An alternative is to give `refreshed` an override map that bypasses `literal_or`'s range. Add a regression that mirrors the spawn boundary test at reload (1.0e300 override, unrelated edit, capacity and value still `f32::MAX`), plus one on the addition path.

## Comment drift

- 🟢 `crates/scripting-core/src/refresh_plan/combat.rs:2`, `movement.rs:2`, `presentation.rs:2`: "`//! See: context/lib/scripting.md §2 (Hot reload).`". `scripting.md` §2 (Context Model, lines 33-136) has no Hot reload subsection. The reload contracts these builders follow are in `entity_model.md` §2 (Defense layers and damage types, Equipment sets) and `scripting.md` §11 (Defense layers) and §12 (life-state reload). Point each header at the section that governs that builder.
- 🟢 `crates/scripting-core/src/refresh_plan/combat.rs:6-8`: "Defense layers ride with health: rebuild them by layer name, keeping values, last good parameters and the last-hit stamp; add a layered component the edit introduced, or remove one it dropped." The function now also applies worn or staged capacity overrides before the clamp (`effective_health`). On a reload that adds `equipment`, it fills layers whose capacity changed (`fill_added_capacities`), so those values are not kept. The doc should mention both.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/refresh_plan.rs | +251/−444 | +0/−0 | 1-559 and 2150-2356 in full. Whole baseline diff read: every added and removed line, including all moved bodies and the `equipment: None` fixture edits. |
| crates/scripting-core/src/refresh_plan/combat.rs | +109/−0 | +0/−0 | 1-109 (whole file) |
| crates/scripting-core/src/refresh_plan/equipment.rs | +227/−0 | +0/−0 | 1-227 (whole file) |
| crates/scripting-core/src/refresh_plan/movement.rs | +149/−0 | +0/−0 | 1-149 (whole file); compared line by line with the removed parent body |
| crates/scripting-core/src/refresh_plan/presentation.rs | +209/−0 | +0/−0 | 1-209 (whole file); compared with the removed parent bodies (only `pub(super)` and signature wrapping differ) |

**Required context read:**
- `context/lib/index.md` 1-216, `development_guide.md` 1-454 and `testing_guide.md` 1-272, all in full.
- E10 `index.md` 1-425, `research.md` 1-265, `plan.md` 1-625 and `proof-map.md` 1-168, all in full.
- Routed sections:
  - `entity_model.md` 21-185 (§2 Components incl. Weapon mounts, Equipment sets, Defense layers; §3; §4 incl. Equipment selection) and 321-436 (§7c in full).
  - `scripting.md` 33-136 (§2 in full), 690-764 (§11 in full), 805-848 (§12 Entity addressing incl. equipment steps) and 894-921 (§12 life states, NPC reload, Assist head).
  - `networking.md` 366-379 (metadata validity gates incl. NPC carried equipment).
  - `resource_management.md` 496-541 (§7 in full).

**Producers and consumers read outside the scope:**
- `crates/entities/src/registry/npc_equipment.rs` 1-347 (canonical storage, declared flag, revision, incarnations, warn-once table).
- `crates/entities/src/registry/npc_equipment/switching.rs` 1-321 (cancel, operations, mount-change list).
- `crates/entities/src/components/defense_layers.rs` 1-260 and 458-463 (`refreshed`, `literal_or`, settle and refill).
- `crates/foundation/src/defense.rs` 13 and 284-286.
- `crates/foundation/src/data_descriptors/types/behavior/recursive.rs` 200-224 (`attack_weapons`: sorted and deduplicated).
- `crates/entities/src/data_descriptors/types/mounts.rs` 40-70 (`is_builtin_weapon`).
- `crates/entities/src/data_descriptors/types/equipment.rs` 225-260.
- `crates/sim/src/scripting/builtins/npc_equipment.rs` 1-158 (spawn parity: key, draw seed, resolved weapons, built-in fallback, warn tuple).
- `crates/sim/src/scripting/builtins/npc_equipment/tests.rs` 330-393.
- `crates/sim/src/scripting/builtins/data_archetype/materialize.rs` 55-90 and 140-175.
- `crates/sim/src/sim/npc_equipment.rs` 110-175 (equip apply).
- `crates/sim/src/sim/defense_parameters.rs` 380-410 and 455-490.
- `crates/scripting-core/src/runtime/staged_commit.rs` 250-499 (plan over the post-deferral `next_descriptors`, apply, and rejection on apply error).
- `crates/scripting-core/src/runtime/visual_deferral.rs` 1-141.
- `crates/scripting-core/src/runtime/staged_preflight.rs` 70-160 and `runtime/data_script.rs` 85-130: the other consumers of `DescriptorRefreshAction`; both ignore the new variant correctly.
- `crates/entities/src/registry/npc_lifecycle.rs` 70-76 (`is_npc`).
- grep: `install_npc_equipment` has one production caller (`equip_at_spawn`), which netcode does not reach.

**Probes traced with no finding:**
- **Spawn and reload parity:** the same `equipment_draw_index(draw_seed, weights)`, the same first-descriptor rule for resolved weapons, the same set-`wield` and built-in fallback, and the same warn-once tuple (owner, archetype, key, declared). A repoint of an archetype without `equipment` therefore does not warn a second time.
- **Spurious repoint:** none, because `attack_weapons` is sorted.
- **Built-in detection** reads the post-deferral mesh, so the rig is the one loaded with the level.
- **Removal mid-switch:** the switch cancels, the hand moves to the first weapon not built into the rig, gear and overrides drop, and values clamp to base.
- **Addition with a new expression layer:** it keeps its deferred `Fill`.
- **Unchanged capacity on addition:** the layer keeps its value.
- **Plan-time read:** planning only reads the registry. The equipment action is applied before the Health and DefenseLayers replaces that were computed from the same pending items. Removes are preflighted before any write.
- **Unknown key on a spawner copy:** it warns once per owner, and a despawned spawner id falls back to the id label without a panic.
- **No new switch or wield action on a connected client:** clients have no carried-state entries, so `plan_equipment` returns early.

## Reading gaps
- Unchanged test bodies at `refresh_plan.rs` 560-2149 were not read line by line. Every changed line in that range (the `equipment: None` fixture fields) was reviewed through the baseline diff.
- `scripting.md` §12 lines 765-804, 849-893 and 922-935, and the rest of `networking.md` (including §Version gates and snapshot ordering) were not read. This flow does not cross the wire codec, snapshot ordering or reaction dispatch. The equipment metadata gate it feeds (lines 366-379) was read.
- The AI and sim consumers of the `CancelSwitch` operation and the mount-change drain after reload were not traced beyond the registry API. They belong to slices S21 (staged commit) and S14 (reload proofs).

### Open question (not a finding)
- A hot reload that adds or removes `equipment` also re-equips an NPC whose death has settled (a corpse). `plan_equipment` has no settled-death check, so the corpse's carried items and gear change and its mounts recompose. The Decision says such a reload "equips each live instance", and that "A corpse keeps its carried weapons, wielded weapon and worn gear". Runtime `equip` explicitly skips settled subjects. Whether a corpse counts as a "live instance" for the reload exceptions is an **owner decision**; the brief does not settle it.

## What's done well
- The registry's declared flag makes "never re-equip a surviving declaration" structural: one early return, with no diffing of set bodies. Edits to a set cannot reach live instances.
- Spawn provenance is immutable on the reload path. `replace_npc_equipment_items` keeps weapon incarnations by name, so a kept weapon keeps its live resources and a removed-then-re-added one arrives fresh.
- Staged items are routed through `pending_items` into `effective_health` and `fill_added_capacities`, so the layer rebuild sees the post-reload overrides before the kept-value clamp, all without mutating the registry during planning.
- The extracted builder modules are byte-faithful moves.

## Self-check
- Each finding cites live file:line with quoted text and was cross-checked against producer and consumer source: the spawn, equip and per-tick paths, `literal_or`, and `LAYER_CAPACITY_RANGE`. The spawn boundary test and the schema test both confirm that overrides above 1e6 are intended.
- The finding does not propose changing any Decision or Acceptance row; it restores the stated contract.
- The corpse question is filed as an owner decision, not a fix.
- No tests, builds or Cargo commands were run. No runtime evidence is claimed, and no file was written or edited.
