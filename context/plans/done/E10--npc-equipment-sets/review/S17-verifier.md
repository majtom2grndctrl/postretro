# S17 — Verifier

Reviewer: independent verifier lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none on these paths; `git diff --stat 26a1227f8..HEAD -- crates/scripting-core/src/data_descriptors/` is empty).

Contract surface (from triage): twin closed keys, handle identity and kind, undefined/default behaviour, order, weight and layer capacity, and mesh mount shapes, as authored values pass through `equipment_from_js` / `equipment_from_lua` → `equipment_entries_from_json` → the entity descriptor. Also: behavior lowering keeps the authored rest exits and the wield action.

## Verdict
**approve_after_fixes.**

Both readers feed one shared lowering helper. That helper uses a closed serde schema (`deny_unknown_fields` on the entry, the set and the layer override) and one validator (`validate_equipment_entries`).

The surface agrees across layers on these points:
- **Handle kinds:** `equipment`, `gear`, the weapon `defineEntity` value, and `HandleRef::DefenseLayer`.
- **Defaults:** an omitted or undefined `weight` is 1; omitted `weapons`, `gear` and `layers` are `[]`; an omitted `wield` is `None`.
- **Order:** authored order is preserved in both VMs.
- **Numbers:** finite and ≥ 0, with no upper ceiling, as the brief states.
- **Mount shapes:** `holstered` is read by both runtimes; `MOUNT_KEYS` and `validate_mounts` reject `holstered` beside `muzzleSocket`.
- **Behavior lowering:** `restExits` records only the authored rest rows and leaves out the generated breakOn row. That matches the foundation doc and the `attack_availability.rs` consumer. The wield action lowers to the same canonical-name IR in both runtimes.

The single substantive mismatch is S17-CV-01: one capacity rejection path doesn't name the layer the brief says it must. The rest are nits and comment drift.

## Code findings

### 🟡 Should fix
**S17-CV-01** — `crates/scripting-core/src/data_descriptors/equipment_lowering.rs:112-113`

Quoted code:
```rust
let normalized = serde_json::from_value(entry.clone())
    .map_err(|error| invalid(format!("{path}: {error}")))?;
```

The layers loop (`:94-111`) checks only the `layer` handle; it never checks `capacity`.

Layers that disagree:
- **Brief, Decisions › Load rules (`index.md:83`):** "a capacity that is not a finite literal ≥ 0 (the rejection names the set and the layer)". Acceptance A083 repeats it: "names what its rule names … bad override capacity".
- **Code:** the `entities` validator names the layer only for a *numeric* bad capacity (`crates/entities/src/data_descriptors/types/equipment.rs:88-95`: `"{label} layer `{name}`" … "capacity must be a finite literal >= 0"`). A non-numeric capacity stops at serde first, and `serde_json::from_value` errors carry no field path.

Concrete sequence, the same in both runtimes:
1. An author copies the base-layer habit of writing an expression: `defineEquipment("kit", { layers: [{ layer: armor, capacity: runtime.const(40) }] })`. The string form `capacity: "40"` and a missing `capacity` behave the same way.
2. The TS SDK `lowerLayerOverrides` copies the entry unchanged. In Luau, a fluent ref is a table whose methods sit on its metatable, so the raw walk sees an object.
3. Expected: a rejection naming the set and the layer, e.g. "… set `kit` layer `armor`: capacity must be a finite literal >= 0".
4. Actual: `archetype `grunt` equipment[0] set `kit`: invalid type: map, expected f64` (or `missing field `capacity``). The layer isn't named.

A JS fluent `NumberRef` does name the layer, but only by accident: its own function properties trip the raw walk, whose label includes the layer. So the two runtimes also word the same mistake differently.

The existing test `npc_equipment_readers_reject_duplicates_empty_weights_and_invalid_capacities` covers only `capacity: -1`.

Proposed fix: in the layers loop, once the layer name is resolved, require `layer.get("capacity")` to be `Some(Value::Number(_))`. Otherwise return `invalid(format!("{path} layer `{name}`: capacity must be a finite literal >= 0"))`, using the same wording as the validator. Add a twin test for a string, an IR object and a missing capacity.

### 🟢 Nits
**S17-CV-02** — `crates/scripting-core/src/data_descriptors/js/mesh_mounts.rs:104` and `lua/mesh_mounts.rs:127`

Quoted: "`{path}.item` must be a weapon name; `defineEntity` lowers a weapon descriptor to its canonical name".

This line is unchanged, but it sits in a function the diff edits. Its doc comment now says "The SDK lowers each item to its identity name", and the brief makes `item` "weapon canonical name or gear name" (`index.md:224`).

Sequence: on a bare `defineMod` entity, `mesh.mounts: [{ item: visor, attachments: {...} }]` with an un-lowered gear handle rejects with a message that sends the author to weapon descriptors.

Fix: say "must be a weapon or gear name; `defineEntity` lowers a weapon `defineEntity` value or a `defineGear` handle to its name".

**S17-CV-03** — `js/equipment.rs:99-112` (`own_keys` insertion order) vs `lua/equipment.rs:47-70` (`table.pairs` hash order)

The project's twin rule is "same validation, same degradation". Both runtimes do reject, but the *first* reported field can differ.

Sequence: `{ set: { kind: "equipment", name: "kit", wield: <function>, typo: <function> } }`.
- QuickJS reports `….wield` (insertion order).
- Luau reports whichever key the hash order yields first.

The mesh reader avoids this on purpose (`js/mesh_mounts.rs:11-12`: "sorted so the first rejected key matches the Luau reader"). Errors raised at the serde stage are deterministic either way, because `serde_json::Map` is a BTreeMap and no `preserve_order` feature is enabled.

Fix: walk the string keys in sorted order in both raw adapters.

**S17-CV-04** — `js/equipment.rs:99`

Quoted: `for key in object.own_keys::<String>(Filter::new().string())`, with the comment "Include non-enumerable … own keys".

The TS `defineDefenseLayer` handle hides `current` and `capacity` as non-enumerable data properties (`sdk/lib/data_script.ts:689-690`). `HandleRef` is closed (`crates/foundation/src/defense.rs:54`: `#[serde(tag = "kind", deny_unknown_fields)]`).

Sequence: a set built without `defineEquipment`, the raw form `tests/equipment.rs` itself uses, with `layers: [{ layer: armor, capacity: 40 }]` where `armor = defineDefenseLayer("armor")`:
- QuickJS rejects with "not a declared handle: unknown field `current`".
- Luau loads, because the accessors live on the metatable and raw `pairs` sees only `kind` and `name`.
- The same JS handle loads in `components.health.layers`, which goes through the enumerable-only bridge.

Today only the SDK's `lowerLayerOverrides` hides this. Fix: in the layer branch of the JS raw walk, take only `kind` and `name` from an object whose `kind` is `defenseLayer`, or skip non-enumerable own keys whose value is a store ref.

## Comment drift
- 🟢 `js/entity.rs:11`: "Shape: `{ canonicalName?: string, …, components?: { inventory?…, behavior?…, light?…, emitter?… } }`". The new `equipment?` component is missing. `js/entity.rs:12-13`: "Most component data uses the JSON bridge and serde. Life states use a schema-aware raw adapter …". Equipment now uses one too. `lua/entity.rs:11` has the same shape list without `equipment`.
- 🟢 `lua/behavior.rs:13-18`: "Validate the behavior graph's raw Luau fields … every stance and attack handle's declaration … and `BehaviorActivityDescriptor.sound`". Also `:33-34`: "Check the declaration of every stance and attack handle reachable from `table`". Neither mentions the new wield-action VM-value guard at `:53-60`.
- 🟢 `equipment_lowering.rs:51-52`: "this function normalizes empty Luau containers only at known array positions". `array()` (`:15-18`) also turns an empty JS `{}` into `[]`, so JS `weapons: {}` loads as an empty list. That matches the established `listed_modes` and `take_attack_list` convention, but the comment says it's Luau-only.
- 🟢 `tests/equipment.rs:1`: "Raw handles deliberately exercise production converters before SDK task 8." Task 8 has landed, and this is a plan-task reference the development guide's §5.3 advises against. Suggest: "Raw handles exercise the production converters without the SDK."

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| attack_mode_lowering.rs | +1/−1 | 0 | 1-335 (full) |
| behavior_lowering/expand.rs | +18/−1 | 0 | 1-593 (full) |
| …/fixtures/stance_overhead_slam.lowered.json | +1/−0 | 0 | diff hunk |
| behavior_lowering/lowering_only.rs | +1/−0 | 0 | 1-145 (full) |
| behavior_lowering/mod.rs | +19/−0 | 0 | 1-580 (full) |
| behavior_lowering/stance_tests.rs | +15/−0 | 0 | diff hunk 1249-1266; 71-111 (fixture context) |
| behavior_lowering/tests.rs | +1/−0 | 0 | diff hunk; 295-325 |
| equipment_lowering.rs (A) | +208 | 0 | 1-208 (full) |
| js/entity.rs | +16/−0 | 0 | 1-230 (all hunks) |
| js/equipment.rs (A) | +119 | 0 | 1-119 (full) |
| js/mesh_mounts.rs | +15/−5 | 0 | 1-147 (full) |
| lua/behavior.rs (A) | +228 | 0 | 1-228 (full), compared against removed lua/entity.rs body |
| lua/entity.rs | +20/−214 | 0 | 1-514 (full) plus full diff |
| lua/equipment.rs (A) | +97 | 0 | 1-97 (full) |
| lua/mesh_mounts.rs | +13/−5 | 0 | 1-164 (full) |
| mod.rs | +5/−0 | 0 | diff hunks |
| tests/equipment.rs (A) | +418 | 0 | 1-418 (full) |

Required context read:
- Read in full: `context/lib/index.md` (1-216), `development_guide.md` (1-454), `testing_guide.md` (1-272), and E10 `index.md` (1-425), `research.md` (1-265), `plan.md` (1-626) and `proof-map.md` (1-168).
- `scripting.md`: 1-136 (§1, §2 complete) and 690-763 (§11 complete); §12 only through grep hits at 821 and 844 (equip/wield steps) and the hot-reload lines.
- `entity_model.md`: 21-185 (§2 Components, §3, §4) and 417-436 (§7c Stances and attacks, Equipment and switching).
- `resource_management.md`: 496-541 (§7).

Producers and consumers read outside scope:
- `crates/entities/src/data_descriptors/types/equipment.rs` 1-260.
- `types/mounts.rs` 1-220.
- `types/entity.rs` 395-504.
- `crates/foundation/src/data_descriptors/types/behavior.rs` 80-229 (`ActionVerb` / `RawActionVerb`).
- `foundation/src/defense.rs` 1-97 and the `HandleRef::from_json` region.
- `foundation/.../combat/health.rs` 45-56 and 130-211.
- `foundation/.../behavior/recursive.rs` 80-91 and 350-395.
- `crates/scripting-core/src/runtime/attack_availability.rs` 150-280 (the `rest_exits` consumer).
- `scripting-core/src/conv.rs` 100-326.
- `sim/src/scripting/builtins/npc_equipment.rs` 152-153 (`layer_capacity`).
- SDK: `sdk/lib/data_script/equipment.ts` and `.luau` (full), `entity_references.ts` and `.luau` (full), `data_script.ts` 300-470 and 640-720, `data_script.luau` 1000-1060, `attacks.ts` 44-66, `activation.ts` 1-80, `util/expression_refs.ts` 1-80, `sdk/types/postretro.d.ts` 3612-3629, `postretro.d.luau` 4324-4334.
- rquickjs 0.14 `Value::is_object`; mlua 0.12.2 `Table::pairs`, `raw_get`, and Luau number conversion.

## Reading gaps
- `context/lib/networking.md`: not read. My flow (descriptor lowering) doesn't touch snapshot ordering or version gates.
- `scripting.md` §3–§10 and §12 outside grep hits: not read in full; the lowering flow doesn't cross them.
- `entity_model.md` §7c lines 321-416: scanned by grep for equip/wield/stance terms only; §5-§9 not read.
- Unchanged ranges: `stance_tests.rs` 1-70 and 112-1248, `tests.rs` 1-294, `js/entity.rs` 231-471.

## Open questions (not findings)
- **Override capacity ceiling (owner decision).** Base literal capacity is checked against `LAYER_CAPACITY_RANGE` [0, 1e6] (`health.rs:144-148`). Set overrides accept any finite value ≥ 0 (tests take 1e12 and 1e300), and `layer_capacity` saturates at `f32::MAX`. The brief's rule names only "finite literal ≥ 0", so adding a ceiling would change a load rule. I'm noting the divergence from §11's literal ranges rather than proposing a fix.
- **String wield on bare entities.** `behavior_lowering/mod.rs:275-292` accepts a canonical string `wield` ("Canonical strings also serve the normalized native descriptor seam"), so string rejection for the wield action lives only in the SDK. On a bare `defineMod` entity (no `defineEntity`), `action: { wield: "rifle" }` loads in both runtimes, while a bare `weapons: ["rifle"]` is rejected by Rust. A098's "reject a string, in both runtimes" holds only through the SDK. This matches the existing mount `item` and loadout convention.
- **Pre-existing Luau gap outside the changed lines.** The new guard at `lua/behavior.rs:53-60` covers only wield actions. A Luau `action = { attack = atk, at = function() end }` still turns `at` into null, so it reads as omitted and the attack fires on entry. QuickJS rejects the same value: `js_to_json` turns the function into `{}`, and serde rejects that `at`. That's a twin divergence on the attack action, worth a follow-up task.
- **Strict walk into weapon values.** The equipment raw adapters walk the whole weapon `defineEntity` value strictly: functions, symbols, vectors and mixed tables reject. The same value is accepted as an attack weapon, a wield target or a mount item. I found no SDK-produced weapon value that trips this, so it's noted, not reported.

## What's done well
- One shared helper and one validator serve both VMs, and both use closed schemas at the entry, set, layer and gear boundaries.
- The raw adapters keep unknown keys, including undefined and non-enumerable ones, and reject non-finite numbers, functions, symbols and cycles before the JSON bridge can launder them. Known optional keys keep the "undefined means omitted" rule.
- The tests assert identical error text across the twins, cover defaults, closed keys, values the VMs can't represent, cycles and the warn-and-drop path when there's no behavior, and check log records with the capture harness.
- `restExits` is cleanly separated from the generated breakOn rows. It's on the lowering-only reject list, and a round-trip test covers it.
- The Luau behavior extraction is byte-faithful apart from the added wield guard.

## Self-check
- I read every changed line in scope in full; the A files cover their diffs and the M files their hunks plus context.
- Each finding quotes live source with exact line numbers and names the two layers that disagree.
- S17-CV-01 rests on how `serde_json::from_value` errors behave; I didn't run a test to confirm the exact message.
- No findings already resolved upstream (S01–S04) are repeated.
- No tests, builds or Cargo commands were executed, so this report claims no runtime evidence. No files were written.
