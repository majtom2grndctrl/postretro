# tools/

Developer-side helpers for the Postretro project. The Python scripts here are not built
by `cargo`; `texture-tool/` is a Cargo crate and is the one exception.

## Contents

### `gen_specular.py`

Generates packed specular/PBR textures from per-channel source maps. Run with `python3
tools/gen_specular.py --help` for usage. Used during asset authoring; not invoked by the
build pipeline.

### `gen_normal.py`

Helper for producing normal maps from height/source data. Run with `python3
tools/gen_normal.py --help` for usage.

### `gen_emissive.py`

Generates static emissive `_e.png` siblings from diffuse textures. It retains
bright source-color texels as sRGB content. Every texture takes one default
luminance cutoff (0.75), whatever its name's prefix; `--cutoff` lowers it to keep
more of a sign's pattern. How strongly the result glows is the mod's
`materials.toml`, not the generator. Its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_emissive.py`. Output PNGs are deliberately untagged (no `sRGB`, `gAMA`, or
`iCCP` chunk); `_e` is an sRGB-content convention and `prl-build` accepts it
regardless of PNG color-space metadata. Run with `python3 tools/gen_emissive.py
--help` for usage.

### `gen_model_material_maps.py`

Generates a model's `_s`, `_p`, `_t`, `_e` and `_n` siblings from one
flat-painted diffuse texture. It reads the paint as material classes (black,
grey metal, white, warm, green, blue), each with one highlight brightness,
smoothness and tint. Small bright saturated regions glow; a large one is a
painted panel and does not. Relief is a groove narrower than a texel along
hard paint steps and along drawn linework, averaged per texel. `--no-normal`
suits a texture too fine for drawn seams, `--shaded` one with painted shading
or photo detail. Each run replaces the whole set: a sibling it does not
write, hand-painted or not, is deleted. Bake the model afterwards with
`postretro bake-model-textures`. Its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_model_material_maps.py`.

### `gen_dev_model_material_maps.py`

Regenerates the sibling maps of every model under `content/dev/models`, and
records how each was made: painted weapons, characters read as named
surfaces (cloth, armour, dry and wet skin), and `exo_red`'s authored maps.
It runs from any directory.

### `migrate_neon_prefix.py`

Moves a mod off the retired `neon_` texture prefix, which once gave a texture a
glow strength of 4.0. It renames each `textures/<collection>/neon_x.png` and its
slot siblings to `x`, rewrites `.map` face references, and writes
`emissive = 4.0` into the mod's `materials.toml` for each renamed texture with an
`_e` map (an existing entry for the old name is carried to the new key instead).
Dry run by default; `--apply` performs it. It refuses, writing nothing, on a name
collision or a new name whose prefix is a known material prefix. Its prefix list
copies `MATERIAL_PREFIXES`; a `postretro-render-data` test keeps the two in step.
Standard library only (Python 3.11+). Run with `python3
tools/migrate_neon_prefix.py <mod root> [--apply]`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_migrate_neon_prefix.py`.

### `gen_fluid_textures.py`

Generates the dev mod's tileable fluid surface textures (`content/dev/textures/fluids/`):
water, neon water, sludge, lava and slime, each on a periodic domain and quantized to a
small palette so single-texel motion stays visible. Standard library only, fixed seeds.
Run with `python3 tools/gen_fluid_textures.py --out content/dev/textures/fluids`.

### `gen_cyberpunk_textures.py`

Generates the dev mod's cyberpunk level surfaces (`content/dev/textures/cyberpunk/`): pixel art on a shared
palette, for a night rooftop, the way up to it and a canal-side market below. Each is a full material. All have
`_n` (from the drawn height, not from colour), `_s`, `_p` and `_t`, which is above 0 on bare metal, glass and water
alone; relief pieces have `_h`; the lit pieces have `_e`, with strength set in the dev mod's `materials.toml`. Level
surfaces only: no sky image, no order map, and no building facade with lit or unlit windows.

| Texture | Size | Repeats |
| --- | --- | --- |
| `concrete_parapet` | 128×64 | both ways |
| `concrete_coping` | 64×16 | along U |
| `concrete_brick_city` | 64×64 | both ways |
| `concrete_stairwell_wall` | 64×128 | along U |
| `concrete_tile_glazed` (reflects) | 128×64 | both ways |
| `concrete_ceiling_services` | 128×64 | both ways |
| `concrete_roof_membrane`, `concrete_roof_membrane_wet` (reflects) | 128×128 | both ways; the two share a layout |
| `concrete_floor_corridor` (reflects) | 128×128 | both ways |
| `grate_walkway` | 64×64 | both ways |
| `metal_cladding_dark`, `metal_duct_lagged` | 128×64 | both ways |
| `metal_hvac_corrugated`, `metal_vent_louver` | 64×64 | both ways |
| `metal_pipe_wall` | 128×64 | both ways |
| `metal_cable_tray` | 128×32 | along U |
| `metal_neon_strip` | 64×16 | along U |
| `metal_fan_grille`, `metal_junction_panel`, `metal_meter_bank` | 64×64 | single face |
| `metal_door_bulkhead` | 64×128 | single face |
| `glass_sign_marks` (reflects) | 128×64 | single face |
| `metal_status_panel`, `metal_lamp_caged` | 32×32 | single face |
| `concrete_paving_quay`, `concrete_paving_quay_wet` (reflects) | 128×128 | both ways; the two share a layout |
| `concrete_canal_wall` | 64×128 | along U |
| `concrete_posters_pasted` | 128×64 | along U |
| `wood_shopfront_boards`, `cloth_awning_patched` | 64×64 | both ways |
| `metal_shutter_rolled` | 128×128 | single face |
| `metal_ac_unit` | 64×64 | single face |
| `glass_sign_lightbox` (reflects) | 64×32 | single face |
| `glass_sign_tall` (reflects) | 32×128 | single face |

`cloth` is no engine prefix and no surface claims it, so the awning shades as the default material, has no `_h`, and
throws the default dust when shot. The engine warns once per load that it does not know the prefix.

Every face wearing a surface marked "reflects" takes a reflection probe, so use those where the reflection will be
seen; the generator holds every other `_p` below the threshold. `stuff.py` gives each drawn material its `_s`, `_p`
and `_t`, and dirt and rain move them.
The drawing lives in the `cyberpunk_textures/` package beside it, which has no entry point of its own. Standard
library only; it writes its own PNG compression, so the bytes match on every machine. Run with `python3
tools/gen_cyberpunk_textures.py`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_cyberpunk_textures.py`.

### `metal_register_screen/`

Reads the VGPR and SGPR counts AMD's Metal compiler gives each mover beauty
pipeline's fragment entry (`fs_pixel`, `fs_smooth`), which sit near a register
cliff on the Mac target. Run `tools/metal_register_screen/screen_mover.sh <out dir>
[fragment entry...]` on a Mac with an AMD RDNA GPU after any edit to
`kinematic_brush.wgsl` or a snippet it composes; it screens both entries by
default. Its README gives the method and the recorded counts.

### `gen_specular_texel_fixtures.py`

Generates the exact-value specular fixtures in `content/dev/textures/test/` used by the
`specular-texel-sharpness` dev map: a `_p` smoothness ramp, a `_t` tint inlay, a carved `_h`+`_p` gloss tile
(`concrete_carved_gloss`), a `glass_gloss_tiles` set and a tinted carved gloss tile
(`concrete_carved_tinted_gloss`), plus four art-direction materials for the side rooms of the
`glossy-reflections-test` dev map (`concrete_satin`, `metal_polished`, `metal_fade_band`,
`concrete_tile_grout`), nine fixtures in all, each 16×16 with its `_s` sibling. Standard library only, no randomness;
siblings are untagged linear grey. Its test checks every byte. Run with
`python3 tools/gen_specular_texel_fixtures.py`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_specular_texel_fixtures.py`.

### `gen_scripted_run_fixtures.py`

Generates the maps, models and textures of the scripted-run capture fixtures
(`content/dev/maps/scripted-run-*.map`; `scripted-run.README.md` beside them says what
each is for). It imports three sibling modules, which are not entry points:
`scripted_run_maps.py` (the maps), `scripted_run_brushwork.py` (the brushes, rooms and
map file they are built of) and `scripted_run_assets.py` (the models and textures). The
output is committed; edit the modules, not the output. Run with
`python3 tools/gen_scripted_run_fixtures.py`; its test, which checks the committed files
against a fresh run, runs with
`python3 -m unittest discover -s tools/tests -p test_gen_scripted_run_fixtures.py`.

### `gen_see_through_fixtures.py`

Generates the see-through fixture textures in `content/dev/textures/test/`, RGBA bar lattices whose holes are
alpha 0: `metal_fence_cutout`, `grate_deep_cutout` with a height map, and `light_lattice_cutout` with a glow; and
glass at partial alpha: `glass_tank`, `glass_amber`, `glass_shots_pass`, and `glass_cracked` with a height map. The
`see-through-*` dev maps wear them. Standard library only, no randomness.
Its test checks every texel. Run with `python3 tools/gen_see_through_fixtures.py`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_see_through_fixtures.py`.

### `gen_impact_sprites.py`

Generates the sprites the engine's own effects draw, `core/textures/impact/{spark,dust,chip,blood}`, as grey
frames that each layer's `color` tints. Standard library only, no randomness. Run with
`python3 tools/gen_impact_sprites.py`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_impact_sprites.py`.

### `gen_dev_particle_sprites.py`

Generates the dev mod's own particle sprites, `content/dev/textures/{fire_puff,soot_puff,glow_puff,spark,molten_drop,bolt_scrap}`.
Standard library only, no randomness. Run with `python3 tools/gen_dev_particle_sprites.py`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_dev_particle_sprites.py`.

### `gen_particle_gallery_map.py`

Generates `particle-gallery.map`, the dev level where particle effects are judged, with the sign and dirt textures it
wears in `content/dev/textures/gallery/`. `particle_gallery_signs.py` draws those; `particle_gallery_quay.py` holds the
canal and market round the stations. Standard library only, no randomness.
Run with `python3 tools/gen_particle_gallery_map.py`; its tests run with
`python3 -m unittest discover -s tools/tests -p test_gen_particle_gallery_map.py`.

### `gen_see_through_maps.py`

Generates the `see-through-playtest` and `see-through-movers` dev maps, `see-through-floors` with the features of both
one to a floor, the `see-through-perf`, `see-through-units` and `see-through-movers-perf` measurement maps with an
opaque-textured twin of each, and the capture scenes of those six in `content/dev/maps/test-fixtures/`. Standard library
only, no randomness. Its test reads the maps back and checks that opaque brushes seal them, nothing overlaps, the walks
are walkable and no floor's lift shaft sees into a room. Run with `python3 tools/gen_see_through_maps.py`; its tests run
with `python3 -m unittest discover -s tools/tests -p test_gen_see_through_maps.py`. The brush and entity helpers are in
`see_through_brushes.py`. Each map to walk has its own module: `see_through_playtest.py`, `see_through_floors.py` and
`see_through_movers.py`.

### `gen_sky_perf_maps.py`

Writes `sky-perf` and `sky-perf-brick`, a room whose view is one face wearing the example sky and its twin wearing a
lit brick, and `sky-water`, that sky over still water, with their capture scenes and both textures. Run with `python3 tools/gen_sky_perf_maps.py`; its tests run
with `python3 -m unittest discover -s tools/tests -p test_gen_sky_perf_maps.py`.

### `measure_sky.py`

Times the sky's pass against that brick's on an idle machine: `--build` first, `--stills` for pictures.
`content/dev/maps/sky-perf.README.md` says how to read the figures. Its tests run with
`python3 -m unittest discover -s tools/tests -p test_measure_sky.py`.

### `measure_see_through.py`

Compiles and captures one measurement map and its opaque twin, and prints the GPU and CPU figures side by side:
`python3 tools/measure_see_through.py perf` or `units`. `content/dev/maps/see-through-perf.README.md` says what each
figure holds. Its tests run with `python3 -m unittest discover -s tools/tests -p test_measure_see_through.py`.

### `gen_dev_glyphs.py`

Generates the dev mod's placeholder input glyph art: one PNG per input name for
keyboard and mouse, Xbox, PlayStation, and Nintendo, drawn from shapes and a
small bitmap font. Standard library only (no Pillow). Run with `python3
tools/gen_dev_glyphs.py --out content/dev/ui/glyphs`.

### `blender_model_rebake.py`

Turns a downloaded high-poly source glTF (Sketchfab, Rodin, etc.) into an
engine-ready low-poly character/prop with a freshly baked texture atlas: joins
all mesh nodes into one, welds and Collapse-decimates to a target triangle
count, re-unwraps, and Cycles-bakes the diffuse albedo onto a single atlas. The
output satisfies the model loader's constraints (one mesh node, one material,
feet-at-origin, base-color-only — see `context/lib/resource_management.md` §7).

Requires Blender 4.5 LTS (headless). Run from the source glTF's own directory so
its `textures/` resolve:

```sh
blender --background --python tools/blender_model_rebake.py -- \
    <source.gltf> <out_atlas.png> <out.gltf> <atlas_res> <target_tris>
```

Then bake the atlas into the runtime `.prm` cache:

```sh
postretro bake-model-textures <out.gltf>
```

### `build_dev_viewmodels.py`

Rebuilds the first-person rifle and shared Exo Red arms from the two dev
`model.gltf` files. From the checkout root with Blender 5.3, run

```sh
blender -b --factory-startup --python-exit-code 1 -P tools/build_dev_viewmodels.py
```

The outputs are `cyberpunk_weapons/rifle/view.gltf` and `exo_red/arms.gltf`
under `content/dev/models/`, each with its own binary buffer. Both reuse the
textures and licences in their source directories. Keep the rifle placement
from `reference-rifle.ts` and set the arms' `positionFromCenter.up` to
`-0.25`. The fire clip cycles the slide, leaving the kick to the motion layer.
The left grip rides the magazine. The reload marks `mag_out` and `mag_in`
match `weapons/rifle_mag_out` and `weapons/rifle_mag_in`.

### `mutant_stagger.py`

After rebuilding `mixamo_brute`, or to retune the poses, run
`blender -b --factory-startup --python-exit-code 1 -P tools/mutant_stagger.py`
from the checkout root. The script adds the following clips to the library
shared by the mutant and cannon brute. Both models keep their existing rigs.
`content/dev/scripts/cannon-champion.ts` declares a state for each.

| Clip | Seconds | Playback |
| --- | ---: | --- |
| `knocked_back` | 0.8 | Once, from idle to the seated pose |
| `sit_dazed` | 1.2 | Loop while the marker lasts |
| `get_up` | 1.1 | Once, from the seated pose back to idle |
| `reveal_hold` | 1.8 | Loop in a low guard until the reveal |

### `mixamo_to_gltf.py`

Converts Mixamo FBXs to engine glTF: a rig plus clips into one character, or
clips into a shared library. Runs in headless Blender, which rejects ASCII FBX.
The script's docstring and `--help` cover every flag. Library and binding
contract: `docs/character-animation.md`.

```sh
# Build a library. The rig FBX sits inside the clip folder; none of its own
# animation enters the library. To add a clip, place its FBX there and rerun.
blender --background --python tools/mixamo_to_gltf.py -- \
    --input-dir clips/ --base rig.fbx --library \
    --output content/mymod/models/clip_libraries/mixamo_rifle/library.gltf

# Convert a character: mesh and skeleton only, bound to that library.
# The path is relative to --output, with forward slashes.
blender --background --python tools/mixamo_to_gltf.py -- \
    --input-dir trooper/ --base trooper.fbx \
    --clip-library ../clip_libraries/mixamo_rifle/library.gltf \
    --output content/mymod/models/trooper/model.gltf
```

A library keeps every bone the rig has; pass `--strip-face` to drop facial bones
its meshes lack. `--library` and `--clip-library` cannot be combined. Numbered
`mixamorig<N>:` prefixes normalize to `mixamorig:` in every mode, including
`--no-tag`.

To bind an already-exported character with no Blender run, stub `bpy` and
`mathutils`, import the script, and call `bind_gltf_to_clip_library(gltf_path,
clip_library)`. It strips clips, compacts the `.bin` and stamps the reference in
place. It also tags a numbered or untagged rig; a tagged canonical model keeps its
tags. `tools/tests/test_mixamo_to_gltf.py` shows the stubbing.

### `telemetry_reduce.py`

Summarizes one telemetry file written with `POSTRETRO_TELEMETRY=<path>` by the
engine, `prl-build`, or both appending to the same path. It joins the file per
run and per load: producer states and exit reason, bake stage durations, each
load's phase table, geometry install and matching bake, cancelled generations,
SH and lightmap miss buckets per level, CPU stage and GPU pass p50 and max
across timing windows, each crossing of a seamless seam (its load, its waits and
what held them, how it ended and what the swap cost), and camera-route playback
window figures with their pacing and cap, noting when the cap changed between
windows. A playback window counts frames over 33 ms, not
`playback_trace_reduce.py`'s budget.
Standard library only. Run with `python3 tools/telemetry_reduce.py
<file.jsonl>`, or add `--json` for the same summary as JSON. Its tests run with
`python3 -m unittest discover -s tools/tests -p test_telemetry_reduce.py`.
The crossings sit in `telemetry_parts/` beside it, which has no entry point of
its own.

### `playback_trace_reduce.py`

Joins a camera-route playback record (`--camera-route-report`) with a Metal
System Trace export of the same run. Each frame's drain and frame encoders
carry a `pr-frame <k> <site>` debug group (`<site>` is `lightmap`, `sh` or
`frame`), so the reducer attributes drain GPU time to the record row that
recorded it, and to its drain, never by time overlap. Marks from older builds carry no
site: those are classified by their command buffer's label, and work on a
buffer wgpu relabelled "(wgpu internal) Signal" makes that frame's drains read
`missing` and is reported apart as unattributed. Per frame it reports
the interval, lightmap and SH drain GPU time, and the cold and pool-growth
flags. Per run it reports interval p50, p95, max and frames over budget over
route frames, hold, no-draw and change-marked rows apart, drain GPU statistics
with warm, cold and pool-growth drains apart, and over-budget frames charged two
ways. A row's interval is the time the previous frame took, so an over-budget
row is charged that frame's drain, alone and with earlier drains still on the
GPU when it began. That start is bounded from the trace, so a drain ending
inside the bounds is listed as possibly in flight. A drain the trace holds only
in part, or that may have been in flight, reads `missing`, never a number, and
the run summary names which frames blanked how many readings.
Every GPU figure names the GPU clock from an `ioreg` poll joined by time, or
says it went unrecorded. Standard library only. Run with

```sh
python3 tools/playback_trace_reduce.py --record <run.playback.json> \
    --trace-dir <dir of exported tables, .xml or .xml.xz> \
    [--toc <toc.xml>] [--ioreg <poll log>]
```

The trace directory must hold two table exports, `metal-application-intervals`
and `metal-gpu-intervals`. The clock join also needs the export's table of
contents (`xctrace export --toc`): put it in the trace directory, or name it
with `--toc`. Without one, or with a start date that does not parse, the
clock is reported over the whole poll log, labelled with the reason.
`--budget-ms` sets the frame-interval budget (default 16.667 ms). By default
the over-budget and per-frame tables list only frames with a drain, or over
budget with one charged or missing; `--all-frames` lists every frame. Add
`--json` for the full summary. A malformed record, an unreadable table, or
a record no frame mark matches exits 2. The script's docstring defines the
join, matched frames and the over-budget charge. Recording a run, its trace and the poll on a
Mac: `docs/camera-routes.md` §"GPU time on a Mac".
Its `memory` mode needs no trace. It summarizes what used GPU and host memory
over one run from the run's memory window snapshots: per family p50 and peak,
per pool slack in physical bytes, host rows and `unattributed`, with the span
before the first row, hold-only windows and windows after a mid-run change
reported apart:

```sh
python3 tools/playback_trace_reduce.py memory --record <run.playback.json> \
    --events <telemetry.jsonl> --run <telemetry run id> [--samples <samples.jsonl>] [--json]
```

It reads the record only when the record names that telemetry run, refusing
an aborted one; otherwise it reads the run's own events and marks the summary
partial. The script's docstring defines the selection and the samples format.
Its tests run with
`python3 -m unittest discover -s tools/tests -p "test_playback_trace_*.py"`.

### `lightmap_walk_sweep.py`

Runs the lightmap residency walk measurement (an ignored engine-binary test)
once per value of one lever, such as `POSTRETRO_LIGHTMAP_WALK_SLICE_COUNT`,
saves each run's log, and tabulates late block-frames outside the stream wait,
holds and each walk's figure, then the median and range across the values. The
walk repeats exactly but swings widely between nearby lever values, so a
hypothesis is judged on the spread. Standard library only. Run with
`python3 -I tools/lightmap_walk_sweep.py --lever <ENV> --values a,b,c --prl
<level.prl> --out <dir>`; `--env K=V` fixes other levers, `--reads` picks the
read mode (default `completed`), `--cargo-prefix` wraps cargo, and
`--summarize-only` re-reads existing logs. Its tests run with
`python3 -m unittest discover -s tools/tests -p test_lightmap_walk_sweep.py`.

### `texture-tool/`

Rust PNG processor that writes a whole world-material bundle — diffuse, `_s`
specular, `_n` normal, and `_h` height (Surface Depth) — from one source image,
at a chosen size and quantization. Unlike the scripts above it is Cargo-built,
not Python:
`cargo run --release --manifest-path tools/texture-tool/Cargo.toml -- --help`.
Flags, spec profiles, and the batch-manifest format:
`tools/texture-tool/README.md`. Author-facing height-map guidance:
`docs/level_design.md` §Surface Depth.

### `scripts/`

Placeholder for future automation scripts (e.g. `new-mod.sh`, `new-level.sh`). See
`tools/scripts/README.md`.

## Requirements

Python 3.8+ for all standalone (non-Blender) scripts in this directory.

Install the third-party deps into a venv, from the repo root:

```sh
python3 -m venv .venv && source .venv/bin/activate
pip install -r tools/requirements.txt
```

(A `uv`-managed venv works the same way: `uv venv && uv pip install -r tools/requirements.txt`.)

Per-script deps:

| Script | Third-party deps |
| --- | --- |
| `gen_specular.py` | Pillow |
| `gen_normal.py` | Pillow, numpy (optional — see below) |
| `gen_emissive.py` | Pillow |
| `gen_sdf_shadow_fixture.py` | none (stdlib only) |
| `gen_scripted_run_fixtures.py` | Pillow |
| `gen_stress_map.py` | none (stdlib only) |
| `inspect_fbx_ascii.py` | none (stdlib only) |
| `telemetry_reduce.py` | none (stdlib only) |
| `playback_trace_reduce.py` | none (stdlib only) |

`playback_trace_reduce.py` is the entry point for the package beside it,
`playback_reduce/`: trace input, record validation, the join, the clock and the
text summary each sit in their own module, and memory mode's pool block sits
apart from its summary. The package is stdlib-only and has no entry point of
its own.

`gen_stress_map.py` imports nine sibling helper modules: `stress_environment.py`
(environment-volume shapes and particle emitters), `stress_zones.py` (zoned
layout for `--preset env-volumes`), `stress_street.py` (the street map for
`--preset street`), `stress_seam_pair.py` (two maps joined by a seamless seam,
for `--preset seam-pair`), `horde_seam_pair.py` (the same with 270 NPCs
behind an open seam, for `--preset horde-seam`), `oversized_seam_pair.py` (a
whole lit hall as the seam, for `--preset oversized-seam`),
`airlock_seam_pair.py` (a small airlock behind a fight, for `--preset
airlock-seam`), `puzzle_seam_pair.py` (a hallway round a jumping puzzle, for
`--preset puzzle-seam`) and `dock_seam_pair.py` (a platform that rides into a
dock, for `--preset dock-seam`). All are stdlib-only and are not entry points.
Beside the maps in `content/dev/maps/`, `stress-env-volumes.README.md`,
`stress-street.README.md`, `stress-seam.README.md`, `horde-seam.README.md`,
`oversized-seam.README.md`, `airlock-seam.README.md`, `puzzle-seam.README.md` and
`dock-seam.README.md` describe the fixtures.

The generator's tests run with the standard library:
`python3 -m unittest discover -s tools/tests -p test_gen_stress_map.py`, and
`-p 'test_*_seam_pair.py'` for the six seam pairs.

`gen_normal.py` imports `numpy` inside a `try`/`except`: if it's missing, the
script still runs but falls back to a flat/neutral normal map instead of the
Sobel-filtered one.

`blender_model_rebake.py`, `prop_to_gltf.py`, `mixamo_to_gltf.py`,
`extract_cyberpunk_weapons.py`, `mutant_stagger.py` and `build_dev_viewmodels.py` import Blender's
Python API. They run **inside Blender's bundled Python interpreter** (`blender
--background --python tools/<script>.py -- ...`), not a standalone
interpreter — nothing from `requirements.txt` needs to be pip-installed for
them.

### Invocation

```sh
python3 tools/gen_specular.py --input <path> --recursive
python3 tools/gen_normal.py   --input <path> --recursive
python3 tools/gen_emissive.py --input <path> --recursive
```

Pass `--help` to any generator for full option reference.

## Map compilation

Map compilation is handled exclusively by the in-tree `prl-build` crate
(`cargo run -p postretro-level-compiler -- input.map -o output.prl`). No external
toolchain is required.
