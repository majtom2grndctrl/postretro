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
| 6 | 3040 to 3936 | A pool under a bridge, a glass railing across it at x 3440, two balconies over the water west of the railing. The east wall north of the door has height maps: corrugated metal to y 272, carved concrete after it | The railing draws over the water beyond it from the balconies and from the far bank. North of the bridge its foot is level with the water, south of it the foot hangs clear. For the east wall, see below |
| 7 | 3968 to 4576 | Two shut booths with a rifle trooper in each. The first is behind glass that stops shots, the second, past the wing wall, behind glass that passes them (`shots = "pass"`, green) | The first trooper follows you and never fires; your pistol, plasma and rockets stop on the glass. It may still play its firing pose, with no shot. The second trooper trades fire with you |
| 8 | 4608 to 5888 | An arena with three rifle troopers beyond a divider at x 5248: fence to y 440, glass from 456 to 736, open past 752 | Both sides fight through the fence, splash included. Stand behind the glass part: nobody fires through it, and they move until they have a line through the fence or the gap. The north wall is height-mapped corrugated metal: see below |

The two lamps are the only movers, and both wear an opaque texture.

## Comparing Surface Depth Low and High

Surface Depth, in the graphics options, sets how far off relief is still drawn.
It applies live, so stand still and switch. Two opaque textures here have height
maps:

| Texture | Low draws it to | High draws it to |
|---|---|---|
| Carved concrete, big blocks | about 42 m | about 140 m |
| Corrugated metal, narrow ribs | about 30 m | about 100 m |

Each flattens gradually over the last quarter of its reach. Positions are map
units; the eye is about 60 above the floor.

| Stand | Look | What you see |
|---|---|---|
| Room 4, at (2000, 256) | East through the doorways, at the far wall 49 m off | Low: both halves flat. High: both carved |
| Catwalk west ledge, at (128, 256) | East, at the same wall 97 m off | Only High carves the concrete. The metal is nearly flat on both |
| Arena, at (4624, 640) | East along the north wall, which runs out to 33 m | Low: the ribs fade from about 22 m (x 5470) and are gone past 30 m (x 5780). High: they start to fade at about the same place, because at this slant their texels get small on screen, but more slowly: a trace is left at the corner |

Expect very little. In captures at 1600x900 and 1920x1080, switching between Low
and High changes at most 0.2% of the frame from room 4 or the arena. In an open
54 m hall with a carved far wall it changed at most 1.6%.

Seen square on from far away, as the far wall is, relief shows as darker
grooves rather than as depth. The arena wall is the one seen at a slant, where
the ribs have visible sides. The arena spot is out from behind the baffle, so
deal with the troopers first.

To see both textures close up, walk to the far wall from the pool's far bank, or
to the arena's north wall. Walking east from the catwalk on Low, the far wall's
concrete starts to carve about 42 m out, in room 4.

## The catwalk's two rails

Both are fences 4 units thick, in a texture that repeats every 32 units: a
12-unit bar, then a 20-unit hole.

- **North rail: how to build one.** Its top and ends wear solid metal, and it
  runs 12 units onto the east ledge so that it ends on a bar.
- **South rail: what goes wrong.** It wears the fence texture all over and ends
  on a hole. Its top falls on the holes, so only the bars that cross it draw: from
  above they float like loose tiles. Its east end stands clear of the last bar.
