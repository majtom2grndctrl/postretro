# E26--map-cli-read-surface — research

Read at a478322a. Derivation behind the brief's Decisions.

## Stride order
- The edit model (design doc §6.2) exists so that several operations compose in memory. Moving `merge-brushes` onto it proves only byte parity: `merge-brushes` is one operation and has no reported defect. Owner decision 2 already ties the move to "before the second mutating verb", so it ships with that verb.
- Read verbs mutate nothing, so they do not need the edit model. Selectors and descriptors are the grammar every later verb addresses objects with, and the part of the CLI that is hardest to change once agents and project scripts depend on it. They go first.
- Exact rational geometry (§6.3) has no consumer before `clip`, `carve` and the `brush` verbs. `merge-brushes` is correct in `f64` with its scaled tolerance. Descriptor coordinates round to 1/1000 unit, so `f64` vertex error (around 1e-10 on integer-point planes) cannot change the printed text except within 1e-10 of a rounding boundary. Real maps put vertices on a grid, nowhere near one.

## Label key
- `parse.rs` `is_runtime_map_entity_key` passes every key except `RESERVED_MAP_ENTITY_KEYS` and `_tb_*` into `MapEntityRecord::key_values`. That bag is written to PRL section 29 (`level-format/src/map_entity.rs`) for runtime classname dispatch. An unstripped `label` would reach runtime and scripts, so the adapter must drop it.
- The compiler has no unknown-key warning for entity keys (searched under `format/` and `parse*`), so declaring `label` adds no compiler noise.
- The FGD has base classes (`EntitySpawn`, `AiEnemy`, `Light`, `DynamicLight`), but most `@PointClass` and `@SolidClass` entries use no base. Every class gains one shared base; classes with an existing base list both.
- TrenchBroom 2026.2 checks (design doc §10): an undeclared `label` survives a save. A key changed in one linked instance changes in every instance, which is why labels in linked groups resolve within one instance. It is untested whether protection stops that.

## Descriptors
- **Owner omitted from brush descriptors.** The design doc proposed `brush@world[...]`. Grouping, ungrouping or moving a brush to another layer in TrenchBroom changes its owning `func_group` without moving it. Bounds change only when the brush itself changes. A brush that exactly duplicates another's bounds is rare; the `~N` tiebreak covers it.
- **Every tie gets a suffix.** If the first duplicate were left bare, adding a second copy would silently retarget the bare descriptor. Suffixing all copies makes the bare form ambiguous, so it is refused, as any ambiguous selection is.
- **`~N` is not identity.** A TrenchBroom save reorders, so a held `~2` can name its twin after the author's save. Harmless while nothing writes. The entity-edit stride decides whether mutating verbs refuse a `~N` selection.
- **Precedence.** Label, then `name`, then region name, then `_tb_id`, then geometry. Labels exist only for tooling, so they win. `name` is the scripting identity (`scripting.md` §12) and is usually unique, but nothing checks it yet (`check` is step 4), so uniqueness is tested per file.
- **Largest reference level** (design doc §6.8): 6,741 brushes, 1,160 entities, 640 unnamed lights. Lights get `light@x,y,z`. Two lights at one origin are the tie case.

## Region membership
- Bounds overlap alone misplaces diagonal brushes, so the test uses each solid: separating-axis on two convex polytopes, with face normals and edge-cross axes. Both are small.
- Positive volume excludes walls that only touch a region drawn as the room's air. An author who wants the walls inside draws the region around them.
- The design doc's lock test (§4.10) is looser: it refuses any object whose bounds intersect a locked region, so the walls around a region drawn as the room's air stay protected. The entity-edit stride decides the lock test; it does not inherit this one.

## In-memory index
- The largest `content/dev` map is about 2.9 MB; the reference level is 5 MB and 72,800 lines. A line-oriented parse in Rust is expected in the tens of milliseconds, and descriptors and a bounds index are linear. At ten times that size, a cold query stays well under a few seconds. That is an estimate; the measure row confirms it.
- A persisted index needs a serialization format, a staleness rule (size, mtime, content hash) and a location for maps outside a project. None of that changes a result, only speed. Deferred until the measurement or a `serve` mode asks for it.

## Diff pairing
- Identity keys pair objects across any change. Content-identical objects pair as unchanged, whatever their order. A moved geometric object has no identity, so a translated copy pairs only when it is unique. Otherwise "removed plus added" is the honest answer, as the design doc's §4.1 says.

## refs
- The worldspawn `data_script` key resolves relative to the map's directory (`level-compiler/src/main.rs` `resolve_data_script_source`), with extensions `.ts`, `.js` or `.luau`. The mod root comes from `project::Project::mod_root`.
