# self-launching-payload

Brief · compact · reads: `context/lib/build_pipeline.md` §Distribution packaging (§Payload layout, §Player-data directory, §Output-root containment) · `context/lib/boot_sequence.md` §1 · research: `research.md` · read at 56559403

## Problem
The owner raised this as a requested capability for players. A player payload starts through a launcher script, `<game>.bat` or `<game>.sh`, that pins the working directory and passes `--mod` and `--app-name` to an engine binary named `postretro-engine`. That has four consequences:
- A player who double-clicks the engine gets a game that cannot find its content.
- The task manager names the engine rather than the game.
- On macOS, a double-clicked `.sh` opens in an editor instead of running.
- On Windows the engine is a console app, so the game always opens a console window. A boot failure prints only to that console, which then closes.

When this is done, the payload's executable is the game: `<game>[.exe]`, or `<game>.app` on macOS. Double-clicking it from anywhere starts the game with its own mod and player-data directory. The process carries the game's name. A boot failure tells the player what went wrong and where the log is.

## Decisions
- **The engine applies a launch file beside its own executable.** The file is engine-owned and lists the mod and the app name. The engine still learns nothing about `postretro.toml` (`build_pipeline.md` §Authoring launch); `dist` writes the launch file from it. When the file is present, the engine changes its working directory to the payload root first, before any path or telemetry sink resolves. It then treats the file's values as defaults that an explicit flag overrides, matching `postretro run`, where the caller's flags win. When the file is absent, nothing changes. SDK, checkout and `postretro run` launches carry none.
- **A malformed or unreadable launch file fails the boot, naming the file.** A partial launch could silently write player data under the wrong name, which strands saves (§Player-data directory).
- **The payload's engine is named after the package, and the launchers retire.** This is pre-stable, so the scripts are not kept as a fallback.
- **`dist` recognizes its own payloads by the launch file, not by the engine's name.** The provenance guard and `sdk-check` key on that file, which does not change when the package is renamed.
- **The package-name rule refuses names that are not valid file names on a shipped platform.** That covers Windows reserved device names, `< > " | ? *`, control characters, and a trailing dot or space. The executable now carries the name, and today's `<package>.bat` already breaks on these. The tool and the engine share one case table (§Player-data directory), so both refuse the same names.
- **Release engines log to a file in the player-data directory.** The file keeps the latest run and its predecessor, and records at info level whatever the console shows. A player with no terminal then still has a log to send.
- **Not this brief:**
  - Code signing and notarization: §SDK release records that bundles are unsigned.
  - Embedded icons and version resources.
  - Linux, which is not shipped.
  - SDK bundle layout: its engines stay `bin/postretro-engine` and `bin/postretro-engine-release`.

## Acceptance

### Automated
- [ ] From a working directory outside the payload, an engine with a valid launch file beside it boots against the payload's `core/`, `content/<mod>` and `baked/materials`. Player data goes under the file's app name.
- [ ] Each explicit `--mod` or `--app-name` overrides the launch file's value for that field. Fields not given on the command line keep the file's values.
- [ ] A launch file that does not parse, that names an invalid mod, or that names an app name the shared rule refuses fails the boot. It exits non-zero naming the file and writes nothing under any player-data directory.
- [ ] With no launch file, a boot from the same working directory resolves exactly as it does today.
- [ ] `dist` writes `<package>[.exe]` and the launch file, and no `.bat` or `.sh`. A second `dist` replaces a payload it built. It refuses a non-empty directory under `dist/` with no launch file and no `.dist-incomplete`.
- [ ] The package-name case table refuses `CON`, `nul`, `a<b`, `a|b`, `game.`, `game ` and a control character, and still accepts `My Game`, `my.game` and `runner's-mod`. The tool's check and the engine's check agree on every row.
- [ ] A release engine writes its log under the player-data directory, keeps one previous run, and logs the content root, the core root and the player-data directory at boot.
- [ ] `sdk-check` verifies a payload with the new layout.

### Manual
- [ ] Windows: double-clicking `<game>.exe` in Explorer starts the game with no console window. A deliberately broken launch file shows a message naming it and the log path.
- [ ] macOS: double-clicking the payload's executable starts the game, after the quarantine step `docs/distribution.md` gives. The process list shows the game's name.

## Path
- **Working-directory pin:** at the top of `main()`, before `telemetry::start_engine_run`, so a relative `POSTRETRO_TELEMETRY` and every later root resolve against the payload. Nothing in the engine calls `set_current_dir` today. Read the launch file next to `std::env::current_exe()`. Args are collected twice, in `main` and again in `build_session`, so inject the defaults once, where both see them.
- **Resolution:** `startup/session.rs` `build_session`, then `resolve_content_root`, `resolve_app_dirs` and `CoreRoot::from_flag`. These are first-occurrence flag readers (`path_flag_value`), which is why caller flags win when the defaults are appended last.
- **Tool:** `crates/tool/src/dist/launcher.rs` retires. Change `dist/mod.rs` (engine copy), `dist/resolve.rs` `guard_payload_root`, and `crates/xtask/src/sdk_check/verify.rs` `verify_payload`.
- **Name rule:** `startup/app_dirs.rs` `validate_app_name`, `crates/tool/src/manifest.rs` `validate_package_name`, and `startup/app_name_cases.toml`.
- **Logging:** `telemetry/mod.rs` `install_engine_logger`, which is `env_logger::init()` when telemetry is off. App dirs resolve after the logger is installed, so the file sink attaches once they do, or the order moves.
- **Docs at landing:** `docs/distribution.md` (layout, launching, what recipients should expect) and `build_pipeline.md` §Payload layout, §Player-data directory and §Completion gate. Add the changelog Upgrading step: delete earlier payloads before running `dist`.

## Open questions
- **macOS packaging.** A bare executable double-clicked in Finder opens Terminal to run it. The native form is `<game>.app`, but it reopens `plans/done/game-user-dirs`' non-goal on bundle identity. A `.app` needs a `CFBundleIdentifier`, which allows only letters, digits, `-` and `.`, so a package name such as `My Game` must be converted. That makes the identifier a second one-way identity. It also splits the executable (`Contents/MacOS`) from the payload tree (`Contents/Resources`, the only place that survives App Translocation). The working-directory, provenance and `sdk-check` decisions then need the launch file to locate the root, not the engine's own directory. Two options:
  - A bare executable keeps every decision as written. Players see a Terminal window, and the game still runs on double-click.
  - `<game>.app` is the native experience, and the identifier rule and root split come with it.
  
  Recommendation: `.app`, since macOS is two of the three shipped platforms. — owner — **blocks build**
- **Windows console and boot errors.** Recommendation: release engines build as GUI-subsystem apps, so no console window opens. A boot failure shows a native message box naming the error and the log file. The message box adds a small platform dependency to the release engine. — owner — **blocks build**
- **Window title.** Recommendation: the launch file carries the game's title, defaulting to the package name, so the window stops saying "Postretro". — owner — **blocks build**
- Launch-file name and format — **delegated**
