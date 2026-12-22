# S19 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30, no overlay. Not written to disk: the harness is read-only, so the coordinator saves this verbatim. No tests, Cargo or clippy were run, so there is no runtime evidence. For the extraction check I wrote two scratch files, `removed.txt` and `added.txt`, under the session scratchpad (`/tmp/claude-0/s/087699968018/scratchpad/`); nothing was written to the repo.

## Verdict
approve_after_fixes. There are no 🔴 findings.

- **Extraction.** The move of `combat.rs`, `movement.rs` and `presentation.rs` out of `refresh_plan.rs` is faithful. I diffed every line removed from the parent against the three child files. The only differences are signature formatting (`pub(super)`, one rustfmt rewrap) and `plan_defense_layers_refresh`, which was deliberately edited.
- **Comments.** The new `equipment.rs` carries almost no "why" for its non-obvious rules. Its governing doc pointers do not describe reload behaviour. The three extracted headers cite a section that does not exist.
- **Counts.** Findings: 4 🟡 (HD-01 to HD-04) and 6 🟢 (HD-05 to HD-10).

## Code findings

### 🟡 Should fix
**S19-HD-01 · comment drift · `combat.rs:1-2`, `movement.rs:1-2`, `presentation.rs:1-2`.**
- Quoted live text (identical in all three files): `//! Component descriptor refresh builders.` and `//! See: context/lib/scripting.md §2 (Hot reload).`
- `scripting.md` §2 ("Context Model") has no "Hot reload" section. The only hot-reload mention in §2 is the Luau virtual-module sentence "Virtual module loads are not file dependencies for staged hot reload".
- No library doc carries a descriptor-refresh contract. The closest are the `DescriptorProvenance` row in `entity_model.md` §2 Components, `entity_model.md` §2 "Defense layers" (hot reload keeps layer values), and `movement.md` §4 Swim and Vault (what survives a rebuild).
- All three files also have byte-identical line 1, so it does not say what each owns (defense layers, health and weapon; movement posture; light and emitter). `development_guide.md` §5.2 asks for "what this file owns".
- Fix: give each file its own owner line and cite sections that exist. For example, `combat.rs` → `entity_model.md` §2 (Health, DefenseLayers, Weapon); `movement.rs` → `entity_model.md` §7b and `movement.md` §4; `presentation.rs` → `entity_model.md` §2 (Light, BillboardEmitter).
- `runtime/visual_deferral.rs:2` and `runtime/staged_commit.rs:2` use the same nonexistent `scripting.md (Hot reload)` pointer. They are out of scope; I note them for the same fix.

**S19-HD-02 · missing "why" · `equipment.rs:9-25`, `26-31`, `49-56`, `114-148`, `189-227`.**
- `plan_equipment`, `apply_equipment`, `effective_health` and `fill_added_capacities` have no doc comments (`pending_items` has none either; see HD-05).
- `equipment.rs:23` is `if current.has_declared_equipment() && declared {`, followed by `return;`. It is the core contract: "Hot reload never re-equips" surviving declarations, with set edits reaching only the next spawn or equip. A reader cannot tell this return is deliberate.
- `equipment.rs:49-56` (`let mut seen = BTreeSet::new();` … `(seen.insert(name) && descriptor.weapon.is_some())`) implements the first-descriptor lookup rule. The sibling code in `crates/sim/src/scripting/builtins/npc_equipment.rs:11-12` explains it: "Match the canonical first-descriptor lookup even when a duplicate name's first descriptor has no weapon component". The reload copy says nothing.
- `equipment.rs:26-31` reads `new_descriptor.mesh` for built-in detection. That mesh is the post-visual-deferral table, which is why an implicit repoint uses the retained rig. The code does not say so.
- `equipment.rs:123-127` picks `source.spawner.unwrap_or(entity)` as the warning owner. This sets the warn-once scope, which matches the key owner at spawn, and it is not documented.
- `fill_added_capacities` (`189-227`) is the one place that decides "a layer whose capacity the add changed arrives full". It has only the inline comment at 214-215.
- The durable library does not carry the reload exceptions. A grep of `context/lib` for "re-equip", "adds or removes equipment" and "implicit attack" finds nothing. `entity_model.md` §2 Equipment sets and §7c "Equipment and switching" mention reload only as "reject a hot reload that would strand a rest". The `See: entity_model.md §7c; scripting.md §2` header on `equipment.rs` therefore leads to docs that do not describe this module's rules (the brief's "Hot reload never re-equips" and add/remove-at-once Decisions). These comments are the only durable statement until the lib is amended.
- Fix: add a doc comment to `plan_equipment` stating the three outcomes (surviving declaration: leave alone; add or remove: re-derive from the retained key and draw seed; implicit: repoint to the attack weapons) and why. Add one-line "why" comments at 23, 49 and 123.

**S19-HD-03 · drift hazard (duplicated derivation) · `equipment.rs:33-81` against `crates/sim/src/scripting/builtins/npc_equipment.rs:50-85`.**
- Both build `NpcEquipmentItems` from a chosen entry. They use the same rules: filter weapons by resolved names, wield only a carried non-built-in weapon, else the first non-built-in carried weapon, and map the set's layer capacities.
- The sim copy is `equip_at_spawn`; the reload copy is inline in `plan_equipment`. Neither points at the other, and the weapon-name catalog is built twice (`resolved_weapon_names` in sim, an inline `BTreeSet<&String>` here).
- `scripting-core` cannot depend on `sim`, but the rule could sit beside `NpcEquipmentItems` in `entities`.
- Minimum fix: a comment on each copy saying it mirrors the other and what must change in both.
- Behavioural difference worth stating: spawn builds default (empty) items when equipment is declared but nothing was chosen (`npc_equipment.rs:101-102`), while reload does `let Some(chosen) = chosen else { return; };` (`equipment.rs:46-48`). It is unreachable under load validation (non-empty list, not all weights zero), but it is undocumented.

**S19-HD-04 · comment drift, adjacent contract · `combat.rs:6-9` and `entity_model.md` §2 "Defense layers and damage types" (line 112).**
- `combat.rs:6-9` reads: "Defense layers ride with health: rebuild them by layer name, keeping values, last good parameters and the last-hit stamp; add a layered component the edit introduced, or remove one it dropped."
- The live function now also reapplies the instance's worn capacity overrides before values clamp (`effective_health`, `combat.rs:22`). On an equipment add it also fills layers whose capacity changed (`fill_added_capacities`, `combat.rs:27-33`). The doc states neither.
- `entity_model.md:112` reads: "a kept layer clamps at once to a lowered literal capacity". For an equipped NPC the kept layer now clamps to the override capacity. Reload test `refresh_plan.rs:2217` pins armor at 30 of a set's 40 over a base capacity of 0 or 5. The lib text is wrong for that case once equipment ships. It is currently masked because the lib still says equipment is "decided, not yet built".
- Fix: add one sentence to the `combat.rs` doc. Amend `entity_model.md` §2 at landing (it is not on the brief's explicit docs-amended list).

### 🟢 Nits
**S19-HD-05 · likely clippy · `equipment.rs:150-153`.** `fn pending_items<'a>(plan: &'a DescriptorRefreshPlan, entity: EntityId) -> Option<(&'a NpcEquipmentItems, bool)>` has one input reference, so the explicit `'a` looks elidable (`clippy::needless_lifetimes`). Unverified: I did not run clippy. The plan says preflight clippy has not run yet.

**S19-HD-06 · avoidable cost on the reload path (not per-frame) · `equipment.rs`.**
- `effective_health` (171) does `let mut health = base.clone();` unconditionally. This runs for every health-bearing entity on every reload, including props and pawns that have no equipment and no overrides. The old code passed `&health` with no clone. Skip the clone when there is no pending item set or no `layer_capacities`.
- `pending_items` scans `plan.actions` linearly at 172, 196 and, per layer, at 203. Hoist it once per call.
- `plan_equipment` rebuilds `weights` (42) and the `weapons` catalog (49-56) per entity, although both depend only on the descriptor list. It is only reached after the early return, so the cost is bounded, but it could be hoisted.

**S19-HD-07 · structure · `refresh_plan.rs:8-10, 14-29, 497`.**
- The children use `use super::*`, so the parent keeps imports it never uses itself. My count shows zero parent uses (lines 32-528) of `FalloffKind`, `LightKind`, `LightDescriptor`, `parse_bool`, `parse_f32`, `parse_nonneg_f32`, `parse_vec3`, `MovementState`, `Transform` and `DefenseLayersComponent`. They are imported at lines 15-28 only for the children, which hides each child's dependencies.
- `use combat::*;` sits beside path-qualified `equipment::plan_equipment`, which is inconsistent.
- `plan_touchable_replace` (497) is the only component builder left in the parent.
- Each child could import what it uses.

**S19-HD-08 · header and consistency · `refresh_plan.rs:1`, `214-217`.**
- Line 1 is `// Hot-reload refresh planner for live descriptor-authored components.` with no `See:` line (§5.2 wants two lines). The file is now the root of four child modules and was heavily edited (§5.4).
- The `NpcEquipment` arm silently counts a missing target (`summary.dropped_missing_targets += 1; continue;`). The Replace and Remove arms log `log::warn!("[Scripting] dropping descriptor refresh action for missing entity …")` at 233 and 249.

**S19-HD-09 · tests in `refresh_plan.rs`.**
- Exact float equality, contrary to `testing_guide.md` §3: `assert_eq!((layers.layers[0].capacity, layers.layers[0].value), (40.0, 30.0))` at 2238-2239, `(0.0, 0.0)` at 2266 and `(70.0, 70.0)` at 2291. Use an epsilon.
- Fixture JSON is on single lines of 162, 238, 189 and 245 characters (2161-2164, 2274). Line 2274 is also unformatted: `new.equipment=Some(…`.
- Missing blank lines before `fn npc_reload_fixture` (2156/2157) and before `#[test]` at 2326.
- `npc_equipment_reload_new_expression_layer_retains_deferred_fill_when_equipment_is_added` (2327) is cited by no A-row in `proof-map.md` or `plan.md`. The R32 key counts "27 prior +5 equipment", but only four are mapped, at `#L2217`, `#L2246`, `#L2270` and `#L2300`. I verified those four anchors against the live file.

**S19-HD-10 · small readability · `equipment.rs`.**
- Line 52 `.filter_map(|descriptor| {` shadows the function parameter `descriptor` (line 11), which the `builtin` closure also captures.
- Line 109 `descriptor.canonical_name.clone().unwrap_or_default()` hides an impossible `None` (the entity is matched by canonical name). Prefer `expect`, or document it.

## Comment drift
- **🟡** HD-01 (dangling section pointer), HD-02 (reload contract unstated, and absent from the lib), HD-04 (`combat.rs` doc and `entity_model.md:112` no longer cover the override clamp).
- **Verified accurate, no finding:**
  - `refresh_plan.rs:85-86`: "Reload-only equipment toggle/implicit attack-repoint exception. Original spawn provenance remains in the registry, without selected set identity." This matches `apply_equipment`, which touches only items and the declared flag, and leaves `spawn` alone.
  - `equipment.rs:214-215`: the new-expression-layer Fill comment matches `DefenseLayersComponent::refreshed` setting `LayerRefill::Fill` for new expression layers.
  - The moved `plan_weapon_replace` and `plan_health_replace` comments match `WeaponComponent::refresh_from_descriptor` (it cancels activation) and `HealthComponent::refresh_from_descriptor`.
  - The `movement.rs` symbol references all exist: `break_off_vault`, `leave_swim_without_swim_block`, `carry_life_state_stamps`, `capsule_is_standing`, and `movement_descriptor_from_js/_lua`.
  - The `entity_model.md` §7b reference is correct.
- **Resolved findings (listed in the packet, not re-reported):** none touch these files.

## Coverage
| Path | Baseline +/- | Overlay | Ranges read |
|---|---|---|---|
| `refresh_plan.rs` | +251/−444 | 0 | 1-750 in full. The whole baseline diff, including every hunk after 750 (five `equipment: None` additions and the new tests 2157-2356). 751-2156 not read directly. |
| `refresh_plan/combat.rs` | +109 | 0 | 1-109, whole file |
| `refresh_plan/equipment.rs` | +227 | 0 | 1-227, whole file |
| `refresh_plan/movement.rs` | +149 | 0 | 1-149, whole file |
| `refresh_plan/presentation.rs` | +209 | 0 | 1-209, whole file |

Required context read in full: `context/lib/index.md`, `development_guide.md`, `testing_guide.md`, `context_style_guide.md`; the E10 `index.md`, `research.md`, `plan.md` (1-625) and `proof-map.md`.

Library sections read in full: `entity_model.md` §2 (21-119), §4 (159-184), §7b (301-318) and §7c (321-436). Excerpts only: `scripting.md` §2 (equipment, defense-layer and virtual-module paragraphs), §11 (defense-layers bullet, equipment facts, capacity exception) and §12 (equipment steps); `networking.md` (NPC carried-equipment paragraph, version-gate note, randomness note); `resource_management.md` §7 Sockets.

Producers and consumers read outside scope:
- `crates/entities/src/registry/npc_equipment.rs` 1-230
- `crates/entities/src/registry/npc_equipment/switching.rs` 94-120
- `crates/entities/src/components/defense_layers.rs` 176-241
- `weapon.rs` 414-460 and `health.rs` 140-170
- `crates/sim/src/scripting/builtins/npc_equipment.rs` 1-158
- `crates/scripting-core/src/runtime/staged_commit.rs` 300-449
- `staged_preflight.rs` 60-155
- `data_script.rs` 85-127

## Reading gaps
- `refresh_plan.rs` 751-2156: pre-existing tests, not read directly. I saw only the baseline diff hunks, which add `equipment: None` at five places.
- `networking.md`, `scripting.md` §12 and `resource_management.md` §7: read by targeted excerpt only. The scoped files do not cross them except through the presence-flag and revision effects, which belong to other slices.
- Behavioural correctness of reload (S21 staged commit, S24 caches) is out of this lens. The one cross-file check I made was the order of plan, apply and descriptor commit in `staged_commit.rs`.
- I cannot confirm HD-05 (clippy) without running clippy.

## What's done well
- A faithful, behaviour-preserving extraction. The moved bodies and their long rationale comments (capsule/pawn compatibility, ability-budget reset, swim/vault carry) survived verbatim.
- `refresh_plan.rs:78-82` (the `large_enum_variant` allow) remains accurate after the new variant.
- `apply_descriptor_refresh_plan` still preflights before applying, and the new equipment action reuses that guarantee. The `npc_equipment_reload_implicit_repoint_is_immediate_and_apply_rejection_is_atomic` test exercises it.
- Layer-override handling: `effective_health` plus `fill_added_capacities` keep the override-before-clamp ordering explicit, and the deferred-Fill comment is correct.

## Self-check
- Every finding quotes live on-disk text I read this session. Line numbers come from `grep -n` or `Read` of the live files; the `entity_model.md:112` quote was read from the live file.
- HD-05 is the only unverified claim (clippy). HD-06 and HD-07 are cost and structure observations. Neither is a correctness finding.
- I made no edits to source, tests, docs, plan or status files, and ran no tests.
- Nothing new for memory.
