# see-through-floors: one feature a floor

Ten rooms stacked about 38 m apart, for finding out what a frame's time goes
on. Lifts join them. No floor can see another, and no room's light reaches one.
`see-through-playtest` holds the same features in one walk.

## Build and run

From the workspace root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/see-through-floors.map -o content/dev/maps/see-through-floors.prl --fail-on-leak
cargo run -p postretro-cli -- run --install-root . content/dev/maps/see-through-floors.prl
```

The `.prl` is a local build artifact; do not commit it. The map is written by
`tools/gen_see_through_maps.py`: change it there, never by hand, and run
`python3 -m unittest discover -s tools/tests -p test_gen_see_through_maps.py`.

## Floors

Bottom to top. The first four share one shape and one small sliding block.

| Floor | Room | Compare it with |
|---|---|---|
| 1 control | Flat opaque walls. Its static lights are baked and no more | |
| 2 static | The same lights, bright enough that the block earns them live shadows | 1, for live shadows and brightness |
| 3 dynamic | Floor 2 with six dynamic lights | 2, for dynamic lights |
| 4 relief | Floor 2 with height maps on both long walls: corrugated metal north, carved concrete south | 2, for relief; itself with Surface Depth off |
| 5 grates | The playtest's room 2 | |
| 6 cracked | The playtest's room 3 without its sliding lamp | |
| 7 tints | The playtest's room 5 | |
| 8 long | 150 m, with height maps on both long walls and the east end | Itself on Low and High: carved concrete draws to about 42 m on Low and 140 m on High |
| 9 pool | The playtest's room 6 | |
| 10 fights | The playtest's room 8, with three rifle troopers | |

The compiler gives live shadows only to static lights at least half as bright as
the map's brightest. Floor 2's are the brightest. A brighter light anywhere on
the map can take live shadows from other floors.

## The lifts

They run on their own and wait 4 seconds at each end. Nothing guards an open
doorway while the lift is away, and the drop is a full floor. Troopers can ride
the lift too.
