# Enemy death lifecycle fixture

Build and run the dev map from the checkout root.

```sh
cargo build -p postretro-engine -p postretro-cli -p postretro-level-compiler -p postretro-script-compiler --features postretro-engine/dev-tools
target/debug/prl-build content/dev/maps/e10-enemy-death-horde.map -o content/dev/maps/e10-enemy-death-horde.prl
target/debug/postretro run --install-root . maps/e10-enemy-death-horde.prl
```

- The green switch releases two squads of six through the west and east rooms. The red switch releases the same wave for one second and then deals enough damage to leave twelve bodies. The map keeps eight counted corpses, preferring to remove those beyond the baffles when the first player stays in the west.
- The two stationary brutes on the west firing line are the story gate. Settle the nearer one first, then the farther one with `keep_corpse 1`. Their deaths release a second pair near the north lights. That pair also includes one exempt enemy. Fill the budget with another wave and check that both exemptions persist. Use torso pistol shots to leave wave corpses and a rocket into nearby geometry to gib them by splash. Fire through a corpse at a living enemy to check that shots pass.
- The single brute northwest of the story firing line is the combat zombie. Down it, watch the XP increase by 5, and let it stand after three seconds. Down it again and finish it during that interval for 15 more XP. In two-player co-op, have the second player fire the finishing hit.
- The `waves.kills` shared store counts each entry into `dead` in the wave squads. The placed story pair uses a `progress` gate. The TypeScript and Luau level scripts exercise the same impact override and entry subscription.

## Repeatable horde performance run

Build the authoring engine and companion tools with `--profile profiling` and `postretro-engine/dev-tools`. Use one build for every variant. Add `postretro-engine/observe-live` if you want to sample the live body roster in a separate verification run.

1. Create benchmark copies of the map in this directory so the relative script path still resolves. Add `e10-benchmark-auto` to either wave spawner's `_tags`, keeping `e10-wave-spawner`. Set only the worldspawn `corpse_budget` differently between copies. Bake a budget-zero control and the candidate budgets on the same engine revision, using the same bake settings.
2. The tagged spawner enables a fixed schedule for both squads. It releases twelve enemies every two seconds for 32 waves, with a one-second live interval. Fresh waves settle to corpses with exact damage. Earlier corpses survive that scripted damage to exercise the budget. Each variant runs the same schedule without keyboard input.
3. Record one camera route of at least 66 seconds on the budget-zero copy, with the west squad and its corpses in view during the measurement interval. Play that same route on each copy with `POSTRETRO_CPU_TIMING=1`, `--camera-route-hold 0`, and `--camera-route-pacing wall-clock`. Give each run its own `--camera-route-report` and `POSTRETRO_TELEMETRY` paths. Keep the window visible and the display awake. Leave the pawn at its starting position so its perception remains comparable across runs.
4. Read unmarked intervals from elapsed seconds 30 through 60 in the playback report. For AI time use full `cpu_timing_window` events enclosed by elapsed seconds 28 through 64 so slow runs can include a complete 120-frame window. Align telemetry time with playback using each `playback_window` event's `last_frame` and the corresponding row's `route_time_s`. Multiply each `sim_ai` average by its recorded frame count to recover AI milliseconds. Divide the sum by the total fixed ticks from the `ticks` rows over those windows. In a separate run with `--observe-live <PORT>`, sample `component: "health"` and `tag: "e10-wave"`. The health `death_handled` flag identifies settled wave deaths. Scripted damage after the last tick of a frame can leave fresh zero-health bodies until the next sweep. The automated horde test checks the corresponding 384 entries in `waves.kills` and the peak settled corpse count.
5. Pin the machine and GPU, engine revision, compiler flags, worker count, camera route, extents, present mode and cache mode. Run the control and each candidate with the same warmup. Set the selected case's timing ceiling to the measured cost plus 25 percent. Remove the temporary map copies and their compiled payloads when the run is finished.

To check whether performance drifted across a long series, repeat the budget-zero wave control with the same executable and route. A separate quiet control leaves out `e10-benchmark-auto`, keeps `corpse_budget` at zero and runs the same route with just the three placed enemies.
