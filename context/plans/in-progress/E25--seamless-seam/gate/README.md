# Frame gate of the seam pairs, on another machine

Plays scripted walks through three pairs of maps, ten times over, and records every frame. `stall-judge.py` judges the records by AC 12's frame budget (`../index.md`). The figures of the Radeon Pro 5300M are in `../plan.md`, *Second gate*. What this must answer: do the horde and airlock pairs pass on a GTX 1660 Super too? The oversized pair only reports.

`airlock.json` fits the two maps in `maps/`: the airlock pair as it was at `3fe374920`, with today's level scripts, one in TypeScript and one in Luau. The dev maps of the same names have a fight and a button before the airlock, which a walk file cannot play. Copy `maps/` over them in `content/dev/maps/` before the bake, and do not commit that. A game is scripted in one language, so also bake the pair twice more: with both `data_script` keys ending in `.ts`, and with both in `.luau`. A seam finds its map in `content/dev/maps/`, so keep the three pairs aside and copy the one a run needs there.

Two rules (`context/lib/development_guide.md` §6.3): write what you expect before you run, and nothing else runs on the machine meanwhile, builds and other games included. The display must be awake and unlocked, and the engine's window in front. On Windows a program started in the background gets no window in front, so click the game's window as each run starts. After a build or a bake, let the disk go quiet first: the log is written to it by the frame thread.

## Build

1. A clean checkout of the branch. `git apply context/plans/in-progress/E25--seamless-seam/gate/gate-window.patch` lets the window open at 1920x1080 pixels whatever the display's scale. Do not commit it.
2. `cargo build --release -p postretro-engine --features dev-tools`, and the map compiler: `cargo build --release -p postretro-level-compiler --bin prl-build`.
3. Bake `airlock-seam-a`, `airlock-seam-b`, `horde-seam-a`, `horde-seam-b`, `oversized-seam-a` and `oversized-seam-b`, one at a time: `target/release/prl-build content/dev/maps/<name>.map --no-tui -o content/dev/maps/<name>.prl`. Bake model textures if a run logs a placeholder (`using p` in the log).
4. A fresh checkout has no `content/dev/start-script.js`, and the engine exits without it: `cargo build --release -p postretro-script-compiler`, then `target/release/scripts-build --in content/dev/start-script.ts --out content/dev/start-script.js`.
5. A new `--app-name` profile stops at the first-launch accessibility panel. Close it once by hand, or set `accessibility_panel_shown = true` in that profile's settings.

## Run

Each walk, with `POSTRETRO_GPU_TIMING=1`, `GATE_PHYSICAL=1080` and `RUST_LOG=error` set, as a player has it, the log sent to a file (the pilot alone takes `info`, for the lines it checks):

```
target/release/postretro-engine <map> <start> --play-input <walk> --play-input-report <new file>.jsonl --app-name postretro-gate1080
```

| Walk | Map in `content/dev/maps/` | `<start>` | Takes at most |
|---|---|---|---|
| `airlock.json` | `airlock-seam-a.prl` | none | 8 min |
| `horde.json` | `horde-seam-a.prl` | `--start-pose=-9.5,1.0,14,0,0` | 4 min |
| `horde-steady.json` | `horde-seam-a.prl` | `--start-pose=9.55,1.0,66.17,0,0` | 12 min |
| `oversized.json` | `oversized-seam-a.prl` | `--start-pose=-9.75,1.0,51.8,0,0` | 8 min |

Pilot `horde` first. A good run logs 20 `[Swap]` lines, none with `crosses behind a loading`, no placeholder, `render extents: surface=1920x1080`, and ends with a `[Play] … frames in` line that has no frames without a GPU time. Fix what is off before the rest. Then `airlock` on each of its three pairs, `horde-steady` twice, `oversized`. The engine quits by itself.

## Judge

```
python stall-judge.py horde-steady-1.jsonl horde-steady-2.jsonl horde-1.jsonl
python stall-judge.py airlock-1.jsonl
python stall-judge.py airlock-ts-1.jsonl
python stall-judge.py airlock-luau-1.jsonl
python stall-judge.py oversized-1.jsonl
```

Report its whole output, the CPU's power plan, the display's refresh rate, and anything a run logged as a warning or error that the Mac's list in `../plan.md` does not name. Keep the records.
