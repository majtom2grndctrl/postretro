# see-through-playtest: a walk through fences, grates and glass

Eight rooms in a line, west to east. Start at the west end and keep walking;
nothing on the way needs a key, a jump or a weapon until the last two rooms.
The starting loadout has every weapon the walk asks for.

## Build and run

From the workspace root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/see-through-playtest.map -o content/dev/maps/see-through-playtest.prl --fail-on-leak
cargo run -p postretro-cli -- run --install-root . content/dev/maps/see-through-playtest.prl
```

The `.prl` is a local build artifact; do not commit it. The map is written by
`tools/gen_see_through_maps.py`: change it there, never by hand, and run
`python3 -m unittest discover -s tools/tests -p test_gen_see_through_maps.py`.

## Stations

Positions are map units.

| # | Room (x) | What is there | What to look for |
|---|---|---|---|
| 1 | 0 to 832 | A grate catwalk 224 units over a lit room: flat grate to x 416, height-mapped after it. Stairs at the south wall lead back up from below | You stand on it. The red and blue blocks below show through the holes. The floor below is lit with no grate shadow. Looking along the catwalk, the bars hold together with distance; past x 416 the holes have inner walls. The two rails differ on purpose: see below |
| 2 | 864 to 1376 | A lane between two grate walls: flat on the south side before a blue wall, height-mapped on the north before a green one | Walk close to either and look along it. Height-mapped holes show side walls and close sooner at a shallow angle; flat ones never show a wall |
| 3 | 1408 to 1920 | A cracked pane at y 352, and a lamp that slides along it and back | Crack walls catch the light and lose it again as it passes. You can walk round behind |
| 4 | 1952 to 2464 | A fence and an opaque wall of one size side by side at y 336, before a sliding lamp at the north end | On the south wall and the floor before it, the opaque wall's shadow slides. The fence has none |
| 5 | 2496 to 3008 | A teal pane and an amber pane in line along x at y 352 to 480; a glass tank half full of water at the south | The near tint lies over the far one from either end. From above the tank and beside it, water and far glass do not flicker as you move |
| 6 | 3040 to 3936 | A pool under a bridge, a glass railing across it at x 3440, two balconies over the water west of the railing | The railing draws over the water beyond it from the balconies and from the far bank. North of the bridge its foot is level with the water, south of it the foot hangs clear |
| 7 | 3968 to 4576 | Two shut booths with a rifle trooper in each. The first is behind glass that stops shots, the second, past the wing wall, behind glass that passes them (`shots = "pass"`, green) | The first trooper follows you and never fires; your pistol, plasma and rockets stop on the glass. It may still play its firing pose, with no shot. The second trooper trades fire with you |
| 8 | 4608 to 5888 | An arena with three rifle troopers beyond a divider at x 5248: fence to y 440, glass from 456 to 736, open past 752 | Both sides fight through the fence, splash included. Stand behind the glass part: nobody fires through it, and they move until they have a line through the fence or the gap |

The two lamps are the only movers, and both wear an opaque texture.

## The catwalk's two rails

Both are fences 4 units thick, in a texture that repeats every 32 units: a
12-unit bar, then a 20-unit hole.

- **North rail: how to build one.** Its top and ends wear solid metal, and it
  runs 12 units onto the east ledge so that it ends on a bar.
- **South rail: what goes wrong.** It wears the fence texture all over and ends
  on a hole. Its top falls on the holes, so only the bars that cross it draw: from
  above they float like loose tiles. Its east end stands clear of the last bar.
