# airlock-seam-a and airlock-seam-b: a small airlock

A seamless seam to walk and to copy: a chamber with a door at each end. In A a
fight stands before it, and the next map loads while it lasts. There should be no
wait at the door and nothing to see at the swap.

`puzzle-seam-a` and `-b` are the same thing with no door, and `dock-seam-a` and
`-b` with a platform. `horde-seam` and `oversized-seam` are for measuring.
[docs/level-seams.md](../../../docs/level-seams.md) tells how to build one by
hand.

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
  tagged `airlock` and its lamps `airlock_lamp`, for the script.
- **A's rooms**, west of the airlock, under cool light: a start room, a landing,
  and the fight, 19.5 x 16.3 m, with three guards. A tall screen hides the
  airlock from the way in, and two low walls give cover. The button's booth
  stands beside the airlock's door, under a warm lamp.
- **B's room**, 23 m square, east of the airlock: two pillars, a higher roof and
  warm light.
- **Stub**, a small closed room behind each map's other door. A crossing player
  never sees it.

## The fight, the button and the doors

| When | What moves |
|---|---|
| A player turns in to the fight | The next map starts to load: a `level_seam_prefetch` covers the room and its way in. |
| The last guard dies | The cover plate slides up off the button. |
| The button is pressed | A's door opens, and shuts itself 1.5 s later. |
| Both doors are shut | The maps change. |
| A player arrives in B | B's door opens. After that it opens at a touch from either side. |
| A player comes back to A | A's door opens and the plate goes up, though the guards are back. |

From inside the airlock A's door opens at a touch, so a player who turns round is
never shut in. The plate never comes back down. An invisible wall that stops only
NPCs keeps the guards out of the doorway, because a living NPC in a seam holds
the door.

The next map is usually in long before the fight ends. If it is not, the lamps
pulse until it is.

## Script

`scripts/airlock-seam.ts` runs A and `scripts/airlock-seam.luau` runs B. They
give the same wire, so either runs either map. Each map's seam names its own
reaction for an arriving player in `on_arrive`.

## Start poses

The command prints a `--start-pose` for each.

| Pose | Where |
|---|---|
| `start` | the player start |
| `the fight` | A only: just inside the fight |
| `the button` | A only: before the covered button |
| `at the way in` | facing the door that opens |
| `arrival` | the middle of the airlock, facing the door to this map's rooms, as a crossing arrives |

## Look for

- The plate moves as the last guard falls, and the button shows behind it.
- The door ahead opens as if the airlock had cycled, with no change in light on
  the walls, the lamps or the weapon.
- Walk back to A: the door opens onto the fight, and the button still works.
