# airlock-seam-a and airlock-seam-b: a small airlock

The seam of the ideal size, `airlock_seam`: a chamber with a door at each end.
There should be no wait at the door and nothing to see at the swap.
`horde-seam-a` and `-b` cover a seam of the expected size and `oversized-seam-a`
and `-b` one that is too big.

## How they were made

`tools/gen_stress_map.py` writes both; the layout is in
`tools/airlock_seam_pair.py`. Edit that, never the maps: a test compares them
with the generator. The same arguments give the same bytes.

```bash
python3 tools/gen_stress_map.py --preset airlock-seam
python3 -m unittest tools.tests.test_airlock_seam_pair
```

## Build

One at a time:

```bash
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/airlock-seam-a.map --no-tui -o content/dev/maps/airlock-seam-a.prl
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/airlock-seam-b.map --no-tui -o content/dev/maps/airlock-seam-b.prl
```

Each `.prl` is a local build artifact; do not commit it.

## Layout

- **Airlock**, 9.8 x 6.5 x 4 m, the seam. Two lamps light it. It is the same,
  brush for brush, light for light and door for door, in both maps, and both
  maps measure the crossing from the landmark `airlock_landmark`. The seam is
  tagged `airlock` and its lamps `airlock_lamp`, for a script.
- **Room**, 23 m square, west of the airlock in A and east of it in B. It holds
  the player start and a speed bump: in A a cover wall, under cool light; in B
  two pillars, under a higher roof and warm light.
- **Stub**, a small closed room behind the other door. A crossing player never
  sees it.

## Doors

Both doors spawn shut. In each map only the door to its room has a trigger: walk
up to it and it opens, walk on and it closes behind you. The other door stays
shut until the next map is in, where it is that map's way into its room. With
both shut the chamber sees nothing past itself, so the swap can happen anywhere
in it.

A player who crosses goes on to the far door, and to go back walks out into the
new room and in again.

## Start poses

The command prints a `--start-pose` for each.

| Pose | Where |
|---|---|
| `start` | the player start |
| `at the way in` | in the room, facing the door that opens |
| `arrival` | the middle of the airlock, facing the door to this map's room, as a crossing arrives |
