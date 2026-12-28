# Art source

The full-detail originals of dev mod assets that are cut down for runtime.
Nothing here is loaded by the engine, baked, or packaged: it sits outside
`content/`, and neither `postretro dist` nor the SDK bundle reads it.

Each folder under `models/` mirrors one under `content/dev/models/` and keeps
its terms (`license.txt`; `limitator` records none). The Mixamo assets
(`exo_red`, `mutant`, `mutant_arm_cannon`) may live in this repository and ship
in a game built from it, never as downloads for other creators.

`previews/` holds before-and-after renders from the first slimming pass
(Blender Workbench, not the engine).

## Regenerating the runtime models

From the checkout root:

1. `blender -b --factory-startup --python-exit-code 1 -P tools/slim_dev_model_meshes.py`
   decimates the meshes (triangle targets are at the top of the script).
2. `python tools/resize_dev_model_textures.py` resizes the textures (sizes are
   at the top of the script).
3. `python tools/gen_dev_model_material_maps.py` rebuilds the derived maps.
4. `postretro bake-model-textures <model.gltf>` for each changed model.

`exo_red/arms.gltf` is cut from the full-detail body here
(`tools/build_dev_viewmodels.py`) and uses the runtime textures.
