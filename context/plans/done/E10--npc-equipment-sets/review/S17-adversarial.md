# S17 — Adversarial

Reviewer: independent adversarial lens (opus); HEAD da085b01a; target cfbcaad14..26a1227f8993f605ea940f555029eb9e88fbdd30 plus overlay (none: `git diff 26a1227f8 HEAD -- crates/scripting-core/src/data_descriptors/` is empty, and the working tree has no changes on scoped paths).

## Verdict
approve_after_fixes. The lowering flow is sound for content that goes through the SDK builders. Closed keys hold, handle kinds are checked, defaulted weight and wield are preserved, order is kept, and the weight and capacity rules work. `restExits` keeps authored rest exits apart from generated `breakOn` rows, and the consumer (`runtime/attack_availability.rs:207-219`) reads them correctly. The wield action lowers to the same IR in both runtimes. Two edges break owner rules:
- A bare string wield is accepted at the native boundary in both runtimes, against A098 and the "Weapons are referenced by identity" decision.
- QuickJS rejects a hand-written set that uses the real TS defense-layer handle, which Luau accepts. This breaks the twin-reader rule.
Neither fix changes a Decision or an Acceptance row.

## Code findings

### 🟡 Should fix

**S17-AT-01 — crates/scripting-core/src/data_descriptors/behavior_lowering/mod.rs:275-292**

Live code:
```rust
if action.contains_key("wield") {
    if let Some(weapon) = action.get_mut("wield")
        && let Some(object) = weapon.as_object()
    { … *weapon = Value::String(name); }
    // Canonical strings also serve the normalized native descriptor seam.
    …
    return Ok(());
}
```

How to reproduce:
1. A TS mod declares an entity directly in `defineMod({ entities: [{ canonicalName: "grunt", components: { …, equipment: [{ set: rifleKit }], behavior: { …, activities: { draw: { animation: "draw", motion: "hold", action: { wield: "rifle" } } } } } }] })`, without calling `defineEntity`. scripting.md §2 supports "bare `defineMod` entities". The Luau equivalent also works.
2. The TS SDK guard `validateWieldReferences` runs only inside `defineEntity` (sdk/lib/data_script.ts:388); the Luau guard likewise (data_script.luau:705). So no SDK check runs.
3. `resolve_action` sees a string, not an object, skips lowering and returns `Ok`.
4. Serde accepts `{wield: "rifle"}`. The mod-wide check `references::check_equipment_references` only asks whether a set lists the name, so the descriptor loads.

Expected: A098 says the wield action "accept[s] a weapon handle and reject[s] a string, in both runtimes", and the Decisions require weapon references by identity.

Actual: the string loads in both runtimes.

The same slice rejects strings natively elsewhere:
- set `weapons`/`wield`: `equipment_lowering.rs:23-28`, `weapon_name` requires an object;
- attack `weapon`: `attack_mode_lowering.rs:205-210`.

The reader test pins the gap: `tests/equipment.rs:340` loads `{wield: "rifle"}` successfully. The string branch exists because only the TS SDK pre-lowers wield to a string (entity_references.ts:163-172); the Luau SDK keeps the handle and Rust lowers it.

Fix: have the TS SDK keep the handle in `action.wield`, as Luau already does, and make `resolve_action` reject a non-object `wield` with the attack-weapon wording. Then flip `tests/equipment.rs:340-354` to use handles and add a rejection case. If the owner considers SDK-only enforcement enough (the mount-`item` precedent), A098's scope is an owner decision.

**S17-AT-02 — crates/scripting-core/src/data_descriptors/js/equipment.rs:99-112 (with :38-40)**

Live code:
```rust
for key in object.own_keys::<String>(Filter::new().string()) {
    let value: JsValue = object.get(key.as_str())…;
    …
    values.insert(key.clone(), raw_json(ctx, value, …)?);
}
```
and
```rust
if raw.is_function() { return Err(invalid(path, "must contain only finite JSON data")); }
```

How to reproduce, with `const armor = defineDefenseLayer("armor")`:
1. A grunt with `health: { max: 100, layers: [{ layer: armor, capacity: 0 }] }` and `equipment: [{ set: { kind: "equipment", name: "kit", layers: [{ layer: armor, capacity: 40 }] } }]`, passed through `defineEntity`. This literal type-checks: `Equipment = { readonly kind: "equipment"; readonly name } & EquipmentOptions`, postretro.d.ts:3622. `defineEntity` doesn't touch `equipment`, and only `defineEquipment` lowers layer overrides.
2. On purpose, `own_keys` here also walks non-enumerable keys (see the test at tests/equipment.rs:260-266). It reaches the hidden `current` key (data_script.ts:688-690), a `storeRef`. Its non-enumerable `byPlayer` is a function (data_script.ts:621-637).
3. QuickJS rejects: `…set.layers[0] layer \`armor\`.layer.current.byPlayer: must contain only finite JSON data`.
4. The same Luau literal loads. The Luau handle keeps `current`/`capacity` behind a metatable `__index` (data_script.luau:1024-1028), and `table.pairs` iterates raw, without metamethods, so lua/equipment.rs:47 sees only `{kind, name}` and lowers it.

Expected: scripting.md §1 says the descriptor parsers are behavioral twins with the same validation. Actual: TS rejects, Luau loads.

A second instance: through `defineEquipment` too, any TS weapon entity listed in `weapons`/`wield` whose own descriptor holds a real layer handle (in `components.health.layers`) is rejected the same way in QuickJS only.

Fix: in `raw_json`, recognise an object whose `kind` is `"defenseLayer"` and keep only its `kind` and `name`, skipping the non-enumerable `current`/`capacity`. This mirrors the SDK's `lowerLayerOverrides` (equipment.ts:23-41). For weapon entities, read only the enumerable view the generic bridge uses below the validated top-level keys. Add a twin test using the real `defineDefenseLayer` handle in a hand-written set.

### 🟢 Nits

**S17-AT-03 — js/equipment.rs:99 vs lua/equipment.rs:47.** JS walks object keys in insertion order (`own_keys`); Luau walks them in hash order (`table.pairs`). Neither sorts before recursing.

Example: a set with two bad values, `{kind:"equipment", name:"kit", wield: NaN, typo: () => 1}` in JS and `{kind="equipment", name="kit", wield=0/0, typo=function() end}` in Luau. JS always reports `.wield`; Luau may report `.typo` first. Both reject, but the messages differ. `same_error` (tests/equipment.rs:48-54) only covers inputs with a single defect.

The mesh readers sort keys "so the first rejected key matches the Luau reader" (js/mesh_mounts.rs:11-19). Fix: sort string keys before recursing in both raw readers.

**S17-AT-04 — lua/behavior.rs:67.** Live code: `LuaValue::Integer(index) => format!("{path}[{}]", index - 1),`. This was moved verbatim from the old lua/entity.rs; the move is otherwise byte-identical apart from visibility and the new wield block at :53-60.

Reproduce: a Luau behavior with `{ [-2^63] = {} }` anywhere in the graph. mlua 0.12.2 (state/raw.rs:923-928) converts `-2^63` to `Integer(i64::MIN)`, so `validate_handle_fields_lua` computes `i64::MIN - 1`. Dev builds check overflow (Cargo.toml `[profile.dev]`), so this panics during subsystem mod init. The policy is: return `Result`, never panic. The new lua/equipment.rs:57 guards with `index >= 1`.

Fix: `index.saturating_sub(1)`, or format the raw key.

**S17-AT-05 — equipment_lowering.rs:61-74.** An author who writes `equipment: [rifleKit]` (the handle itself, not `{ set: rifleKit }`) gets `archetype \`grunt\` equipment[0] set \`<unnamed>\`: pass a defineEquipment handle`, though they did pass one.

Fix: when the entry's own `kind` is `"equipment"`, say "wrap it as `{ set: handle, weight? }`".

## Comment drift
- 🟢 behavior_lowering/mod.rs:283 — "Canonical strings also serve the normalized native descriptor seam." The branch actually serves the TS SDK's pre-lowered string, and accepts any string a bare entity authors (see AT-01).
- 🟢 js/entity.rs:11 and lua/entity.rs:11 — the descriptor shape comments list `behavior?…light?…emitter?` but not the newly read `equipment?`.
- 🟢 js/entity.rs:331 — the mesh shape still reads `mounts?: ({ item, attachments } | { item, muzzleSocket })[]`, with no `holstered` and no gear item.
- 🟢 js/mesh_mounts.rs:104 and lua/mesh_mounts.rs:127 — the error text "`item` must be a weapon name; `defineEntity` lowers a weapon descriptor to its canonical name" is stale, since the item can be a gear name now. The diff updated the sibling messages but not this one.

## Coverage
| Path | Baseline +/- | Overlay +/- | Ranges read |
|---|---|---|---|
| attack_mode_lowering.rs | +1/−1 | 0 | 1–335 |
| behavior_lowering/expand.rs | +18/−1 | 0 | 1–593 |
| behavior_lowering/fixtures/stance_overhead_slam.lowered.json | +1/−0 | 0 | 1–84 |
| behavior_lowering/lowering_only.rs | +1/−0 | 0 | 1–145 |
| behavior_lowering/mod.rs | +19/−0 | 0 | 1–580 |
| behavior_lowering/stance_tests.rs | +15/−0 | 0 | 71–122, 1249–1266 |
| behavior_lowering/tests.rs | +1/−0 | 0 | 290–325 |
| equipment_lowering.rs | +208/−0 | 0 | 1–208 |
| js/entity.rs | +16/−0 | 0 | 1–471 |
| js/equipment.rs | +119/−0 | 0 | 1–119 |
| js/mesh_mounts.rs | +15/−5 | 0 | 1–147 |
| lua/behavior.rs | +228/−0 | 0 | 1–228 (diffed against the removed lua/entity.rs block) |
| lua/entity.rs | +20/−214 | 0 | 1–514 |
| lua/equipment.rs | +97/−0 | 0 | 1–97 |
| lua/mesh_mounts.rs | +13/−5 | 0 | 1–164 |
| data_descriptors/mod.rs | +5/−0 | 0 | 1–198 |
| tests/equipment.rs | +418/−0 | 0 | 1–418 |

Required context read in full: context/lib/index.md, development_guide.md, testing_guide.md; E10 index.md, research.md, plan.md, proof-map.md.

Routed sections read: scripting.md §1–§2 (1–135), §8 (409–435), §11 (690–763); entity_model.md §2 Weapon vocabulary through Equipment sets (60–80), §4 (159–184), §7c (321–433); resource_management.md §7 (496–540).

Producers and consumers read outside scope:
- crates/entities/src/data_descriptors/types/equipment.rs 1–293
- crates/foundation/src/data_descriptors/types/behavior.rs 78–230
- crates/scripting-core/src/runtime/attack_availability.rs 1–356
- crates/scripting-core/src/behavior_lowering/prune.rs 1–160
- crates/scripting-core/src/conv.rs 119–325
- crates/entities/src/data_descriptors/types/mounts.rs 26–110
- sdk/lib/data_script/equipment.ts (all), equipment.luau (all), entity_references.ts 1–192, entity_references.luau 1–190
- sdk/lib/data_script.ts 385–431, 612–728; data_script.luau 704–711, 920–944, 1019–1031
- sdk/lib/data_script/attacks.ts 1–75; activation.ts 1–60; activation.luau 1–74; util/expression_refs.ts 60–101
- the IrNode enum in crates/foundation/src/ir/mod.rs 113–175
- mlua-0.12.2 src/state/raw.rs 914–937; mlua-sys luau/lua.rs 80–90
- Cargo.toml profile sections

## Reading gaps
- behavior_lowering/stance_tests.rs lines 1–70 and 123–1248: unchanged tests outside the +15 diff (I did read the `offense()` fixture the new test uses).
- behavior_lowering/tests.rs lines 1–289: unchanged.
- networking.md: not read. Descriptor lowering never reaches snapshot ordering or version gates.
- scripting.md §12: not read. It covers group steps and life states, not lowering.
- I could not check from the source tree whether a dependency turns on serde_json's `preserve_order` feature (I may not run Cargo). AT-03 doesn't depend on it.

## What's done well
- Strict closed-schema boundaries: the entry, set, gear and layer schemas all reject unknown keys after lowering, and the raw adapters stop functions, non-finite numbers, symbols, cycles and non-contiguous containers from being silently turned into null.
- Optional `weight` and `wield` keep their defaults across JS `undefined` and Luau `nil` without hiding unknown keys.
- Empty Luau tables are normalized only where an array belongs.
- `restExits` captures authored rest rows after pruning and lowering, so the generated `breakOn` row can never count as a way out, and it is rejected when authored.
- The wield action is routed apart from attack inference and the `attacks` list.
- The twin tests compare full error strings across both runtimes.

## Self-check
- Every finding cites live file:line, quotes the code, and gives a concrete input sequence I traced through current source, including the SDK and mlua internals it depends on.
- AT-04 is pre-existing code in a moved block and is marked as such.
- No finding repeats an already-resolved item (S01–S04).
- No finding proposes changing a Decision or an Acceptance row; AT-01 notes that A098's scope could become an owner decision.
- I ran no tests, builds or Cargo commands, and made no edits or commits; this report is returned in my final message.
