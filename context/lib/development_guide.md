# Development Guide

> **Read this when:** starting work on the project, adding a feature, or onboarding a new agent. Covers conventions, constraints, and coding standards.
> **Key invariant:** context files describe durable decisions — follow them, update them when they're wrong, never silently deviate.
> **Related:** [Architecture Index](./index.md) · [Context Style Guide](./context_style_guide.md) · [Testing Guide](./testing_guide.md)

---

## Workspace

**Never hand-maintain a crate roster here.** Query it. `crate-graph.md` is the generated
snapshot — every workspace crate, its layer, and its dependent count — kept fresh by the
`crate-graph --check` preflight gate. For anything it doesn't answer:

```bash
cargo run -p xtask -- crate-graph --rdeps <crate>   # blast radius (what breaks if I change this)
cargo run -p xtask -- crate-graph --deps <crate>    # what this pulls in
cargo run -p xtask -- crate-graph --mermaid         # full edge diagram, on demand
```

A crate's own `Cargo.toml` carries the rationale for each external dependency, annotated
at the workspace root.

Four properties the graph cannot show, because they are rules rather than edges:

- **`foundation` and `entities` are VM-free**; `scripting-core` is the VM-coupled layer.
  Anything touching rquickjs or mlua belongs above the floor, not in the substrate.
- **`net` is glam-free and postretro-free.** The dependency arrow points engine → net and
  never back.
- **Two crates ship binaries under a different name** than the package: `level-compiler`
  builds `prl-build`, `script-compiler` builds `scripts-build`.
- **Dev-dependency edges are invisible to the graph** — `crate-graph` reduces to normal
  edges only. A test-only edge does not enter the layering, so it cannot violate it.

### Layering invariants

Crates form a one-way dependency graph: `foundation` and `entities` at the base, CPU library crates in the middle, the terminal `renderer` crate holding all `wgpu`, the `postretro-engine` binary on top. No crate depends upward — an edge pointing back toward the binary is the mistake this section prevents.

**`entities` is a compile chokepoint.** Renderer, render-cpu, UI, lighting, and scripting-core all depend on it. Changing a public type or field there recompiles the whole downstream stack. Keep `entities` to the registry mechanism plus stable component *storage* — the POD structs the registry's closed component vocabulary holds.

**Domain logic stays out of `entities`.** Stat resolution, balance rules, resource math, per-kind behavior — none belongs at the chokepoint, where its churn needlessly recompiles the render and UI stack. Pure substrate lives in a leaf crate; `entities` re-exports it as a component column. Movement is the precedent: `foundation` owns the movement substrate, `entities` re-exports it as the player-movement component. This is the data side of the engine-data floor (`scripting.md §12`).

**Fixed-tick gameplay lives in `postretro-sim`.** It owns navigation, triggers, combat resolution, and the scripting runtime/handlers that drive the headless simulation seam. Collision, movement, and kinematic movers live in the lower `postretro-physics` substrate. Enemy policy lives in `postretro-ai` above sim and is injected into the tick through sim's synchronous effects contract. The binary supplies data at that boundary; sim never depends upward on AI, binary input, UI, renderer, or application state.

**Target shape.** `postretro-combat-model` holds combat domain data — stat resolution, resources, augments, damage taxonomy — off the registry, plus shot-authority and carried-loadout data. `postretro-physics` owns movement, kinematic movers, and static trimesh and mover collision below `postretro-sim`. `postretro-collision` sits below it: a glam-only leaf of pure geometry queries over level data, with no movement, entities or engine ids. It holds convex leaves with contents masks, the AABB tree built over them at level load, and the pure `resolve_environment` every body calls (`entity_model.md` §7, Environment Volumes). Its query core takes its own plain input types; a physics-side adapter converts loaded level data, and `level-compiler` does not depend on it. Static trimesh and mover collision move down into it later, without inverting a physics dependency; parry is not used there. `postretro-sim` owns fixed-tick orchestration and exposes the synchronous AI-effects boundary; `postretro-ai` holds enemy policy above it; `postretro-netcode` depends on sim and has sole ownership of registry replication and authoritative network gameplay (`networking.md`). Normal dependencies point downward: netcode → sim → physics and lower crates, while only the binary composes sim with AI. Neither sim nor netcode depends on AI, the binary, renderer, UI, or input. The render stack reads entity state from `entities` directly, making sim a sibling to renderer; the binary orchestrates input → game logic → audio → render → present.

**Tooling.** The committed `crate-graph.md` is a generated snapshot of the layers and chokepoint ranking, kept fresh by the `crate-graph --check` preflight gate. Generate the full edge diagram on demand with `cargo run -p xtask -- crate-graph --mermaid` (it isn't committed — no dense graph to hand-maintain). Query the graph live with `--rdeps <crate>` for a crate's blast radius (reverse deps), or `--deps <crate>` for what it pulls in. The invariants above (nothing depends on the binary, `foundation` stays a leaf, `entities` depends only on `foundation`) are enforced by the `layering_invariants_hold` test — an upward edge or a widened chokepoint fails `cargo test`.

### Build and run

`xtask run` builds the `scripts-build` sidecar, regenerates `sdk/types/` (`scripting.md` §7), then runs the engine: `cargo run -p xtask -- run [cargo flags...] -- [engine args...]`. A bare `cargo run -p postretro-engine` assumes the sidecar is already built and leaves `sdk/types/` as it is.

**Standard configuration: default `dev` profile with `dev-tools`.** Builds, runs, and targeted tests share that one warm artifact set; any other profile or feature set compiles its own. `dev` keeps incremental builds, `debug_assert!`, and line-table debug info (file:line backtraces), with workspace crates optimized enough to play-test. It turns off rustc's implicit thin-local LTO: at opt-level ≥ 1 that pass re-optimizes much of a crate after any codegen edit, and it dominated edit rebuilds of the binary.

```bash
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/<map>.prl
cargo test -p <crate> <filter>   # add --features dev-tools where the crate has it
cargo run -p postretro-level-compiler -- <in>.map -o <out>.prl   # compile a level (binary: prl-build)
```

Other profiles are deliberate exceptions. `--release` (thin LTO, no incremental: an edit rebuild takes a minute or more) is for distribution, perf validation, and preflight's release check. `--profile dev-debug` drops workspace optimization and restores full debug info for stepping through code in a debugger. `--profile profiling` keeps `dev` codegen and incremental builds but drops debug assertions and overflow checks; use it for perf iteration and profiling with `dev-tools` or `tracy`: `cargo run -p xtask -- run --profile profiling --features dev-tools -- <map>.prl`. Debug assertions skew `dev` timings: on Mac, `objc2` checks every Objective-C message, about 2.7 ms of Metal submit per frame. Shipped numbers stay on `--release`.

**Headless runs in a release engine.** `cargo run -p xtask -- observe <runspec.json>` builds the sidecar and a debug engine with captures built in, which recompiles the mod's start script on every run. A release engine takes the same `--headless` flag but runs the precompiled `start-script.js` or `start-script.luau`, never looks for `scripts-build`, and fails before any tick when neither script exists. Compile a TypeScript entry first:

```bash
cargo run --release -p postretro-script-compiler -- --in <mod>/start-script.ts --out <mod>/start-script.js
cargo run --release -p postretro-engine --features observability -- --headless <runspec.json>
```

A runspec with a `capture` section needs `--features observability,capture`; without `capture` the engine refuses it by name before loading the map.

A release run cannot tell that `start-script.js` is older than its sources, and logs nothing. Recompile after every script edit. `--profile profiling` behaves as release here: the compiler path is gated on debug assertions.

**Scripted aim.** Every headless run aims by a yaw and a pitch from the player's eye, and each weapon launches along that aim as in play. A scripted shot then goes where a player's would. An aim from a fixed world point goes wrong once the player moves. Until a command aims, the player keeps the spawn facing. A teleporter's turn lasts until the next command that aims (owner, 2026-12-24).

Runtime-only environment variables never trigger a rebuild: `RUST_LOG`, `WGPU_BACKEND`, and the `POSTRETRO_*` diagnostics (§6.4). SDK bundle: `cargo run -p xtask -- sdk-dist` builds it; `cargo run -p xtask -- sdk-check` builds it and runs its `dist` on an external project outside the repository (`build_pipeline.md` §Distribution packaging, §SDK bundle).

**Command-line flags.** Every shipped binary answers `-h`/`--help` with its usage and exits, so a flag can be looked up without launching anything.

- **Engine.** Flags are declared once in a registry (`crates/postretro/src/startup/cli_flags.rs`), each with its value shape, feature gate, help text and whether its value is secret (§6.5). `--help` is generated from the registry. An undeclared flag token exits 2 before telemetry or a window starts. A test fails on any flag literal in an argv-reading file the registry does not declare, so a new flag is declared or the build is red. A bare `--` is a separator and passes.
- **Single-parser binaries.** `prl-build`, `scripts-build` and the texture tools keep hand-written help, and a test compares the help's flags with the flag literals in the parser, failing on any difference. `gen-script-types` and `mint-identity` take one flag each and reject anything else.

**Windows shells.** Windows sessions often run Windows PowerShell 5.1 rather than `pwsh` 7+ or bash. Bash examples in docs and skills state intent; translate the shell wrapper on Windows:

- **Chaining.** `&&` and `||` fail to parse in PowerShell 5.1. Separate commands with `;` and check `$LASTEXITCODE`, or run dependent steps separately.
- **POSIX utilities.** `head`, `tail`, `xargs`, `rm -rf`, and `2>/dev/null` are absent. Use cmdlets (`Select-Object -First`/`-Last`, `Remove-Item -Recurse -Force`, `(cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages.name`).
- **Python.** `python3` may hit the Windows Store stub when only `python` is installed. Check which binary runs before launching `tools/` scripts or reducer tests.
- **Tree walks.** Never pipe an unscoped `Get-ChildItem -Recurse` into `Where-Object`; PowerShell walks `target/`, `.git/`, and worktree checkouts before filtering. Scope `-Path` or use `git ls-files`.
- **Free disk space.** Inside a Windows AppContainer sandbox, `Get-PSDrive` reports blank `Free`. Read `[System.IO.DriveInfo]::new(<drive>).AvailableFreeSpace` for the 15 GB budget check below.

### Worktree builds

Default: sequential tracks on the main checkout's warm `target/`. A worktree is for genuine parallelism or another commit's build. Each one builds the engine cold; the `rquickjs-sys` QuickJS C dependency dominates.

- **One checkout, one `target/`.** Never point a worktree at another checkout's target dir. Cargo names workspace-crate artifacts relative to the workspace root and judges freshness by mtime. A second checkout's build overwrites same-named artifacts, and the first treats them as fresh — its tests silently run the other commit's code.
- **Lean and disposable.** Target dir inside the worktree, `CARGO_INCREMENTAL=0` (incremental is ~a quarter of a debug target), only the packages the track needs, one profile. Delete the target with the worktree.
- **Comparison binaries** (A/B against another commit): build, copy the binary out, delete that target at once.
- **Disk budget first.** Start a worktree build only if free space stays above 15 GB plus its size: ~8 GB for a release binary, ~25–30 GB for a full debug test build. Otherwise run the track on the main checkout. The budget covers every build in flight.
- **Cap at 3 concurrent.** Past three simultaneous engine builds, compiles saturate CPU and exhaust disk; a full volume surfaces as linker "No space left on device" or bus errors that fail correct work. Batch the next group after the first merges.
- **No shared dependency cache.** Stable Cargo cannot share third-party artifacts across workspaces without also sharing workspace crates. `sccache` trades disk for compile time, the wrong trade on a constrained machine. Cargo's cross-workspace cache, nightly-only so far, is the eventual fix.

## Stack

### Engine (`postretro-engine`)

| Concern | Crate |
|---------|-------|
| Windowing | winit 0.30 |
| Math | glam |
| PRL loading | postretro-level-format |
| Audio | kira 0.12, owned by `postretro-audio` |
| Gamepad | gilrs 0.11 |
| Errors | thiserror 2 (subsystems), anyhow 1 (top-level) |
| Logging | log 0.4 + env_logger 0.11 |
| Scripting (JS/TS) | rquickjs (QuickJS embed) |
| Scripting (Luau) | mlua (Luau embed) |
| Collision | parry3d 0.31 (glam-native: its `Vector` is `glam::Vec3` and its rotation is `glam::Quat`, so points pass through unconverted; parry's shape, pose, hit, and error types stay private to the `postretro-physics` crate; subsystem-boundary coordinates and query results use engine-owned types built from `Vec3`) |

### Renderer (`postretro-renderer`)

| Concern | Crate |
|---------|-------|
| GPU | wgpu 30 (Vulkan, Metal, DX12) |
| Async blocking | pollster 1 (wgpu adapter/device init only) |

### Level compiler (`postretro-level-compiler`)

| Concern | Crate |
|---------|-------|
| .map parsing | shambler (re-exports shalrath). Uses nalgebra internally — convert to glam at boundary. |
| PRL format | postretro-level-format |
| Math | glam |
| Parallelism | rayon (SH baker and other CPU-heavy compile stages) |

---

## Agent TL;DR

- Optimize for **readability over cleverness**; prefer small, explicit changes.
- **Runtime performance is a first-class goal** — structural choices that favor it belong in the initial implementation. See §1.4.
- Respect **subsystem boundaries**: renderer, audio, input, game logic are distinct modules with explicit contracts.
- **Deliver the impact defined in specs and tasks.** Specs define what and why; use judgment on how. When the plan doesn't survive contact with the code, adapt — but surface deviations and update the context files. See §1.
- **Iterate in the default `dev` profile with `dev-tools`** — one warm build cache. See Workspace › Build and run.
- Do not flatten module structure. See §2.
- **No `unsafe` blocks.** See §3.5.
- **Bake code calls transcendentals only through `bake_math`** (libm), so baked bytes match across OSes. See §3.7.

---

## 1) Implementation Quality

Specs and task descriptions define the **impact** to deliver — the *what* and *why*. The recommended approach is the starting plan, not a mandate. Deliver the intended impact cleanly; use judgment when the plan doesn't survive contact with the code.

### 1.1 Deliver the impact

Read the spec and task before writing code. They tell you what outcome matters and what constraints apply. Start with the recommended approach, but treat it as a plan, not a contract.

**Do:**
- Handle error states and edge cases within the defined scope.
- Write tests now, while you have full context on what the code should do.
- When the approach works as specced, deliver it without embellishment.

**Don't:**
- Add capabilities the task didn't ask for ("while I'm here, I'll also add...").
- Skip work that's clearly within scope and justify it with `// TODO` or version labels.
- Invent abstractions, helpers, or config options for hypothetical future needs. Seams for planned, named features are not hypothetical (§1.3).

### 1.2 Plan deviations

Sometimes the spec's approach hits a wall — type conflict, borrow checker issue, API constraint. The response depends on scale:

**Small adjustment** (same impact, minor approach change):
1. Explain what you found and propose the alternative.
2. On confirmation, implement the alternative.
3. Update the spec/context files to reflect the actual approach taken.

**Significant change** (different contracts, shifted scope, new trade-offs):
1. Stop and surface the issue with enough detail to decide.
2. Propose options with trade-offs.
3. On resolution, update context files *before* resuming implementation.

The key principle: **specs are working documents — update them during implementation, never silently deviate.** After the feature ships, durable knowledge lives in context files and code comments; the spec is consumed and removed. See §1.5.

### 1.3 Clean, not clever

Over-engineering is as costly as under-delivering. Both create surface area that has to be understood, tested, and maintained.

| | Under-delivering | Over-engineering |
|---|---|---|
| **What** | Shipping scope with missing validation, error handling, tests, or the work-bounding the design needs to perform | Adding scope, abstractions, or infrastructure the task didn't request |
| **Cost** | Broken states, follow-up work, lost context, a feature that works but costs too much | Unnecessary complexity, harder reviews, maintenance burden |
| **Example** | "Map loading works but panics on missing lightmap section" · "SH probes fill the whole bounding box, void included" | "Added a generic asset loading framework with plugin hooks" |

**Scope is not ambition.** The rule polices breadth: features, hooks, config nobody asked for. It never licenses a naive version of what *was* asked. Inside scope, build the right shape: bounded work, baked inputs, netcode that holds at real latency. Simplest means simplest correct, budgeted version. When the destination is clear, build the full shape in strides. Small increments earn their cost only where the path is uncertain.

Targets (pre-RTX, perf, co-op scope) are design inputs: [Architecture Index](./index.md) §1.1. A version that misses them is under-delivery, even when tests pass.

### 1.4 Follow-up criteria

Adjacent work discovered during implementation gets a follow-up task, not a scope expansion.

- **Robustness gaps** outside the task's scope → file a follow-up with enough context for the next agent.
- **Unmeasured micro-optimizations** (instruction tuning, hand-vectorizing, cache tricks) → file a follow-up. Structural levers under **Performance** (bounding, culling, baking) are part of the task.
- **Abstractions** without multiple concrete consumers → three similar lines beat a premature helper. A seam for a planned, named feature is not speculative: land it with its first consumer. Shape it to that feature's definition, not a guess. If another plan owns the decision, leave it to that plan.

**Performance.** Runtime performance is a first-class goal, and this engine's costs are specific — design for them while writing the code, not later. Two domains matter: the per-frame hot path (Input → Game logic → Audio → Render → Present) and build/load iteration time.

In the per-frame hot path, four levers carry most of the weight:

- **Bound the work before optimizing the unit.** The engine's measured wins come from visibility and culling — portal traversal, cell-indexed draw candidates, BVH cone/frustum culls — and from ranking to a fixed budget, then dropping the overflow. Cap how much runs per frame first.
- **Bake over compute** (architectural invariant — see [Architecture Index](./index.md) §2). Precompute offline — lightmaps, SH irradiance, portal visibility, BVH — so the runtime stays cheap. Reach for a baked input before a per-frame computation.
- **Spend GPU budgets deliberately.** VRAM sits on a fixed memory floor (2 GiB, `index.md` §1.1); per-stage sampled-texture and binding slots are hard, low ceilings — several pinned by regression tests. Init-time allocations (shadow pools, atlases) and binding counts are up-front budget decisions, not later tuning. Treat a new large allocation or a new sampled binding as drawing down a fixed pool.
- **Spend work only where it can matter.** Bake and compute where the player can be and see. Probes, lightmap texels, visibility, and nav stay inside the playable hull; the exterior void gets nothing. Cull bake rays and lights by reachability before tracing: no rays through solid geometry or past a light's range. A new bake stage or pass states its domain (which space, which receivers) and why it is no larger.

Inside the hot path the ordinary defaults still hold: avoid per-frame allocations, prefer cache-friendly layouts, keep hot loops free of needless indirection. Design decisions, not speculative tuning.

**Performance is part of the task, not a follow-up.** A change is done when it works *and* its hot-path cost is designed, bounded, and measured. A plan names each hot path the change touches and the constraint it carries: no per-frame allocation, writes driven by change rather than by frame, bounded GPU work with no stalls, and a measurement where a timing surface exists. Delegated work carries those constraints in its brief. Review checks them.

**Build and load time is a budget too.** The offline bake dominates compile time — the bake is the engine's most-optimized CPU path (content-hash stage caching, rayon-parallel SH, incremental per-light bake), and near-instant boot is a product goal. The discipline is the warm/cold contract: the cold `--release` build is the exact ship source of truth and favors correctness; the warm iteration path is cached and parallelized and bakes the same bytes at the same bake fidelity; `--release` adds only the cache bypass and `high` fidelity. Interactive builds default to `low` mover bounce, an approximation the Build Summary marks (`build_pipeline.md` §Build Cache, Bake fidelity). Coupling: "Bake over compute" moves cost *into* the bake, so weigh what a new baked input costs the build loop, not just the frame.

**Bound the full resource lifetime.** A working-set or disk bound spans the full lifecycle: production, buffering, serialization, cache or container writes, return, and cleanup. Count representations that coexist. Persistence can duplicate the output of an otherwise bounded algorithm.

**Netcode feel is a budget too.** Co-op clients on home connections must feel smooth: no rubber-banding, no jitter on remote entities, no input lag on the local player. Verify with the dev latency harness at realistic latency, jitter, and loss; loopback alone is unmeasured. Levers: prediction and reconciliation that converge without snapping, snapshot interpolation with an adequate buffer, sending only what changed. Scope stays co-op (index §4).

When per-pass GPU timing (`POSTRETRO_GPU_TIMING=1`) or a profile confirms a real bottleneck, optimize aggressively — but keep the result clean. An optimization that makes the code unmaintainable is not acceptable, even with measurements behind it. Fast *and* clean is the goal; brittleness moves the cost from runtime to maintenance.

Never leave a bare `// TODO: fix later`. Either file a follow-up with context or fix it now.

### 1.5 Documentation lifecycle

See [Context Style Guide](./context_style_guide.md) §Documentation Lifecycle for the full lifecycle rules. In brief: specs are consumed during implementation; after a plan ships, durable knowledge belongs in context files and implementation-level "why" in code comments.

### 1.6 Breaking API changes

This project does not maintain backward compatibility. There are no external consumers, and compatibility shims add maintenance weight with no current benefit.

If a task requires a breaking change to a public API (function signatures, format types, wire format):

1. **Confirm with the project owner before proceeding.** Breaking changes ripple across crates; get explicit sign-off.
2. **Scope the full break as a plan.** Identify all call sites and include the fixes. Don't land the API change and leave callers broken.

When users are brought in and a stable platform is required, this policy will be revisited.

---

## 2) Module Organization

**Rule: split by responsibility, not by line count.** A file earns a split when it serves distinct jobs. Line count alone is not a trigger.

### 2.1 File size guidance

- **~400–500 lines** (source, non-test): yellow flag. Consider splitting on next significant addition.
- **~600+ lines**: split before adding more code.
- **Test files**: exempt. Test suites are flat and linear; large is fine.

Rust is more verbose than some languages (explicit error handling, pattern matching, lifetime annotations). Use judgment — 500 lines of straightforward match arms is different from 500 lines of tangled logic.

Existing files above these thresholds are not immediate refactoring targets. Apply when adding significant new code.

### 2.2 Valid seams for splitting

Split along natural boundaries:

1. **Responsibility** — file serves two distinct jobs. Extract each into its own module.
2. **Consumer** — different modules use different subsets of exports. Each subset becomes its own module.
3. **Change frequency** — stable plumbing vs. actively-evolving logic. Separate to reduce churn.

### 2.3 Splits to avoid

- Arbitrary line-count splits with no conceptual boundary.
- No grab-bag `utils.rs` / `helpers.rs` files. Co-locate single-caller helpers with their caller.
- Separating types from implementation. Co-locate structs, enums, and their `impl` blocks with the code that uses them (exception: shared types at subsystem boundaries).

### 2.4 Directory structure

- **Subsystem directories** (`src/render/`, `src/input/`): use `mod.rs` or a barrel file for the public API. Internal modules are `pub(crate)` or private.
- **Shaders directory** `src/shaders`: Keep all shaders in `.wgsl` files under `src/shaders`. Load them with `include_str!()`. Never embed shader source inline in Rust files.
- **Flat is fine for uniform directories** (all the same kind of thing — e.g., all entity types, all texture loaders). 20+ files OK.
- **Mixed-concern directories**: introduce subdirectories when you can't tell at a glance which files relate to each other.

### 2.5 Split timing

- **Proactively**: when adding significant new functionality to an already-large file. You have full context; the split is cheapest now.
- **At authoring**: a new file is sized as it is written. §2.1's thresholds bind the file you create, not only the one you edit. A feature that lands as one oversized module was never split — the rule below protects existing files, not new ones.
- **Not retroactively** just to meet a number. Only when the file actively causes pain (hard to navigate, too many responsibilities).
- **Never during a bugfix.** Don't mix structural refactoring with behavior changes in one changeset.

---

## 3) Rust Conventions

### 3.1 Readability first

- Prefer **plain, explicit Rust** over clever type-level gymnastics.
- Prefer **descriptive names** and early returns over deeply nested logic.
- Keep functions small; extract helpers only when it reduces duplication.

### 3.2 Ownership at module boundaries

In Rust, ownership semantics *are* the data contract. When defining how subsystems exchange data, be explicit about:

- **Owned vs. borrowed** — does the receiver take ownership or borrow? A map loader handing vertex data to the renderer is an ownership transfer. A renderer reading from a shared resource table is a borrow.
- **Lifetime constraints** — if a borrowed reference crosses a subsystem boundary, the lifetime relationship must be clear and intentional, not accidental.
- **Clone decisions** — cloning to avoid a borrow fight is sometimes the right call. Document why when the clone isn't obvious.

### 3.3 Error strategy

| Mechanism | Use for | Notes |
|-----------|---------|-------|
| `Result<T, E>` | Operations that can fail | Default error path |
| `Option<T>` | Absence is normal, not an error | e.g., optional content sidecar |
| `thiserror` | Error types at subsystem boundaries | Typed, matchable errors |
| Ad-hoc errors | Internal helpers | Convert at the boundary |
| `anyhow` | Top-level application code only | Main loop, initialization — not subsystem code |
| `?` | Error propagation | Explicit `match` only when handling specific variants or adding context |

### 3.4 Trait contracts

When a subsystem is abstracted behind a trait, the trait's semantic contract matters more than its signature. Document what an implementor must guarantee — not just the types, but the behavioral invariants.

Traits earn their existence when there are (or will concretely be) multiple implementations. Don't extract a trait from a single concrete type speculatively.

### 3.5 No `unsafe`

Do not write `unsafe` blocks. The crate stack (wgpu, winit, kira, gilrs, glam) provides safe APIs — there is no routine need for `unsafe` in engine code.

Two approved exceptions: the test-only counting allocator, which forwards every call to the system allocator (`testing_guide.md` §Resource bounds), and one read of the Metal device's allocated size for memory accounting, macOS `dev-tools` builds only (`rendering_pipeline.md` §12, Memory Accounting).

If a situation appears to require `unsafe`, stop and consult the project owner. Do not proceed until the need is confirmed and a risk mitigation approach is agreed on. If `unsafe` is approved, document the rationale and invariants with a `// SAFETY:` comment.

### 3.6 `debug_assert!`-only helpers

When a helper exists only to feed a `debug_assert!`, gate both the helper and the `debug_assert!` statement with `#[cfg(debug_assertions)]` — not `#[allow(dead_code)]`. A bare `debug_assert!` still *compiles* its arguments in release (it expands to `if cfg!(debug_assertions) { assert!(..) }`), so an ungated call still name-resolves the helper and fails release builds once the helper is gated. Gate the statement too, and helper and caller appear and disappear together — no dead-code warning, no release break.

```rust
#[cfg(debug_assertions)]
fn forward_pipeline_sampled_texture_count() -> u32 { /* ... */ }

#[cfg(debug_assertions)]
debug_assert_eq!(forward_pipeline_sampled_texture_count(), REQUIRED_SAMPLED_TEXTURES);
```

The `cfg` gate states why the helper and its assertion are absent in release; `#[allow]` only suppresses the symptom.

### 3.7 Deterministic bake maths

A map compiles to the same bytes on every OS. The platform libm does not guarantee that: macOS and Windows round some f32 `sin`/`cos`/`powf` results one ULP apart, and a ULP that lands on a rounding boundary flips a baked byte. So bake code calls transcendentals only through the level compiler's `bake_math` module, which wraps the pure-Rust `libm` crate: `sin`, `cos`, `sin_cos`, `tan`, `asin`, `acos`, `atan`, `atan2`, `ln`, `log2`, `powf`, `hypot`, `cbrt`, and the glam rotations and perspective projection built from them. Shared maths the compiler bakes through (the reflection-probe blur in `level-format`, bearings in `sky`) calls `libm` directly. Exactly rounded operations (`sqrt`, `powi`, arithmetic) need nothing.

**Gate:** the `clippy.toml` files of `crates/level-compiler`, `crates/level-format` and `crates/sky` carry a `disallowed-methods` list banning the inherent `f32`/`f64` transcendentals and the glam methods that call them (`from_rotation_*`, `from_axis_angle`, `from_euler`, `angle_between`, `slerp`, `Vec*::powf`, the camera `perspective*` projections, …). Preflight's `clippy -- -D warnings` fails on a new call. Test code is exempt (a crate-level `cfg_attr(test, allow(clippy::disallowed_methods))`): a test may compare against std's maths. An integration test is its own crate, so it allows the lint on the item, saying why. A new bake crate, or a crate the compiler starts baking through, adds the same list.

The gate stops at those three crates. The compiler also bakes through `physics` (mover path fractions) and `visibility` (the portal walk), which call no transcendental on those paths: keep it so by hand, or give the crate the list. No list sees into a dependency. One known exception: shambler's `face_indices` orders each face's corners by `atan2`. That stays safe because a welded convex face's corners lie far apart in angle and the sign of each angle comes from exact dot products, so a one-ULP difference cannot reorder them.

Switching a stage onto `bake_math` changes its output computation, so it bumps that stage's cache epoch (`build_pipeline.md` §Build Cache). A baked file outside the stage cache bumps its own format epoch: `.prm` went to 4 when its sRGB encode moved to `libm`, because the compiler reuses a sidecar by its source images alone.

---

## 4) Engine Constraints

### 4.1 Renderer owns GPU

All `wgpu` calls live in the renderer module. Other subsystems do not depend on `wgpu` types or interact with GPU resources directly. This keeps the rendering logic cohesive and prevents GPU concerns from leaking across the codebase.

Within the renderer, separate data logic (visibility determination, atlas packing, vertex generation) from GPU interaction (buffer uploads, render passes, pipeline creation). Data logic operates on engine types and is testable without a GPU context. GPU interaction is a thin layer that consumes the output.

### 4.2 Event loop ownership

winit owns the event loop. Once `event_loop.run()` is called, winit controls the top-level control flow. Engine subsystems respond to events dispatched by the loop — they never block it.

Blocking the event loop freezes the window, breaks input handling, and on some platforms triggers an OS "not responding" state. Long-running work (asset parsing, level decompression) must be done before entering the loop or on a background thread for CPU-side processing.

### 4.3 Frame ordering

Each frame follows a fixed sequence. Subsystems run in this order because later stages depend on results from earlier ones:

1. **Input** — poll events, update input state
2. **Game logic** — fixed timestep update (entity movement, collision, game rules)
3. **Audio** — update listener position, trigger sounds based on game events
4. **Render** — determine visible set, draw visible geometry, dynamic lights, sprites, post-processing
5. **Present** — swap buffers

Game logic runs at a fixed timestep decoupled from the render rate. Render interpolates between the last two game states for smooth visuals at variable framerates.

### 4.4 Pipeline state discipline

wgpu uses explicit render pipelines and bind groups — there is no hidden global state. Each rendering stage creates or references the pipelines and bind groups it needs. Shared resources (textures, uniform buffers) are passed explicitly.

---

## 5) Code Comments

### 5.1 Comments that earn their keep

- **Why, not what.** Explain rationale. The code shows behavior.
- **Non-obvious context.** Why a capability lives in this module, ordering dependencies, wgpu quirks, performance-sensitive paths. Things a reader can't derive from the code alone.
- **Keep comments concise.** Follow the **"Direct and brief"** and **"Seamless"** principles from [Context Style Guide](./context_style_guide.md).

### 5.2 File headers

File headers orient a reader, not educate them. Two lines: what this file owns, then which context file governs it.

**Good:**
```
// Lightmap atlas packing and upload to GPU.
// See: context/lib/rendering_pipeline.md §3
```

**Too much:**
```
// This module handles the full lightmap lifecycle: parsing baked
// lightmap data from BSP faces, packing them into a texture atlas
// using a shelf-packing algorithm, uploading to wgpu via
// queue.write_texture, and providing UV offset/scale lookups for
// the renderer to use during face drawing...
```

The header's job is to tell you *which context file to load*, not to summarize that file.

### 5.3 Comments to avoid

- **Restating code.** If the code is unclear, improve the code — don't narrate it.
- **Changelog annotations.** `// Added in commit abc123`. Git handles provenance.
- **Orphan TODOs.** `// TODO: fix later` without a follow-up task or actionable context. File a task and reference it, or fix it now.
- **Duplicating context files.** Don't restate architectural decisions in comments. Two sources of truth, both eventually wrong.

### 5.4 Revising on encounter

When you find a misleading, stale, or code-restating comment in a file you're already changing:

- Fix or remove it in the same changeset. A missing comment beats a lying one.
- Scope to code you're touching. Don't sweep unrelated files for comment cleanup.

---

## 6) Logging & Debuggability

### 6.1 Logging rules

- Prefix logs with a subsystem tag: `[Renderer]`, `[Loader]`, `[Audio]`, `[Input]`, etc.
- Log actionable failures once at the boundary; avoid spamming logs in hot paths (per-frame rendering, per-face traversal).
- Prefer structured errors for failures that could surface to the user or to diagnostic tooling.
- Make the happy path easy to follow in code; keep failure branches explicit.

### 6.2 Panic policy

- **Never panic in subsystem code** for recoverable conditions. Return `Result`.
- **`unwrap()` and `expect()` are allowed** only when the invariant is structurally guaranteed — e.g., a mutex lock in single-threaded code, an index into a vec you just checked the length of.
- **`expect()` over `unwrap()`** when the invariant isn't obvious from immediate context. The message documents what went wrong.
- **Panics in initialization are acceptable.** If the GPU adapter can't be acquired or a required asset is missing at startup, crashing with a clear message is better than limping along.

### 6.3 Root-causing & verification

- **Trace the whole data path before concluding.** Enumerate every pipeline stage; assign each a clean/suspect verdict before ranking causes. The first plausible cause is rarely the real one.
- **Confirm with a cheap experiment before fixing.** Devise a discriminating test that pins or bypasses the suspect stage. Implement the fix only once the experiment has narrowed it down.
- **Prefer live, reusable debug toggles** (debug-UI checkboxes, env flags) over throwaway instrumentation.

**Hypothesis before run** (owner). Covers every run made to learn something: experiment, performance run, capture, playtest, repro. Automated tests need none written: each already asserts its expected result.

- **Write it first.** State what confirms it, what refutes it, and what each result changes next. If neither changes anything, skip the run.
- **Check data in hand.** Source, arithmetic or an earlier run may already answer it.
- **Make the fewest runs that separate the outcomes.** A grid of settings tests no hypothesis.
- **Pilot first.** One run of the hardest configuration validates the data before a batch.
- **Repeat the unchanged case.** A difference inside its spread is no result.
- **Confirm a suspect is present before removing it.** Read source or count it, or spread passes for a cause.
- **Report a verdict:** confirmed, refuted or not separated.

Stress and performance runs also follow `testing_guide.md` §Resource bounds. Frame timing confounders: `rendering_pipeline.md` §12.

### 6.4 Diagnostic gating

- **Runtime instrumentation compiles into every build**, toggled by a `POSTRETRO_*` environment variable (`POSTRETRO_GPU_TIMING`, `POSTRETRO_CPU_TIMING`; see `rendering_pipeline.md` §12). A diagnostic present only in some builds is worse for modders than one uniformly available.
- **Invariant checks compile into every build too.** The tick overlap check (`movement.md` §1) is a panicking assertion in tests, on by default with debug assertions and off in release; `POSTRETRO_OVERLAP_CHECK=1` turns it on in any build and `0` off. A malformed value warns once and keeps the build default.
- **Diagnostic surfaces sit behind cargo features.** `observability`, `observe-live` and `capture` add no dependencies. `dev-tools` carries egui. The Tracy profiler bridge is its own feature (`tracy`). Release builds and player payloads enable none of them; the SDK's authoring engine enables `dev-tools`, `observability`, `observe-live` and `capture` (`build_pipeline.md` §Distribution packaging). The telemetry file sink is the one exception (§6.5): release engines and `prl-build` carry no diagnostic feature, and both must reach it.
- **Agent-facing surfaces belong in SDK bundles.** Agent-oriented development is part of the architecture. A surface an agent drives (batch runs, captures, measurement routes) ships in the SDK's authoring engine, so a modder's agent can use it on their maps. Player payloads never carry one.
- **`--play-input <file.json>` plays the windowed player from a script** (`dev-tools`). The file holds a runspec's `commands`, which here also take a `use` press, the `ticks` one pass plays, and an optional `repeat` count and `hold`. Ticks count from the first level's first and run on across seams and loads; the player's own input does nothing until the last pass, and then the engine exits 0, or non-zero if it closed early. At `RUST_LOG=info`, `[Play]` lines give the start, the end and, once a second, the level, feet and yaw. `--play-input-report <file>` beside it writes a JSON line for every frame of the run: its kind (a load beside, the swap, the stepper), CPU work without display waits, GPU time and present interval. GPU time needs `POSTRETRO_GPU_TIMING=1`; `gpu` in the line names its clock, or why it is missing. If the clock stops by itself, later lines read `clock_stopped`, and the record ends with a line of `kind` `gpu_clock_stopped` that says why and names the last frame timed. The wait for the display is split into acquire and present, each with its start. A GPU reading its clock may have taken late carries its bounds. Each long GPU call made off the frame thread, and each load dispatch and level freeing, is a line of its own, `kind` `call`, with no `frame` (`rendering_pipeline.md` §12). A frame with over 16.7 ms of CPU work also carries `cpu_stages`: its work by stage, in ms, each with its parent (`rendering_pipeline.md` §12). That needs `POSTRETRO_CPU_TIMING=1`. `cpu` in the line reads `stages`, or why they are missing: `timer_off`, or `cut_short` for a redraw that returned before its end. A frame within the limit has neither key.
- **A launch seed for a `dev-tools` surface ships with that surface.** A `POSTRETRO_*` variable may preset a panel at launch (`POSTRETRO_SH_PROBE_OVERLAY`: `rendering_pipeline.md` §12; `POSTRETRO_PLAY_DRAIN_CAP_MIB`: `rendering_pipeline.md` §4; `POSTRETRO_NET_LAG`: `networking.md` §Testing the conditioned link). Builds without the feature ignore it. A malformed value warns once and leaves the panel default; it never blocks boot.

### 6.5 Telemetry

- **Typed events beside log lines.** The engine and `prl-build` also emit their agent-facing diagnostics as typed events in one versioned JSON envelope, which a leaf crate owns. Each event is built at its log line's emit point from the snapshot that line formats. Telemetry never changes a log line or reporter output. No text is parsed back.
- **Covered:** boot, mod-init and level-load phases, unload, geometry install, a load ahead of a seam, the wait there and its fallback, a level swap whole or stopped, SH and lightmap streaming windows, CPU and GPU timing windows, camera-route playback windows and their memory windows, bake stages and the bake summary, captured log records, and run bracketing.
- **Envelope.** Each event carries the run, a per-process sequence, monotonic time, the source process, the running level and its kind. Sequence is the order events enter the file and ring. Time may run backward across threads. A new kind or payload field is no version bump: readers skip kinds they do not know. Absent values read `null`, never zero. The CPU window omits them instead, since it reuses the capture report's shape.
- **The run brackets itself.** `run_start` comes first and names every known producer's state: enabled, disabled (with its enabling variable), pending, or unsupported (with a reason). An absent family is therefore never read as zero. Telemetry switches on no producer. GPU timing reads pending until the adapter settles it. Headless and capture runs close no timing window, so they list timing unsupported. `run_end` comes last, on every exit the process controls, so a file without it was killed.
- **Run header argv hides secrets.** The engine records its launch argv with each secret flag's value (`--password`) replaced by a fixed placeholder, in both the split and `=` forms. The flag registry marks a flag secret and finds its value token as the unknown-flag check does (§Build and run, Command-line flags; `networking.md` §Role model: never logged).
- **Running level.** A load becomes the running level at commit, named by its generation and absolute `.prl` path. Unload names the level it ends, then clears it. A level's streaming windows close before that, so their final partials name it too. Suspend closes them and clears the level without an unload. Between levels, events name none.
- **File sink: `POSTRETRO_TELEMETRY=<path>`.** JSONL, in every build (the §6.4 exception). Each process appends whole lines and flushes each one. A failed open or write warns once and disables the sink.
- **Live ring.** A run with `--observe-live` keeps a bounded ring of events and log records for the live `events` verb (`networking.md` §Not netcode); `prl-build` keeps none. Events and log records have separate count and byte caps. Pins keep the run header, each producer's latest state and the latest of each load event. Evictions are counted.
- **Log capture.** With a sink or a live channel, capture raises the max log level to info. Each process's own logger still sees only what its filter accepts. Without either, logger setup is untouched.
- **Reducer.** `tools/telemetry_reduce.py` (stdlib Python) summarizes one file: load phases, window miss buckets, timing percentiles, bake stages and seam crossings, joined per run and per load. A crossing is keyed by the generation of the load ahead of its seam. An App test writes the recorded crossings its tests read. A bake joins a load by its output `.prl`.
