# horde-seam-a and horde-seam-b: an open seam with a horde behind it

The fixture for what a seamless swap costs when the next map is full of
entities. Map B places 270 NPCs; map A places none. The seam has no door, so a
player can run straight out of it while B is still filling in. Lighting is
modest on purpose, about what a combat space has, with some of it changing in
play: two lights in the seam that flicker and pulse, a lift by the near mouth
and a light that casts its shadow. `stress-seam-a` and `-b` cover levels heavy
with light, and `oversized-seam-a` and `-b` a seam that is too big.

## How they were made

`tools/gen_stress_map.py` writes both; the layout is in
`tools/horde_seam_pair.py`. Edit that, never the maps: a test compares them
with the generator. The same arguments give the same bytes.

```bash
python3 tools/gen_stress_map.py --preset horde-seam
python3 -m unittest tools.tests.test_horde_seam_pair
```

The command prints a `--start-pose` for each place named under Start poses.

## Build

One at a time:

```bash
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/horde-seam-a.map --no-tui -o content/dev/maps/horde-seam-a.prl
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/horde-seam-b.map --no-tui -o content/dev/maps/horde-seam-b.prl
```

Each `.prl` is a local build artifact; do not commit it. The Build Summary's
`Seam window "horde_seam"` line gives the map's share of the memory target,
which should be well under the limit it prints, with no warning. The share is a
lower bound: it does not count the NPC's model, which scripts load.

## Layout

From the seam outward. B is laid out like A, then turned half round the seam.
A is lit cool and B warm.

- **Seam hallway**, one Z whose long middle leg is 20 m end to end. The
  middle 8 m of that leg sees neither mouth. The hallway is the same, brush for
  brush and light for light, in both maps, and the seam's brushes fill it. No
  light outside it reaches in. In the middle part one light flickers (`style` 1)
  and one pulses (`brightness_curve`).
- **Approach room**, 26 x 20 m, at the near mouth. It holds the speed bump, which
  gives the next map a few seconds to load and never changes. In A it is two
  cover walls, too high to vault, with their gaps at opposite ends. In B it is a
  deck 3 m high from wall to wall, with steps up at one end on both sides.
- **Lift**, a 2.4 m slab in the approach room against the wall by the near
  mouth, always rising and falling. A light stands over it. No key makes a
  static light cast moving shadows: the compiler picks each steady runtime point
  or spot light of 4 m reach or more and at least half the brightest such
  light's intensity, and this one is. The lift casts its shadow, and in B so do
  the NPCs on the deck.
- **Rooms**, 21 m square, joined in a snake by doorways that never face each
  other. Two pillars stand in each. A has 4, all empty, and starts the player in
  the last, 93 m from the seam and outside its generated prefetch region. B has
  12, the last of them about 300 m from the seam.
- **Start room**, B only, a small room off the approach with no NPC in it, so a
  launch or a respawn does not land in the horde.
- **Stub**, a small closed room past the far mouth. A player who outruns the
  load ends up there. Walking back into the seam starts the wait again.

## Shadow-casting lights

Only two lights cast moving shadows, both in the approach room: the one over the
lift and one by the far door. The rooms' lights are baked only, so the NPCs
there cast none. A moving body that a casting light reaches is drawn into that
light's shadow maps every frame, whether or not the camera can see it. A casting
light in every room would draw the whole horde from the seam, and leave the
level entered no time in its frame to judge a swap by.

## The horde

Every NPC is a `reference_enemy` tagged `enemy`, placed in the map, with no
spawner. All stand on clear floor on the navmesh.

| Where in B | NPCs | Walk from the seam |
|---|---|---|
| Approach room, four on the deck and two behind it | 6 | 13 to 23 m |
| First room | 11 | 31 to 50 m |
| Rooms 2 to 12, 23 in each | 253 | 49 to 320 m |

The walks are straight lines from doorway to doorway and leave the speed bump
out. An NPC in the seam holds the swap. A has none, so the way from A to B is
never held. B's stand too far from the seam to reach it on their idle patrol,
but one that chases the player in holds the way back until it leaves or dies.

## Start poses

| Pose | Where |
|---|---|
| `start` | the player start |
| `speed bump` | inside the approach room's far door, facing the seam |
| `seam mouth` | just outside the near mouth, facing in |
| `blind leg` | the middle of the long leg |
| `way out` | just inside the near mouth, facing out, the lift ahead |
| `mid horde` | B only: a doorway halfway along the snake |

To cross by hand, launch A from `seam mouth`, or from its player start to meet
the prefetch region at a run. To see B fill in, sprint on through the seam
without stopping.
