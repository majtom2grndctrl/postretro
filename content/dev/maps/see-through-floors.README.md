# see-through-floors: one feature a floor

Seventeen rooms stacked about 40 m apart, for finding out what a frame's time
goes on. Lifts join them. No floor can see another, and no room's light reaches
one. Floors 5 to 7, 9 and 10 are rooms of `see-through-playtest`, and floors 11
to 17 are the rooms of `see-through-movers`, in walk order.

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
`see-through-movers.README.md` says what to look for in each room of floors 11
to 17. Its positions are for that map, not this one.

| Floor | Room | Compare it with |
|---|---|---|
| 1 control | Flat opaque walls. Its static lights are baked and no more | |
| 2 static | The same lights, bright enough that the block earns them live shadows | 1, for live shadows and brightness |
| 3 dynamic | Floor 2 with six dynamic lights | 2, for dynamic lights |
| 4 relief | Floor 2 with height maps on both long walls: corrugated metal north, carved concrete south | 2, for relief; itself with Surface Depth off |
| 5 grates | The playtest's room 2 | |
| 6 cracked | The playtest's room 3 without its sliding lamp | |
| 7 tints | The playtest's room 5 | |
| 8 long | 150 m, with height maps on both long walls and the east end | Itself with Surface Depth off: carved concrete draws to about 140 m |
| 9 pool | The playtest's room 6 | |
| 10 fights | The playtest's room 8, with three rifle troopers | |
| 11 portcullis | The movers' room 1: a fence gate on switches, and a rifle trooper beyond it | 1, for a gate and a trooper under baked lights |
| 12 shadow movers | The movers' room 2: a gate and a metal plate bob before one dynamic spotlight | 3, for one dynamic spotlight on two movers against six dynamic lights in the open |
| 13 grate lift | The movers' room 3: a grate lift over a lit trench | 5, for a grate that moves against grates that stand still |
| 14 framed door | The movers' room 4: a sliding door, part metal, part fence, part glass | 7, for glass in a door against glass that stands still |
| 15 crossing | The movers' room 5: a teal door sliding along an amber pane | 7, for two tints that cross and move against two that stand still |
| 16 pool movers | The movers' room 6: a gate and a glass door moving over a pool | 9, for glass moving over water against a glass railing |
| 17 glass fight | The movers' room 7: a glass door with a rifle trooper beyond it | 10, for one trooper behind moving glass against three round still glass and fence |

Floors 11 and 17 are mirrored, west for east. So the lift brings you to the end
the walk starts from, with the door between you and the trooper.

## Which lights cast live shadows

The compiler gives live shadows only to static lights at least half as bright as
the map's brightest. Floor 2's are the brightest, at 700, so the line is at 350.
A brighter light anywhere on the map can take live shadows from other floors.

| Static lights | Floors |
|---|---|
| Live shadows, 350 or more | 2, 3 and 4 (700), 9 (450), 10 (600), 16 (400) |
| Baked and no more, under 350 | 1, 7, 8, 11, 14, 15 and 17 (300), 5 (120 and 180), 6 (90 and 120), 12 (90), 13 (150 and 300), the lifts and their passages (60) |

So floor 16 is the one floor of movers whose static lights cast live shadows.
Dynamic lights are apart from this rule: floor 3 has six and floor 12 has one.

## The lifts

They run on their own and wait 4 seconds at each end. Nothing guards the shaft
while the lift is away, and the drop is a full floor. Troopers can ride the lift
too.

A bent passage, three runs long, joins each doorway to its shaft. It is 128 units
wide and 112 high.

From above, with the room on the left:

```text
     +-----------------+
     |                 |
     |     +-----+     |
     |     |     |     |
-----+     |     |     |
      door |     + - - +
-----------+     | lift|
                 +-----+
```

The bends are there for streaming. Baked light loads for the space within 32 m
of the camera, for all that can be seen from anywhere in that space, and for a
little beyond. A shaft that opened straight into both rooms would see both, so
each floor would keep the other loaded, however long the shaft. With the bends,
the shaft sees neither room.

What that means for baked light:

- **In a room or its passages**, no other floor is loaded.
- **In a shaft**, one or both of the floors it joins may be loaded, more of them
  nearer the ends. Measure from inside a room.
- **After a ride**, the floor you left goes once you step out of the shaft: its
  lightmaps at once, its probes about two seconds later.

The first two are read from a compile of this map, at the furthest reach (32 m)
as well as the default (16 m). The probe pool starts at under a third of the
whole map's size, so it cannot keep every floor. The third follows from the
engine's rules, and no run has timed it.
