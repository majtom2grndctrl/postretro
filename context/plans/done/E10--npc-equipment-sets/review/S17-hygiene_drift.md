# S17 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none).

## Verdict
**approve_after_fixes.** The slice has no live comment that would mislead an agent into a wrong action, so there are no 🔴 findings.

Five pieces of live text now describe a contract the diff changed:
- the `mounts` shape doc in `js/entity.rs`
- the component-shape docs in both entity readers
- the mount `item` error text
- the new `wield` raw-value check in `lua/behavior.rs`
- a stale "SDK task 8" pointer in the tests

One new log tag breaks the `[Scripting]` convention. The changelog has no entry for the equipment surface or the new load rejections; that file is outside the scoped paths.

I diffed the moved Luau behavior-validation bodies against the old `lua/entity.rs`. They are identical except for the added `wield` block (`lua/behavior.rs:53-60`), which is undocumented (HD-04).

## Code findings

### 🟡 Should fix

**S17-HD-06 — Log tag convention.**
- Where: `crates/scripting-core/src/data_descriptors/js/entity.rs:152` and `lua/entity.rs:193`.
- Live text: `"[scripting] archetype `{owner}`: components.equipment without behavior is ignored"`.
- Problem: `grep` finds 132 `[Scripting]` tags under `data_descriptors/` against 2 lowercase `[scripting]`. The two are exactly these new lines, and the baseline had none. `development_guide.md` §6.1 requires a subsystem tag.
- Fix: use `[Scripting]`. `tests/equipment.rs:319-322` asserts only the substrings "prop" and "without behavior", so no test changes.

**S17-HD-07 — Missing changelog entry (outside the scoped paths; the coordinator may want to dedupe).**
- Where: `docs/changelog.md`, `## Unreleased`.
- Problem: the code-review checklist asks for a line for any change a game developer would notice. `grep -i "equipment|defineGear|holstered"` in `docs/changelog.md` returns nothing.
- What is missing: `defineEquipment`/`defineGear`, `mesh.mounts` gaining `holstered`, and the behavior of the `wield` action.
- Upgrading step needed: an archetype whose attacks name two non-built-in weapons now rejects at load. That rule is proved at `tests/mounts.rs:382` in the proof map (A022).
- Fix: add an `### Added` line and an Upgrading step.

### 🟢 Nits

**S17-HD-11 — Re-export placement and visibility.**
- Where: `data_descriptors/mod.rs:68-70`.
- Live text: `mod equipment_lowering;` / `mod error;` / `pub use equipment_lowering::equipment_entries_from_json;`.
- Problem: the `pub use` sits inside the alphabetised `mod` list. The file keeps re-exports in the block from line 130 on.
- Visibility: `data_descriptors` is `pub mod` (lib.rs:88), but the only callers are `js/equipment.rs:17` and `lua/equipment.rs:15` (`rg` finds no other caller). A `pub(crate) use` in the re-export block would match the sibling `lower_behavior` and `lower_attack_weapon_and_mode` re-exports.

**S17-HD-12 — Exact float equality in tests, and a magic value.**
- Where: `tests/equipment.rs:72` (`assert_eq!(..capacity, 1e12)`), `:75` (`[3.0, 1.0, 0.0]`) and `:106` (`weight, 1.0`).
- Problem: `testing_guide.md` §3 says never assert exact equality on floats. These are literals passed straight through, so the risk is low.
- Why 1e12: it is the "finite capacity above the base-layer ceiling" case, but nothing says so.
- Fix: one comment line saying the value is chosen to exceed the base-parameter ceiling.

## Comment drift

### 🟡 Weakened or wrong now

**S17-HD-01 — Stale `mounts` shape in the mesh doc.**
- Where: `js/entity.rs:330-335`.
- Live text: ``mounts?: ({ item: string, attachments: { [socket]: string } } | { item: string, muzzleSocket: string })[] }``.
- Problem: this diff changed the shape. `mounts_from_js` (`js/mesh_mounts.rs:70-72`, updated in the diff) and `MOUNT_KEYS` (`entities/.../mounts.rs:26`) now accept `holstered`, and `item` may be a gear identity. This adjacent doc was not updated.
- Fix: `mounts?: ({ item, attachments?, holstered? } | { item, muzzleSocket })[]`, with `item` named as a weapon or gear name.

**S17-HD-02 — Component-shape docs omit `equipment`, and "raw adapter" is stale.**
- Where: `js/entity.rs:11-13` and `lua/entity.rs:11`.
- Live text: ``components?: { ... behavior?: BehaviorGraphDescriptor, light?: LightDescriptor, emitter?: BillboardEmitterComponent } }``. The JS doc then says "Life states use a schema-aware raw adapter so unknown keys and empty objects reach validation."
- Problem: `components.equipment` is now read at `js/entity.rs:146-158` and `lua/entity.rs:184-199`. It uses its own raw adapter (`js/equipment.rs`, `lua/equipment.rs`) precisely so unknown keys, undefined and non-enumerable keys survive.
- Fix: add `equipment?: EquipmentEntry[]` to both shape lists, and name equipment beside life states in the JS adapter sentence.

**S17-HD-03 — Mount `item` error says weapon-only.**
- Where: `js/mesh_mounts.rs:104` and `lua/mesh_mounts.rs:127`.
- Live text: ``"`{path}.item` must be a weapon name; `defineEntity` lowers a weapon descriptor to its canonical name"``.
- Problem: `MountDescriptor.item` is documented as "Canonical weapon name or gear identity" (`entities/.../mounts.rs:35`). The `mounts_from_*` doc comments were updated to "identity name"; the error strings were not. A hand-written gear entry with a non-string `item` is told to supply a weapon.
- Fix: "must be a weapon or gear name; `defineEntity` lowers a weapon descriptor and `defineGear` a gear handle to its name".
- Test impact: this changes the expected string pinned at `tests/mounts.rs:188`, which is outside the S17 paths. The related `validate` text "non-empty weapon name" at `mounts.rs:131` is also outside the paths.

**S17-HD-04 — New `wield` raw-value check has no why, and the docs omit it.**
- Where: `lua/behavior.rs:53-60`.
- Live text: `if let LuaValue::Table(action) = table.raw_get("action")... && !matches!(action.raw_get::<LuaValue>("wield")..., LuaValue::Nil) { reject_vm_values_lua(&action, &format!("{path}.action"))?; }`.
- Problem: this block is new. It is inside a function documented as "Check the declaration of every stance and attack handle reachable from `table`" (lines 33-34). The caller doc (lines 13-18) lists only handle declarations and activity `sound`. Nothing says why a `wield` action's own fields (for example `at = function`) are checked here: the JSON bridge would turn them into `null` and read them as omitted. It also fires on any reachable table with an `action` field, not only activities.
- Fix: add to both docs "and a `wield` action's raw fields", plus one why line.

**S17-HD-05 — Stale plan-task pointer.**
- Where: `tests/equipment.rs:1`.
- Live text: `// Raw handles deliberately exercise production converters before SDK task 8.`
- Problem: the SDK constructors exist and are tested beside it in `tests/equipment_sdk.rs`, whose header says "through the real preludes". The pointer is to an ephemeral plan task number and is no longer true. The file also lacks the guide's two-line "what / governing context" header.
- Fix: "Raw handles exercise the production converters directly; `equipment_sdk.rs` covers the SDK constructors. See: context/lib/scripting.md §2."

### 🟢 Context worth adding

**S17-HD-08 — Misplaced comment in the `wield` branch.**
- Where: `behavior_lowering/mod.rs:283`.
- Live text: `// Canonical strings also serve the normalized native descriptor seam.`
- Problem: it sits above the `at` check (284-291), but it explains the object-only weapon rewrite at 276-282, where a string `wield` passes through untouched. As placed it reads as describing `at`. `resolve_action` has no doc for the new branch, and the file header (lines 1-2) and `lower_behavior`'s doc cover only attack and stance handles.
- Fix: move the comment above `if let Some(weapon)`, and add that the weapon handle in `wield` lowers to a canonical name here.

**S17-HD-09 — `restExits` has no why.**
- Where: `behavior_lowering/expand.rs:150-162,189-191`.
- Problem: the code records only the authored rows' targets, so generated `breakOn` rows cannot count as an exit. The rationale exists only in the consumer docs (`foundation .../recursive.rs:88-90`, `attack_availability.rs:206-207`). The `expand_level` doc at 112-115 does not mention that it now also writes the exit table.
- Fix: one line at the insertion saying the table holds authored exits only, so a `breakOn` row never excuses a stuck rest.

**S17-HD-10 — Context pointer text is imprecise (and a related header is stale).**
- Where: `equipment_lowering.rs:2`, `js/equipment.rs:3`, `lua/equipment.rs:3`.
- Live text: `See: context/lib/scripting.md §2 (Equipment sets and gear).`
- Problem: the actual §2 paragraph is "Equipment set and gear declarations" (scripting.md:91). The pointer should use that name.
- Related: `attack_mode_lowering.rs:1-3` says it lowers "an attack's `weapon` and `mode` references". `weapon_entity` is now also the shared weapon-identity reader for `wield` and equipment sets, which the header does not say.

## Coverage

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| `attack_mode_lowering.rs` | +1/-1 | 0 | diff; 1-30, 180-300 |
| `behavior_lowering/expand.rs` | +18/-1 | 0 | 1-593 (full) |
| `behavior_lowering/fixtures/stance_overhead_slam.lowered.json` | +1/-0 | 0 | full |
| `behavior_lowering/lowering_only.rs` | +1/-0 | 0 | 1-145 (full) |
| `behavior_lowering/mod.rs` | +19/-0 | 0 | 1-580 (full) |
| `behavior_lowering/stance_tests.rs` | +15/-0 | 0 | diff; 71-131 |
| `behavior_lowering/tests.rs` | +1/-0 | 0 | diff |
| `equipment_lowering.rs` | +208/-0 | 0 | 1-208 (full) |
| `js/entity.rs` | +16/-0 | 0 | 1-471 (full) |
| `js/equipment.rs` | +119/-0 | 0 | 1-119 (full) |
| `js/mesh_mounts.rs` | +15/-5 | 0 | 1-147 (full) |
| `lua/behavior.rs` | +228/-0 | 0 | 1-228 (full); body-diffed against the old `lua/entity.rs` |
| `lua/entity.rs` | +20/-214 | 0 | 1-514 (full) |
| `lua/equipment.rs` | +97/-0 | 0 | 1-97 (full) |
| `lua/mesh_mounts.rs` | +13/-5 | 0 | 1-164 (full) |
| `data_descriptors/mod.rs` | +5/-0 | 0 | 1-198 (full) |
| `tests/equipment.rs` | +418/-0 | 0 | 1-418 (full) |

**Required context read.**
- `context/lib/index.md`, `development_guide.md`, `testing_guide.md` and `context_style_guide.md`: full.
- E10 `index.md`, `research.md`, `plan.md` (lines 1-625) and `proof-map.md`: full.
- `entity_model.md` 60-71, 114, 175 and 321-436 (§7c complete).
- `scripting.md` 33-136 (§2 complete), 690-756 (§11) and 844.
- `resource_management.md` 514 (Sockets paragraph).

**Producers and consumers read outside scope.**
- `crates/entities/src/data_descriptors/types/equipment.rs`, 1-293: the schema and validators the lowering feeds.
- `entities/.../types/mounts.rs`, 1-40, 105-140: `MOUNT_KEYS`, the `item` doc and the `validate` text.
- `foundation/src/data_descriptors/types/behavior/recursive.rs`, 70-100: the `rest_exits` doc.
- `scripting-core/src/runtime/attack_availability.rs`, 190-235: the `restExits` consumer.
- rquickjs-core 0.14.0 `value/object.rs`, `Filter` semantics. I confirmed `Filter::new().string()` includes non-enumerable keys, so `js/equipment.rs:96-98` is accurate.
- `docs/changelog.md`, the head of `## Unreleased`, and a grep.

## Reading gaps
- `networking.md` (snapshot ordering and version gates): not read, because the lowering flow does not cross it.
- `scripting.md` §10 and §12 (hot reload): not read; only the §12 equipment-steps line (844) via grep.
- `entity_model.md` §2 and §4: only the paragraphs on Weapon vocabulary, Weapon mounts, Equipment sets, MeshComponent and Equipment selection, not the whole table.
- `resource_management.md` §7: only the Sockets paragraph.
- `behavior_lowering/{declarations,prune,floor}.rs` bodies: unchanged by the diff, only grep-checked for `action` references.
- `stance_tests.rs`: read only the diff, the `offense()` fixture and the helpers (71-131). `tests.rs`: diff only. `tests/mounts.rs` and `tests/equipment_sdk.rs`: not read (outside scope); I only grepped the pinned error string.

## What's done well
- The Luau behavior-validation extraction is a clean move. Only visibility changed, and the one logic addition is isolated.
- The twin readers keep unknown, undefined and non-enumerable keys alive up to the closed schema. The `js/equipment.rs:96-98` comment explains this and matches `Filter` semantics. Tests pin the same-error parity between the two runtimes.
- `restExits` is guarded as a lowering-only field (`lowering_only.rs`, tests, and the fixture and test updates), and its consumer docs name the stuck-rest check.

## Self-check
- Every finding quotes the live on-disk text at the line I read. I did not use grep hits as a substitute for reading the scoped files.
- Findings I dropped: dated checkpoint history in `plan.md` is not a live comment, and status words in `context/lib` ("decided, not yet built") are owned by the docs-amendment step.
- I could not write the report file (harness is read-only), so this message carries the complete report.
- No tests, builds or Cargo were executed, so I claim no runtime evidence.
