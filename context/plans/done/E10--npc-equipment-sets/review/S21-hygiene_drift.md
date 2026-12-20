# S21 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none).

## Verdict
approve_after_fixes. The extractions are faithful. I diffed the old `commit_staged_manifest_result` body (core.rs old 396-900) against staged_commit.rs after whitespace normalisation. The only logic delta is `validate_life_state_snapshots` becoming `validate_descriptor_snapshots`. entity_checks.rs differs from the old types.rs block only by `pub(super)` on the two guard helpers. No dead code, orphan TODOs or hot-path waste in the scoped lines. Reload is a cold path.

Comment drift is small but real. There is one stale header (core.rs:1) and one pointer to a nonexistent section (staged_commit.rs:2). A few "why" and doc gaps are listed as nits. Nothing here changes a Decision or Acceptance row.

## Code findings
### 🟢 Nits
S21-HD-04 — crates/scripting-core/src/runtime/entity_checks.rs:98 `pub(super) fn check_guard_layer_reads(` and :146 `pub(super) fn check_guard_attack_turn_reads(`.
- Baseline made both private (`fn`). Their only external users are tests in types.rs (types.rs:860-961, imported via types.rs:15 `#[cfg(test)] use super::entity_checks::{check_guard_attack_turn_reads, check_guard_layer_reads};`).
- types.rs:13 `pub(crate) use super::entity_checks::check_entity_defense_references;` is a pass-through. mod.rs:32-35 re-exports it from `types`, and mod_init_exec.rs:36 imports it via `super::types::{... check_entity_defense_references ...}`.
- The tests did not move with the code, which breaks the testing guide §4 co-location rule. The re-export is a compatibility shim, against dev guide §1.6 and the repo's "update all call sites" note.
- Fix: move the two guard test modules into entity_checks.rs and restore private visibility. Point mod.rs and mod_init_exec.rs at `entity_checks` and drop types.rs:13. types.rs is S22's file, so confirm with that slice.

S21-HD-06 — crates/scripting-core/src/runtime/staged_commit.rs:22-498. The file is 499 lines and all of it is one function.
- Dev guide §2.1 yellow flag ("~400–500 lines"). §2.5 says the thresholds bind a file at authoring.
- The extraction was a deliberate behaviour-preserving prep (plan.md:482-487), so this is a follow-up, not a defect.
- Natural seam: lines 54-330 are pure pre-mutation validation. staged_preflight.rs already holds the other pre-commit validators. Lines 331-498 are plan, apply and registry commit.

S21-HD-07 — crates/scripting-core/src/runtime/core.rs:30 `pub(super) fn validate_live_brain_faction_seed_compatibility(`.
- Its only caller is staged_commit.rs:208, via the cross-sibling import at :13 `use super::core::validate_live_brain_faction_seed_compatibility;`.
- It is a pre-commit validator, so staged_preflight.rs fits better. Its doc comment ("a staged descriptor commit cannot change those seeds") already describes staged commit.

## Comment drift
### 🟡
S21-HD-01 — core.rs:1-2.
- Live text: `// \`ScriptRuntime\` construction, hot-reload wiring, and staged-manifest commit.` / `// See: context/lib/scripting.md`.
- Wrong now: `commit_staged_manifest_result` moved to staged_commit.rs (core.rs old 407 vs new, `grep -n commit_staged_manifest_result core.rs` shows only test calls). Production core.rs (lines 1-361) holds construction, watcher, enqueue/poll, deferred-snapshot install and accessors. The commit body is gone. An agent hunting the commit gates reads this header and opens the wrong file.
- Fix: `// \`ScriptRuntime\` construction, hot-reload wiring and deferred-descriptor install; staged commit lives in staged_commit.rs.` Keep line 2.

S21-HD-02 — staged_commit.rs:2.
- Live text: `// See: context/lib/scripting.md (Hot reload).`
- scripting.md has no heading or bold label "Hot reload". `grep -n "^#.*[Hh]ot reload"` over context/lib finds none. Hot-reload text is scattered: scripting.md:110, :133, :188, :862, :900, :913, :924. The `(…)` convention elsewhere names a real bold label, e.g. `(Impact-policy composition and evaluation)` in sim/impact_policy.rs:3.
- The same pointer sits in visual_deferral.rs:2 (S22 file, out of scope). Queued as S19-HD-01 (ledger.md:56). The live line still exhibits it, so I report it for my file.
- Fix: cite a real anchor, e.g. `See: context/lib/scripting.md §2 (Mod-init context lifecycle) and §12 (hot reload remap of NPC and player life states)`.

### 🟢
S21-HD-03 — staged_commit.rs:308-310.
- Live text: `// Presentation retention can add removed descriptors. Validate the exact active union and the separate next-level snapshot before changing deferred state, live components, or stores.`
- `validate_descriptor_snapshots(&incoming_descriptors, &next_descriptors)` (staged_preflight.rs:11-17) runs the life-state name-limit check on both snapshots. `check_attack_availability(active)` runs on the active union only. The comment reads as if both get every check.
- Fix: `Validate the active union (life-state names and attack availability) and the next-level snapshot (life-state names only) …`. See open question 1 for the behavioural side.

S21-HD-05 — mod_init.rs and staged_preflight.rs.
- mod_init.rs:174-178: `super::attack_availability::check_attack_availability(&manifest.entities).map_err(...)` has no comment saying why it runs after the VM, before store reconciliation, and is separate from `check_entity_defense_references`. Both are non-obvious. Suggested: it needs the whole descriptor union, mounts and weapon lookups, which the per-VM manifest drain lacks.
- The `run_mod_init` doc `Errors:` list (mod_init.rs:31-38) and the header (mod_init.rs:1-3) omit the new rejection. The list was already non-exhaustive, so this is minor.
- staged_preflight.rs:10: the doc `/// Availability is judged after presentation deferral, before any live write.` omits that the function also runs `validate_life_state_snapshots` first.
- The header `See: context/lib/scripting.md and context/lib/movement.md.` lacks `entity_model.md §7c (Equipment and switching)`, which attack_availability.rs:2 cites.

Also noted, no fix proposed here: index.md:382 and :392 still name `runtime/types.rs` and `runtime/core.rs` for code that moved. plan.md:250 and :486 record the moves, and index.md is owner-owned.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| runtime/core.rs | +11/−629 | +0/−0 | 1-420 in full; diff hunks (4); test-region diff line 1327 (`equipment: None`); lines 1905-1913 via grep. Lines 420-1905 are unchanged test bodies. |
| runtime/entity_checks.rs | +175/−0 | +0/−0 | 1-175, diffed against the old types.rs block |
| runtime/mod.rs | +6/−0 | +0/−0 | 1-39 |
| runtime/mod_init.rs | +6/−0 | +0/−0 | 1-356 |
| runtime/mod_init_exec.rs | +4/−0 | +0/−0 | diff; 1-6, 28-42, 330-350, 845-862, 1925-1955 |
| runtime/staged_commit.rs | +499/−0 | +0/−0 | 1-499, diffed against the old body |
| runtime/staged_preflight.rs | +9/−0 | +0/−0 | 1-154 |

Required context read in full: index.md, development_guide.md, testing_guide.md, context_style_guide.md, the E10 index.md, research.md, plan.md (1-625) and proof-map.md.

Routed contracts read:
- entity_model.md: 58-122 (§2 weapon vocabulary, mounts, equipment sets, defense layers), 159-186 (§4), 321-436 (§7c).
- scripting.md: 1-136 (§1, §2), 690-964 (§11-§14).
- resource_management.md: 496-541 (§7).
- networking.md: only the "Mod identity" and "Version gates" openings.

Producers and consumers read outside scope:
- runtime/visual_deferral.rs 1-141
- runtime/attack_availability.rs 1-356
- runtime/equipment_checks.rs 1-134
- runtime/equipment_surface_tests.rs 1-30
- runtime/types.rs diff and 494-536
- runtime/staged_preflight/tests.rs 1-25
- crates/postretro/src/startup/staged_manifest_lifecycle.rs 205-300
- review/ledger.md and S19/S20 reports, for dedup

## Reading gaps
- core.rs 420-1905 are unchanged test bodies, not read line by line; only the diff hunks and cfg-gate lines (11-24, 1905-1913) were checked.
- mod_init_exec.rs outside the ranges listed above (about 1,900 unchanged lines) was not read.
- scripting.md 140-690 (not crossed by this flow).
- entity_model.md 1-57, 120-158 and 186-320 (not crossed).
- networking.md was skimmed only at "Mod identity" and "Version gates". Snapshot apply ordering was not read; this slice has no wire or snapshot lines.
- resource_management.md outside §7.
- attack_availability/integration_tests.rs, attack_availability/references.rs, equipment_checks/mounts.rs and equipment_checks/tests.rs were not read; they belong to S20 and S23.

## Open questions (not findings)
1. staged_commit.rs:311-314 and 388. `check_attack_availability` judges only the active union (kept old `mesh` plus incoming). The deferred next-level snapshot (`self.deferred_mesh_descriptors = deferred.then_some(incoming_descriptors)`) is installed at core.rs:219-231 `install_deferred_mesh_descriptors` with no availability or equipment check.
   - Sequence: a reload edits a `mesh.mounts` entry so a weapon becomes built-in (`muzzleSocket`, no `attachments`) or a second wieldable weapon appears on an archetype without `equipment`. Availability reads `mesh.is_builtin_weapon`, so the active union (old mesh) passes. At the next level load the unvalidated new mesh installs.
   - index.md:51 ("judge the descriptors that will run … deferred `mesh` blocks included") is satisfied by the active union. I cannot tell whether the next-level snapshot is meant to be exempt, so this is an owner decision, not a fix.
2. The `[Equipment]` log tag in equipment_checks.rs:84,100 differs from the `[Scripting]` and `[Mod-init]` tags used elsewhere in this crate (dev guide §6.1). That is S23's file; flagged for that slice only.

## What's done well
- The extractions were done as bare moves with the same bodies. The whitespace-normalised diff shows one real change, the `validate_descriptor_snapshots` call at staged_commit.rs:311.
- Availability is judged after visual deferral and before any live write. staged_commit.rs:306-330 keeps the all-or-nothing gate, with a clear comment on the retained-descriptor union.
- The cfg gating in staged_commit.rs keeps release-build imports clean. Imports are `#[cfg(debug_assertions)]` where only the debug body uses them, and the release arm still consumes its parameters.

## Self-check
Every finding quotes the current on-disk text. HD-01 was checked by grepping core.rs for `commit_staged_manifest_result` (test calls only). HD-02 was checked by grepping all context/lib headings and bold labels for "Hot reload". HD-04 and HD-07 were checked by grepping every use of the named functions across crates. The dedup against S19-HD-01 was checked in ledger.md:56 and S19-hygiene_drift.md:16-21. I did not write the report file (the harness forbids file creation) and ran no tests or Cargo, so I claim no runtime evidence. Severities are my judgment, and the coordinator may raise HD-01 to 🔴 for consistency with how S03 treated stale ownership headers.
