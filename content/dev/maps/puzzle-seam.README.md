# puzzle-seam-a and puzzle-seam-b: a hallway round a jumping puzzle

A seamless seam with no door, to walk and to copy. The seam is the whole way
through: a hallway, a bend, a room of ledges over a pit, a bend, a hallway. The
maps change while nobody in it can see out, which may be while a player is in the
air. [docs/level-seams.md](../../../docs/level-seams.md) tells how to build one by
hand.

## How they were made

`tools/gen_stress_map.py` writes both; the layout is in
`tools/puzzle_seam_pair.py`. Edit that, never the maps: a test compares them
with the generator. The same arguments give the same bytes.

```bash
python3 tools/gen_stress_map.py --preset puzzle-seam
python3 -m unittest tools.tests.test_puzzle_seam_pair
```

## Build

One at a time:

```bash
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/puzzle-seam-a.map --no-tui -o content/dev/maps/puzzle-seam-a.prl
cargo run --release -p postretro-level-compiler --bin prl-build -- \
  content/dev/maps/puzzle-seam-b.map --no-tui -o content/dev/maps/puzzle-seam-b.prl
```

Each `.prl` is a local build artifact; do not commit it.

## Layout

- **Hallway**, 3.3 m wide, at each end, west in A and east in B.
- **Puzzle room**, 21 x 16 m and 10.6 m from the pit's floor to the roof. Two fins
  split it into an S, so from past the middle of the first jump neither hallway's
  mouth shows. With the hallways it is the seam, `puzzle_seam`: the same, brush for
  brush and light for light, in both maps.
- **A's rooms**, under cool light: a start room, a gallery and a bay. A low wall
  crosses the bay; hop it. It is the first jump of the puzzle, with nothing to
  lose.
- **B's rooms**, under warm light and higher roofs, with timber walls. A deck
  crosses the bay, with steps at opposite ends of its two sides.
- **Stub**, a small room past each map's far mouth, with a shut door at its end
  that never opens. A player who goes straight across never sees it.

```text
 mouth ->  nook  |      |  ledge 4  -----  ledge 5
            ~    | fin  |                  |
          ledge 1|      |  ledge 3   |     |
            |    |      |            | fin |
          ledge 1 ----- ledge 2      |     ~
                                     |    nook  -> mouth
```

## The puzzle

Six jumps, each 2.8 to 4.1 m, which a player clears at a walk. Nothing in the
room moves, so both maps show the same ledges whenever the change comes.

A fall costs time and no health. The pit is 4 m deep, too deep to climb out of,
and one flight of steps leads from its west part up to the first ledge. From
there a player goes on east, or takes one more jump back to the west hallway.

## Turning back

The maps change on the first jump in from either side. A player who turns round
after it leaves by the hallway they came in by, but in the other map, so they
come out in its stub. Going in again crosses back at the first jump, and then
that hallway leads home. This is how every open seam works: one that a player
arrived in does not fire again until they have stepped out of it.

## Start poses

The command prints a `--start-pose` for each.

| Pose | Where |
|---|---|
| `start` | the player start |
| `speed bump` | before the low wall in A, the deck in B |
| `mouth` | before this map's end of the hallway |
| `first jump` | the west nook, facing the first gap |
| `first ledge` | the first ledge's near end, facing along it |
| `middle` | the middle ledge |
| `pit` | the pit's floor |

## Look for

- Nothing changes as you take the first jump: no flash on the walls or ledges, no
  hitch, no jump in your place or speed.
- Turn back after the first jump, and judge the stub: does its shut door read as
  "not this way", or as a mistake?
- Fall on purpose, before and after the first ledge, and find the steps.
