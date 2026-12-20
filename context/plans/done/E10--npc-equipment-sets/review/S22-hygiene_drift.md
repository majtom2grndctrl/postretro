# S22 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30. No post-baseline overlay on these paths (`git diff 26a1227f8..HEAD` is empty for all three).

## Verdict
approve_after_fixes. The move is behavior-preserving. I diffed the body of `defer_visual_asset_descriptor_refreshes` and `projectile_presentation_asset_paths` in `visual_deferral.rs` against `core.rs` at cfbcaad14, and they match line for line. The retention policy matches the brief:
- A removed descriptor with a `mesh`, `viewmodel` or weapon `projectile` is kept.
- One with none of those is deleted at once.
- A dropped projectile restores the old projectile and resolution.

The `types.rs` removal is a verbatim move to `entity_checks.rs`, plus `equipment: None` and `holstered: None` fixture fields. I found no defect and no 🔴. There are two 🟡 comment-integrity findings and one 🟡 test-colocation finding, plus 🟢 nits.

## Code findings

### 🟡 Should fix
**S22-HD-03 · `crates/scripting-core/src/runtime/types.rs:13-15` and `:858-969` · tests orphaned from the moved code.**
- Live text: `pub(crate) use super::entity_checks::check_entity_defense_references;` and `#[cfg(test)] use super::entity_checks::{check_guard_attack_turn_reads, check_guard_layer_reads};`.
- `mod guard_attack_turn_read_tests` and `mod guard_layer_read_tests` still sit in `types.rs`, but the functions now live in `entity_checks.rs`.
- To keep those tests compiling, `entity_checks.rs:98` and `:146` were widened to `pub(super)`. The production file also carries a test-only import.
- `entity_checks.rs` has no tests, and the testing guide §4 co-locates tests with the code.
- `mod.rs:32-34` re-exports through `types` rather than from `entity_checks` directly, which adds one hop.
- Fix: move the two test modules into `entity_checks.rs` under `#[cfg(test)]` and drop the test-only import. Drop `pub(super)` on the guard-read functions if nothing else needs it. Optionally re-export from `entity_checks` in `mod.rs`.
- Same pattern in `core.rs:21-22`: `#[cfg(all(test, debug_assertions))] use super::visual_deferral::defer_visual_asset_descriptor_refreshes;` exists only for the tests at `core.rs:1334`, `:1473` and `:1513` and for `weapon_mount_reload_tests.rs:182`. `visual_deferral.rs` has no tests of its own.

### 🟢 Nits
**S22-HD-04 · `visual_deferral.rs:9` and `:122` · redundant gate.** `mod.rs:19-20` already gates the module with `#[cfg(debug_assertions)] mod visual_deferral;`. Both `#[cfg(debug_assertions)]` attributes on the functions are redundant. Drop them.

**S22-HD-05 · `visual_deferral.rs:23-26` · empty `if` arm.**
- Live text: `if next.mesh == old_mesh { // Keep checking the weapon presentation fields below. } else { ... }`.
- This is moved verbatim. `if next.mesh != old_mesh { ... }` reads without the placeholder comment.

## Comment drift

**S22-HD-01 · 🟡 · `visual_deferral.rs:2`.**
- Live text: `// See: context/lib/scripting.md (Hot reload).`
- `scripting.md` has no "Hot reload" section or heading. I grepped all headings and bold paragraph labels, and found only incidental mentions at lines 133, 169, 188 and 862.
- The "(Hot reload)" parenthetical is new on this branch. cfbcaad14's `core.rs` header was a bare `See: context/lib/scripting.md`.
- The contract this file implements is the "Hot reload (debug only)" paragraph at `boot_sequence.md:301` (§6 Lifetimes), plus `resource_management.md:559` (§8.2 table row "Debug descriptor reload") and `:599`.
- Fix: point the header at `context/lib/boot_sequence.md §6 (Hot reload)`.
- Out-of-scope siblings carry the same dangling pointer and should get the same fix: `staged_commit.rs:2`, and `refresh_plan/combat.rs:2`, `refresh_plan/movement.rs:2` and `refresh_plan/presentation.rs:2` (all `scripting.md §2 (Hot reload)`).

**S22-HD-02 · 🟡 · `visual_deferral.rs:7-8` and `:83-85`.**
- Live text: `// cannot update those consumers atomically, so preserve presentation paths until / reload while still applying ordinary weapon tuning changes immediately.` and `// holder attachment stale. Keep the full descriptor until reload.`
- "Until reload" inside a hot-reload function reads as self-contradictory. The code, the warn strings and the docs all mean until the next level load or install: `...remain in use until the next level load`, and `boot_sequence.md:301`.
- This is moved verbatim, but the file is new in scope, so the text is wrong-by-ambiguity now.
- Fix: write "until the next level load" in both places.

**S22-HD-06 · 🟢 · `visual_deferral.rs:4-8` (doc comment) and `:89-94`.**
- The comment lists only mesh and weapon presentation. It gives no why for what is deliberately not retained.
- Brief Decisions "Hot reload never re-equips" and the Path section say:
  - `equipment` set edits reach the next spawn or equip, so they are not deferred here.
  - Mount, gear and holstered edits ride `mesh`, which this function retains whole.
  - An immediately deleted weapon descriptor stays carried by name in live NPCs (the "Pure tuning descriptors ... delete immediately" line).
- Suggested addition: one sentence noting that `equipment` and `behavior` are intentionally not retained here.

**S22-HD-07 · 🟢 · owner-owned brief and research cross-refs (housekeeping, not for fixer).**
- `index.md:382`: `check_entity_defense_references, crates/scripting-core/src/runtime/types.rs`, and "`validate_life_state_snapshots` (`runtime/staged_preflight.rs`, called from `runtime/core.rs`)".
- `index.md:392`: `defer_visual_asset_descriptor_refreshes` (`crates/scripting-core/src/runtime/core.rs`).
- `research.md:15` and `:37` name the old locations.
- The symbols now live in `runtime/entity_checks.rs` and `runtime/visual_deferral.rs`. The staged call site is `runtime/staged_commit.rs:311` and calls `validate_descriptor_snapshots`, which wraps `validate_life_state_snapshots`.
- The brief labels these "symbols as read at 1f9cf67f", and `plan.md:250` and `:486` record the moves, so this is not wrong. If the Path is meant to stay navigable, it needs a one-line owner-approved note.

No other comment drift found. Headers on `visual_deferral.rs` and `types.rs` are two lines and point at the right docs. The `types.rs` header, "hot-reload dependency classifier", still holds. `weapon_mount_reload_tests.rs` has two added fixture lines and no drift.

## Coverage
| Path | Baseline +/- | Overlay | Ranges read |
|---|---|---|---|
| `runtime/types.rs` | +4/-170 | +0/-0 | Full diff. Lines 1-30, 395-479, 780-969. Removed bodies compared against `entity_checks.rs:1-175` and `staged_commit.rs`. |
| `runtime/visual_deferral.rs` | +141/-0 | +0/-0 | 1-141 (all), diffed against cfbcaad14 `core.rs:28-162`. |
| `runtime/weapon_mount_reload_tests.rs` | +2/-0 | +0/-0 | 1-189 (all). |

Required context read in full:
- `context/lib/index.md`
- `context/lib/development_guide.md`
- `context/lib/testing_guide.md`
- `context/lib/context_style_guide.md`
- E10 `index.md`, `research.md`, `plan.md` and `proof-map.md`

Outside scope, read for the flow:
- `runtime/mod.rs:1-40`
- `runtime/staged_commit.rs:1-60` and `:280-330`
- `runtime/core.rs:1-40`, `:1334-1545` and `:1895-1913`
- `runtime/entity_checks.rs:1-100` plus a grep of its signatures
- `runtime/staged_preflight.rs:1-30`
- `context/lib/boot_sequence.md:275-303`
- `context/lib/resource_management.md:559` and `:599`
- `context/lib/entity_model.md:21-65` and `:66-80`, with line 426 and the "Equipment sets" paragraph

## Reading gaps
- `context/lib/entity_model.md` §2 (about 60-119), §4 and §7c were not read end to end. Several §2 lines were cut at 1500-1800 characters, and §4 and §7c were only grepped. The three scoped files carry no §4 or §7c content.
- `context/lib/scripting.md` §2 beyond lines 1-54 was not read in full (only §2's hot-reload-related lines were grepped), and §11 and §12 were not read at all, apart from grepped reload and defense-layer lines. `networking.md` was not read, and neither was `resource_management.md` §7 beyond a grep of its socket and mount lines.
- The scoped files cite none of these sections, and the scripting-core flow touches no wire. The checks that matter here (the hot-reload paragraph, the `resource_management.md` §8.2 row, the `entity_model.md` Weapon mounts and Equipment-sets paragraphs) were read. This is a coverage shortfall to be aware of, not a skipped file.

## Open questions
- `context/lib/entity_model.md` still says "Decided, not yet built (`ready/E10--npc-equipment-sets/`)" in several places and links to a plan, which the style guide forbids. Its Entries rule, "`{ item, attachments }` or `{ item, muzzleSocket }`... Both, or neither, rejects load", predates `holstered`. These belong to the promotion-time doc amendments and are out of S22's scope. Flagging for whoever owns that pass.

## What's done well
- The extraction is clean and behavior-preserving, and the plan says so. The `types.rs` residue is only the re-export, the test import and the fixture field.
- `visual_deferral.rs` keeps "why" comments on the two non-obvious decisions: the whole-descriptor retention of a removed presentation-bearing descriptor, and the stale-holder-attachment case.
- The existing deferral tests in `core.rs` already cover mesh deferral, projectile restore, complete-deletion retention and tuning-only immediate deletion.

## Self-check
Every finding quotes live on-disk text read at HEAD da085b01a. HD-01 was checked by grepping `scripting.md` headings and bold labels, and HD-02's wording was checked against the `log::warn!` strings and `boot_sequence.md:301`. HD-03's visibility claim was checked at `entity_checks.rs:98` and `:146`. No Cargo or tests were run, so there is no runtime evidence. The reading gaps are listed above. Nothing here changes a brief Decision or Acceptance row.

## Memory note
No new user-memory facts learned. The user-memory snapshot was empty, and I did not query chat memory.
