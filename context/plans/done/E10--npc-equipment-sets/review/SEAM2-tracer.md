# SEAM2 — Seam Tracer
Reviewer: independent tracer lens (opus); HEAD efc8661f7 at start, 568105a at delivery (the overlay was committed during the review; cited lines re-checked at 568105a); target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

## Verdict
approve_after_fixes. The staged reload path is ordered correctly from end to end:
- Visual deferral runs before the preflight, so availability and mount checks see the deferred old mesh.
- `validate_descriptor_snapshots(incoming, active)` checks declarations on the incoming descriptors and graphs on the active union.
- The refresh plan is built from the active union before `replace_entity_types`, and applied before the snapshot set and store reconcile.
- The app then reinstalls defense parameters, refreshes the spawner and drains mount changes only under runtime spawn authority.
- The AI sees the result on its next tick through `programs.sync` → `weapons.sync` → `begin_tick` → `refresh_equipment_state` (crates/ai/src/lib.rs:642-651). The weapon controller keys on graph Arc, generation, equipment revision and life_revision, so a reload-time item replace or `CancelSwitch` is picked up before the first readiness or burst decision.

The one remaining defect is a producer/consumer mismatch. The refresh plan computes legacy (no-`equipment`) carried weapons from the new descriptor's graph. The AI keeps firing the retained spawn-time graph and resolves attacks by stable alias. The plan and the AI therefore disagree whenever an attack key is renamed, removed or added, or `behavior` is dropped. It does not abort anything, but it silently disarms live NPCs, and the staged preflight does not catch it, because the preflight checks the new graph (the open owner question Q5).

## Code findings

### 🟡

**SEAM2-ST-01 — crates/scripting-core/src/refresh_plan/equipment.rs:101-120** (owner decision interaction: Q5 "live retained graph not checked" and Q3)

Live text:
```
    } else {
        warning = current.spawn().key.clone();
        let carried_weapons: Vec<_> = descriptor
            .behavior
            .as_ref()
            .map(|graph| {
                graph
                    .attack_weapons()
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
            .unwrap_or_default();
        let wielded_weapon = carried_weapons.iter().find(|name| !builtin(name)).cloned();
```
`descriptor` here is the incoming or active descriptor (planned from the active union in `plan_descriptor_refresh`).

The consumer resolves differently:
- The AI never reseats a live brain on reload; it keeps the retained graph (`brain_programs.rs` sync).
- It resolves each retained attack key by alias: `live.and_then(|live| live.attacks.get(name)).or_else(|| graph.attacks.get(name))` (crates/ai/src/brain_programs/projectile_attacks.rs:135).
- Availability requires `wields_weapon(resolved.canonical_weapon_name())` (projectile_attacks.rs:141-147).
- Once registry entries exist, `wields` and `carries` read the canonical `carried` list (crates/ai/src/brain_programs/equipment.rs:108-126).
- The AI's own implicit list already uses the retained-keys-plus-alias rule (equipment.rs:50-58). The refresh plan's list does not.

Sequence (a), an attack renamed on a legacy archetype:
- Before: archetype `grunt` has no `equipment`; `behavior.attacks = { shot: { weapon: "rifle" } }`. A live grunt spawns and `equip_at_spawn` installs carried=[rifle], hand=rifle.
- Mod edit and hot reload (TS or Luau): `attacks = { blast: { weapon: "plasma" } }`.
- The staged preflight checks graphs on the active union, sees `blast`→plasma, and passes.
- `plan_equipment` takes the legacy branch. Items [rifle] differ from [plasma], so it pushes `NpcEquipment` with carried=[plasma], wielded=plasma.
- On the next AI tick, the retained graph has only `shot`. `effective_attack` finds no `shot` in the live graph, falls back to retained `shot`→rifle, and `carries("rifle")` is false. So `shot` is unavailable, and `blast` is not in the retained graph.
- Expected: either (i) the live NPC keeps firing what its retained graph can resolve (the pre-E10 behavior and the documented intent "an edited attack weapon is carried and wielded with no switch"), or (ii) the preflight rejects the reload.
- Actual: the live grunt can never attack again. Engaged rows that require `shot` strand, the netcode capture publishes carried=[plasma], and remote mounts show a plasma rifle the NPC cannot fire.

Sequence (b), `behavior` removed:
- Reload drops `behavior` (so no `equipment` either). The live grunt keeps its Brain component, `is_npc` stays true, and it has registry entries.
- `plan_equipment` legacy branch: `descriptor.behavior` is None, so carried=[] and wielded=None. Live grunts are disarmed.
- In the same commit, `refresh_npc_descriptors` (crates/sim/src/spawner.rs:133-139) deliberately keeps the level-resolved cached entry: `Some(active) if descriptor_materializes_ai_enemy(active)` fails, and only `cached.life_states = None` changes. Grunts the spawner creates after the reload are therefore still armed with the old graph and old carried weapons.
- Expected: live and new copies agree (both keep the old retained-graph arms until level load, matching the FX4 spawner policy).
- Actual: within one reload, live NPCs are disarmed while new spawns are armed.

Sequence (c), an attack added beside the retained one (a softer case): new `attacks = { shot: rifle, zap: arc }`. Carried becomes [arc, rifle] and wielded is the first non-builtin in sorted order (arc). Retained `shot` → rifle is carried but not in hand, so the NPC has to switch before it can fire again. That contradicts the doc's "wielded with no switch". This case is tolerable but shows the same mismatch.

Proposed fix: derive the legacy-branch carried list from the live entity's retained graph with alias resolution, which is the same rule `EquipmentSnapshot::bind` uses for `implicit`. Iterate over the retained graph's attack keys, resolve each with `live.attacks.get(name).or(retained.attacks.get(name))`, collect the weapons, sort and dedup, and filter by `weapon(...)` resolution. This needs the retained graph reachable from the registry (the Brain component holds the program Arc; otherwise expose the spawn-time graph through the canonical carried state). At minimum, when the new descriptor has no `behavior`, skip the legacy re-derive entirely to match the spawner's FX4 retention. Add a staged-path test for each of (a) and (b) beside the existing `staged_commit_rebinds_marked_npc_mounts_without_a_fixed_tick`. Alternatively, if the owner answers Q5 by having the preflight reject reloads that strand retained graphs, then (a) becomes a refusal and only (b) needs the code fix. Route this through the owner question rather than choosing silently.

## Comment drift
- crates/scripting-core/src/refresh_plan/equipment.rs:13-16: "An archetype without `equipment` repoints to its graph's attack weapons, so an edited attack weapon is carried and wielded with no switch." The comment does not say which graph. The code reads the incoming graph, while the AI fires the retained one, so the "no switch" promise only holds when attack keys are unchanged (see ST-01). Reword once ST-01 is decided.

## Coverage
Baseline = cfbcaad14..26a1227f8; Overlay = 26a1227f8..568105a (the overlay that was uncommitted during the review, committed at 568105a).

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/runtime/staged_commit.rs | +499/-0 | +5/-4 | 1-501 |
| crates/scripting-core/src/runtime/staged_preflight.rs | +9/-0 | +5/-3 | 1-157 |
| crates/scripting-core/src/runtime/visual_deferral.rs | +141/-0 | +7/-8 | 1-141 |
| crates/scripting-core/src/runtime/attack_availability.rs | +355/-0 | +242/-100 | 1-499 |
| crates/scripting-core/src/refresh_plan.rs | +251/-444 | +122/-10 | 1-534 (tests 534-2468 not read) |
| crates/scripting-core/src/refresh_plan/equipment.rs | +227/-0 | +98/-33 | 1-292 |
| crates/scripting-core/src/refresh_plan/combat.rs | +109/-0 | +11/-8 | 1-112 |
| crates/entities/src/registry/npc_equipment.rs | +347/-0 | +7/-13 | 1-341 |
| crates/entities/src/registry/npc_equipment/switching.rs | +321/-0 | +13/-6 | 1-328 |
| crates/ai/src/weapon_controller/switching.rs | +197/-0 | 0 | 1-197 |
| crates/ai/src/weapon_controller/lifecycle.rs | +240/-0 | 0 | 1-240 |
| crates/ai/src/brain_programs/equipment.rs | +207/-0 | 0 | 1-207 |
| crates/ai/src/brain_programs/projectile_attacks.rs | +29/-20 | +2/-2 | 1-149 |
| crates/sim/src/scripting/builtins/npc_equipment.rs | +157/-0 | +5/-0 | 1-162 |
| crates/sim/src/sim/npc_equipment.rs | +174/-0 | 0 | 1-174 |
| crates/sim/src/spawner.rs | +64/-31 | +37/-6 | 122-143 plus the overlay diff |
| crates/sim/src/sim/defense_parameters.rs | +17/-7 | 0 | 330-500 plus the diff vs cfbcaad14 |
| crates/sim/src/sim/weapon_stage/switching.rs | +75/-0 | 0 | 1-75 |
| crates/sim/src/scripting/builtins/npc_mounts.rs | +258/-14 | +4/-2 | 1-452 |
| crates/postretro/src/startup/staged_manifest_lifecycle.rs | +9/-1 | +75/-2 | 1-489 plus the overlay diff |
| crates/netcode/src/replication/capture.rs | +296/-0 | +13/-9 | 1-300 |

Required context read completely: context/lib/index.md, development_guide.md, testing_guide.md; E10 index.md, research.md, plan.md (1-625), proof-map.md (1-168); review/triage.md, ledger.md, fix-queue.md; scope.json.

Routed contracts read:
- entity_model.md 21-185 and 321-435
- scripting.md 33-135 and 690-935
- networking.md 337-382 and 1313-1457
- resource_management.md 496-541

Producers and consumers read outside the scope list:
- crates/ai/src/lib.rs 625-664 (AI tick order)
- crates/ai/src/brain_programs.rs 205-350
- crates/sim/src/sim/weapon_stage.rs 20-64
- crates/sim/src/sim/weapon_stage/state.rs 320-369
- crates/entities/src/registry/npc_lifecycle.rs 70-76
- foundation recursive.rs 214-223 (`attack_weapons`)

## Reading gaps
- crates/scripting-core/src/refresh_plan.rs 534-2468 (tests): I can't say which of ST-01's sequences are already pinned or contradicted by a test.
- equipment_checks.rs, equipment_checks/mounts.rs, attack_availability/references.rs, entity_checks.rs (the preflight helpers called from attack_availability.rs): I relied on their call sites.
- The AI compute/graph_eval readiness and burst consumers beyond the sync, equipment snapshot and switching code (S03/S04/S07 internals).
- Netcode client-side attachment apply and remote materialize (S12/S27 client half). I read only the host capture.
- The S13/S14 test files.
- The S16/S17 SDK/TS and Luau lowering entry files. I traced from the staged commit inward and assumed the lowered `equipment` and `behavior` shape matches the scripting.md §11-12 contracts.

## What's done well
- The gate order in the staged commit (deferral before validation, plan before replace) keeps availability and mount checks on the deferred mesh and the effective descriptor set.
- Equipment refresh is staged as an exception action and applied as one cancel, replace and declare step with a revision bump. The AI and capture observe it through revision keys alone; there is no extra cadence coupling.
- `CancelSwitch` on an idle weapon is harmless (weapon_stage/switching.rs only touches Lowering and Raising), and a missing outgoing or target weapon degrades to an immediate swap or a cancel instead of aborting.
- Worn-capacity overrides are applied literally before refresh, re-applied after it unclamped, and skipped by the sim's capacity evaluation, so expression bases cannot overwrite equipped layers.
- The spawner's FX4 retention (spawner.rs:133-139) is a careful no-prop-source guard. ST-01 asks the refresh plan to follow the same policy.

## Self-check
- I made no edits, created no files and spawned no agents.
- I ran no Cargo commands, builds or tests. All claims come from static reading, and none rests on runtime evidence.
- The overlay was committed concurrently (HEAD efc8661 → 568105a, clean tree). The cited lines for equipment.rs, spawner.rs, brain_programs/equipment.rs and projectile_attacks.rs were re-checked at 568105a.
- I did not re-report findings already resolved or queued (S01-CV-01, S02-HD-01/02/03, S03-HD-01/02, S03-CT-CD01, S04-CT-01, S15-CT-01, S19-AT-01, S22-CT-01/02, S23-CV-02, S24-CT-01/S28-AT-01, S27-CT-01/02, owner Q3/Q4/Q5/Q7/Q8). ST-01 is new, and I cross-referenced Q3 and Q5.
- I used nothing from memory.
