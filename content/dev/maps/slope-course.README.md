# Slope Course

Dev map for judging ramps, stairs and curbs by feel, chasing enemies over them,
and two-machine co-op. It opens from the menu: LEVEL SELECT, Development tests,
Slope Course. Build it first, from the workspace root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/slope-course.map -o content/dev/maps/slope-course.prl
cargo run -p postretro-cli -- run --install-root . content/dev/maps/slope-course.prl
```

The `.prl` is a local build artifact; do not commit it.

Units: 1 map unit = 0.0254 m. The floor is at z 200, 5.08 m above world height
0, so script reloads are tried on raised ground. Nothing in the map is below
z 184. The worldspawn sets no `nav_*` keys.

## Reading the signs

The glowing signs are digits built from thin brushes. A small raised square
after a number is a degree mark. On the stairs, `16-24` is rise and tread in map
units. A plain number on a curb or ledge is its height in centimetres.

Ramp colours show what a character with the default `slopes` does there. They
are painted on, so they do not follow a retuned `slopes`.

| Colour | Slope | Expected |
|---|---|---|
| Green | 50° and under | Full speed |
| Yellow | 55° to 69° | Slows, and at 69° stands but cannot climb |
| Purple | 70° | Slips back, still on its feet |
| Red | 71° and up | Loses footing and slides |

Stairs, curbs and the 0.5 m ledge are blue. The red ledge is too tall to step
onto.

## Stations

You start in the middle of the main hall, facing the ramps (east). The stairs
are behind you, the chase room is through the north doorway, and the south hall
is through the south one.

- **Ramp row (east side).** Twelve ramps, 3.25 m wide, each rising 5.69 m to one
  shared deck. South to north: 20, 30, 40, 45, 50, 55, 60, 65, 69, 70, 71 and
  75°. Walk down any ramp, or drop off the deck.
- **Stairs (west side).** Nine flights, 3.25 m wide, each rising 3.66 m to one
  shared deck. South to north: 8-16, 12-16, 16-16, 16-24, 16-32, 18-16, then the
  narrow treads 8-8, 8-12 and 12-12.
- **Diagonal pair (north-west corner).** A 3.25 m platform with a 30° ramp on
  its south-west side and a 60° ramp on its north-east side, both turned 45° to
  the grid.
- **Curbs and ledges (south hall, west side).** Seven lanes, run westward. North
  to south: curbs of 5, 15, 40 and 49 cm and a 49 cm slab with 60° bevels, each
  crossed twice, then a 50 cm ledge and a 55 cm ledge.
- **Crests (south hall, east side).** Three 2.44 m humps, run eastward. North to
  south: `50-0-50` with a flat top, then `50-50` and `30-30` with none.
- **Barrier (south hall, south-east corner).** An 8.13 m block with an 82° face
  (`82°`) and a vertical wall (`90°`). Nobody should get up either.
- **Chase room (north doorway).** A 4.06 m ledge with a 60° ramp on its north
  side, 2.35 m long on plan, and a 30° ramp on its south side, 7.04 m long. Two
  `reference_enemy` stand past the 60° ramp. From there the 30° way means
  walking round the ledge first, so it is clearly the longer one.
  A brute with `climbAngle: 35` is still to be added, between the two enemies at
  `768 3400 248`. It should go round by the 30° ramp.

## True angles

Plane points are fractional and the compiler reads them as 32-bit floats, so an
angle is not exact. These come from the plane points as it reads them.

| Station | Nominal | True | Error |
|---|---|---|---|
| Ramp row | 20° | 20.000002° | +0.000002° |
| Ramp row | 30° | 30.000001° | +0.000001° |
| Ramp row | 40° | 40.000005° | +0.000005° |
| Ramp row | 45° | 45.000000° | +0.000000° |
| Ramp row | 50° | 49.999991° | -0.000009° |
| Ramp row | 55° | 54.999988° | -0.000012° |
| Ramp row | 60° | 59.999985° | -0.000015° |
| Ramp row | 65° | 65.000007° | +0.000007° |
| Ramp row | 69° | 69.000016° | +0.000016° |
| Ramp row | 70° | 69.999980° | -0.000020° |
| Ramp row | 71° | 70.999998° | -0.000002° |
| Ramp row | 75° | 74.999997° | -0.000003° |
| Diagonal pair | 30° | 30.000004° | +0.000004° |
| Diagonal pair | 60° | 59.999977° | -0.000023° |
| Bevel (four faces, worst) | 60° | 59.999847° | -0.000153° |
| Crest, both sides | 30° | 30.000003° | +0.000003° |
| Crest, both sides | 50° | 49.999991° | -0.000009° |
| Crest, both sides, flat top | 50° | 49.999991° | -0.000009° |
| Barrier | 82° | 81.999986° | -0.000014° |
| Chase ledge | 30° | 29.999996° | -0.000004° |
| Chase ledge | 60° | 60.000018° | +0.000018° |

The 50° and 70° faces are rounded to land just under their edge, never over.
The curb and ledge heights are within 0.001 mm of their signs.

## Manual checks

1. Run up and down each ramp to 50°. It should feel like flat ground. From 55°
   the slowdown should read as effort, and at 70° slipping should read as losing
   grip. View bob and the run animation should match the motion.
2. Jump while running uphill, and dash up and off the ramps. Compare a dash up
   50° with one up 55°.
3. Run over each crest and off the top of the 30° and 50° ramps. You should stay
   on the ground, with no launch.
4. Run every flight up and down without a stall. The narrow treads may slow you
   but never stop you.
5. Run each curb lane without a hitch. The 50 cm ledge steps up and the 55 cm one
   does not.
6. Stand on the ledge in the chase room and let the enemies come. Then lead them
   through the doorway, up the ramp row and up the stairs.
7. Host the map with a second machine joined and repeat 1 to 5 on the client.
   Nothing should rubber-band. There are three player spawns.
