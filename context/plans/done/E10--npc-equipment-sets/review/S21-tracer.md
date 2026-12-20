# S21 — Tracer

Reviewer: independent tracer lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths).

## Verdict
**approve_after_fixes.**

The extractions out of `core.rs` are faithful:
- `commit_staged_manifest_result` → `staged_commit.rs`: one call change.
- `defer_visual_asset_descriptor_refreshes` / `projectile_presentation_asset_paths` → `visual_deferral.rs`: visibility only.
- `validate_live_brain_faction_seed_compatibility`: stays in `core.rs`, visibility only.
- The entity checks → `entity_checks.rs`: visibility only.

Every staged validation runs before the first live write: `stamp_attack_mode_numbers` stays the only pre-existing, documented exception. Refresh planning is read-only. Staged overrides reach the defense-layer rebuild before its clamp.

Two seams on the traced path disagree about which descriptor list is judged versus which list runs:
1. Boot judges the raw manifest, while runtime and reload use the de-duplicated list.
2. A staged reload judges only the active union, whose `mesh` is the deferred old mesh. The incoming next-level snapshot is promoted unchecked at the next level load.

Neither can corrupt a live level. Both let content that boot rejects reach a running level, or make boot and reload disagree.

## Code findings

### 🟡 Should fix

**S21-CT-01** — `crates/scripting-core/src/runtime/mod_init.rs:174` — `super::attack_availability::check_attack_availability(&manifest.entities).map_err(`

- **Producer/consumer mismatch.** Boot runs the availability, equipment and mount checks on the raw `manifest.entities`, which can hold duplicate `canonicalName`s.
  - `equipment_checks::descriptor_table` (`equipment_checks.rs:13-21`) keeps the **first** descriptor of a name.
  - Every descriptor is iterated, including ones a later duplicate shadows (`attack_availability.rs:15`, `equipment_checks.rs:36-48`, `:74`).
- **Consumers.**
  - The boot drain upserts in order, so the **last** body wins (`session/mod.rs:1133-1135`; `upsert_entity_type`, `entities/data_registry.rs:983-1008`).
  - The staged reload removes duplicates last-wins before the same check (`staged_commit.rs:198-199` → `dedup_entity_type_snapshot`, `data_registry.rs:1017-1043`).
- **Sequence.** Entities are `[rifle#1 (canonicalName "rifle", hitscan, no projectile in mode), grunt (set kit {weapons:[rifle]}, rest's only exit = attack shot on rifle), rifle#2 ("rifle", projectile)]`.
  - Expected: boot judges rifle#2, the descriptor that will run, and loads.
  - Actual: boot judges rifle#1 and rejects "rest … has no available way out while wielding `rifle` in equipment set `kit`".
  - A staged reload of byte-identical content commits.
  - Swap the two rifles and boot accepts a mod whose runtime rest is stuck, while every later reload of the same content is rejected.
  - A shadowed duplicate archetype carrying an older set body also fails "two sets of one name whose bodies differ" at boot only.
- **Fix.** At boot, check `DataRegistry::dedup_entity_type_snapshot(manifest.entities.clone())`, the same snapshot the staged path checks.

**S21-CT-02** — `crates/scripting-core/src/runtime/staged_preflight.rs:11-17` — `validate_life_state_snapshots(incoming, active)?; super::attack_availability::check_attack_availability(active)`. Related lines: `staged_commit.rs:305-330`; `core.rs:219-231` (`data.replace_entity_types(descriptors);`).

- **Where the rules live.** The mesh-dependent equipment load rules exist only in the mod-wide pass, which a reload runs on `active`. Readers can't check them because gear identity is mod-wide (`validate_across_components`, `entity.rs:445-488`):
  - gear `muzzleSocket` and holstered-only gear (`equipment_checks/mounts.rs:22-34`);
  - per-set different-model holstered collisions (`mounts.rs:57-77`);
  - per-set gear socket model conflicts (`equipment_checks.rs:105-127`);
  - the unused-entry warning (`mounts.rs:43-55`).
- **What `active` contains.** After `defer_visual_asset_descriptor_refreshes`, `active.mesh` is the OLD mesh (`visual_deferral.rs:23-32`).
- **Where incoming goes.** The incoming snapshot is stored as `deferred_mesh_descriptors` (`staged_commit.rs:388`). `install_deferred_mesh_descriptors` (`core.rs:219-231`, called unconditionally from `lifecycle_install.rs:301-312`) installs it at the next level load with no validation.
- **Sequence.**
  1. Boot: grunt set kit {weapons:[rifle, plasma]}; mounts rifle {attachments: hand_r, holstered: {spine_upper: A}}, plasma {attachments: hand_r}. Valid.
  2. Edit only the mesh: plasma gains `holstered: {spine_upper: B}`.
  3. Readers pass and the build succeeds. Deferral restores the old mesh, so `active` passes and the reload commits.
  4. The next level load installs the incoming mesh. Two set weapons put different holstered models on one socket, which the brief's load rules say "rejects load".
  - Expected: rejected, like boot.
  - Actual: committed, and the next level runs content boot would refuse. The same applies to a newly added gear `muzzleSocket` or a holstered-only gear entry.
- **Fix.** In `validate_descriptor_snapshots`, also run the equipment declaration/mount checks on `incoming` (with its own `descriptor_table`). `validate_life_state_snapshots` already sets this precedent: it checks "the authored next-level snapshot, then … the active level's union". This changes no Decision or Acceptance row: these are load rules, and the owner's deferral ruling covers only the graph checks.

**S21-CT-03 (owner decision)** — `staged_preflight.rs:16` — `super::attack_availability::check_attack_availability(active)`. Related: `core.rs:219-231`.

- **Gap.** The stuck-rest and initial-descent checks never judge the next-level snapshot, and nothing re-checks it at `install_deferred_mesh_descriptors`.
- **Sequence.**
  - Set kit carries rifle and cannon. In the old mesh the cannon is built in (`muzzleSocket` only). A rest's only exit is the cannon attack, which is valid under every hand.
  - Edit: the cannon entry gains `attachments`, so it becomes a held weapon.
  - The reload commits, because `active` keeps the old mesh.
  - The next level load installs incoming. Under the rifle-wielded permutation the rest is stuck, and boot would reject the same content.
  - The owner-accepted A057 cases behave the same way: weapon turned hitscan, or a deferred descriptor removal.
- **Why owner decision.** A057 and Decisions ("The checks judge the descriptors as the reload deferral leaves them … commits") make "commit" the contract. Rejecting on the incoming snapshot would change that, so this is reported, not fixed.
- **Mitigation within the contract.** At commit, warn naming the archetype, set, rest and hand that will stick at the next level load. Optionally re-check at install.

### 🟢 Nits

**S21-CT-04** — `crates/scripting-core/src/runtime/attack_availability.rs:19-21` — `descriptor.validate_across_components().map_err(|error| error.to_string())?;`

- **Scope widened.** Before E10 the staged commit never ran `validate_across_components` on the active union. It now does, and it applies every rule against the deferred old mesh, not just the one-wieldable rule the brief needs:
  - `repeating_releases_loop` (`entity.rs:477`);
  - `validate_shared_attack_sockets` (`entity.rs:479-485`).
- **Sequence.** An edit makes mesh state `fire` looping and sets a release activity's `passes: 3` in the same save.
  - The reader on incoming passes.
  - The active union (old non-looping `fire`) fails.
  - Result: Rejected. Before this baseline, the same reload committed.
- **Ask.** Confirm this is intended ("judge what runs"). Otherwise call only the equipment and one-wieldable parts here.

**S21-CT-05** — `crates/scripting-core/src/runtime/equipment_checks.rs:36-48`; `attack_availability.rs:203-218`

- **Gap.** Descriptors that were removed but are kept until the next level load (`visual_deferral.rs:95-118`) take part in the set-body, gear and graph checks. The diagnostic doesn't say they are kept, unlike `validate_life_state_snapshots` (`staged_preflight.rs:39-54`: "retained from the previous snapshot until the next level load … reload the level").
- **Sequence.** In one save, delete mesh-bearing archetype `grunt` and add gear to set `kit`, which `brute` also lists.
  - Result: Rejected with "equipment set `kit` has different bodies on archetypes `grunt` and `brute`", which names an archetype the author deleted.
  - Every later reload is rejected until a level load.
- **Fix.** Label kept descriptors in these errors the same way.

## Comment drift
- 🟢 `crates/scripting-core/src/runtime/core.rs:1` — "`ScriptRuntime` construction, hot-reload wiring, and staged-manifest commit." The commit body now lives in `staged_commit.rs`.
- 🟢 `crates/scripting-core/src/runtime/staged_commit.rs:2` — "See: context/lib/scripting.md (Hot reload)." `scripting.md` has no Hot reload section. `visual_deferral.rs:2`, outside this slice, has the same pointer.
- 🟢 `crates/scripting-core/src/runtime/staged_commit.rs:308-310` — "Validate the exact active union and the separate next-level snapshot before changing deferred state…" Only the life-state name limit judges the next-level snapshot. Availability and equipment rules judge `active` only (CT-02/03).

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `runtime/core.rs` | +11/−629 | 0/0 | 1–362 (all production), 363–682, 1300–1335. Test region 363–1913 confirmed identical to baseline 982–2527 by diff apart from line 1329 (`equipment: None`). The removed 629 lines were diffed against `staged_commit.rs` and `visual_deferral.rs`. |
| `runtime/entity_checks.rs` | +175/−0 | 0/0 | 1–175, plus diff against baseline `types.rs` 436–610 |
| `runtime/mod.rs` | +6/−0 | 0/0 | diff and 1–23 |
| `runtime/mod_init.rs` | +6/−0 | 0/0 | 1–356 |
| `runtime/mod_init_exec.rs` | +4/−0 | 0/0 | diff hunk 1949–1955; 320–370; 840–875 |
| `runtime/staged_commit.rs` | +499/−0 | 0/0 | 1–499, plus diff against baseline `core.rs` 399–979 |
| `runtime/staged_preflight.rs` | +9/−0 | 0/0 | 1–155 |

**Required context read:**
- `context/lib/index.md` 1–216
- `development_guide.md` 1–454
- `testing_guide.md` 1–272
- E10 `index.md` 1–425, `research.md` 1–265, `plan.md` 1–625 (working tree), `proof-map.md` 1–168
- `scripting.md`: §2 33–135, §5 store 163–192, §12 890–935
- `entity_model.md`: equipment, reload and provenance lines 56, 71–78, 112–114, 175, 426, plus all headings

**Producers and consumers read outside the slice:**
- `runtime/attack_availability.rs` 1–356; `attack_availability/references.rs` 1–83, plus the uncommitted comment-only diff
- `runtime/equipment_checks.rs` 1–135; `equipment_checks/mounts.rs` 1–118; `equipment_checks/tests.rs` 200–230
- `runtime/visual_deferral.rs` 1–141
- `refresh_plan.rs` 1–530 and 2150–2356; `refresh_plan/equipment.rs` 1–227; `refresh_plan/combat.rs` 1–109
- `sim/src/scripting/builtins/npc_equipment.rs` 1–158
- `entities/src/data_registry.rs` 975–1075; `entities/.../types/equipment.rs` 125–142; `entities/.../types/entity.rs` 430–520; `entities/src/registry/npc_equipment.rs` 117–147
- `foundation/.../behavior/recursive.rs` 214–223
- `postretro/src/session/mod.rs` 1085–1150; `startup/lifecycle_install.rs` 290–330; `startup/staged_manifest_lifecycle.rs` 100–379

## Reading gaps
- `core.rs` 683–1299 and 1336–1913: unchanged test code, confirmed identical to baseline by `diff`, not read line by line.
- `entity_model.md` §2, §4 and §7c beyond the equipment, reload and provenance lines; `scripting.md` §11 (I read only the derivation-exception excerpt, line 754); `networking.md` and `resource_management.md` §7. This flow does not cross the wire or socket resolution.
- `refresh_plan.rs` 531–2149 (tests); `refresh_plan/movement.rs` and `presentation.rs`; the `staged_manifest.rs` off-thread build lane.
- The platform-resume re-run of `run_mod_init`: the boot drain upserts and never removes descriptors that are absent from the new manifest. Not traced.

**Open questions:**
1. `refresh_plan/equipment.rs:16-25` has no settled-death filter. A reload that adds or removes `equipment` replaces a corpse's carried items and gear, which changes its mounts. The Decisions say "the corpse keeps its carried weapons, wielded weapon and worn gear", while the reload exception applies "to each live instance". Should corpses be skipped, as the `equip` step skips them?
2. CT-04: is the wider active-union validation intended?

## What's done well
- Every extraction diffs byte-for-byte against the baseline apart from visibility, imports and the one intended call change.
- Staged validation, from dedup through `validate_descriptor_snapshots` and crouch planning, finishes before the first registry or store write.
- The refresh plan stays pure. `pending_items` feeds staged overrides into `DefenseLayersComponent::refreshed` before its clamp. New expression layers keep their deferred fill.
- Set selection on reload reuses the original seed, key and spawner, and the first-descriptor weapon table, the same way spawn does.
- The app's after-commit hook drains mount changes against the active (deferred-mesh) table, consistent with "mount edits apply at next level load".

## Self-check
Every finding cites a file:line I read, with quoted live text and a concrete sequence. Line numbers were taken from the current tree at HEAD da085b01a. No production source differs between 26a1227f8 and HEAD for these paths. The only uncommitted change near the slice is a comment in `references.rs`. I edited nothing and ran no tests, builds or Cargo, so I make no runtime claims. CT-03 is labelled as an owner decision because a fix would contradict A057. The other findings change no Decision or Acceptance row.
