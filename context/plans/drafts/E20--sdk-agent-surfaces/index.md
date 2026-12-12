# E20--sdk-agent-surfaces

Brief · compact · Epic 20 · reads: `context/lib/development_guide.md` §6.4, §6.5 · `context/lib/build_pipeline.md` §Distribution packaging (§SDK bundle, §Why the tool is not xtask) · `context/lib/networking.md` §Not netcode: the live introspection channel · research: `research.md` · read at 8a7fa855

## Problem
The owner, and modders' agents, cannot use the engine's agent-facing surfaces from an SDK bundle. `development_guide.md` §6.4 says these surfaces ship in the SDK's authoring engine, but that engine builds with `dev-tools` only. Batch runs, frame capture and the live introspection channel are therefore missing from every bundle, and their only drivers are xtask verbs, which do not ship. Separately, `dist` copies whatever file it is given as the player engine and nothing reports what that binary carries, so a payload holds the feature-free release engine only by convention. When this is done, a bundle alone, with no cargo and no checkout, runs a batch runspec, a capture scene and a live-channel session against a project's own map, and `docs/` tells a modder's agent how. `dist` refuses any engine that does not report itself as a release build with no diagnostic features.

## Landed ahead of build
Branch `sdk-observability-capture` (2026-12-11) built part of this brief. What remains is the `observe-live` verb and protocol crate, `--build-info` and `dist`'s identity check, the silent-flag warning, the source scan, and the docs page's telemetry and `observe-live` verb sections.
- The authoring engine carries `dev-tools`, `observability`, `observe-live` and `capture`; the release engine none (`xtask/src/dist.rs` `Profile::DebugAuthoring`).
- `sdk-check` bakes its fixture level with the bundle's `prl-build` and boots it through `bin/postretro run --headless`, checking the document and that a fixture `player` stands on the floor. It checks no build identity yet.
- Engine diagnostics name no xtask command (`session/mod.rs` hint strings, `startup/session.rs` feature messages). No source scan enforces it yet.
- `docs/agent-runs.md` covers runspecs, capture scenes and the live channel's raw protocol. It documents `map` as a path from the project root, the owner's rule (Decisions).
- Both owner decisions of 2026-12-11 below are built: the `AGENTS.md` template ships, and `run`'s level argument reads from the working directory.
- Also fixed there, outside this brief: the live hello names the launch level instead of always empty; `postretro run` prints its launch line to stderr; capture defaults to sync-proof SH when `POSTRETRO_SH_STREAMING` is unset.

## Decisions
- **The authoring engine carries `observability`, `observe-live` and `capture` beside `dev-tools`.** This makes the §6.4 rule true. None of the three adds a dependency. `tracy` stays out because it adds one. The engine stays a debug build, for TypeScript auto-compile and hot reload (`build_pipeline.md` §SDK bundle). The bundle's `postretro-engine-release`, and every player payload engine, carry none of them.
- **Carved out of `E20--scripted-run-capture`.** That brief keeps the scripted capture section and its proof, and builds on the features this one ships. Its bundle-gating decision, and the `docs/` page it planned, start here.
- **Batch runs and capture are driven through `postretro run`.** `run` already forwards engine arguments verbatim (`crates/tool/src/run.rs` `parse_args`) and pins the working directory to the project, which is where runspec and scene paths resolve. These two modes get no new tool verb. The xtask `observe` and `capture` verbs stay as the checkout's launchers.
- **The live channel's client is a `postretro observe-live` verb** (surface below). It is a thin client. It connects only to localhost, checks the hello's protocol number, sends one request per connection as the channel requires, and prints each reply's JSON verbatim. It does not interpret a dump: the engine owns that vocabulary (`networking.md` §Not netcode). It exits non-zero on a refused connection, a protocol mismatch or an error frame, and the message names the cause.
- **The tool's client is the second consumer that `postretro-observability-protocol` was waiting for** (roadmap Epic 20, `plans/done/E20--live-socket-channel`). The crate starts with framing, the hello and the protocol number, on serde alone. The engine's transport and the tool both build against it. Neither reimplements framing. The typed runspec and output types stay deferred, because the client passes dumps through opaquely and gives them no typed consumer. The crate is not `postretro-telemetry`, which `plans/done/E20--streaming-telemetry` keeps separate. The tool still links no engine and no script VM (`build_pipeline.md` §Why the tool is not xtask).
- **The engine reports its build identity: `postretro-engine --build-info`.** It prints one JSON line with the version, the build profile and the diagnostic features compiled in, then exits 0. It exits before any window opens, any settings are read, or the first-launch hold. It sits on the same early exit `--headless` and `--capture` use.
- **`dist` refuses a player engine that does not report itself as release with no diagnostic features.** This holds for the default and for an explicit `--release-engine`. An engine that does not answer the query within a short bound is refused too. There is no override: a payload never wants a debug or diagnostic engine. Pre-stable, so an older engine with no `--build-info` is refused rather than tolerated.
- **A flag from an absent feature never passes silently.** `--observe-live` in a build without the feature warns once and the run continues, matching how camera-route flags behave. `--headless` and `--capture` keep their non-zero exit that names the feature.
- **Engine diagnostics name remedies a bundle holder can run.** No runtime message names a `cargo run -p xtask` command. This carries the `docs/` rule into the binary, since bundle users read these messages.
- **`sdk-check` boots an engine.** It checks the build identity of both shipped engines and of the payload engine `dist` copied. From the relocated bundle, with no cargo, it runs a batch runspec on its fixture level through the bundle's tool and checks the JSON document. Capture and the live channel are not checked there. Capture needs an adapter the release runners may lack. The live channel needs a window and waits behind the first-launch hold.
- **One `docs/` page covers agent-driven development.** It covers runspecs, capture scenes, the `observe-live` verb, the telemetry sink and `tools/telemetry_reduce.py`, using bundle-runnable commands only. It says the authoring engine is a debug build, so its timings are not shipping numbers. Release-grade timing runs through `postretro run --engine bin/postretro-engine-release` with the telemetry and timing variables (`development_guide.md` §6.4, §6.5).
- **The starter ships an `AGENTS.md` at the project root** (owner, 2026-12-11). It is short and points a modder's coding agent at `docs/`, `docs/agent-runs.md` foremost, rather than duplicating them. Its template is `sdk/templates/AGENTS.md`, beside the starter, since the starter is the mod root. The bundle copies it to its root; `docs/external-projects.md` tells a developer to do the same, and `sdk-check` checks both roots (`build_pipeline.md` §SDK bundle).
- **Every command-line map is a path from the working directory** (owner, 2026-12-11), so a terminal tab-completes it. Runspec and capture-scene `map` keys, and `run`'s level argument, all read `content/<mod>/maps/<name>.prl` from the project root; with `--mod` the engine refuses a map outside that mod. Catalog `path` entries in scripts stay mod-relative: they are content references, not command lines. This overturns the recommendation to resolve against `--mod`.
- **Not this brief:**
  - Scripted-run capture: `E20--scripted-run-capture` owns it.
  - A third, optimized diagnostic engine in the bundle. The release engine with telemetry already covers measurement.
  - Bypassing the first-launch accessibility hold for agent runs. That is an `E23--accessibility` decision, and batch and capture already exit before the hold.
  - Capture honoring `--baked-root`. Its materials-root derivation already matches the project layout `run` uses (`research.md`).
  - Live verbs beyond `dump` and `events`.
  - The debug engine's runtime write of SDK type definitions to a compile-time path. A separate direct fix owns it.

### Tool surface
Normative for verb, argument names and output shape.

```bash
# Windowed authoring run with the live channel on port 7777
bin/postretro run content/base/maps/arena.prl --observe-live 7777

# One registry dump; --spec takes the same filter block as a runspec's "dump"
bin/postretro observe-live 7777 dump
bin/postretro observe-live 7777 dump --spec dump.json

# Telemetry ring: one page from a cursor, or follow until the engine exits
bin/postretro observe-live 7777 events --since 0 --max 200
bin/postretro observe-live 7777 events --follow --kinds load_phase,sh_window

# Batch and capture through the authoring launcher
bin/postretro run --headless runs/arena-smoke.json
bin/postretro run --capture scenes/arena-hall.json

# What an engine binary carries
bin/postretro-engine-release --build-info
# {"version":"0.9.0","profile":"release","features":[]}
```

`dump` prints one JSON document. `events` prints one reply per line. `--follow` polls with each reply's `next` cursor until the connection is refused, then exits 0.

## Acceptance

### Automated
- [x] The SDK build plan gives the authoring engine `dev-tools`, `observability`, `observe-live` and `capture`. Every other shipped binary builds release with no non-default feature, and `tracy` appears in none.
- [ ] `--build-info` prints the profile and the compiled-in diagnostic features. A release build with no features reports `release` and an empty list. A debug build carrying all four reports `debug` and all four. Neither run opens a window or creates a settings file.
- [ ] `dist` with the default engine accepts the bundle's `postretro-engine-release`. `dist --release-engine` naming the bundle's authoring engine `bin/postretro-engine` is refused before the payload root is touched, and the message names the profile and features it found. A binary that does not answer `--build-info` is refused within the bound and leaves no process running.
- [ ] `observe-live` against a test transport prints a `dump` reply's JSON verbatim. `events --follow` prints successive pages, advancing the cursor, and exits 0 once the transport closes. A hello with a different protocol number exits non-zero naming both numbers. A refused connection exits non-zero naming the port. An error frame exits non-zero and prints the frame.
- [ ] The engine's transport and the tool's client exchange a hello, a `dump` and an `events` page through the shared framing. A body over the request cap is rejected on both sides alike.
- [ ] In a build without `observe-live`, `--observe-live 7777` logs one warning naming the feature and boots as without the flag. In a build with it, no such warning is logged.
- [ ] A source scan of the engine's non-test code finds no `cargo run -p xtask` string. The scan fails on a planted one.
- [ ] `sdk-check` passes. It covers build identities for both bundle engines and the payload engine, and a batch runspec run through the relocated bundle's `bin/postretro run --headless` with no cargo on `PATH` that exits 0 and writes a JSON document naming its map.

### Manual
- [ ] On the owner's Mac, from a relocated bundle, against a project map:
  - a capture scene writes its PNG through `run --capture`;
  - a windowed `run --observe-live` session answers `observe-live dump` and `events --follow`.
- [ ] Each command on the `docs/` page runs as written from a bundle, against a project made by following `docs/external-projects.md`.

## Path
- **Build plan:** `crates/xtask/src/dist.rs` `Profile::DebugDevTools` and the test `sdk_bundle_authoring_engine_carries_playback_and_its_release_engine_does_not`, which pins the exact feature arguments.
- **Build identity:** `crates/postretro/build.rs` already exports `POSTRETRO_BUILD_PROFILE_DIR`; features come from `cfg!`. The early exit is in `startup/session.rs` `build_session`, beside `headless_arg` and `capture_arg`.
- **`dist` check:** `crates/tool/src/dist/mod.rs` `run` resolves `Helper::ReleaseEngine` (`crates/tool/src/binaries.rs`). Check before stage 5 touches the payload root. The host-builds-for-host rule makes the engine runnable where `dist` runs.
- **Protocol crate:** move `observe_live/mod.rs` `write_frame`, the read path, `ServerHello`, `OBSERVE_LIVE_PROTOCOL` and `MAX_REQUEST_BODY_BYTES` into it. Check layering in `development_guide.md` §Workspace, and regenerate `crate-graph.md`.
- **Tool verb:** add a `crates/tool/src` module beside `camera_route/`. The `events` request shape is `{"verb":"events","since","max","kinds"}` (`observe_live/events.rs`), and `dump` is the `ObserveRequest::Dump` tag (`observe_live/ingress.rs`).
- **Silent flag:** `observe_live_port_arg` is cfg-gated, and `resolve_map_path` steps over the value. The warning precedent is `camera_route_flags::warn_camera_route_flags_without_feature`.
- **Hint strings:** `session/mod.rs` `OBSERVE_LAUNCH_HINT`, used by `require_scripts_build_sidecar` and the missing-manifest error.
- **`sdk-check`:** `crates/xtask/src/sdk_check/mod.rs` step 4 ("boot check skipped") and `verify.rs` `verify_payload`. Its fixture level already exists. The batch run needs the starter's script to compile under the debug engine, which the bundle's `scripts-build` serves.
- **Client shape: a tool verb.** Two rivals were weighed:
  - A stdlib Python client in `tools/`, following `telemetry_reduce.py`. Rejected: it would copy the framing, and Windows bundles cannot count on Python being installed.
  - MCP as the first client. Rejected: the roadmap sets that frontend later. When it comes, it sits on the socket, not on this command, so "not a wrapper around a CLI" still holds.
- **First slice:** the authoring feature set plus `--build-info`, then `sdk-check`'s batch run from a relocated bundle. This tests the riskiest assumption: that batch mode resolves a project's map and scripts under `run` with no checkout.
- **Docs at landing:**
  - `build_pipeline.md` §SDK bundle: the feature set, the `dist` identity check, and `sdk-check`'s batch boot, which retires "no headless mode".
  - §6.4: the feature line.
  - §6.5: the file-sink exception now rests on `prl-build` and release engines.
  - `networking.md` §Not netcode: the shipped client.
  - `docs/changelog.md` under `## Unreleased`.

## Open questions
- The bound for an unanswered `--build-info` — **delegated**
