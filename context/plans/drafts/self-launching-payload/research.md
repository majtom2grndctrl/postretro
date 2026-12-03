# self-launching-payload — research

Read at 56559403.

## Boot resolution
- `main()` collects args. It then calls `telemetry::start_engine_run`, which reads `POSTRETRO_TELEMETRY` as a path, then `install_engine_logger`, then `run_engine`, which calls `startup::build_session`.
- `build_session` collects args again and branches out early for `--capture`, `--headless` and playback. It then resolves, in order:
  - the map path;
  - the content root (`mod_content_root` is `content/<mod>` under the working directory);
  - app dirs (`AppDirs::resolve`, through `ProjectDirs`, which does not depend on the working directory);
  - options;
  - `--baked-root`. Absent, it becomes the content root's grandparent `baked/materials` (`startup/worker.rs` `derive_prm_root_dev_layout`);
  - `--core-root`. Absent, it becomes `core/` under the working directory (`crates/ui/src/core_root.rs`).
- Every flag reader takes the first occurrence (`path_flag_value`, `PATH_FLAGS`).
- Nothing in the engine calls `set_current_dir`.

## Logs and failures
- `install_engine_logger` runs `env_logger::init()` when telemetry is off. That writes to stderr only, and only errors unless `RUST_LOG` is set. There is no file sink.
- A boot failure is an `Err` returned from `main()`: Rust prints `Error: …` and the process exits 1. There is no dialog.
- No `windows_subsystem` attribute, resource embedding, icon, manifest or Info.plist exists anywhere in the repo. The window title is hard-coded "Postretro" (`main.rs` `window_attributes`).

## Payload and recipients
- `dist/resolve.rs` `guard_payload_root` accepts an empty directory, one holding `.dist-incomplete`, or one holding `postretro-engine[.exe]`. It does not check the launcher.
- `sdk_check/verify.rs` `verify_payload` requires the engine and `<package>.{bat,sh}`.
- `docs/distribution.md` "What recipients should expect":
  - On Windows, SmartScreen's "Run anyway".
  - On macOS, `xattr -dr com.apple.quarantine <folder>`.
  - Launching runs the launcher (`my-game.bat`, `./my-game.sh`). Starting the engine directly "fails to find the game".
- No docs mention `.app` bundles, App Translocation or `.command` files.
- App Translocation runs a quarantined app from a randomized read-only location and copies only the `.app`. Content beside it is therefore unreachable. Content inside `Contents/Resources` survives. The quarantine step `docs/distribution.md` already gives avoids translocation altogether.

## Package-name rule
- `validate_app_name` and `validate_package_name` refuse:
  - names blank, `.` or `..` after whitespace is trimmed;
  - a leading `-`;
  - `/`, `\` and `:`.
- Accepted cases include `My Game`, `my.game`, `runner's-mod` and `50%off`.
- Windows file names the rule does not refuse: reserved device names, `< > " | ? *`, control characters, and a trailing dot or space, which Windows strips (`docs/distribution.md` already notes that `my-game.` and `my-game` collide).
