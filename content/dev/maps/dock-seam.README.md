# dock-seam-a and dock-seam-b: a platform that rides into its dock

A seamless seam at the end of a ride, to walk and to copy. The platform climbs
through a tall shaft that only A holds, and stops in a small dock, the seam. The
door behind shuts, the maps change, and the door ahead opens.
[docs/level-seams.md](../../../docs/level-seams.md) tells how to build one by
hand.

## How they were made

`tools/gen_stress_map.py` writes both; the layout is in
`tools/dock_seam_pair.py`. Edit that, never the maps: a test compares them
with the generator. The same arguments give the same bytes.

```bash
python3 tools/gen_stress_map.py --preset dock-seam
python3 -m unittest tools.tests.test_dock_seam_pair
```

## Build

One at a time:

```bash
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/dock-seam-a.map --no-tui -o content/dev/maps/dock-seam-a.prl
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/dock-seam-b.map --no-tui -o content/dev/maps/dock-seam-b.prl
```

Each `.prl` is a local build artifact; do not commit it.

## Layout

- **Dock**, 4.9 x 3.7 x 4 m between its two doors, the seam `dock_seam`. One lamp
  lights it, and the platform covers nearly all its floor. The same, brush for
  brush, door for door and platform for platform, in both maps.
- **A's shaft**, 17 m tall, under cool light with warm lamps low down. It turns
  twice round a pillar, so neither end shows from the other. The dock is 10.6 m
  above its floor.
- **A's other rooms**: a start room, a pump room and an approach, on the shaft's
  floor.
- **B's rooms**, under warm light: a hall with two walls to walk round, and a start
  room.
- **Stub**, a small closed room behind each map's other door. A crossing player
  never sees it.

## The ride

| When | What moves |
|---|---|
| A player starts in A | The dock's west door opens and the platform comes down to the landing, which takes 8 s. The walk there takes 4 or 5. |
| The console by the landing is pressed | 0.9 s later the platform sets off: up to the dock from the landing, down from the dock, or back the way it came. |
| The platform reaches the dock | The west door shuts behind it. |
| Both doors are shut | The maps change. |
| A player arrives in B | The east door opens. After that it opens at a touch from either side, and shuts itself. |
| A player comes back to A | The west door opens and the platform takes them down. |

The platform starts each map at the dock, because whoever arrives there stands on
it. A player who falls off lands on the shaft's floor unhurt, beside the console.
The console works from the platform's deck too.

## Script

`scripts/dock-seam.ts` runs A and `scripts/dock-seam.luau` runs B. They give the
same wire, so either runs either map. Each map's seam names its own reaction for
an arriving player in `on_arrive`, and the platform names one for reaching the
dock in `close_event`.

The two maps share one number, `dockSeam.lampStep`, declared in
`scripts/dock-store.ts` and kept by the mod's store. Both `on_arrive` reactions
move it on by one, from 1 to 5 and round again, and whichever map runs lights its
two `dock_lamp` lamps by it: red, amber, green, blue, violet. Those lamps stand
outside the dock, so the dock itself never changes colour. Once a player has
crossed, the number shows at the top right as `DOCK LAMPS 1/5`.

## Start poses

The command prints a `--start-pose` for each.

| Pose | Where |
|---|---|
| `start` | the player start |
| `landing` | A only: beside the platform's landing, facing its way in |
| `ride's end` | A only: over the shaft's floor, facing the dock. The platform passes here. |
| `at the way in` | B only: before the dock's door |
| `arrival` | on the platform in the dock, facing the door to this map's rooms, as a crossing arrives |

## Look for

- The platform comes into view as you reach the shaft, or soon after.
- At the top the door shuts behind you before the one ahead opens, and between the
  two nothing changes: not the lamp, not the platform's look, not your footing.
- Go back: the platform is under you in A, and takes you down with no button.
- The lamps beyond the door ahead: as the maps light them until the first crossing,
  then red in B, amber when you are back in A, green in B again. Amber in A is the
  proof that A read what B wrote: a count of its own would say red. The number at
  the top right goes 1, 2, 3 with them.
