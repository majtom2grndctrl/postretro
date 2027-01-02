# Postretro

Retro-style FPS engine (Doom/Quake boomer shooter, cyberpunk aesthetic, modder-friendly). Rust + wgpu core.

## Start here — required

Read `context/lib/index.md` before doing anything else. It routes to the right context docs for your task. Do not skip this for planning, Q&A, or implementation — the index is short and the routing matters.

## Key constraints

- **No `unsafe` without approval.** See `context/lib/development_guide.md` §3.5.
- **Renderer owns GPU.** All wgpu calls live in the renderer module.
- **Frame order:** Input → Game logic → Audio → Render → Present.
- **Owner rules live in git.** A rule for later sessions goes in `context/lib/` (engine, product) or the `draft-session` / `draft-brief` skills (planning), not only local memory. Write it per `context/lib/context_style_guide.md`; say where it landed.

## Content tooling

Authoring runs, asset bakes, the weapon-mount solver, in-place `.map` editing, and distribution assembly live in the `postretro` CLI, which compiles nothing and ships inside SDK bundles. A command that works on a project finds it by walking up for `postretro.toml`; one that works on a single file, `map` among them, needs none. It finds its helper binaries by looking beside its own executable — so build what it needs first. Its engine-owned trees (`core/`, `sdk/`, `docs/`, `tools/`) resolve under the **install root**, which a checkout build in `target/` cannot derive, so pass `--install-root .` from the workspace root for `run` and `sdk-dist`. A player payload's `dist` is the game developer's command, run from a bundle; `cargo run -p xtask -- sdk-check` builds the bundle and runs that `dist` on an external project outside the repository.

```bash
cargo run -p postretro-cli -- --help                     # full usage
cargo run -p postretro-cli -- run --install-root . content/dev/maps/campaign-test.prl
cargo run -p postretro-cli -- bake-model-textures <scene.gltf>
cargo run -p postretro-cli -- solve-weapon-mount <skeleton.gltf> --weapon <weapon.gltf> --check
cargo run -p postretro-cli -- mint-identity dev
cargo run -p postretro-cli -- map merge-brushes <file.map> --check
```

Human-facing docs live in `docs/` and are copied verbatim into every SDK bundle. Every command there must be runnable by someone holding only a bundle — `cargo run -p xtask -- …` belongs in `context/`, never in `docs/`. The bundle ships no game content, so no command in `docs/` names a `content/dev` path (`context/lib/build_pipeline.md` §SDK bundle).
