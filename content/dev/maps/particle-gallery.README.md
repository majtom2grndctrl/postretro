# particle-gallery.map

A walk past what particle effects can do, for judging them by eye. You start at the west end
facing east. Eleven numbered bays open to the north off one walkway, then a moonlit court. Each has
a lit sign over its mouth or on its parapet.

The place is a shut market at night: a covered walk beside a flooded canal, under the `rooftop` sky,
in the `cyberpunk` textures. The mood to hold is an old, damp port city with new machines bolted to
it: jade and slate with pockets of warm light, still water, nobody about. No purple neon. The canal
is shallow; walk out by the gap in the kerb beside any post.

`tools/gen_particle_gallery_map.py` writes the map, its signs and the dirt of one panel, and
`tools/particle_gallery_quay.py` holds the place round the stations; edit those, not the map. The
effects are `scripts/particle-gallery-effects.ts`, the level script `scripts/particle-gallery.ts`, and
the rocket's own effects `scripts/rocket-effects.ts`.

From the workspace root:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/particle-gallery.map -o content/dev/maps/particle-gallery.prl --fail-on-leak
cargo run -p postretro-cli -- run --install-root . content/dev/maps/particle-gallery.prl
```

The `.prl` is a local build artifact; do not commit it. Bake again after a sprite changes. An edit
to an effect needs no bake.

## Stations

Positions are map units. A bay is 384 wide: bay 1 is x 0 to 384, bay 2 x 384 to 768, and so on.

| # | Sign | What is there |
|---|---|---|
| 1 | LIGHT BEHIND | Additive smoke, its lamp against the far wall behind it. |
| 2 | LIGHT IN FRONT | The same smoke, its lamp over the bay's mouth. |
| 3 | SURFACES | Panels of metal, stone, wood, dirt and a texture no surface claims, to shoot. AMMO, on the console at its mouth, adds 500 rounds to the reserve of every weapon that has one; reload to use them. |
| 4 | BODIES | Two target dummies, which get up again. |
| 5 | PIXEL LOOK | Smoke and scrap with `pixelLook` on to the left and off to the right. |
| 6 | STREAKS | One fountain of sparks with `stretchMs` to the left, without it to the right. |
| 7 | COLLIDE | Drops that die, stick and bounce, over a step and the floor before it. |
| 8 | FOG | Additive smoke to the left, cutout smoke and gore to the right, in fog. |
| 9 | GLOSSY FLOOR | The same three over a mirror-like floor. |
| 10 | WATER AND GLASS | Left, a still pool: gore falls into it, smoke hangs over it, gore drifts under it. Right, a pane with gore before it, gore and smoke behind it. |
| 11 | CROWD | Four emitters of bouncing drops, off until START is pressed. About 13,000 pieces, which ask for more collision casts than any tier allows. |
| 12 | MOONLIT COURT | Under open sky and a strong moon in the east, the map's `light_sun`: additive smoke, cutout smoke, bouncing drops and gore. |
| 13 | ROCKET | Concrete across the east end of the walkway. The west end wall is the same, in dim light. |

## What to look for

| Check | Where to stand | Do | What should be seen |
|---|---|---|---|
| Smoke glows with a light behind it | On the walkway at bay 1, x 192, looking north. Then walk into the bay, past the smoke, and look back south at it. | Nothing. | From the walkway the smoke glows toward the lamp. From beyond it, with the lamp behind you, it is plainly duller. |
| Smoke lit from behind the eye does not flash | In bay 2 under the sign, x 576, looking north. Then in the court, x 4260, looking north-east at station 12 with the moon ahead, and from beside the backstop looking back west with the moon behind. | Walk toward the smoke and away. Fire past it. | Even, steady light on the smoke from bay 2, with no flare as you or a muzzle flash light it from behind the eye. In the court it glows when you look toward the moon and not when you look away from it. |
| The rocket's trail and blast | On the walkway at x 3000. Rocket launcher in hand. | Fire west at the far wall, then east at the backstop. Fire once across the walkway, from the side of its path, and once at a dummy. | The trail is one unbroken line of smoke that swells and thins, at least as good as before. The blast is a flash and fire, then dark smoke that rises and shrinks away, with sparks as streaks and molten debris that bounces, settles and goes dark where it lies. Chips fly from the concrete too, and blood from a dummy. |
| Blood, chips, sparks and dust as pixel art | Bay 3, about 150 units from the panels, then close up. Then bay 4. | Shoot each panel with the rifle and the shotgun, square on and at a slant. Shoot a dummy. Look at a piece as it flies and once it has stopped. | Sparks from metal, pale chips from stone, brown chips from wood, dust from dirt and the plain panel, blood from a dummy. Each keeps to hard square pixels of the walls' size, moving and at rest. Bay 5 shows the look on and off side by side. |
| Water and glass with gore | Bay 10. First at the pool's south edge, x 3570, looking down and north. Then before the pane at x 3740, then behind it. Then in the pool, looking up. | Nothing. | Gore above the pool covers the water and shows in its reflection. Gore under it is tinted and never drawn on top. Through the pane, what is behind is tinted by the glass and what is before it is not. Nothing pops in front as you move. |

To compare the trail with the one before particle effects, run a build from before them on any map
both can load and fire down a long room.

At the crowd, press START and watch some drops pass through the floor while the rest bounce. Lower
the particle quality on the options menu and more pass through. Press STOP before you judge other
stations: the crowd fills most of the room that all cutout particles share. In a build with the
`dev-tools` feature, the diagnostics panel shows live particles and casts (`docs/diagnostics.md`).