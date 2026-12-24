# scripted-run — fixtures for capture runs

Eight small maps for the GPU tests of scripted headless runs that capture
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
| `scripted-run-effects` | Ten rooms: glow panels, lanterns, fog volumes, an emitter, a burst, sliding blocks | `effects`, `limiter`, `dump` |
| `scripted-run-actors` | Skinned actors, a guard with a weapon, two ghost links, and a mast 42 m from the player | `actors`, `limiter`, `isolated`, `continuous` |
| `scripted-run-body` | The shadow of the player's body and of what it holds | `actors` |
| `scripted-run-profile` | One view that shows every render setting | `profile` |
| `scripted-run-player` | A walk off a dais into a teleporter; a promoted light in the spawn view | `view`, `continuous` |
| `scripted-run-promotion` | Promoted lights that compete for shadow slots. No `player_spawn`, so no player | `promotion`, `view`, `continuous`, `dump` |
| `scripted-run-pools` | Mirror pools, a deep pool, and a room the player sees only after it turns | `isolated`, `continuous` |
| `scripted-run-approach` | A long run to two rooms that have not streamed in at the start | `residency` |

## How a test makes something happen

- **Fuses.** A one-hit NPC sits in a sealed closet. The runspec fires at it on
  tick k, and its death runs a reaction on that tick. A shot starts at the
  runspec's `aim.origin`, so walls between the player and the closet do not
  matter.
- **Aim and movement.** The runspec turns the player or walks it.
- **Variant.** A test may replace `scripts/scripted-run/variant.luau` in its
  copy of the mod: the render profile, an unarmed player, a weapon with look lag
  and kicks.

`crates/postretro/tests/capture_support/scripted_run/` copies the mod to a
temporary folder, bakes one map there, writes the runspecs and measures the
PNGs. Its `effects` and `actors` modules name the rooms and the fuses.

Map coordinates are TrenchBroom units, 1 unit = 0.0254 m. The engine's x is
map −y, its y is map z, and its z is map −x. Yaw 0 looks along map +x.

## Run

```bash
cargo test -p postretro-engine --features capture,observability --test scripted_run_residency -- --ignored
```

Each test bakes its own map; none takes more than a few seconds. Without a GPU
adapter the tests skip, or fail when `POSTRETRO_REQUIRE_GPU` is set. A capture
run on one of these maps looks like this; a frame with no `camera` is the
player's own view:

```json
{
  "map": "<mod>/maps/scripted-run-pools.prl",
  "ticks": 16,
  "commands": [
    { "tick": 0, "aim": { "origin": [0, 1, 0], "direction": [0, 0, -1] } },
    { "tick": 10, "aim": { "origin": [0, 1, 0], "direction": [0, 0, 1] } }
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
textures. Edit the script and run it; do not edit its output. The scripts are
written by hand.

```bash
python3 tools/gen_scripted_run_fixtures.py
python3 -m unittest discover -s tools/tests -p test_gen_scripted_run_fixtures.py
```
