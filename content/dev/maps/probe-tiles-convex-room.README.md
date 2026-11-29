# Probe Tiles Convex Room Fixture

Negative control for direction-aware probe visibility (`ProbeDepthTiles`, id
59). One sealed box room with one light: no wall is thinner than the probe
spacing, so no lattice segment between two valid probes crosses a wall. Its
ceiling-hugging probes still take tiles (see Probe lattice), so the proof is
visual: `capture_probe_depth_tiles` renders it with and without id 59 and
expects no pixel to darken by more than 2 levels.

Build a local artifact on demand:

```bash
cargo run -p postretro-level-compiler -- content/dev/maps/probe-tiles-convex-room.map -o content/dev/maps/probe-tiles-convex-room.prl
```

Do not commit generated `.prl` files or `baked/materials/` sidecars.

## Layout

TrenchBroom units (1 unit = 0.0254 m, z up). Floor top is z 0.

- **Room:** x 0–512, y 0–384, ceiling z 256 (13.0 × 9.8 × 6.5 m).
- **Walls, floor and ceiling:** each 64 units thick (1.63 m), thicker than the
  default 1 m probe spacing, so a valid probe's lattice neighbour across one is
  always inside it or outside the hull, and invalid.
- **Light:** one baked `light` at (256, 192, 192), `light` 300, `_falloff_range`
  640.
- **Player start:** (256, 64, 48), yaw 90.

## Probe lattice

Probe planes are world-fixed: at the 1 m default spacing they fall half a meter
off every whole meter, at 19.685 units × an odd number. In this room the top
plane falls 2.4 mm below the ceiling (z 255.9). The others fall 0.25 m from the
north wall (y 374.0), 0.5 m from the floor and the south and west walls, and
0.505 m from the east wall (x 492.1). Moving a wall moves it against the planes.

The bake keeps 18 depth tiles. 15 go to probes 2.4 mm under the ceiling: their
texels facing along it mix ceiling hits near 0 m with open-room depth. The
other 3 go to probes one plane below, each with such a probe as a neighbour.
That is correct per-direction depth, not a leak; probe relocation (roadmap)
moves such probes off the ceiling, and their tiles with them.
