# Working in a PostRetro project

PostRetro is a retro-style FPS engine. This project is a game built on it: content and scripts here, engine and tools in a separate SDK install.

## Find the docs first

The docs are Markdown files in the SDK install's `docs/` folder, beside the `bin/` that holds the `postretro` you run: if `command -v postretro` (Windows: `where postretro`) prints `<sdk>/bin/postretro`, read `<sdk>/docs/`. If `postretro` is not on `PATH`, ask the user where the SDK is. In the SDK bundle itself, `docs/` is next to this file. Read the doc for the task before guessing:

- `modding.md`: what a mod is and how its pieces fit. Start here.
- `scripting-reference.md`: the TypeScript API in `start-script.ts` and `scripts/`.
- `level_design.md`: `.map` authoring, entities, lights, compiler flags.
- `items-and-shops.md`: recipes for pickups, shops, paid doors and upgrades, and what a level keeps when a player quits. Read its last section before placing keys or rewards.
- `map-agent-guide.md`: reading and editing a `.map` with `postretro map` (also printed by `postretro map --agent-guide`).
- `agent-runs.md`: headless runs, their pictures, videos and contact sheets, frame capture and the live channel. Use these to check your work.
- `external-projects.md`: project layout, the authoring loop, `--baked-root`.
- `changelog.md`: what changed per SDK version, and upgrade steps.

## Layout

- `postretro.toml`: the project marker; `mod` names the folder under `content/`.
- `content/<mod>/`: the game. `start-script.ts` is the entry script; `maps/` holds `.map` sources and compiled `.prl` levels; `prefabs/` holds groups to use in many maps, each a `.prefab.map` file.
- `baked/`, `.build-caches/`, `dist/`: generated. Never edit them.
- `.postretro/types/`: generated script types the mod's `tsconfig.json` reads.

## Commands

Run every command from the project root (the folder holding `postretro.toml`). The binaries live in the SDK's `bin/`; call them by path if they are not on `PATH`. Paths, level paths included, are relative to the project root. The examples use the mod `base`; use the one `postretro.toml` names.

```bash
postretro run                                    # boot the mod
postretro run content/base/maps/arena.prl        # open one level
postretro run --headless runs/spawn.json > out.json   # scripted run, JSON to stdout, optional PNGs, video or contact sheet (agent-runs.md)
postretro run --capture scenes/hall.json         # render the level as authored to a PNG (agent-runs.md)
prl-build content/base/maps/arena.map --baked-root baked --core-root <SDK>/core \
  --cache-dir .build-caches/prl-cache -o content/base/maps/arena.prl   # compile one level
postretro map find content/base/maps/arena.map class:light   # read or edit a .map in place
postretro map check content/base/maps/arena.map   # what is wrong with a map; run it last
postretro types                                  # refresh .postretro/types/
postretro dist                                   # bake every catalogued level and build a player payload
```

`postretro --help`, `postretro map --help` and `postretro-engine --help` list everything else. Pass `--baked-root baked` to every `prl-build`: a wrong value reports no error, and every world texture renders as a placeholder. `--core-root` names the SDK's `core/` folder, whose own sprites bake beside the mod's. Scripts need no build step; the authoring engine compiles `.ts` on launch and hot-reloads edits.

To put a prefab in a map, use `postretro map place`; never rename the group it makes. After a prefab changes, run `postretro map update-prefabs <name> maps/`, then `check` ("Prefabs" in `map-agent-guide.md`).

Before you hand a map back, run `postretro map check` on it: mend each error, and say which warnings you left and why.
