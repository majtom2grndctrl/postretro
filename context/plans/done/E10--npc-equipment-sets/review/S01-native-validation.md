# S01 native documentation example validation

Date: 2026-12-17. Worktree branch: `codex/e10-npc-equipment-sets`.

## Inputs

Validated both complete TypeScript code fences cited by S01-CV-01:

- `docs/scripting-reference.md`, “NPC equipment sets” (75 authored lines, including the full `rearm` reaction).
- `docs/weapon-mounts.md`, “NPCs carry weapons the same way” (26 authored lines).

Each snippet was preserved intact. I added only the surrounding `defineMod` registration needed to initialize it as a mod. The first registered `rifle`, `pistol`, `grunt`, `armor`, and the existing `rearm` reaction; the second registered `rifle`, `pistol`, and `trooper`.

The temporary `./weapons` module exported valid SDK projectile weapon descriptors (`defineEntity`, projectile resolution, projectile visual, and shot activation). The temporary `./defenses` module exported `armor` from `defineDefenseLayer()`. These satisfy external project references without depending on game content. The native runtime received the bundled JavaScript through each project's `start-script.js`.

The fixture generator is [S01-native-reproduce.py](S01-native-reproduce.py). It extracts the current documentation fences by heading, writes the exact stubs and mod registrations, preserves the Rust harness text, and can install that harness temporarily. Scratch source, stubs, bundles, and project roots are reproducible under `/private/tmp/s01-native-validation`; no unique input depends on that directory surviving. The two extracted source files retain the exact documentation fences; each was followed only by the registration described above. To recreate inputs and bundles (without running the test):

```sh
python3 context/plans/in-progress/E10--npc-equipment-sets/review/S01-native-reproduce.py --bundle --install-test
```

The generator uses the existing binary for these bundle commands:

```sh
target/debug/scripts-build --in /private/tmp/s01-native-validation/reference/example.ts --out /private/tmp/s01-native-validation/reference/start-script.js
target/debug/scripts-build --in /private/tmp/s01-native-validation/mounts/example.ts --out /private/tmp/s01-native-validation/mounts/start-script.js
```

Both bundler invocations exited 0. The temporary Rust harness created `ScriptCtx`, `PrimitiveRegistry`, and `ScriptRuntime` with `skip_identity_enforcement: true`, then called `run_mod_init` for both roots. It asserted the manifest IDs and registered entity names, plus the expected equipment-set names, carried items, wield selection, armor layer/capacity, and visor gear.

## Result

```text
cargo test -p postretro-scripting-core --test native_s01_equipment_docs -- --nocapture
running 1 test
test complete_documentation_equipment_examples_initialize_natively ... ok
1 passed; 0 failed
```

The actual command was `CARGO_INCREMENTAL=0 S01_REFERENCE_ROOT=/private/tmp/s01-native-validation/reference-root S01_MOUNTS_ROOT=/private/tmp/s01-native-validation/mounts-root cargo test -p postretro-scripting-core --test native_s01_equipment_docs -- --nocapture`. Afterward, remove `crates/scripting-core/tests/native_s01_equipment_docs.rs` and its now-empty `tests` directory. This follow-up preserved the exact harness and generator only; it did not rerun the test. No `dev-tools` feature or broader test suite ran. Compilation took 24.90s; both native mod initializations completed in the test's 0.07s. The temporary integration test file was removed after the run. No production source or docs were edited by this validation, and no commit was made.

This verifies native descriptor loading and the documented equipment payload. It does not execute AI behavior or verify rendering of the illustrative model paths.
