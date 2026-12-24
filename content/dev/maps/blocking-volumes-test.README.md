# Blocking Volumes Dev Map

Manual QA map for `blocking_volume`, the invisible wall. One hall with a bay per
case, and a second room at its east end with an enemy in it.

Colour in the floor marks each volume by whom it stops:

- **red**: everyone;
- **purple**: players only;
- **green**: NPCs only.

Yellow marks a place to stand, or the floor of the pit.

## Build and run

From the repository root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/blocking-volumes-test.map -o content/dev/maps/blocking-volumes-test.prl
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/blocking-volumes-test.prl
```

With the authoring engine already built from this checkout, the tool launches it
without compiling:

```bash
cargo run -p postretro-cli -- run --install-root . content/dev/maps/blocking-volumes-test.prl
```

The build should end with `Warnings: 0`. Do not commit the `.prl`. The `.map` was
written by a one-off script that is not checked in: edit it directly or in
TrenchBroom.

## See the volumes

**Alt+Shift+B** outlines every volume in its colour. The same switch is in the
diagnostics panel (**Alt+Shift+`**), Agents tab, Overlay layers, "Blocking
volumes", with the colours named under it. Both need a `dev-tools` engine, as
above. Every volume should have an outline, and the three kinds should be easy
to tell apart.

## What to try

You start at the west end, facing east. Positions are map units (x, y). Hold
Left Shift to run and tap it to dash. Crouch with C, drop with G, pick up with E.

### The three bays, north wall

Each doorway is filled by a volume from floor to ceiling. Run, dash, jump and
slide into all three, straight and at an angle. Then shoot through each.

| Bay | Floor | You | Behind it |
|---|---|---|---|
| 1 (416, 648) | red | held | a target; shots hit it |
| 2 (736, 648) | green | walk through | a target; shots hit it |
| 3 (1584, 648) | purple | held | an enemy; shots hit it, and it walks out at you |

Bay 3's enemy sees you only when you stand between the purple floor and the
screen south of it. It snarls, then comes. Back away from the doorway to let it
out.

### Low volumes, south side

- **Vault height (512, 176).** The drawn block and the red patch east of it have
  the same shape, 1.22 m high. Jump at the block and you vault onto it. Jump at
  the volume and you hit it and drop back. If you crouch in mid-jump, your feet
  come up far enough to land on top of either; that is a landing, not a vault,
  and it is why a real barrier should reach the ceiling.
- **Flat top (736, 176).** 0.81 m high. A plain jump lands on it, and you stand
  in the air over the red patch. You can walk about on it and jump off.
- **Corner (1088, 112).** Two volumes meet, one red and one purple. Run and dash
  into the corner from the north-west. You should stop dead or slide along a
  side, and never slip out between them.
- **Diagonal (1232, 176).** One unit (2.5 cm) thick, along the middle of the red
  bar. Dash into it from both sides, square on and glancing. The bar is raised
  by a unit so you can see it; you step over it without noticing.

### The pit, south wall

A pit 0.9 m deep, split into two cells. A purple volume closes the west cell
(1580, 248). The east cell (1716, 248) is open. A weapon lies in front of them.

1. Face the west cell, pressed against the volume, and drop a weapon. It stays
   in your hands.
2. Step back a metre or more and drop it again. It lands on your side.
3. Do the same at the edge of the east cell. The weapon lands in the pit. Hop
   down and take it back.

Nothing you drop should ever end up in the west cell.

### The enemy room, through the door at (1944, 80)

A green volume crosses the room at y 548, from x 2112 to the east wall. The way
round is the gap at its west end. Go in and straight to the yellow square
(2152, 176). The enemy at the north end needs about a second to notice you. It
should run to the gap, round the end of the volume and up to you, never through
it.

You can walk through the volume, so cross it and watch the enemy take the long
way back.

The enemy may stand still, facing you, when you are close behind the volume or
far to the east of the gap. That is a known fault in the path search round
sharp corners. It is not the volume: a drawn wall there does the same. Go back
to the yellow square and it should come.

## Co-op

Both machines need this checkout and the same built `.prl`. The host opens UDP
port 27015 to the other machine.

```bash
# On the host
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/blocking-volumes-test.prl --host
# On the other machine, with the host's address
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/blocking-volumes-test.prl --connect 192.168.1.20:27015
```

`--host 27016` picks another port. Three spawns are placed, so up to three
players start apart.

On the client, run and dash into bay 1, bay 3, the corner and the diagonal, and
slide along each. The view should stop as cleanly as at a drawn wall, with no
snapping back. Then walk through bay 2, which should not stop you or tug at you.

To try a worse connection on one machine, use `127.0.0.1:27015` as the address
and put `POSTRETRO_NET_LAG=75` before the client's command. That adds 75 ms each
way.
