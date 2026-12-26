# see-through-movers: a walk through gates, grate lifts and glass doors

Seven rooms in a line, west to east. Start at the west end and keep walking. Two
doors open from a green switch beside them, and one opens by itself. The starting
loadout has every weapon the walk asks for. `see-through-floors` has the same
rooms one to a floor, as floors 11 to 17, for finding what a frame's time goes on.

## Build and run

From the workspace root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/see-through-movers.map -o content/dev/maps/see-through-movers.prl --fail-on-leak
cargo run -p postretro-cli -- run --install-root . content/dev/maps/see-through-movers.prl
```

The `.prl` is a local build artifact; do not commit it. The map is written by
`tools/gen_see_through_maps.py`: change it there, never by hand, and run
`python3 -m unittest discover -s tools/tests -p test_gen_see_through_maps.py`.

## Stations

Positions are map units. "Wrong" says what a fault would look like.

| # | Room (x) | What is there | What to look for |
|---|---|---|---|
| 1 | 0 to 960 | A portcullis at x 496, y 192 to 320, in a wall across the room. On each side a green switch (y 336) raises it and a red one (y 416) lowers it; either way takes about 7 seconds. A rifle trooper starts at (832, 96) and a red block stands at (896, 432) | Raise it and shoot through it as it moves. Shots pass the holes and the bars alike, hit what is beyond, and leave no mark on the gate. The trooper fires back through it. You cannot walk through it. Wrong: a shot that stops on the gate, or a room beyond that goes black while the gate is shut |
| 2 | 992 to 1504 | A gate (x 1056 to 1216) and a metal plate (x 1280 to 1440) of one size at y 336. Both rise 48 units and sink again, before a spotlight at (1248, 588) | Look at the south wall and the floor before it. The plate's shadow moves with the plate; the gate has none. Wrong: any shadow behind the gate, its metal edges included |
| 3 | 1536 to 2336 | A grate lift at x 1826 to 1950, y 34 to 158. It goes from the floor to a ledge 160 units up and back, and waits 4 seconds at each end. A lit trench is under it, with a red and a blue block. Stairs lead down from x 1680 | Ride it both ways. The blocks show through the deck at rest and on the move, and your feet stay on the deck. Then stand in the trench and look up through it. Wrong: feet that sink to the floor below, holes that fill in as it moves, or a shadow of the deck in the trench |
| 4 | 2368 to 3008 | One sliding door at x 2688, y 192 to 320: an opaque metal frame, a fence panel in its south half and a glass panel in its north half. A green switch on each side (y 128) opens it; it shuts by itself after about 4 seconds | Shoot each part while it is shut and while it slides. Shots pass the fence panel, and stop on the glass and on the frame. Wrong: a panel that behaves like its neighbour, or a panel that lags behind the frame |
| 5 | 3040 to 3552 | A short teal door at x 3286 that slides along a long amber pane at x 3298, y 96 to 416, and back | From the west the teal lies over the amber, from the east the amber over the teal, all along the travel. You can walk round either end. Wrong: the order flips or flickers as the door slides or as you move |
| 6 | 3584 to 4352 | A pool under a bridge. At x 3970 a gate rises and sinks south of the bridge, and a glass door slides under a metal beam north of it. Both hang 4 units over the water | From either bank, the water beyond the glass door shows through it with the teal tint, all along the travel. Wrong: water drawn over the glass, or flicker as either moves. For the mirror image, see below |
| 7 | 4384 to 5344 | A glass door at x 4880, y 192 to 320, with a rifle trooper beyond it at (5216, 96). It starts when you pass x 4480, then opens and shuts for good, with 5 seconds at each end | Shut, the trooper sees you and follows you but holds fire, and your shots stop on the glass. As it opens the trooper takes a spot and fires. Wrong: shots through the shut door, or a trooper that never fires once it is open. It may still play its firing pose behind the glass, with no shot |

Room 7's door starts once. To meet it shut again, restart the level.

The trooper in room 7 can notice you from about 50 m, so it may already be up
against the door when you arrive. The door stays shut until you are in the room.

## The pool's mirror image

Set reflection quality to Very High or Ultra in the graphics options: the lower
settings do not draw this mirror. Stand on the near bank, at about (3650, 100)
for the gate or (3650, 400) for the glass door, and look east and down at the
water.

- **The gate** is mirrored with its holes open, and the mirror moves with it.
- **The glass door** has no mirror image. That is by design.
- The bridge and the beam are mirrored as solid shapes, which shows the mirror is
  on.
