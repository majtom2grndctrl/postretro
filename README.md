```text
      ██████╗                           ██████╗ 
     ██╔══██╗ ██████╗ ███████╗████████╗██╔══██╗███████╗████████╗██████╗  ██████╗ 
    ██║  ██║██╔═══██╗██╔════╝╚══██╔══╝██║  ██║██╔════╝╚══██╔══╝██╔══██╗██╔═══██╗
   ██████╔╝██║   ██║███████╗   ██║   ██████╔╝█████╗     ██║   ██████╔╝██║   ██║
  ██║     ██║   ██║╚════██║   ██║   ██╔══██╗██╔══╝     ██║   ██╔══██╗██║   ██║
 ██║     ╚██████╔╝███████║   ██║   ██║  ██║███████╗   ██║   ██║  ██║╚██████╔╝
╚═╝      ╚═════╝ ╚══════╝   ╚═╝   ╚═╝  ╚═╝╚══════╝   ╚═╝   ╚═╝  ╚═╝ ╚═════╝ 

                          -=[ BOOMER SHOOTER ENGINE ]=-
```

Postretro is a Quake-style FPS engine in Rust that looks and feels “like they used to make,” but embellishes the past with updated, lean technologies under the hood that enable game builders to **bring more boom to the boomer shooter.**

The visual target is something like Turbo Overkill or Moros Protocol — chunky pixels, baked lighting, specular maps, cyberpunk atmosphere. But the goal is to earn that look through low-cost rendering techniques, resulting in _a game that **feels like** you remember_ but _**looks better** than the real thing._

For example: we want to bring back monster closets, but make them more theatrical and visually polished than was feasible in the 90s, while still retaining a vintage low-poly and blocky texture art direction.

The engine is past rendering levels: you can build a game on it. Game builders download an SDK bundle, make maps in TrenchBroom, script them in TypeScript or Luau, and ship a player build, all without cloning this repository or installing Rust.

## Where Things Stand

The world pipeline runs end to end: author in TrenchBroom, compile to Postretro's own `.prl` format, and the engine draws it through portal traversal, a global BVH and indirect draw calls.

Lighting is baked physically and drawn in a retro style. Lightmaps carry static direct light with soft shadows from area lights, SH irradiance volumes carry colored multi-bounce indirect light, dynamic and animated lights layer on top, and moving platforms carry baked light of their own. Water and glossy floors and walls reflect the room. Lighting and reflections stream by room, so a level is not limited to what fits in memory at once.

Volumetric fog volumes are authored in TrenchBroom, with directional scattering and scripted flicker and color changes.

Enemies are skinned 3D models that patrol, chase, strafe, telegraph their attacks and die, driven by statechart behavior over a baked navmesh.

Combat has hitscan and projectile weapons, with alternate fire and switchable attack modes.

Player movement is a declarative state machine: walk, jump, crouch, slide and vault, tuned per character in data rather than scripted per tick.

Co-op is built in: host and join from the menu, with client prediction, and character and run saves.

Script a game in TypeScript or in Luau: both reach the same scripting surface. Pick one per game, because mixing them is not fully supported. The debug engine hot-reloads scripts and entity definitions while you play.

Accessibility starts at first boot: reduce motion follows the operating system's setting, a flash limiter tames strobing effects, and every input can be remapped, with mono audio and adjustable screen shake and hold timing besides.

There is tooling for automation too: a `postretro map` command line that reads and edits maps in place, headless runs and frame captures for scripts and coding agents, and camera routes that measure a level's performance and memory.

What's next lives in `context/plans/roadmap.md`, and each SDK release's changes in [`docs/changelog.md`](docs/changelog.md).

## Context Architecture (Like Project Docs for Agents)

**The real reason I’ve open sourced this project**

Most projects end up with documentation that quietly lies — a design doc describing a function renamed two months ago, an architecture guide pointing at a module that got split in half. The more specific a document is about code, the faster it rots. That's not a discipline problem you can fix by trying harder; it's structural. The code is where truth lives, and copies of the truth go stale.

So Postretro splits its docs into two layers with very different expectations:

- **Durable knowledge** (`context/lib/`) — the things that stay true even when code shifts underneath them: design principles, subsystem boundaries, data contracts, frame ordering, the reasoning behind the architecture. A renderer rewrite shouldn't invalidate "all wgpu calls live in the renderer module." These docs rarely need maintenance, which is exactly why they're worth maintaining.
- **Ephemeral artifacts** (`context/plans/`) — the working notes of active development: briefs, research, function names, algorithm choices. Essential while a feature is being built, disposable once it ships. Briefs move `drafts/` → `ready/` → `in-progress/` → `done/`.

The litmus test: *if we rewrote this module differently, would the sentence still be true?* Yes → durable. No → it's a plan, or better, a code comment next to the thing it describes.

This matters more for an AI-assisted project than a traditional one. Every agent session starts cold and loads context from scratch. Feed it stale detail and it gives confident answers about a codebase that no longer exists. Feed it a compact, durable picture of how the system is *meant* to fit together, and it can read the live code for the specifics. Agents start from `context/lib/index.md`, which routes them to the minimum docs they need.

### Context Folder Structure

```
context/
  lib/                  # Durable architectural knowledge (the "context library")
    index.md            # "Agent router" — directs agents to files relevant to their current task
    [topic].md          # Durable architectural knowledge about a specific topic

  plans/                # Work tracking (ephemeral by design)
    roadmap.md          # Open work, by epic
    drafts/             # Briefs being written, not yet reviewed
    ready/              # Reviewed briefs, queued for implementation
    in-progress/        # Actively being worked on
    done/               # Completed briefs, kept for reference
```

### Decision Lifecycle

```
               idea
                │
                ▼
              brief
      (implementation details)
            (ephemeral)
                │
                │─────────────────┐
                │                 │
                ▼                 │
           context/lib/           │
      (conceptual summaries)      │
            (durable)             │
                                  ▼
                            code + comments
                              (durable)
```

#### 1. Plan

A new feature starts as a planning conversation, then a brief in `context/plans/drafts/`. A brief records the problem, the decisions, the acceptance criteria and a suggested path; the executor owns the task breakdown.

#### 2. Finalize (drafts/ → ready/)

A brief is reviewed before any code exists: an adversarial review of its direction, then a detail review run as a loop until it comes back clean. Durable architectural decisions get written into `context/lib/` — new subsystem boundaries, contracts, pipeline topology, design principles — before the brief moves to `ready/`, so accurate context is in place before any code is written. Once the owner signs off, the brief moves to `ready/`, the backlog of work queued for execution.

#### 3. Execute (ready/ → in-progress/)

One executor builds the brief end to end, referencing `context/lib/` for architectural guidance. Code comments capturing implementation-level "why" decisions are written during development, not as a separate step.

#### 4. Review and Verify

Implementation is checked against acceptance criteria, architectural constraints, and coding conventions. A quality gate runs fmt, clippy, and tests.

#### 5. Distill (in-progress/ → done/)

Revise `context/lib/` to address any context drift that emerged during execution — assumptions that proved wrong, boundaries that shifted, contracts that evolved. Once the context library is up to date, move the completed brief to `done/`, where it stays for reference.

**The guiding principle:** context files describe what survives refactoring. If a sentence would break when a module is reorganized or a function is renamed, it belongs in a task description or code comment — not in `context/lib/`.

### Skills (.claude/skills/)

The lifecycle is supported by Claude Code skills, grouped by the stage they serve:

**Plan** — decide what to build and in what form.

| Skill | Role |
|-------|------|
| `draft-session` | Runs the conversation that precedes an artifact; routes to a direct build, brief, or no work |
| `draft-brief` | Drafts a problem brief — the lightweight plan form for a repo-aware executor |

**Review a brief** — before any code exists.

| Skill | Role |
|-------|------|
| `validate-plan` | Adversarial direction review: is this a reasonable solution to the problem? |
| `review-brief` | Three-lens detail review of a brief, run as a review-and-fix loop until clean |

**Execute** — turn an artifact into code.

| Skill | Role |
|-------|------|
| `build-brief` | Executes a promoted problem brief end to end |
| `build-session` | Talks a feature through, then orchestrates the build in the same session |
| `implement-task` | Implements a single task from a plan or an ad-hoc description |

**Review and verify** — after the code exists.

| Skill | Role |
|-------|------|
| `code-review` | Reviews implementations against their brief, the architecture, and conventions |
| `review-panel` | Spawns reviewer agents sized to the diff, each with a different lens |
| `fix-review-findings` | Acts on panel findings — concurrent agents for local fixes, one agent for knock-on effects |
| `preflight` | Pre-commit gate: fmt, clippy, tests, release compile check, crate-graph snapshot |

**Meta.**

| Skill | Role |
|-------|------|
| `create-skill` | Builds new skills for the project |


## Tech Stack

- **Language:** Rust (edition 2024, MSRV 1.101)
- **Renderer:** wgpu
- **Windowing:** winit
- **Math:** glam
- **Collision:** parry3d
- **Audio:** kira
- **Gamepad input:** gilrs
- **Scripting:** TypeScript and JavaScript on QuickJS (rquickjs), and Luau (mlua)
- **Networking:** renet
- **Level editor:** TrenchBroom
- **Level compiler:** custom (`prl-build`, in the `postretro-level-compiler` crate)

## Getting Started

To make a game, you don't need this repository. Download the SDK bundle for your platform from [GitHub Releases](https://github.com/majtom2grndctrl/postretro/releases) and start with [`docs/modding.md`](docs/modding.md). The bundle holds the engine, the level and script compilers, the `postretro` command line, the TrenchBroom setup, script types and these docs. [`docs/external-projects.md`](docs/external-projects.md) sets up a game in its own repository, and [`docs/distribution.md`](docs/distribution.md) packages it for players.

## Building from Source

This is a Cargo workspace. The engine is `postretro-engine`, the `postretro` command line is `postretro-cli`, the level compiler is `prl-build` and the script compiler is `scripts-build`.

```bash
cargo run -p xtask -- run content/dev/maps/campaign-test.prl                          # build the script compiler and run a map
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/campaign-test.prl  # with the in-game inspector
cargo run -p xtask -- run --release -- content/dev/maps/campaign-test.prl             # optimized
RUST_LOG=info cargo run -p xtask -- run content/dev/maps/campaign-test.prl            # with logging
cargo run -p postretro-cli -- --help                                                  # the postretro command line
cargo run -p postretro-cli -- run --install-root . content/dev/maps/campaign-test.prl  # run through it, as a bundle does
cargo run -p xtask -- sdk-check                                                       # build an SDK bundle and test it outside the repository
```

`cargo run -p xtask -- help` lists the other development tasks.

## Compiling Levels

Levels are authored in TrenchBroom and compiled into Postretro's binary `.prl` format by `prl-build`:

```bash
cargo run -p postretro-level-compiler -- input.map -o output.prl
cargo run -p postretro-level-compiler -- input.map --release   # the exact, uncached build a shipped map comes from
```

A plain build is fast: it reuses cached bake stages from earlier builds. Ship only `--release` builds. A few flags worth knowing:

| Flag | Default | Description |
|------|---------|-------------|
| `-o <PATH>` | input path with `.prl` extension | Output `.prl` path. |
| `--release` | off | Bake every stage exactly, with no cache. |
| `--lightmap-density <METERS>` | `0.025` | Lightmap texel size, in meters. A map's `_lightmap_density` key sets it per map; the flag overrides that. |
| `--sh-probe-spacing <METERS>` | `1.0` | SH irradiance probe spacing, in meters. |
| `--format <FORMAT>` | `idtech2` | Map dialect: `idtech2`, `idtech3` or `idtech4`. |
| `-v`, `--verbose` | off | Detailed per-stage logging. |

`prl-build --help` lists the rest. `--lightmap-density` is the knob to play with if you're chasing the look. Crank the number up for chunkier, more pixelated lighting that leans hard into the retro aesthetic, or dial it down for finer, smoother shading on closer surfaces.

## Architecture

A handful of principles govern the engine. `context/lib/index.md` §2 holds the full list.

| Principle | Rule |
|-----------|------|
| Renderer owns GPU | All wgpu calls live in the renderer module. Other subsystems never touch wgpu types. |
| Baked over computed | Spatial data and indirect lighting are baked offline. Direct light is baked or evaluated at runtime, by the author's choice, and a light is never counted twice on one surface. |
| Physical bake, stylized runtime | The bake may be physical: area lights, soft shadows, colored multi-bounce. Runtime shading stays a closed retro material vocabulary, never PBR. |
| Defaults for novices, controls for experts | Every author-facing control ships a default that looks right untouched. |
| Subsystem boundaries | Renderer, audio, input and game logic are distinct modules with explicit contracts. |
| Frame ordering | Input → Game logic → Audio → Render → Present. |
| No `unsafe` | The crate stack provides safe APIs. If `unsafe` appears necessary, stop and consult the project owner. |

## Non-Goals

- General-purpose game engine
- General-purpose or extensible ECS framework (internal storage is data-oriented; the component vocabulary is the engine's)
- Deferred rendering
- Runtime level compilation
- General-purpose multiplayer: lockstep or rollback, competitive PvP, matchmaking, anti-cheat. Authoritative client-server co-op is in scope.

## License

Postretro is licensed under the [PolyForm Noncommercial License 1.0.0](./LICENSE)
— **free for any noncommercial use** (personal, hobby, research, education, and
qualifying nonprofit/government use).

**Commercial use requires a separate commercial license** — see
[LICENSE-COMMERCIAL.md](./LICENSE-COMMERCIAL.md).

Third-party dependencies remain under their own open-source licenses; see
[THIRD_PARTY_NOTICES.md](./THIRD_PARTY_NOTICES.md).
