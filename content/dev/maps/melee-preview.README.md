# Melee asset preview

The dev room displays all 18 clips as looping world meshes. Use it to inspect the silhouettes, timing, grips and materials from different angles. It leaves the player loadout alone. Weapon actions, shared arms and hit detection are outside this preview.

## Run from the checkout

```sh
cargo run -p postretro-level-compiler -- content/dev/maps/melee-preview.map -o content/dev/maps/melee-preview.prl
cargo run -p xtask -- run --features dev-tools -- content/dev/maps/melee-preview.prl
```

The three `prop_mesh` displays facing the spawn make the level compiler bake the material bundles. Blender is only needed to edit or regenerate the assets with `tools/build_dev_melee.py`.

| From spawn | Left to right while facing the shelf |
| --- | --- |
| Ahead | Bind poses of the blade, fists and hammer |
| Left | Blade – `high_idle`, `low_idle`, `slash`, `backslash`, `overhead`, `thrust`, `rising` |
| Behind | Fists – `idle`, `jab`, `cross`, `cock`, `haymaker`, `punch` |
| Right | Hammer – `idle`, `slam`, `sweep`, `windup`, `crush` |

`cock` and `windup` are wind-ups: `haymaker` and `crush` begin where they end.

## Reuse the models

Use the paths below with the default first-person placement. Each folder travels as a unit with its external `view.bin`, base color, emissive, smoothness and specular PNGs. The blade and hammer carry a `grip_r` socket. The fists have their own articulated wrists and sleeves.

| Model | Triangles | Authored hit spans in milliseconds at speed 1 |
| --- | ---: | --- |
| `models/blade/view.gltf` | 854 | `slash` 120–200, `backslash` 120–200, `overhead` 250–330, `thrust` 80–140, `rising` 110–190 |
| `models/fists/view.gltf` | 3,166 | `jab` 90–140, `cross` 160–230, `haymaker` 110–190, `punch` 110–170 |
| `models/hammer/view.gltf` | 1,888 | `slam` 340–430, `crush` 170–270. The `sweep` clip deliberately omits the event for testing script timing. |

For another project, copy the model folders into the mod's `models/` directory. Bake the materials for each copied model from that project with `postretro bake-model-textures <path-to-view.gltf>`. Distribution builds also bake the models automatically.
