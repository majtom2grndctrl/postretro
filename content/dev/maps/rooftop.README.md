# rooftop.map

A roof under the dev mod's `rooftop` sky, with a switch for each thing the sky does. It is the level
for the sky brief's manual rows (`context/plans/in-progress/living-sky/index.md`, Acceptance).

`tools/gen_rooftop_map.py` writes the map; edit that, not the map. The level script is
`scripts/rooftop.ts`, the sky `skies/rooftop.ts`.

```bash
cargo build -p postretro-level-compiler --bin prl-build
cargo run -p postretro-level-compiler -- content/dev/maps/rooftop.map -o content/dev/maps/rooftop.prl
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/rooftop.prl
```

## The roof

You start at the west end facing east. The tower stands a little right of ahead and the moon to the
left. The console is just ahead: walk up to a switch and press use. Left to right:

| Switch | Does |
|---|---|
| 1 | Blackout: `power` to 0 over 6 s. |
| 2 | Power back: `power` to 1 over 6 s. |
| 3 | The tower falls: `tower`, `dust` and `clouds`, as the brief's reaction moves them. |
| 4 | The tower back, clouds closed, no dust. |
| 5 | One lightning strike: `strike` plays for 400 ms. |
| 6 | A storm builds: the near clouds speed up over 8 s, with three strikes. |
| 7 | The storm passes: `storm` to 0 over 10 s. |

The switches that bring things back wear the lit status panel; the others a junction panel.

- **Open water:** ahead and to the right of the console.
- **Low roof, high roof:** to the left, against the north parapet, both open to the south. The low
  one (neon along its edge) is the farther east. Each covers still water and wet floor.

## Manual rows

The owner judges these. `mockup.html` beside the sky brief is the look to match.

| Row | Where to stand | Press | What should be seen |
|---|---|---|---|
| Defaults | At the start, looking east, then turning a full circle. | Nothing. | Clouds drift, light on them steps, cloud banks pass between towers, windows come and go. |
| Collapse | At the console, facing east. | 3, later 4. | The tower crumbles from the top, dust rises and settles, clouds open outward from it, stars show. |
| Blackout | At the console, facing east. Flash limiter at its default. | 1, later 2. | Dark spreads out from the power plant, each window flickers as it dies, the glow under the clouds dies with it. The roof's own light does not change. |
| Lightning | At the console, facing east and looking up. | 5, several times. | Lightning runs along the clouds and lights the ones round it. The sky does not white out. |
| Storm | At the console. | 6, later 7. | The near clouds speed up and strikes follow, then they slow again. |
| Planar mirror | On the roof south of the open water, looking north and down across it, walking side to side. | Nothing. | The water shows the sky in the right place as you move. |
| Other water and wet floor | Under the low roof, then under the high roof, looking into the water and at the floor, facing into the bay and out. | Nothing, then 5. | Note how far off the reflected sky looks under each roof. |
| Horizon | Anywhere the parapet leaves the horizon in view. Walk, strafe and turn slowly. | Nothing. | No shimmer or crawl at the horizon. |
| Two machines | Host and one client on this map. A second client joins after. | 1 on either. | The other peer sees the blackout; the late joiner sees it finished. |
| Live preview | At the console. | Save a change to `skies/tokens.ts`, then to a PNG under `textures/skies/`, then a broken `skies/tokens.ts`. | The sky changes within a moment with controls where they stood. The broken save warns in the log, naming the file, and changes nothing. |

### Live preview, step by step

No test reaches this through the window, so it is checked by hand. Run the build above, leave it
open, stand at the console facing east and keep the engine's log in view. Put each file back after.

1. Press 1 and let the blackout finish.
2. In `content/dev/skies/tokens.ts` set `zenith` to `[0.01, 0.2, 0.03]` and save. The log says
   `[SkyPreview] the running sky is updated`, the top of the sky turns green, the windows stay dark.
3. Paint a bright block into `content/dev/textures/skies/far_bank.png` and save. It appears in the
   cloud bank between the towers, windows still dark.
4. Delete a bracket in `tokens.ts` and save. The log warns, naming the file; the sky does not change.
5. Put the bracket back and save. The log says the sky is updated again.
6. Press 2. The power comes back on the sky as last saved.

The measuring rows are not this level's: GPU time is `sky-perf.README.md`'s.
