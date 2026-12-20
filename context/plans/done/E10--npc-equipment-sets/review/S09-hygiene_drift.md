# S09 — Hygiene + Drift

Reviewer: independent hygiene_drift lens (sonnet); HEAD e9f3cdbd3; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths). Second pass: all required context and consumers read; HD-01..07 re-verified against live text and the brief.

## Verdict
approve_after_fixes. The code in scope is clean: no `unsafe`, no orphan TODOs, no wgpu leakage, no file over the size guidance. Header section pointers resolve (`entity_model.md` §2 Equipment sets line 71, §4 Equipment selection line 175, §7c Equipment and switching line 426). The drift is confined to comments that did not keep pace with the diff. `validate_across_components` still documents the pre-E10 contract. The `behavior_draws.rs` header ignores the third, stateless stream. `requests.rs` has no governing-context pointer. The rest are missing "why" notes and small wording drifts. Nothing found changes a brief Decision or Acceptance row. The `clear_npc_death_latch` reset that I first rated as drift turned out to be an owner-ruled behavior; I downgraded it to a missing "why". No tests were executed.

## Code findings
### 🟢 Nits
S09-HD-07 — `crates/foundation/src/brain.rs:673` — `    #[test]` follows the previous test's closing `}` on line 672 with no blank line. Fix: add one.

S09-HD-10 — `crates/entities/src/data_descriptors/types/equipment.rs:175` — `assert_eq!(entry().weight, 1.0);`. `testing_guide.md` §3 (Floating-point comparison): "Never assert exact equality on floats." The value is a serde default of exactly 1.0, so the risk is low. Fix: use an epsilon compare, or `assert!((entry().weight - 1.0).abs() < f64::EPSILON)`.

S09-HD-11 — `crates/entities/src/registry/npc_equipment.rs:202` and `:313` — two test modules (`mod tests`, `mod presence_tests`) in one file. `testing_guide.md` §4 expects one co-located `mod tests`. Fix: fold `presence_tests` into `tests`.

## Comment drift

S09-HD-01 · 🟡 · `crates/entities/src/data_descriptors/types/entity.rs:437-444`
Live text: "The checks only the mesh and the behavior together can make, run by both entity readers ... The weapons its attacks name may also share a mount socket only with one model ([`super::mounts::validate_shared_attack_sockets`])."
Code at 446-487 now also:
- validates `equipment` entries against `health` (446-452);
- rejects more than one non-built-in attack weapon when `equipment` is absent (453-475);
- runs the shared-attack-socket check only when `self.equipment.is_none()` (481-487).

The doc mentions none of this and presents the socket rule as unconditional. An agent trusting it would believe the rule still guards equipment archetypes, when the brief moves it to a per-set rule over `holstered` maps (brief Decisions line 23). The one-wieldable rejection is an owner ruling (brief line 30, owner 2026-12-10).
Fix: rewrite the doc to list the three equipment-aware checks. Say the shared-attack-socket rule applies only to archetypes without `equipment`, and that sets get the per-set rule in the mod-wide pass.
Re-verified: kept.

S09-HD-02 · 🟡 · `crates/foundation/src/behavior_draws.rs:1-16` (header) and `:48-53`
Live text: "the counter-based streams the `activityRoll` fact and a stance hold's hidden release time draw from ... a brain stores no RNG state beyond its seed and one counter per stream ... The roll and the release time draw from separate streams". The header's "See:" lists only `networking.md` and `entity_model.md §7c (Stances and attacks)`.
A third stream, `Equipment`, exists (line 49). Per the brief (Path, "counter 0, no stored counter") and research ("a one-off draw can pass counter 0 and store nothing"), it is a single stateless spawn draw. `equipment_draw_index` never advances `counters[2]`, and nothing calls `next_unit(Equipment)`. So "one counter per stream" is only vacuously true for it. The header neither mentions the stream nor points at `entity_model.md §4 (Equipment selection)`, where the contract lives. The `BehaviorDrawStream` doc (lines 38-40, "Each stream keeps its own counter") has the same gap.
Fix: add one header sentence saying the Equipment stream is a single draw at counter 0, never stored. Add the §4 pointer to the "See:" list.
Re-verified: kept.

S09-HD-03 · 🟢 (was 🟡) · `crates/entities/src/registry/npc_lifecycle.rs:228-230`
Live text: `fn clear_npc_death_latch(&mut self, id: EntityId) { self.reset_npc_equipment_weapons(id);` (no doc comment).
The name and body read as a health-latch reset, but it now also bumps `life_revision`, drops the switch and clears pending weapon operations. Re-verification against the brief: a corpse raised by `setLifeState` "comes back carrying and wielding them, with fresh weapon state" (brief line 29). Research round 4 says the same ("A raised corpse gets fresh weapon state"). All three callers (lines 165, 194, 216) are the corpse-to-living or corpse-to-down paths. So the behavior is an owner ruling, not drift. What is missing is the "why" at the call site.
Fix: add a one-line comment, e.g. "A raised corpse keeps its items but its weapon resources start fresh (E10 brief, One wielded weapon)". Withdrawn as a 🟡 drift; kept as a 🟢.

S09-HD-04 · 🟢 · `crates/entities/src/data_descriptors/types/mounts.rs:57-58`, `:38-39`, `:131`, `:138`
Live text:
- "The table entry for `item` (a canonical weapon name), if this character declares one."
- `attachments` doc: "`None` for a `muzzleSocket` entry; present, it is never empty."
- Error text: "`{path}.item` must be a non-empty weapon name" and "`{path}.item` repeats weapon `{}`; each weapon takes one entry".

`item` may now be a gear identity (the `MountDescriptor.item` doc at line 34 says so). `attachments` is also `None` for a holstered-only entry. The two error strings say "weapon" for a gear entry, which would mislead a modder.
Fix: "canonical weapon or gear name"; "`None` for a `muzzleSocket` or holstered-only entry"; "non-empty item name" and "repeats item `{}`; each item takes one entry". If any test pins those strings, update it with them. I did not search for such tests.
Re-verified: kept, extended with the error strings.

S09-HD-05 · 🟢 · `crates/foundation/src/brain.rs:175-177`, `:266-267`, `:287-288`
Live text: `/// Named equipment identity reads; both project as Bool.` sits above `CARRIES_INPUT_PREFIX` only. `WIELDS_INPUT_PREFIX`, `BrainInputRef::Carries` and `BrainInputRef::Wields` have no docs, though every neighbour states the read's meaning and "checked at load". `resolve_brain_input`'s doc still reads "or `None` when it belongs to neither the fixed table nor the `@state.` namespace".
That last sentence was stale before this diff, since defense, attack-turn and status reads existed. This diff adds two more prefixes to it. `scripting.md:750` defines the meaning: `carries` is true while carried; `wields` is true only once fully raised, or while a built-in is carried.
Fix: one-line docs on the second constant and both variants, saying what each read means, with the `wields` raised and built-in rule. Make the `resolve_brain_input` doc say "neither the fixed table nor a prefixed namespace".
Re-verified: kept.

S09-HD-06 · 🟢 · missing "why" and one incomplete doc
- `crates/entities/src/registry/npc_equipment/switching.rs:96-97`. Live text: "Equip/reload cancellation preserves the ordered lower's cancellation side effect". Callers also include settled-death and missing-incoming-descriptor cancels: `crates/ai/src/weapon_controller/lifecycle.rs:47` and `:72`. The doc names two of the four callers; the two un-named ones are lifecycle (death, missing descriptor). Fix: say "equip, reload, settled death or a removed incoming descriptor".
- `switching.rs:87` (`mark_npc_equipment_script_step`) and `:105` (`clear_npc_wield_source`) have no docs. The rule behind `script_applied_tick` is "a script step wins the tick over the graph" (`entity_model.md` §7c, brief line 34). The rule behind `clear_npc_wield_source` is timer fallback once the owning entry left (`ai/.../switching.rs:143-144`).
- `switching.rs:63` (`begin_npc_equipment_switch`) returns `false` when nothing is wielded. The doc does not say so; the AI caller depends on it (`ai/.../switching.rs:188`).
- `crates/entities/src/data_descriptors/types/entity.rs:433` (`pub equipment: ...`) is the only new descriptor field with no doc. `EquipmentEntryDescriptor.weight` (`equipment.rs:38`) does not say that weight 0 means "reachable only by key or `equip`" (`entity_model.md` §4).
Fix: one-line docs each.
Re-verified: kept; first bullet is new.

S09-HD-08 · 🟡 · `crates/entities/src/registry/npc_equipment/requests.rs:1-2`
Live text: "// One reaction-ordered host queue; subjects are captured when the reaction\n// executes and descriptor names resolve only at next-tick apply." No "See:" line. `development_guide.md` §5.2 requires a header of "what this file owns, then which context file governs it". Every sibling in the diff has one (`npc_equipment.rs:4`, `switching.rs:3`). The text is accurate against `sim/src/sim/npc_equipment.rs:17-88` and `scripting.md:844`, but it leaves an agent no context pointer.
Fix: add `// See: context/lib/scripting.md §12 (Equipment steps), entity_model.md §7c.`

S09-HD-09 · 🟢 · `crates/entities/src/registry/npc_equipment.rs:1-4`
The header is three lines of prose plus the "See:" line. §5.2 says two lines and "orient, not educate". Fix: trim to two description lines.

## Open questions (not findings)
- `context/lib/entity_model.md` lines 71 and 426 cite `ready/E10--npc-equipment-sets/`, but the plan lives in `in-progress/`, so the pointer is already broken. `context_style_guide.md` §Documentation Lifecycle also says the durable library never links to plans. Lines 71/114/175/426, `index.md:104`, `scripting.md` lines 91/750/755/821/844, `networking.md` lines 375/1456/1491 and `resource_management.md` §7 say "decided, not yet built", which is the sanctioned wording until the plan lands (plan.md line 225: durable context is updated at "land the plane"). I withdraw this as a finding; it belongs to the landing doc pass. Two items for that pass:
  - drop the plan paths;
  - update the carried-mounts bullets, `entity_model.md:80-81`, which still say an entry is "`{ item, attachments }` or `{ item, muzzleSocket }`" and omit `holstered`.
- `development_guide.md` §1 says "Domain logic stays out of `entities`". `registry/npc_equipment/switching.rs` holds phase transitions (`finish_npc_equipment_lower`, `finish_npc_equipment_raise`, `reset_npc_equipment_weapons`). It keeps only the projection while the countdown stays in sim/AI, and the brief places carried state in the registry (brief line 402), so I did not file it. A placement reviewer may want to confirm.
- `crates/foundation/src/behavior_draws.rs:71-81` (`deserialize_counters`) reads the counters as `Vec<u64>`. I found no non-JSON serializer for `BehaviorDraws` in the repo (grep), and the test is JSON only. If a length-less format ever carries it, the array and `Vec` encodings differ. Not verified further.

## Coverage
Ranges read by path. "diff" is the baseline diff for the path, read in full; "(full)" is the complete current file.

| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| entities/src/attack_mode_numbers.rs | +1/−0 | 0 | diff |
| entities/src/components/brain.rs | +1/−0 | 0 | diff |
| entities/src/data_descriptors/mod.rs | +2/−0 | 0 | diff |
| entities/src/data_descriptors/types/entity.rs | +40/−2 | 0 | diff; 395-621 (struct, `validate_across_components`, `repeating_releases_loop`, `InventoryDescriptor`, test module) |
| entities/src/data_descriptors/types/equipment.rs | +293/−0 | 0 | 1-293 (full) |
| entities/src/data_descriptors/types/mounts.rs | +67/−58 | 0 | diff; 1-245 (full); no test module in the file |
| entities/src/data_registry.rs | +1/−0 | 0 | diff |
| entities/src/lib.rs | +3/−1 | 0 | diff |
| entities/src/life_state_table.rs | +1/−0 | 0 | diff |
| entities/src/registry.rs | +12/−0 | 0 | diff |
| entities/src/registry/npc_equipment.rs | +347/−0 | 0 | 1-347 (full) |
| entities/src/registry/npc_equipment/requests.rs | +75/−0 | 0 | 1-75 (full) |
| entities/src/registry/npc_equipment/switching.rs | +321/−0 | 0 | 1-321 (full) |
| entities/src/registry/npc_lifecycle.rs | +12/−0 | 0 | 1-355 (full) |
| foundation/src/behavior_draws.rs | +20/−2 | 0 | diff; 1-45; 45-244 (rest of non-test source and first tests) |
| foundation/src/behavior_draws/equipment.rs | +109/−0 | 0 | 1-109 (full) |
| foundation/src/brain.rs | +51/−5 | 0 | diff; 1-30; 160-182; 238-300; 402-448 and 660-694 (tests) |

Context read in full:
- `context/lib/index.md` 1-216;
- `development_guide.md` 1-454;
- `testing_guide.md` 1-272;
- `context_style_guide.md` 1-214;
- `entity_model.md` 21-120 (§2), 159-186 (§4), 321-435 (§7c);
- `scripting.md` 33-135 (§2), 690-763 (§11), 765-854 (§12 up to and including Entity addressing and Equipment steps); `scripting.md:913` (hot reload) as a line read;
- `networking.md` lines 375, 1456 and 1491 (equipment, version-gate and randomness clauses); the rest of `networking.md` was not read;
- `resource_management.md` 496-541 (§7);
- E10 `index.md` 1-425; `research.md` 1-265; `plan.md` 1-625; `proof-map.md` 1-168.

Consumers and producers read outside scope (path:ranges):
- `crates/sim/src/sim/npc_equipment.rs:1-175`;
- `crates/ai/src/weapon_controller/switching.rs:1-197` and `lifecycle.rs:1-135`;
- `crates/sim/src/scripting/builtins/npc_equipment.rs:90-175`;
- `crates/scripting-core/src/refresh_plan/equipment.rs:120-150`;
- `crates/sim/src/scripting/builtins/npc_mounts.rs:140-170`;
- `crates/ai/src/brain_scope/binding.rs:25-60`.

All doc claims for the storage API were confirmed against these call sites (queue ordering, restore after an emptied take, `has_declared_equipment`, warn-once scope, life_revision reset, script-step stamp).

## Reading gaps
- `networking.md`: only the three equipment clauses (lines 375, 1456, 1491) were read. The rest is not a contract my files cross. `scripting.md` §12 lines 856-935 (after Equipment steps) and `resource_management.md` outside §7 were not read for the same reason.
- `foundation/src/brain.rs` 300-402 and 448-660 (unchanged code and tests outside the diff) and `behavior_draws.rs` 244-end (unchanged tests) were not read.
- `entity.rs` 1-394 (unchanged parts of the descriptor module, outside the diff) was not read.
- Consumers outside the call sites above (netcode, scripting-core checks) were not read; they are other slices' lenses.

## What's done well
- `equipment_draw_index` normalizes weights by the maximum before summing, documents why ("so large finite weights cannot overflow"), and tests `f64::MAX` and subnormals.
- `deserialize_counters` loads older brain state with the new stream at zero and rejects extra counters; a test covers both.
- The switching operation queue documents why final-only reconciliation is insufficient ("loses the outgoing cancellation in wield → equip"), the kind of "why" comment this lens wants.
- Take/restore queue helpers reuse buffer capacity, and tests assert it.
- `validate_mounts` reports the first bad socket in sorted order so both runtimes agree, with the reason in a comment.

## Self-check
Every finding quotes live on-disk text from HEAD e9f3cdbd3, read in this pass; no overlay exists on these paths. HD-01 and HD-08 are verified against the current code and the brief, HD-02 against the brief, research and plan text on the stateless draw. HD-03 was downgraded after reading brief line 29 and research round 4, and the entity_model finding was withdrawn after reading the style guide's lifecycle rule and plan line 225. HD-04 to HD-06 and HD-09 to HD-11 are low-risk doc or test-style gaps. Line numbers were re-checked with grep. I ran no Cargo or tests, claim no runtime evidence, and did not check clippy. Open questions are unverified.
