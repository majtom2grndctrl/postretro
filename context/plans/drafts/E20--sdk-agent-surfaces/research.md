# E20--sdk-agent-surfaces — research

Read at 8a7fa855.

## Feature surfaces
- `observability`: `--headless <runspec>` (`startup/session.rs` `headless_arg`; `observability/driver.rs` `run_headless`). Prints one deterministic JSON document to stdout and exits 0 or 1. Writes no files. The runspec `map` resolves against the working directory, and the content root is the map's grandparent (`startup/session.rs` `content_root_from_map`). It ignores `--mod`, `--baked-root` and `--core-root`. It needs `scripts-build` beside the engine or on `PATH` (`session/mod.rs` `require_scripts_build_sidecar`), which the bundle root ships.
- `observe-live`: `--observe-live <port>`, localhost only. Verbs: `dump` (`observe_live/ingress.rs` `ObserveRequest::Dump`) and `events` (`observe_live/events.rs`). Frames carry a little-endian u32 length prefix (`observe_live/mod.rs` `write_frame`). Hello is protocol 2 (`ServerHello`, `OBSERVE_LIVE_PROTOCOL`).
- `capture`: `--capture <scene>` (`capture/driver.rs` `run_capture`). Writes a PNG, plus a measurement JSON when the scene asks for one. It also enables `postretro-renderer/capture`.
- None of the three adds a dependency (`crates/postretro/Cargo.toml` `[features]`). `prl-build` has no equivalent features.
- No CI job, test or xtask verb builds the three together, or with `dev-tools`. The cfg gates seen are additive, e.g. `any(test, feature = "capture", feature = "dev-tools")`. Nothing makes them exclusive. Capture with `dev-tools` is untested: the capture report's GPU-timing availability can differ when `dev-tools` is on (`capture/report.rs`).

## Drivers today
- xtask `observe` (`crates/xtask/src/main.rs` `observe_headless`) and `capture` (`capture_frame`) need cargo. They do not ship.
- The capture and headless integration tests use `required-features` and the checkout's `content/dev`.
- No shipped `observe-live` client exists. The only one found is a one-off script in a done plan's baseline folder.
- Shipped drivers:
  - `postretro run`, which forwards arguments verbatim and accepts `--engine` to choose the binary (`crates/tool/src/run.rs`);
  - `generate-camera-route`;
  - `tools/telemetry_reduce.py`;
  - `tools/playback_trace_reduce.py`.
- `docs/` covers none of batch, capture or the live channel. `docs/diagnostics.md` covers the chords and the Diagnostics panel. No agent-instruction file ships in the bundle or the starter (`crates/tool/src/sdk_dist/readme.rs`, `sdk/templates/starter/`).

## Engine provenance
- `dist` resolves `Helper::ReleaseEngine` (`crates/tool/src/binaries.rs`). It looks for `postretro-engine-release` and then `postretro-engine` beside the tool. An explicit `--release-engine` is checked only with `is_file()`. Stage 5 copies the file with no inspection.
- The engine has no `--version` or build-info flag. Telemetry's `run_start` reports playback as unsupported without `dev-tools`, and says nothing about the other features.
- Neither the `sdk-dist` sweep (`sdk_dist/assemble.rs` `sweep_sdk_bundle`) nor `sdk-check` (`sdk_check/verify.rs`) inspects an engine's features.
- With a feature absent:
  - `--headless` and `--capture` exit 1 and name the feature.
  - `--observe-live` is stepped over silently.
  - Camera-route flags warn and are ignored.

## Bundle-hostile details
- `session/mod.rs` `OBSERVE_LAUNCH_HINT` names `cargo run -p xtask -- observe`. It appears in the missing-`scripts-build` and missing-manifest errors.
- Capture finds materials with `startup/worker.rs` `derive_prm_root_dev_layout`, two levels above the content root, and ignores `--baked-root`. Under `run`, that resolves to `<project>/baked/materials`, the same root `run` passes. `sdk-dist-production-contract.md` recorded this as dormant while capture stayed workspace-only.
- `capture_git_revision` reads the working directory's git. In a bundle project it records the project's commit, or none, not the engine's. Nothing compares revisions in a bundle; `--build-info` names the engine.
- `--headless` and `--capture` exit inside `build_session`, before `resolve_app_dirs` and the first-launch hold. `--observe-live` boots windowed and waits behind `first_launch_hold_required`, as camera-route playback does.

## Commitments
- §6.4 "Agent-facing surfaces belong in SDK bundles". The code does not yet follow it.
- `plans/done/E20--streaming-telemetry` Placement: "the live half reaches engine developers only", because the SDK engine carried only `dev-tools`. No security reason is recorded. The socket binds 127.0.0.1 and takes a u16 port, never an address (`plans/done/E20--live-socket-channel`).
- `E20--scripted-run-capture` Decision "Gating" committed `observability` and `capture` to the authoring engine, plus a `docs/` page. This brief takes that over; E20 keeps its scripted section.
- `plans/done/dist-packaging` and `sdk-dist-production-contract` D8: payloads carry a separate optimized engine, never the debug authoring build.
- `E26--map-cli-read-surface` adds `postretro map` verbs and no engine feature. Its agent guide must also run from a bundle alone, so the `docs/` page here and E26's guide should link rather than overlap.
