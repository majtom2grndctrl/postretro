# S23 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD efc8661 (packet said da085b01a; `git diff 26a1227..HEAD` on the scoped paths is empty); target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30, no overlay.

## Verdict
approve_after_fixes. The code is tidy, and I found no dead code and no TODOs. The warning identities and dedup keys in `mounts.rs` match the brief. I checked the counts in the overlap, unused and unfireable tests by hand against the code and they hold. S23-HD-01 is the one item that actively misleads: a code comment and a pinned test both assert a runtime fact that is false for duplicate canonical names at initial mod-init. S23-HD-02 and S23-HD-03 are proof or claim overreach. The rest are minor.

## Code findings

### 🔴 Must fix
**S23-HD-01** — `crates/scripting-core/src/runtime/equipment_checks.rs:16-19`, pinned by `equipment_checks/tests.rs:156-162`.

Live text: `// Match the runtime's first-descriptor lookup, including non-weapons.` with `table.entry(name).or_insert(descriptor)`. The test is `npc_equipment_load_keeps_first_descriptor_lookup_semantics`.

- **What is wrong:** the runtime registry never holds two descriptors with one `canonical_name`.
  - Startup `upsert_entity_type` (`crates/entities/src/data_registry.rs:983-1004`, drained at `crates/postretro/src/session/mod.rs:1131-1135`) overwrites, so the last wins.
  - `replace_entity_types` / `dedup_entity_type_snapshot` (data_registry.rs:1011-1030) keeps the last. Its doc says "a descriptor spread later in `ModManifest.entities` overwrites an earlier one", so duplicates are a supported override pattern.
  - The staged reload dedups first (`runtime/staged_commit.rs:195-199`) and passes the result to `validate_descriptor_snapshots` (`staged_commit.rs:311`), so the reload path is last-wins.
  - The initial load calls `check_attack_availability(&manifest.entities)` (`runtime/mod_init.rs:174`) on the raw list, before any upsert. There the table is first-wins.
  - The AI and sim "first-descriptor" lookups (`ai/src/brain_programs/equipment.rs:30`, `sim/.../npc_equipment.rs:11`) only look first because the slice they receive is already deduped.
- **Concrete sequence:** manifest entities `[guard, rifle(weapon), descriptor("rifle")]`.
  - Expected: the runtime keeps the last, a non-weapon "rifle", so the guard's shot attack is unavailable. The load check should judge that effective set and reject.
  - Actual: the checker resolves "rifle" to the weapon, passes, and the test at tests.rs:161 pins that pass. For `[guard, descriptor("rifle"), rifle("rifle")]` the test at tests.rs:160 pins a rejection although the effective runtime weapon is fireable.
  - The checker also iterates the shadowed duplicates, so `validate_equipment_set_bodies` can report "different bodies on archetypes `grunt` and `grunt`" for a descriptor that never runs.
  - The initial load and the staged reload therefore judge the same manifest differently.
- **Related inconsistency:** the gear/weapon collision set at `equipment_checks.rs:61-65` is built from all descriptors with `weapon.is_some()`, not through `weapon(table, …)`. It is stricter than the table the comment says it mirrors.
- **Fix:** build the table (and the gear and weapon name sets) from the last-write-wins effective set. Either dedup at the `check_attack_availability` entry in `mod_init.rs`, or make `descriptor_table` keep the last descriptor. Rewrite the comment to say "effective (last-write-wins) set" and flip or retarget the tests.
- **Routing:** this is a behavioral mismatch as well as a comment error, so I flag it for the correctness owners of S23. If the owners keep first-wins deliberately (plan.md:331 calls it a requirement), the comment must still say why it differs from the registry.

### 🟡 Should fix
**S23-HD-02** — `equipment_surface_tests.rs:10,41,55`.

Live text:
- test name `npc_equipment_file_backed_surface_has_equal_twin_ir_and_valid_mod_graphs`
- `.expect("TS full descriptor union validates")`
- `.expect("Luau full descriptor union validates")`

- **What is wrong:** `run_mod_init_quickjs` / `run_mod_init_luau` run only per-descriptor readers plus `check_entity_defense_references` (`mod_init_exec.rs:342,855`). The mod-wide pass (`check_attack_availability`: `check_equipment_declarations`, mounts, stuck-rest and initial-descent per hand) is called only from `mod_init.rs:174` and `staged_preflight.rs:16`. This test calls neither.
- **Consequence:** an edit to `content/dev/scripts/equipment-surface.ts` that strands a rest or makes an initial attack unavailable under `plasmaKit` leaves this test green.
- **Same overclaim elsewhere:** plan.md:449 ("validates the entire descriptor union").
- **What is actually proved:** twin IR equality, which is all acceptance row A107 and proof-map.md:156 claim.
- **Fix:** either call `crate::runtime::attack_availability::check_attack_availability(&js.entities)` and the Luau equivalent (reachable because the test module is a descendant of `runtime`), or drive `ScriptRuntime::run_mod_init` as `attack_availability/integration_tests.rs:103-121` does. Otherwise rename the test and expect strings to match what they prove.
- **Sibling precedent:** `ghost_manifest_tests.rs` also asserts the example logs no warnings through a `LogCapture`, which this test does not.

**S23-HD-03** — `equipment_checks/tests.rs:186-205`, test `npc_equipment_load_validates_gear_socket_conflicts_per_set`.

- **Acceptance text:** index.md Acceptance, Gear rows, third bullet: "the same two naming one model there, or in different sets, load." The test covers the different-model rejection and the different-sets load. It never covers two gear items naming the same model on one socket in one set.
- **Mutation that survives:** dropping `&& previous_model != model` at `equipment_checks.rs:119` would make every shared gear socket reject, and no test fails. Contrast the holstered rule, which tests identical models at tests.rs:290-295.
- **Related claim:** proof-map.md:57 (A008) and plan.md:90 say "reject load in both runtimes". Only the native checker is exercised here; the VM-to-native lowering is covered by other tests.
- **Fix:** add a case with `visor` and `helmet` both mapping `head` to one model path and assert `check(...)` is `Ok`.

**S23-HD-04** — `equipment_checks/mounts.rs:1-2`.

Live text: `// Role-aware equipment mount diagnostics over each rig's declared sets.` then `use super::{...}` with no blank line.

- **What is wrong:** development_guide.md §5.2 requires a two-line header: what the file owns, then the governing context file. The sibling `equipment_checks.rs:1-2` and `entity_checks.rs:1-2` follow it.
- **Fix:** add `// See: context/lib/entity_model.md §2 (Equipment sets, Weapon mounts)` and a blank line.

### 🟢 Nits and context worth adding
- **S23-HD-05** — `equipment_checks.rs:39,52` filter on `descriptor.behavior.is_some()` with no "why". The reason is that both VM readers drop `equipment` on a descriptor without `behavior` (`data_descriptors/js/entity.rs:152`, `lua/entity.rs:193`). `mounts::check` (mounts.rs:43,57) and `sim` `check_weapon_mount_tables` use `descriptor.equipment` unfiltered, so a hand-built behavior-less descriptor with sets would be half-checked. Not reachable through the readers. One comment, or the same filter in `mounts::check`.
- **S23-HD-06** — `check_equipment_declarations` (about 100 lines, six passes: set bodies, gear learning, gear/weapon collision, mounts, unresolved-weapon and unfireable warnings, gear socket conflicts) has no doc comment. A short rejects-versus-warns list would carry the contract. The gear-vs-gear socket rule (equipment_checks.rs:105-127) sits in the parent while `mounts.rs` claims "mount diagnostics"; it is a responsibility-split nit (dev guide §2).
- **S23-HD-07** — Lines 112-115 shadow `attachments` three times (Option, then BTreeMap, with a `descriptor` binding at line 94 that means the weapon, not the archetype). `equipment_checks.rs:112-115` and `mounts.rs:64-67` collect into `BTreeMap` for deterministic first-conflict diagnostics. Nothing says so, whereas `entities/.../mounts.rs:184` does ("Sort so both runtimes diagnose the same invalid socket first").
- **S23-HD-08** — `tests.rs:450-452` `guard_fixture_for_teacher()` is a one-call wrapper over `guard("teacher", &["rifle"])`, defined after its use. The inline log filters at tests.rs:112-116 and 143-147 duplicate the `warnings()` helper defined at tests.rs:268. Test `tests.rs:326` says "once per character/gear despite two sets", but that warning is emitted per mount entry, not per set, so the second set never threatens it. `warned_gear`, `warned_unused` and `warned_overlap` only dedup across duplicate-named descriptors.
- **S23-HD-09** — `equipment_surface_tests.rs:72,73,77` use exact `assert_eq!` on f64 (`3.0`, `0.0`, `40.0`). These are authored literals passed through unchanged, but testing_guide.md §3 bans exact float equality with no exemption.

## Comment drift
- **Scoped file, 🔴:** `equipment_checks.rs:17`, S23-HD-01 above.
- **Scoped header checks:**
  - `equipment_checks.rs:1-2` cites `entity_model.md §2 (Equipment sets), §7c`, and both exist. "Equipment sets" is a bold paragraph in §2, not a heading.
  - `equipment_surface_tests.rs:1-2` cites `scripting.md §2 and §12`, which exist.
  - `tests.rs` has no header, as with `attack_availability/integration_tests.rs`.
- **Adjacent, 🟡 (outside the four files, another slice's domain):** `crates/sim/src/scripting_systems/weapon_mounts.rs:85-90` still reads "a loadout weapon the table lacks warns now, as does a weapon an NPC's attacks name ... and an entry naming no weapon descriptor warns". That predates this diff. The same diff made the function set- and gear-aware (weapon_mounts.rs:128-149 and the `gear.contains` filter at line 116), so the doc no longer names sets or gear.
- **Adjacent, 🟢:** `docs/weapon-mounts.md:337` says "Each warning prints once per level load". The row at line 345 ("An entry no set lists ... Warns; never mounts") is emitted by the scoped `mounts::check` at mod init and on each staged reload, not per level load. The level-install warnings come from `sim` `check_weapon_mount_tables`.
- **Adjacent, 🟢:** `content/dev/scripts/equipment-surface.ts:68`, "Contact remains available with no carried weapons, including every rest exit", while the graph has no stances or `restExits`.
- **Durable docs:** `entity_model.md:71,175,426` still say "Decided, not yet built (`ready/E10--npc-equipment-sets/`)". The brief is now in `in-progress/`. The plan defers context updates to landing (plan.md:225), so this is expected, not a finding.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `crates/scripting-core/src/runtime/equipment_checks.rs` | +134/−0 | +0/−0 | 1-134 |
| `.../equipment_checks/mounts.rs` | +117/−0 | +0/−0 | 1-117 |
| `.../equipment_checks/tests.rs` | +554/−0 | +0/−0 | 1-554 |
| `.../equipment_surface_tests.rs` | +884-total row, file 79 | +0/−0 | 1-79 |

**Required context read in full:**
- `context/lib/index.md` 1-216, `development_guide.md` 1-454, `testing_guide.md` 1-272, `context_style_guide.md` 1-214.
- Brief `index.md` 1-425, `research.md` 1-265, `plan.md` 1-625, `proof-map.md` 1-168.
- `entity_model.md` §2 (lines 21-118), §4 (159-183), §7c (321-433).
- `scripting.md` §2 (33-135), §11 (690-763), §12 (765-935).
- `resource_management.md` §7 (496-541).
- `networking.md`: lines 375, 1456 and 1491 only (the equipment paragraphs).

**Producers and consumers read outside scope:**
- `entities/src/data_descriptors/types/equipment.rs` 1-293 and `mounts.rs` 1-245.
- `entities/src/data_descriptors/types/entity.rs` 420-500 (`validate_across_components`).
- `scripting-core/src/runtime/attack_availability.rs` 1-355 and `attack_availability/references.rs` 1-end.
- `attack_availability/integration_tests.rs` 1-130, 205-265 and the test list.
- `runtime/mod.rs` 1-40, `mod_init.rs` 150-300, `mod_init_exec.rs` greps plus 30-60 and 655-700.
- `staged_commit.rs` 180-335, `staged_preflight.rs` 1-50, `entity_checks.rs` 1-66.
- `data_descriptors/js/entity.rs` 120-165.
- `entities/src/data_registry.rs` 975-1060.
- `postretro/src/session/mod.rs` 1110-1145.
- `ai/src/brain_programs/equipment.rs` 15-60.
- `sim/.../npc_equipment.rs` 1-40 and `sim/.../weapon_mounts.rs` 60-200.
- `content/dev/scripts/equipment-surface.ts` 1-149.
- `docs/weapon-mounts.md` 150-352 and `docs/scripting-reference.md` 440-480.
- Sibling test headers in `runtime/`.

## Reading gaps
- `networking.md`: only the three equipment paragraphs. My flow (load validation) does not cross the snapshot ordering or version gates, so I did not read those sections.
- I did not read `runtime/core.rs`'s `defer_visual_asset_descriptor_refreshes` or the retained-union construction. The claim that the reload path judges a deduped set rests on `staged_commit.rs:195-199,311`.
- I did not read the VM equipment readers (S09), `refresh_plan`, `content/dev/scripts/equipment-surface.luau`, or the proof-map and plan test links beyond the scoped `tests.rs` line anchors, which I confirmed (77, 95, 130, 165, 186, 208, 223, 278, 308, 332, 372, 437, 455, 485, 526).

## What's done well
- `mounts.rs` dedup keys carry `(character, set, gear, weapon, socket)`, so per-archetype and per-set warnings stay distinct. The unions of `attachments` and `holstered` keys in a `BTreeSet` make "hand and sling on one socket counts once" hold structurally.
- The overlap and unused tests assert exact counts and negative cases (an unconfigured archetype, an unknown item, a gearless set), so they catch both over- and under-warning.
- Gear learning, role-aware rejects, and warn-versus-error placement follow the brief's reject and warn lists line for line.
- Tests use `LogCapture` (not a private logger) and the shared `check_attack_availability` entry, so they cross the real seam.

## Self-check
I quoted the live text of every drift finding. I re-read `equipment_checks.rs` after concluding S23-HD-01 and confirmed that `descriptor_table` is first-wins and that `mod_init.rs:174` feeds it the raw list. I verified the last-wins claims at `data_registry.rs:983-1030`, `session/mod.rs:1131-1135` and `staged_commit.rs:195-199`. I hand-traced the expected counts in tests 130, 332 and 372. No tests, builds or Cargo were run, so I claim no runtime evidence. The report was returned inline because my harness forbids creating files. Nothing in memory (empty snapshot) bore on this task, and I have no new facts to suggest saving.
