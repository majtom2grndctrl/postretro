# scripted-run — fixtures for capture runs

Twelve small maps for the GPU tests of scripted headless runs that capture
frames (`crates/postretro/tests/scripted_run_*.rs`). In each, a chosen thing
happens on a chosen tick, in a place a test camera can see.

They play only inside their own mod. `crates/postretro/tests/fixtures/scripted-run-mod`
holds its start script; its scripts, models and textures are in the
`scripted-run` folders under `content/dev`, and its two sprites in
`content/dev/textures/scripted_run_green` and `scripted_run_blue`. The sprites
carry the colours because an authored sprite tint is not drawn. The dev mod
registers none of their archetypes, so do not run them as dev maps.

`scripted-capture.map` is separate: one room for `scripted_capture.rs`, which
runs in the dev mod from `crates/postretro/tests/fixtures/scripted-capture.runspec.json`.

## Maps

Each map's header comment gives its layout. The last column names the
`scripted_run_<name>.rs` files that use it.

| Map | Holds | Tests |
|---|---|---|
| `scripted-run-effects` | Ten rooms: glow panels, lanterns, fog volumes, an emitter, a burst, sliding blocks | `effects`, `limiter`, `dump`, `video_slow`, `video_cuts` |
| `scripted-run-actors` | Skinned actors, a guard with a weapon, two ghost links, and a mast 42 m from the player | `actors`, `limiter`, `isolated`, `continuous` |
| `scripted-run-body` | The shadow of the player's body and of what it holds | `actors` |
| `scripted-run-profile` | One view that shows every render setting | `profile` |
| `scripted-run-player` | A walk off a dais into a teleporter; a promoted light in the spawn view | `view`, `continuous`, `video_frames`, `video_poses`, `video_cuts` |
| `scripted-run-promotion` | Promoted lights that compete for shadow slots. No `player_spawn`, so no player | `promotion`, `view`, `continuous`, `dump`, `video_camera` |
| `scripted-run-pools` | Mirror pools, a deep pool, and a room the player sees only after it turns | `isolated`, `continuous`, `video`, `video_frames`, `video_light` |
| `scripted-run-approach` | A long run to two rooms that have not streamed in at the start; a glow panel in one, a glossy panel in the other | `residency`, `limiter`, `video_camera` |
| `scripted-run-range` | A range with a player who holds a rocket launcher | `video`, `video_frames`, `video_camera`, `video_outputs`, `video_docs` |
| `scripted-run-slow` | Things in even motion, for slow motion: rockets from two traps with a ghost link along their way, a mover, a walking enemy, a rising particle, and a player who can crouch | `video_rocket`, `video_poses` |
| `scripted-run-history` | One still view of all that owes its picture to earlier frames or to a clock: two mirrors, a mover, a burst, a glow, a fog volume, a flash that widens, and enemies near and past 40 m. No `player_spawn`, so no player | `video_history` |
| `scripted-run-crowd` | One burst of more colliding particles than a tick may trace, and a room beyond the wall that only those which lost their collision reach | `crowd` |
| `scripted-run-crowd-alone` | The same with no `player_spawn` | `crowd` |
| `scripted-run-trigger` | A rocket whose hit starts a light and a fog volume and plays a light animation that ends between two ticks; an enemy that lives on | `video_light`, `video_frames` |

## How a test makes something happen

- **Fuses.** A one-hit NPC stands where the player sees it and no camera does.
  The player turns to it and shoots it, and its death runs a reaction on the
  tick the shot lands: tick k for a bullet fired on it, later for a rocket. No
  fuse hides another from the player.
- **Aim and movement.** The runspec turns the player or walks it.
- **Variant.** A test may replace `scripts/scripted-run/variant.luau` in its
  copy of the mod: the render profile, an unarmed player, a weapon with look lag
  and kicks, or one with a reload clip, held in arms.

`crates/postretro/tests/capture_support/scripted_run/` copies the mod to a
temporary folder, bakes one map there, writes the runspecs and measures the
PNGs. Its `effects`, `actors` and `approach` modules name the rooms and the
fuses, each with the eye the player shoots it from, so a test aims at a fuse by
name; its `slow` module holds the cameras and the flight of `scripted-run-slow`,
and its `trigger` module the fuse and the camera of `scripted-run-trigger`.

Map coordinates are TrenchBroom units, 1 unit = 0.0254 m. The engine's x is
map −y, its y is map z, and its z is map −x. Yaw 0 looks along map +x.

## Run

Every capture test, `scripted_capture.rs` included, failing where there is no
GPU adapter. `scripted_run_video.rs` also needs `ffmpeg` and `ffprobe` on `PATH`:

```bash
POSTRETRO_REQUIRE_GPU=1 cargo test -p postretro-engine --features capture,observability --test 'scripted_*' -- --ignored
```

In PowerShell, where the quotes round the features matter too:

```powershell
$env:POSTRETRO_REQUIRE_GPU = '1'
cargo test -p postretro-engine --features 'capture,observability' --test 'scripted_*' -- --ignored
Remove-Item Env:POSTRETRO_REQUIRE_GPU
```

Without that variable the tests skip on a machine with no adapter, and a skipped
test passes. For one file, name it: `--test scripted_run_residency`. Each test
bakes its own map; on a software adapter one takes from ten seconds to over a
minute.

One rule needs a build without `capture`: that build refuses a runspec with a
`capture` section. It needs no GPU:

```bash
cargo test -p postretro-engine --features observability --test headless_byte_identity
```

A capture run on one of these maps looks like this; a frame with no `camera` is
the player's own view:

```json
{
  "map": "<mod>/maps/scripted-run-pools.prl",
  "ticks": 16,
  "commands": [
    { "tick": 0, "aim": { "yaw_deg": 0, "pitch_deg": 0 } },
    { "tick": 10, "aim": { "yaw_deg": 180, "pitch_deg": 0 } }
  ],
  "capture": {
    "mode": "continuous",
    "frames": [
      { "tick": 11, "output": "target/begun.png", "resolution": [320, 240] },
      { "tick": 16, "output": "target/partial.png", "resolution": [320, 240] }
    ]
  }
}
```

## Change

`tools/gen_scripted_run_fixtures.py` writes the maps, the models and the
textures, from the `scripted_run_*.py` modules beside it. Edit those and run the
script; do not edit its output. The Luau scripts are written by hand.

```bash
python3 tools/gen_scripted_run_fixtures.py
python3 -m unittest discover -s tools/tests -p test_gen_scripted_run_fixtures.py
```
