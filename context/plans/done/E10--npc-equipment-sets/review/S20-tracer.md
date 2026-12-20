# S20 — Tracer

Reviewer: independent tracer lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay.

Overlay note: the packet says there is no post-baseline overlay on these paths. That is not true of the live tree. `git diff HEAD -- crates/scripting-core/src/runtime/attack_availability/references.rs` shows an uncommitted change to lines 4 and 54-56 (the file goes from 80 lines to 78). I reviewed it as the overlay.

## Verdict
**request_changes.** The core algorithm agrees with the AI runtime on the points it models:
- One shared fireability resolver.
- The same per-row whole-initial-descent rule.
- The same queued-row gate.
- The same wildcard same-pose skip.
- Built-in detection from the rig, after deferral.
- Per-set, per-held-weapon permutations, with a no-hand permutation only when the set holds no held weapon.

The staged path checks the union left after deferral, before any live write. The integration tests exercise the real mod-init and staged-commit boundaries in both VMs.

But the live overlay breaks a test that currently pins behavior (🔴). The mod-init path judges a different descriptor set from the one the runtime installs. The nested-initial check rejects graph shapes that the acceptance rows declare legal. Three further gaps let a stuck rest reach live play: they come from the check judging descriptors that are not the ones live NPCs run. Those need an owner ruling.

## Code findings

### 🔴 Must fix
**S20-CT-01** — `crates/scripting-core/src/runtime/attack_availability/references.rs:4` `use postretro_foundation::equipment_input;` and `:56` `&& let Some(name) = equipment_input(input)` (overlay).
- What `equipment_input` does: it is defined at `crates/foundation/src/brain.rs:274-278` with `.filter(|weapon| !weapon.is_empty())`.
- Sequence: the test `npc_equipment_wield_guard_load_checks_union_and_implicit_attack_weapons` (`runtime/equipment_checks/tests.rs:525-554`) writes the row guard `{"op":"input","name":"@carries."}` (`("", false)` at `:533`). It builds the graph with `serde_json::from_value`, which runs no validation or binding (`recursive.rs:379-406`). It then calls `check_attack_availability`.
- Expected: `Err`. The test asserts `result.is_ok() == false` at `:539`. Before the overlay, the bare prefix strip gave `""`, which is not listed, so the check rejected.
- Actual: `equipment_input` returns `None`, so nothing in this file rejects. Nothing else in `check_attack_availability` reads guards: `validate_across_components` (`entity.rs:445-489`), `check_equipment_declarations` and `check_envelope` don't. The result is `Ok`, and all four prefix/equipment iterations fail.
- Ledger drift: `review/ledger.md:46` says this was "Reverted to the explicit strip with a why-comment". The live file still has the overlay and no comment.
- Fix: restore the explicit `strip_prefix(CARRIES_INPUT_PREFIX).or_else(…WIELDS…)` with the why-comment. Alternatively, keep `equipment_input` and change the test pin, since in production a bare `@carries.` is rejected earlier at guard binding (`resolve_brain_input` returns `None` for an empty name). Either way the gate must go green and the ledger must match the tree.

### 🟡 Should fix
**S20-CT-02** — `crates/scripting-core/src/runtime/mod_init.rs:174` `super::attack_availability::check_attack_availability(&manifest.entities)`, together with `runtime/equipment_checks.rs:17-18` `// Match the runtime's first-descriptor lookup, including non-weapons.` / `table.entry(name).or_insert(descriptor);`.

The mod-init manifest list is raw: `mod_init_exec.rs:303-305` pushes every parsed entity, and `defineMod` (`sdk/lib/data_script.ts:408-431`) does not deduplicate. Startup installs it with `upsert_entity_type` (`postretro/src/session/mod.rs:1133-1135`). That function overwrites an existing name with the later descriptor (`entities/src/data_registry.rs:983-1003`), so the last one wins. The staged path deduplicates last-wins before checking (`staged_commit.rs:195-199`).

Sequence: manifest entities `[rifle(mode bolt fires projectiles), guard(rest's only way out is shot→rifle mode bolt), rifle'(hitscan, bolt without projectile)]`.
- At mod-init, `descriptor_table` picks the first `rifle`, the attack is fireable, and the check passes.
- At runtime the registry holds `rifle'`. `resolve_projectile_attacks` disables `shot` and the rest is stuck. This breaks A055/A056: "a rest whose only way out is an unfireable attack … rejects load".
- The reverse case also happens. Line 15 loops over every duplicate archetype, so a superseded earlier graph can reject a mod whose runtime graph is valid.
- The same manifest can pass mod-init and then fail an unchanged staged reload, or the other way round.
- `equipment_checks/tests.rs:157-162` (`npc_equipment_load_keeps_first_descriptor_lookup_semantics`) pins first-wins on a raw list. After registry deduplication no duplicate names exist (`ai/.../brain_programs/equipment.rs:30-36`, `sim/.../npc_equipment.rs:11-22` scan the deduplicated registry).

Fix: run the check at mod-init over `DataRegistry::dedup_entity_type_snapshot(manifest.entities.clone())`, or over the same last-wins view, so both paths judge what will be installed. Then update the comment and the pinned test.

**S20-CT-03** (🟡; owner wording ambiguity noted) — `crates/scripting-core/src/runtime/attack_availability.rs:202` `if let Some(activity) = unavailable_descent(envelope, &envelope.initial, available, wieldable) {`. Lines `:228-231` call `check_envelope(child, …)` for every nested graph layer of every activity.

So every nested envelope's initial descent must be available under every held-weapon permutation, not only the root initial descent. The runtime fallback is the root alone: `BrainComponent::reseat_to_initial` (`entities/src/components/brain.rs:981-1000`, "Seat the root initial activity") is called from `graph_eval/transitions.rs:148-153`. A row into a compound activity whose descent is unavailable is skipped (`transitions.rs:197-209`, `graph_eval/availability.rs:29-56`). This file's own comment at `:222-223` says the fallback is "the validated root initial".

Sequence: set `kit{rifle,pistol}`, both held. Root `initial: idle`. Activity `volley` is a composite whose offense graph has `initial: rifleShot` (an attack on the rifle), entered by `idle→volley`.
- Under the pistol permutation, line 202 fires inside the child: "initial descent activity `rifleShot` is unavailable while wielding `pistol` in equipment set `kit`".
- Expected (A066 / pin E-41, `index.md:320`): the row is skipped while the pistol is in hand and taken once the rifle is. The graph loads.
- Worse case: a composite whose nested initial is a `wield X` activity can never load. Under the `X`-in-hand permutation, `wieldable` excludes `X`. Yet A066 explicitly describes "a row into a compound activity whose initial descent ends … in a `wield` activity whose `wield` would start nothing".

The Decision text (`index.md:50`) reads "the graph's initial descent (the root's initial activity and each nested initial)", which is ambiguous. `equipment_checks/tests.rs:247-255` pins the strict reading.

Fix: check only the root's initial descent. `unavailable_descent` from the root already walks its nested initials. Skip line 202 on recursive calls and keep the rest checks. If the owner intends the strict reading, A066's compound shapes are unauthorable under `equipment`, and that becomes an owner decision.

**S20-CT-04** (🟡, owner decision: false Decision premise) — `crates/scripting-core/src/runtime/staged_preflight.rs:16` `super::attack_availability::check_attack_availability(active)`. The Decision (`index.md:51`) says the reload checks judge "the descriptors that will run". That premise does not hold for live NPCs:
- A reload "reseats no live brain" (`ai/src/brain_programs.rs:216-218`). Live NPCs keep their old graph rows and activities.
- They resolve the attack's weapon and mode from the new descriptor by alias (`ai/src/brain_programs/projectile_attacks.rs:130-137`).
- Their carried items stay as worn (`index.md:72`).

So the check judges a new graph plus new set bodies, which only new spawns run.

Sequence (no `equipment`): the old graph's rest has one way out, `shot` (rifle, mode `bolt` with a projectile). The reload adds attack `snipe` (rifle, mode `bolt`) as a second rest way out, and changes `shot` to mode `semi` (hitscan, no projectile).
- The check on the new graph sees `snipe` as fireable and commits.
- A live guard keeps the old graph. Its only way out is the `shot` hold, and `shot` now resolves to `semi`, which is unfireable (`attack_available` false). It stays stuck in rest until it respawns.
- Expected (A057, `entity_model.md:426` "reject a hot reload that would strand a rest"): reject.

Possible fix (owner call): also judge each archetype's committed old graph with the new attack weapon/mode by alias and the old carried-set bodies. Or state in the brief that graph edits reach live NPCs only at respawn and accept the stranding.

**S20-CT-05** (🟡, owner decision) — `crates/scripting-core/src/runtime/core.rs:219-231` `install_deferred_mesh_descriptors` → `data.replace_entity_types(descriptors)` runs no `check_attack_availability`. Its caller (`postretro/src/startup/lifecycle_install.rs:301-308`) has none either. At commit, `staged_commit.rs:388` stores the incoming snapshot, which may be invalid, as `deferred_mesh_descriptors`.

The test `npc_availability_staged_checks_use_the_retained_projectile_not_raw_incoming` pins this: at `integration_tests.rs:205-206` it asserts `assert!(super::check_attack_availability(deferred).is_err());` after a successful commit. So does `npc_equipment_staged_removed_projectile_descriptor_keeps_the_rest_exit_after_deferral` (`:578-645`, the deferred set lacks `rifle`, which leaves a stuck rest).

Sequence: a reload turns the weapon behind a rest's only way out into hitscan. It commits correctly per A057. At the next level load, the deferred snapshot is installed and every guard spawned there has a stuck rest, with no load-time rejection or warning beyond the runtime's per-attack warn-once.
- Expected: the stuck-rest guarantee holds at "load".
- Fix (owner call): validate the deferred snapshot at install and refuse or warn, or validate it at commit as a deferred-only warning.

**S20-CT-06** (🟡, owner decision) — `crates/scripting-core/src/runtime/attack_availability.rs:41-56`. `carried` keeps only resolved weapons, and `std::iter::once(None).filter(|_| held.is_empty())` adds the no-hand permutation only when no held weapon resolves. The Decision (`index.md:74`) says a weapon whose descriptor a reload deletes at once "in hand … stays wielded, so the NPC fires only built-in and contact attacks". No permutation models that state.

Sequence: set `kit{rifle,pistol}`, both held. The rest's ways out are `rifleShot` and `pistolShot`. A live NPC holds the rifle with no switch running. A reload deletes `rifle` at once (no mesh, no viewmodel; its projectile is on a mode only).
- The active set is `carried={pistol}`, so only the pistol permutation runs; `pistolShot` counts as a way out and the reload commits.
- The live NPC still holds the deleted rifle. `rifleShot` is unavailable and `pistolShot` is unavailable because the pistol is holstered, so it is stuck until a `wield` or `equip` arrives.
- Expected (A099, `index.md:355`): "Where one of them is a rest's only way out, the reload is rejected." Under the rifle hand it was the only way out.
- The single-weapon case is rejected (`integration_tests.rs:647-667`, `<none>`), but only because `held` becomes empty.
- Fix needs the old descriptors: add a no-hand permutation in staged preflight when a held set weapon resolved before and does not now. Owner call.

## Comment drift
- 🟡 `context/plans/in-progress/E10--npc-equipment-sets/review/ledger.md:46` — "Reverted to the explicit strip with a why-comment." The live `references.rs` still has the `equipment_input` overlay (S20-CT-01).
- 🟢 `crates/scripting-core/src/runtime/attack_availability.rs:1` — "Mod-wide attack availability checks over the descriptors that will run." On the mod-init path this is the raw manifest (CT-02), and on the staged path it is not what live NPCs run (CT-04).
- 🟢 `crates/scripting-core/src/runtime/equipment_checks.rs:17` (on this flow, outside scope) — "Match the runtime's first-descriptor lookup". The runtime registry is deduplicated last-wins; first-wins matches it only after deduplication (CT-02).
- Otherwise none. Comments at `attack_availability.rs:123-124, 208-209, 222-223`, `references.rs:1-2` and `integration_tests.rs:1, 310-311, 351, 523-524, 534-535, 538-539, 562, 582-583` match the code.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| crates/scripting-core/src/runtime/attack_availability.rs | +355/−0 | +0/−0 | 1-355 (all) |
| crates/scripting-core/src/runtime/attack_availability/integration_tests.rs | +667/−0 | +0/−0 | 1-667 (all) |
| crates/scripting-core/src/runtime/attack_availability/references.rs | +80/−0 | +2/−4 (working tree, uncommitted) | live 1-78 (all) plus the baseline-vs-working-tree diff |

Required context read in full: `context/lib/index.md` 1-216, `development_guide.md` 1-454, `testing_guide.md` 1-272; E10 `index.md` 1-425, `research.md` 1-265, `plan.md` 1-626 (348 + 278), `proof-map.md` 1-168.

Routed sections:
- `entity_model.md`: 21-185 (§2 Components and Weapon vocabulary/mounts/state/modes/resources/Equipment sets/Defense layers, §3, §4 incl. Equipment selection) and 321-436 (§7c, all).
- `scripting.md`: §2 33-136 (all, incl. attack/stance/equipment declarations and reload lines 57, 64, 81, 89, 133) and §11 690-763 (all).
- `resource_management.md` §7: 496-540.

Producers and consumers read outside scope:
- scripting-core runtime: `equipment_checks.rs` 1-134; `equipment_checks/mounts.rs` 1-117; `equipment_checks/tests.rs` 1-554; `staged_commit.rs` 1-499; `visual_deferral.rs` 1-141; `staged_preflight.rs` 1-80; `mod_init.rs` 130-215; `mod_init_exec.rs` 30-140 and 290-345; `core.rs` 205-260.
- scripting-core lowering: `behavior_lowering/expand.rs` 1-260; `fixtures/stance_overhead_slam.lowered.json` 1-80.
- entities: `data_registry.rs` 975-1075; `data_descriptors/types/entity.rs` 445-530; `data_descriptors/types/mounts.rs` 52-75; `components/brain.rs` 975-1016.
- foundation: `behavior/recursive.rs` 1-200, 214-224, 340-420, 860-1000; `behavior.rs` 88-240; `brain.rs` 160-330; `combat/projectile_attack.rs` 17-37.
- ai: `graph_eval/availability.rs` 1-56; `graph_eval/transitions.rs` 1-375; `brain_programs.rs` 205-262; `brain_programs/equipment.rs` 1-80 and 163-175; `brain_programs/projectile_attacks.rs` 1-149.
- sim: `scripting/builtins/npc_equipment.rs` 1-60.
- postretro: `session/mod.rs` 1105-1145; `level_load/inputs.rs` 85-110; `startup/lifecycle_install.rs` 295-320.
- sdk: `sdk/lib/data_script.ts` 408-431.
- review artifacts: `review/ledger.md`; grep of the review reports for `references.rs`.

## Reading gaps
- `context/lib/scripting.md` §12: 765-800 was read with each line cut to 600 characters, so it is truncated. 894-903 (life states) was read. The rest of §12 (801-893, 904-935) was not read. My flow does not cross reaction dispatch beyond what §2 and §11 cover.
- `context/lib/networking.md` was not read. This flow (load and reload graph validation) never touches snapshot ordering, version gates or the wire.
- `scripting.md` lines 137-689 and 936-963 were not read; they are not on this flow.
- `entity_model.md` §1 and §5-§7b, §7d-§9 were not read; they are not on this flow.
- `staged_preflight.rs` after line 80 (retained crouch support) was not read; it is not on this flow.
- `ai` `brain_programs/equipment.rs` 80-163 and 175-end (`can_enter_wield` / `keeps_wield_activity` bodies) were not read. I relied on their documented semantics and call sites.
- Possible stale registry entries across a repeated mod-init after platform resume: not verified, so not reported.

## What's done well
- Runtime fireability and the load check call the same function, `WeaponDescriptor::resolve_projectile_attack_mode`.
- The rest check ignores generated breakOn rows by reading lowering's `restExits`. It mirrors the runtime wildcard same-pose skip and the queued-row availability gate exactly.
- Built-in detection uses the active union, whose mesh is the deferred (old) rig. That is the rig live NPCs and new spawns on the current level actually have, and `npc_equipment_staged_checks_retained_rig_and_rejects_before_live_health_changes` proves it.
- Staged validation runs after deferral and before the refresh plan or any store or live write. The integration helper checks atomicity across descriptors, generation, live carried state, health, stores and deferred state.
- Diagnostics name the archetype, set, rest or activity, and the weapon in hand (or `<none>`), as the Decision requires.

## Self-check
- I checked every finding against live source and quoted the live text with exact line numbers.
- CT-01 depends on the working-tree overlay. I confirmed the overlay with `git diff HEAD` and confirmed the test pin at `equipment_checks/tests.rs:533-539`.
- CT-04, CT-05 and CT-06 follow the brief's literal wording, which is why they are marked owner decision. CT-03's severity depends on how the owner reads "each nested initial".
- I executed no tests, builds or Cargo commands, so this report claims no runtime evidence. Test outcomes in CT-01 are derived from source.
- I made no edits and created no files.
