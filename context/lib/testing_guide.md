# Testing Guide

> **Read this when:** adding, updating, or removing tests, deciding what to test, or reasoning about test strategy.
> **Key invariant:** tests document Postretro-specific behavior and cross-subsystem interactions — not language features or crate internals.
> **Related:** [Development Guide](./development_guide.md)

---

## 1. Test Selection

### Priority targets

| Category | Examples |
|----------|----------|
| Cross-subsystem interactions | Map loader producing data the renderer consumes, game events triggering audio, input state driving game logic |
| Data-driven behavior | Texture name prefix → material enum derivation, PRL section presence/absence shaping renderer paths |
| Boundary parsing | PRL loading, FGD entity parsing, config file parsing — anywhere external data enters the engine |
| Domain logic | Cell-locator ordering, lightmap atlas packing, collision detection, point-to-cell visibility lookup |
| Degradation paths | Missing assets, malformed textures, absent optional content sidecars, no-portals visibility fallback |

### Decision criteria

Test it if **all** of these hold:
- Postretro-specific behavior (not a language feature or crate API)
- Crosses a boundary or shows how the system behaves at a seam
- Captures a real scenario or documents a contract for future readers

Apply these criteria to new and existing tests.

### Existing coverage

When adding coverage, review existing tests for the affected behavior in the same change.

Extend an existing test when old and new behavior belong to the same scenario or contract. Preserve assertions for existing behavior; update the name if its scope changes. Add a separate test when combining scenarios would obscure intent or make failures harder to diagnose.

Remove tests that duplicate retained coverage, exercise retired behavior, or no longer meet the decision criteria. Before removing one, confirm it protects no distinct contract, boundary, edge case, or regression that still matters. Move any useful assertions into retained tests first. Similar setup alone does not make tests redundant.

---

## 2. Exclusions

- **Standard library behavior.** Vec operations, string formatting, HashMap lookups. Rust's std is well-tested.
- **Language semantics.** Ownership transfers, pattern matching exhaustiveness, iterator chaining. The compiler enforces these.
- **Crate internals.** glam math correctness, kira playback mechanics, serde deserialization logic. Test that *we use them correctly*, not that they work.
- **Trivial type conversions.** `From`/`Into` impls that the compiler verifies at the type level.

---

## 3. Test Patterns

### Behavior over implementation

Assert observable outcomes: output data structures, subsystem responses, state transitions. Avoid asserting internal data structures that could change without affecting behavior.

### Real interaction flows

Model the actual data path: level load → parsed data → engine structs → renderer-ready buffers. Over-mocking hides the interactions tests exist to document.

### Seam-crossing tests

When testing code that bridges two subsystems, derive mock inputs from the source subsystem's actual output format and assertions from the destination subsystem's contract. If both come from the same mental model, the test proves the adapter is a passthrough — not that the passthrough is correct.

**Example:** testing that PRL face data becomes renderable geometry. The input should match what prl-build actually produces (vertex layout, face indices, texture metadata). The assertion should match what the renderer expects (correct vertex format, valid atlas UVs, proper winding order).

### Drift guards derive from the source

A test guarding two representations against divergence — a Rust enum vs. its generated SDK union, a registry vs. its committed snapshot — derives its expectation from the source of truth, never a second hand-written copy. Map each variant through an exhaustive `match` (no `_` arm) so a new variant is a compile error, not a silently-passing test. Comparing two hand-maintained lists proves only that someone updated both — not that either is correct.

### Paths in assertions

A test that compares a path against a literal compares the path's components joined by `/`, never the host's path string. The host string uses `\` on Windows and `/` elsewhere, so a test that compares it passes on one host and fails on the other. This covers a source-tree scan, such as a grep gate or a single-caller check, and a path made relative to a root, such as a directory walk's result. For a file name alone, take `Path::file_name`; splitting the string at `/` returns the whole path on Windows.

A path compared with another path the same host produced needs no conversion when both are compared as paths. Compared as printed text, such as a tool's `--json` output, the expected path is joined one part at a time: `join("maps").join("a.map")`, never `join("maps/a.map")`. Windows keeps the `/` inside a joined part, so the text differs from what a directory walk prints.

### Log assertions

Some degradation paths emit nothing but a log record — a refusal that still returns
success to its caller, two failure causes that share one return value, a value the design
forbids from gating. Assert on the record. Entry point: `crates/test-log-capture`, a
dev-dependency-only crate; read it for the current surface rather than trusting a copy
here.

The contract:

- **One logger per test process, installed once.** `log::set_logger` is process-global and
  settable once, so a second test logger in the same binary is a correctness bug. Never
  add a private `log::Log` impl to a crate — the harness exists because four of those
  accreted and started losing races to each other.
- **Losing the race panics.** A harness that skips silently when another logger won reads
  green while asserting nothing. That failure mode is why the ad-hoc loggers were retired.
- **Per-thread buffers, so no serializing mutex.** Tests asserting on logs run in parallel
  like any others. A suite-wide test mutex to work around capture reintroduces the problem.
- **Match on level plus message-body substring**, with module-path target as an optional
  filter. Body is primary because the subsystem tag is in the body (see
  [Development Guide](./development_guide.md) §6.1).
- **Records are retained in order**, so exactly-once and negative assertions are both
  available. Negative assertions carry half the value: "warns here and nowhere else" is
  the common shape.
- **`tracing` events are records; `tracing` spans are not.** The harness also sets the
  process's `tracing` dispatcher, so a dependency's `tracing::warn!` arrives at its own
  level and target. Without it, `tracing`'s `log` feature — forced on in Linux
  `dev-tools` builds by `calloop` — logs every span's creation at the span's level, and
  swc opens its passes at `ERROR`.
- **Records logged on a thread with no guard are counted, not captured.** A worker thread's
  output does not reach the test that spawned it; the count surfaces in failure messages so
  an empty capture is explained rather than mysterious.

**A log line an acceptance criterion names becomes contract.** Rewording it breaks a test.
Every other log line stays freely editable noise — do not let asserted strings spread
beyond the criteria that need them.

### Telemetry assertions

Install a hub scoped to the test thread (the telemetry crate's `test-support` feature), never the
process-wide one. Threads the code under test spawns do not see it: assert on events the test
thread emits.

### Test naming

Names describe the exact behavior and boundary under test. Pattern: `<subject>_<verb>_<expected_outcome>`.

```rust
#[test]
fn loader_falls_back_to_white_lightmap_when_rgb_lump_missing() { ... }

#[test]
fn material_derivation_maps_metal_prefix_to_metal_enum() { ... }
```

### Regression tests

When a test is written in response to a bug, include a comment naming the bug it covers. One line: what broke, not how it was fixed.

```rust
// Regression: sector with zero-height floor caused divide-by-zero in span generation.
#[test]
fn span_generator_handles_zero_height_floor() { ... }
```

### Property-based testing

Use `proptest` when the claim is "this always holds for any valid input" rather than "this produces X for input Y."

| Domain | Example invariants |
|--------|-------------------|
| Geometric math | Shadow ortho bounds quantized to texel size for any frustum slice. Projection UVs stay in [0, 1] for any valid camera pose. |
| Numerical monotonicity | Falloff non-increasing with distance. Sort order preserved after filtering. |
| Algorithmic properties | Sort order preserved after filtering. Assignment always ≤ pool size regardless of candidate count. |

Use a regular `#[test]` when the expected output is a specific value.

### Floating-point comparison

Game engine code is full of floating-point math (positions, UVs, colors, interpolation). Never assert exact equality on floats. Use approximate comparison with an explicit epsilon.

### Deterministic time

Game logic tests must control time. Inject a fixed delta time rather than reading wall-clock time. This makes tests reproducible and eliminates timing-dependent flakiness.

A test outside game logic that bounds wall time, such as a build's untimed glue between stages, is `#[ignore]`-gated and run alone. Other tests in a parallel `cargo test` stretch wall time, so the bound fails under load and passes alone.

### Concurrent order

A test that depends on the order of work across threads fixes that order with a handshake, never with timing. A stand-in job signals that it has started, then blocks on a channel until the test releases it. In between, the test queues or triggers the competing work. A sleep guesses the order, and so does assuming a thread already picked up work: both pass on one machine and fail on another. Polling waits for a result to appear; it holds no work back, so it cannot keep one job in flight while the test queues the next. When order is not the contract, assert on the final state, not the sequence it arrived in.

The lightmap plan worker has a test-only park: it returns once the worker is parked, and the worker runs again when the test releases it. A test that needs a plan still out at a given drain parks the worker rather than sleeping.

### Resource bounds

Resource proof covers the full lifetime in [Development Guide](./development_guide.md) §1.4. Observe production, buffering, serialization, persistence, return, and cleanup. A custom allocation seam proves only allocations routed through that seam.

Zero-allocation assertions use `postretro_sim::alloc_probe` (`AllocSnapshot::arm` / `allocs_since`). The probe counts only when `alloc_probe::CountingAllocator` is the test binary's `#[global_allocator]`, and that attribute must sit on a crate-root static. Every crate whose tests arm the probe installs it under `#[cfg(test)]` at its own root. `arm` panics when the allocator is missing; each such crate also carries a positive-control test asserting a real heap allocation is counted.

Peak-byte assertions use the same allocator's process-wide counters of live bytes, peak and largest allocation: atomics beside the calls to the system allocator, so they add no unsafe operation. `PeakWindow::open` resets peak and largest; assert on `peak_above_open` (peak above the live bytes at open) and `largest_since_open`. A realloc counts the old and new block together. A process-wide counter sees every test thread, so each peak test runs alone in its process: its body goes through `alloc_probe::run_alone_in_process`, which re-runs the test binary on that one test with one test thread. `PeakWindow::open` panics outside such a run or while another window is open.

A prediction that reads the current pool's width, as `rayon::current_num_threads()` does, is computed inside a pool as wide as the measured work's. On the test thread it reads the global pool, whose width is the host's core count, so the bound holds on one machine and fails on another.

Manual stress and performance runs pin the fixture, inputs, machine class, worker count, cache mode, metric, baseline, and cleanup. Name upstream limits that could stop the run before the target stage. Any measurement override must preserve the target workload. A performance ceiling is the chosen design's measured cost plus a stated margin (default 25%), citing the run that measured it. A build over its ceiling stops for the owner; it never starts a tuning loop.

### GPU tests

Tests run via `cargo test` with no window. The renderer's data-logic/GPU-interaction split ([Development Guide](./development_guide.md) §4.1) keeps most logic testable as pure functions. A test that needs a device builds a headless one through the renderer's shared harness and skips when no adapter exists, so adapter absence never fails CI. `POSTRETRO_REQUIRE_GPU` (any non-empty value but `0`) turns that skip into a failure; a run that must prove a GPU result sets it. App-crate tests that build an offscreen renderer follow the same policy through one shared helper, and a grep gate keeps every app offscreen constructor behind it. Integration tests that run the engine to capture follow it through `tests/capture_support`.

### Shared artifacts

A repeated setup costs more than most assertions. Before a test makes an artifact (a baked map, built binary, evaluated mod manifest, encoded video or renderer), look for one it can read.

- **Once per process.** Tests that need the same expensive, immutable input make it once and share it through a `static`. A `static` is never dropped, so its files go where a later run clears them, never in a `TempDir`. Each file directly under `tests/` runs as its own process, so tests that share an artifact no cache holds live in one file.
- **Baked maps.** Bake through the stage cache, `prl-build`'s default. `--release` and `--no-cache` bypass it; use them only where the bake itself is under test, as in a warm-against-cold comparison. A test that needs ship lighting passes `--bake-fidelity high`: the same bytes as `--release`, cached (`build_pipeline.md` §Build Cache). A `.prl` left by an earlier build may be stale; rebake it through the cache.
- **Built binaries.** A test that runs `prl-build` or `scripts-build` from another crate, or `postretro` from its own unit tests, asks `postretro-test-built-binary` for it. A plain nested `cargo run` or `cargo build` selects other features and compiles many crates again.
- **Encoded video.** The same crate finds the stand-in encoder, which takes `ffmpeg`'s place and saves the frames it is sent. A test that reads a video's frames uses it, because an encoded file varies with the `ffmpeg` version.
- **Renderers and pipelines.** Shader compilation is most of a GPU test's time. A test of one pass builds a device and that pass, not a whole renderer. A harness that draws many cases through one shader builds its pipeline once. Cases that differ only in what they draw run through one renderer in one test.

**No overlapping artifacts.** Never make a near-copy map, or bake a second time, for a difference the test could derive or set at run time. Give one map every subject its tests need, unless one changes another's result. Frame captures vary the rest in the scene file: camera, mover travel, light terms.

**Private artifacts.** A test makes its own when the setup is its subject, such as whether two cold bakes agree, or when it changes the artifact. Mutable state built on a shared artifact stays private to each test.

### Sandboxed test runs

In the web/sandbox environment, run tests with `CARGO_PROFILE_TEST_SPLIT_DEBUGINFO=off cargo test` — split debuginfo fails to link there. Local runs need no flag.

The session-start hook installs Mesa's lavapipe, so frame captures and GPU tests run there with no GPU. Set `POSTRETRO_REQUIRE_GPU=1` to prove they did not skip. If no adapter is found, install `mesa-vulkan-drivers`; the hook runs in the background and may not have finished.

Never set `LP_NATIVE_VECTOR_WIDTH`. Mesa's shader cache is not keyed on it (seen in 25.2.8), so runs at two widths corrupt each other: a crash, or a wrong picture from a run that exits 0. If it was ever set, delete `~/.cache/mesa_shader_cache` before trusting a capture.

Size each job to the container (4 cores, 15 GB, 2026-12):

- Compile the engine crate's tests alone. That build peaks above 9 GB; a second compile or heavy suite beside it runs out of memory.
- Give each background command one suite. A session kills a command at its time cap, and every suite queued in it is lost.

Network integration tests need permission to bind ephemeral localhost sockets.
`Operation not permitted` at the bind is an environment restriction; rerun with
local socket access before diagnosing gameplay or transport behavior.

### Slow / cold-bake suites — verify focused, not broad

Some suites are expensive and must not be run reflexively:

- `postretro-level-compiler` is the longest suite: 16 minutes on four cores (Linux, 2026-12). A bare `cargo test -p postretro-level-compiler` is not cheap. Name the target or filter the change touches.
- Its **bin** target (`--bin prl-build`) is half of that. Mover-bounce, mover-window and runtime-cell tests bake small maps in-process and take most of its time.
- Its `tests/` suites are the other half: they run `prl-build` for whole bakes. The mover set-piece suites, warm-against-cold suites and mover goldens lead.
- Only its heaviest bakes are `#[ignore]`-gated. Select one on demand, for example `cargo test -p postretro-level-compiler --test animated_weight_maps_fixtures -- --ignored`.
- `postretro-renderer` takes 12 minutes on four cores with software Vulkan (Linux, 2026-12). Its GPU tests crash when they run in parallel inside one process, and a process that runs hundreds of them grows to 4 GB. Run them in short processes, one per core:

  ```bash
  export POSTRETRO_REQUIRE_GPU=1 CARGO_PROFILE_TEST_SPLIT_DEBUGINFO=off
  bin=$(cargo test -p postretro-renderer --lib --no-run --message-format=json | jq -r 'select(.executable).executable')
  "$bin" --list | sed -n 's/: test$//p' | xargs -P 4 -n 24 "$bin" --exact --test-threads=1
  ```
- Compiling the large maps (`stress-warren*`, `campaign-test`) is slow. Routine, non-`#[ignore]` tests use only small, focused fixtures — synthetic in-memory structures or tiny purpose-built fixture maps. Heavy-map harnesses are `#[ignore]`-gated, on-demand only.

A blanket `--ignored` also selects manual measurements and historical comparisons.
Read their ignore reasons and provide their inputs, or exclude them explicitly with
`--skip`. The cluster and lightmap residency dry runs need compiled PRL paths, as does
the canonical partition check (`POSTRETRO_PARTITION_PRL`).
A test that loads a compiled PRL under `POSTRETRO_SH_STREAMING=off`, such as the
mover frame captures, or decodes one of ids 27/34/35/41/45 whole (`from_bytes`, or a
compiler test's volume readers), needs it baked with `prl-build --whole-load-sh`; a
default bake omits those bodies. A baseline compiler from before the SH body-presence
field writes those ids in a format the engine refuses. A test comparing against one bakes
its own side `--whole-load-sh` and upgrades the baseline's PRL with
`sh_body::pre_flag::upgrade_pre_flag_prl`, or, against checked-in digests from that
baseline, downgrades its own with `downgrade_to_pre_flag_prl`. Both sit behind
`postretro-level-format`'s `test-support` feature.
The fitting-map comparison needs `POSTRETRO_OVERSIZE_BASELINE_DIR` containing PRLs
from its named baseline commit. Old-compiler oracle and reseeding helpers can return
without comparing anything when their opt-in variables are absent; a green result
alone does not prove those comparisons ran.

Dev-map frame proofs in the capture tests read a compiled map named by an
environment variable, and fail rather than skip without it; they need a GPU
adapter. The specular frame tests (`capture/specular_frame_tests.rs`) take the
`specular-texel-sharpness` dev map, compiled per its README beside its source:
`SPECULAR_TEXEL_PRL=<absolute .prl path> POSTRETRO_SH_STREAMING=sync-proof cargo test -p postretro-engine --bins --features capture -- --ignored specular_frame_tests --test-threads=1`.

**Keep `GATE_FIXTURES` cheap, and profile before adding to it.** Bake cost tracks probe and texel counts, not `.map` file size. One large fixture can dwarf the rest of the list combined — dropping `occlusion-test` cut the gates 7× (1812s → 260s) while the animated-weight-map fixtures are sub-second each. A full-compile timing is a poor proxy for a gate's share, because the gates bake every fixture twice and weight large texel counts far more heavily.

**Default verification while iterating.** Run `cargo check` plus targeted tests for the touched crate or module: `cargo test -p <crate> <name_filter>`. Narrow to one target to skip the `tests/` suite: `--lib` for a library crate, `--bin <name>` for a binary. Run full `cargo test` once, as the final coordinator gate after integration, review, and fixes.

**Feature-gated code needs its feature in the gate.** Plain `cargo test` and `cargo clippy` never compile code behind a cargo feature — `dev-tools` tests and the `capture` test targets included. When a change touches feature-gated code, or a dependency that code uses, the final gate also runs tests and `clippy --all-targets -- -D warnings` with that feature (e.g. `--workspace --features postretro-engine/dev-tools`). A dependency upgrade reaches every feature set; gate them all.

**Read the test count, not the exit status.** A target-and-filter pair matching nothing prints `0 passed` and exits `ok` — a pass and a no-op look identical at a glance. `--lib` on a binary crate is the standing trap: `postretro-level-compiler` exposes only texture helpers from its lib, so the compiler internals (map parsing, entity dispatch) live in the `prl-build` bin target and `--lib` reaches none of them. Use `--bin prl-build` there. Whatever the target, confirm the count matches the tests you meant to run.

---

## 4. Test Organization

Rust convention: unit tests co-locate with source in `#[cfg(test)] mod tests` blocks at the bottom of the file. Integration tests live in `tests/` at the crate root.

| Location | Purpose |
|----------|---------|
| `mod tests` (in source file) | `#[test]` functions for the module's internal logic |
| `*_test_fixtures.rs` (sibling module) | Test infrastructure: geometry builders, struct constructors, shared helpers |
| `tests/` | Integration tests that exercise subsystem interactions across module boundaries |
| `tests/fixtures/` | Test data: minimal PRL files, texture samples, config files |

### Co-location rule of thumb

`#[test]` functions belong next to the code they verify. **Test infrastructure** — fixture builders, helpers, procedural data constructors — belongs in a separate `#[cfg(test)]` sibling module when large enough to obscure feature code or tests.

Extract into a sibling fixture module when:
- Helper/builder code exceeds ~200 lines
- Fixtures obscure `#[test]` functions
- Multiple test modules need the same builders

```
// Parent module declares the fixture module:
#[cfg(test)]
mod <module>_test_fixtures;

// <module>.rs — feature code + #[test] functions
// <module>_test_fixtures.rs — builders, helpers
```

Test files (both `mod tests` blocks and fixture modules) are exempt from the source file size guidance in [Development Guide](./development_guide.md) §2.1. Test suites are flat and linear — large is fine.

### Test fixtures

Reuse or extend an existing fixture before adding one (§3, Shared artifacts). Prefer minimal, purpose-built test data over production assets. A test PRL should contain only the sections needed for the behavior under test — not a full level. Small fixtures keep tests fast and make the input-output relationship legible.

---

## 5. Non-Goals

- **Snapshot testing** — fragile, low signal. Prefer explicit assertions on specific fields.
- **100% coverage targets** — coverage is a tool, not a goal.
- **Testing crate behavior** — if glam's `Vec3::normalize()` is wrong, that's glam's problem.
- **Visual verification in CI** — rendering correctness is verified manually. Tests cover the logic that *produces* render data, not the rendered output.
- **Testing the GPU layer** — the thin GPU interaction layer is verified by running the engine, not by unit tests. See §3.
