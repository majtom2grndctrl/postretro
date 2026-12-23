# Headless Runs in a Release Engine

**Goal.** `--headless <runspec>` compiles and runs with debug assertions off, on the mod's precompiled start script. One track, no dispatch.

**Decisions**

- Debug unchanged: `scripts-build` missing refuses the run before anything else, same message.
- Release never looks for `scripts-build`. Mod-init rejects a missing start script: exit 1, empty stdout, one `[Headless]` line on stderr.
- The gate is `debug_assertions`, as for the watcher itself. The `profiling` profile therefore behaves as release.
- Hard constraint: the watcher and the TypeScript compiler path stay debug-only. Fix the headless caller.
- A release run cannot tell a stale `start-script.js`. Documented, not checked.
- `start-script.js` is untracked, so the headless test fixtures compile it themselves in release. A release test never reads whatever `.js` a checkout happens to hold.
- `sdk-dist`, `dist` and feature defaults unchanged.

**Files.** `crates/postretro/src/session/mod.rs`, `src/observability/driver.rs`, `tests/headless_*.rs` and their support, the `/preflight` skill, `docs/agent-runs.md`, `context/lib/`.

**Acceptance**

- `cargo check --release -p postretro-engine --features observability`: clean. Same with `dev-tools,observability,observe-live,capture`.
- Headless tests pass in debug and release with `--features observability`; counts reported.
- Release binary, `scripts-build` absent beside it and on `PATH`: exit 0, one JSON document, two runs byte-identical.
- Same, no start script: exit 1, empty stdout, one `[Headless]` line.
- Debug and release documents compared; differences reported.
- `/preflight` passes; time added by the new release check reported.
