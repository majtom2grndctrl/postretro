# TrenchBroom v2026.2's own map code, run headless (2026-12-26)

Written by the run itself. Paths to `driver/`, `build`, logs and `*.back.map` name files that are not kept here: the driver links TrenchBroom's GPL code, so it is no part of this repository.

## Build
- `driver/CMakeLists.txt` compiles the unmodified sources of KdLib, TbBaseLib, TbElLib, TbFsLib, TbGlLib and TbMdlLib, plus TbGlLib's test-utils (`TestGl.cpp`, `TestUtils.cpp`: a GL interface that does nothing). g++ 13, ninja, -O1. No Qt, no vcpkg.
- apt: assimp, freeimage, tinyxml2, freetype, GL headers. conda-forge: fmt 11.2.0, miniz 3.1.2, stduuid 1.2.3. ctre, cpptrace and Catch2 were not needed.
- One hand-written stand-in: `deps/include/version/Version.h` (the version text). It shows only in the `// Generator:` line.
- Real game config: `games/Postretro` is a copy of `sdk/TrenchBroom`, loaded by TrenchBroom's `initializeGameManager`. Four load warnings per map come from postretro.fgd ("Unquoted float default value", lines 21, 140, 822, 934), none from a map.
- Two PNGs from `driver/mktex.py`; `test/absent` is a texture that is not found, on purpose.
- Rerun: `ninja -C build`, `build/tbdriver . A|C|D|E|F|drift N`, `driver/make_b.sh`, `driver/run_b.sh`, `driver/run_d2.sh`, `python3 driver/compare.py maps/C`.

## Same functions as the editor
Value typed: `setEntityProperty`. Lock box: `setProtectedEntityProperty`. "Add protected property": `setEntityProperty(…, "", true)`. `openGroup`/`closeGroup`, `duplicateSelectedNodes`, `createLinkedDuplicate`, `separateSelectedLinkedGroups`, `groupSelectedNodes`, `renameSelectedGroups`, `translateSelection`, `rotateSelection` (centre from the grid's reference point), `flipSelection`, `Map::saveAs`, `Map::loadMap`. The widgets themselves were not run.

## A. Protected keys: `maps/A`, table `maps/A/results.tsv`
178 cases: every one of the 8 sets of copies that protect `light`, protected in the file or in the editor, edits 1, 2, 3, 1 then 2, 2 then 1, both formats; and 9 sequences per format. In every case the unprotected `_falloff_range`, set in the same transaction, reached all three copies, and the reload equalled memory. Both formats and both ways of protecting agree.
Start 300/300/300; edit of copy 1 writes 410, of copy 2 writes 420.

| Protected in | change 1 | change 2 | change 1, then 2 |
|---|---|---|---|
| none (control) | 410/410/410 | 420/420/420 | 420/420/420 |
| all | 410/300/300 | 300/420/300 | 410/420/300 |
| 1 only | 410/300/300 | 300/420/420 | 410/420/420 |
| 2 only | 410/300/410 | 300/420/300 | 410/420/410 |
| 1 and 2 | 410/300/300 | 300/420/300 | 410/420/300 |

Sequences (`A_*_editor_seq_*`):
- change 1, then protect 1: 410/410/410.
- change 1, then protect 2, then change 2: 410/420/410. This gives the owner's picture.
- protect 1, change 1, unprotect 1: 300/300/300. Unprotecting takes the linked value back; the change is lost.
- protect 1, then Create Linked Duplicate: the new copies carry the list. All protected, 410/300/300.
- undo and redo, separate transactions, copy selected but not opened: no difference.
- key `label`, "Add property" on copy 1: a/a/a. "Add protected property" on copy 1: only copy 1 has the key.

## B. Our tool's maps: `maps/B`, logs `make.log`, `run.log`
Input: room, layer `lighting`, `lamp` with an inner group `bulb`, `clone --linked` twice, then one copy turned 90 and one mirrored by the tool.
- Load and save, no edit: no map warning, no issue in the issue browser. The diff is the Generator line and `// brush N` comments, which TrenchBroom writes before every brush and our tool does not. Every other line is equal, link ids and face numbers included.
- Edit copy 2 (light, a brush raised): all three follow, each in its own place. `_tb_id` of the inner groups in the copies written to changes (2, 6 became 10, 11).
- Edit in the inner group of copy 3 (mirrored): all three inner groups follow.

## C. Prefab-shaped instances: `maps/C`, full table `maps/C/compare.md`

## standard

| file C_… | name kept | transformation (rows 1-3) | point, worst | faces not equal at 1/64 | corner, worst | faces out of order / with points 2,3 swapped | rotation, scale, offset off after TrenchBroom carries it back, by texture | texels, worst | origin, worst | keys changed |
|---|---|---|---|---|---|---|---|---|---|---|
| duplicate [1] | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | absent: 0, 0, 0; grid64: 0, 0, 4e-06; wide128x32: 0, 0, 0 | 2.3e-05 | 0 | light.light: 300 -> 450 |
| duplicate [2] | yes | 1 0 0 256 0 1 0 384 0 0 1 32 | 0 | 0/18 | 6.4e-14 | 0 / 0 | absent: 0, 0, 0; grid64: 0, 0, 0; wide128x32: 0, 0, 0 | 3.4e-05 | 0 | - |
| linked-rot45-edit-other [1] | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | absent: 0, 0, 0; grid64: 0, 0, 4e-06; wide128x32: 0, 0, 0 | 2.3e-05 | 0 | light.light: 300 -> 450 |
| linked-rot45-edit-other [2] | yes | 0.707107 -0.707107 0 320 0.707107 0.707107 0 357.49 0 0 1 32 | 1.1e-13 | 0/18 | 2.7e-12 | 9 / 0 | absent: 0, 0, 0; grid64: 8e-06, 0.053, 5.7; wide128x32: 0, 0.029, 1.4 | 37 | 0.00032 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.light: 300 -> 450<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| mirror-x | yes | -1 0 0 368 0 1 0 128 0 0 1 32 | 0 | 0/18 | 7.8e-14 | 6 / 18 | absent: 0, 0, 0; grid64: 0, 0, 6e-05; wide128x32: 0, 0, 0 | 4.4e-05 | 0 | prop_mesh.angles: absent -> 0 180 0<br>kinematic_waypoint.angle: absent -> 180<br>light.mangle: 30 -45 0 -> 150 -45 0 |
| move-offgrid | yes | 1 0 0 269.37 0 1 0 120.877 0 0 1 32.55 | 1.4e-14 | 0/18 | 6.4e-14 | 0 / 0 | absent: 0, 0, 0; grid64: 0, 0, 4e-06; wide128x32: 0, 0, 0 | 4.9e-05 | 1.4e-14 | - |
| move16-lockoff | yes | 1 0 0 272 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | - | 28 | 0 | - |
| move16 | yes | 1 0 0 272 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | absent: 0, 0, 0; grid64: 0, 0, 4e-06; wide128x32: 0, 0, 0 | 4e-05 | 0 | - |
| regroup-inside-then-rot45 | yes | 0.707107 -0.707107 0 320 0.707107 0.707107 0 101.49 0 0 1 32 | 5.7e-14 | 0/18 | 2e-12 | 8 / 0 | absent: 0, 0, 0; grid64: 8e-06, 0.053, 5.7; wide128x32: 0, 0.029, 1.4 | 37 | 0.00032 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| regroup-inside | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | absent: 0, 0, 0; grid64: 0, 0, 4e-06; wide128x32: 0, 0, 0 | 2.3e-05 | 0 | - |
| rot45-far577-x8 | yes | 1 6.66134e-16 0 256 -6.66134e-16 1 0 128 0 0 1 32 | 4.5e-13 | 0/18 | 5e-13 | 0 / 0 | absent: 0, 0.0035, 0.23; grid64: 8e-06, 0.25, 20; wide128x32: 0, 0.12, 5.2 | 36 | 0.005 | prop_mesh.angles: absent -> 0 0 0<br>kinematic_waypoint.angle: absent -> 0 |
| rot45-far577-xyz-x8 | yes | -0.140165 0.463388 0.875 901.189 0.519607 -0.71783 0.463388 -124.784 0.84283 0.519607 -0.140165 -468.538 | 0.00087 | 0/18 | 0.054 | 12 / 0 | absent: 0, 0.29, 0.45; grid64: 0.0023, 0.12, 11; wide128x32: 0, 0.29, 11 | 19 | 0.0029 | prop_mesh.angles: absent -> -56 106 105<br>kinematic_waypoint.angle: absent -> 145<br>light.mangle: 30 -45 0 -> -154 54 4 |
| rot45-far577 | yes | 0.707107 -0.707107 0 488.999 0.707107 0.707107 0 -306.51 0 0 1 32 | 0.00087 | 0/18 | 0.063 | 9 / 0 | absent: 0, 0.00087, 0.056; grid64: 8e-06, 0.053, 5.7; wide128x32: 0, 0.029, 1.4 | 37 | 0.00062 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| rot45-own-x | yes | 1 0 0 256 0 0.707107 -0.707107 192 0 0.707107 0.707107 5.49033 | 2.8e-14 | 0/18 | 1e-12 | 8 / 0 | absent: 0, 0, 0; grid64: 2.1e-05, 0.039, 3.9; wide128x32: 0, 6e-08, 4e-06 | 25 | 0.00032 | prop_mesh.angles: absent -> 0 0 45<br>kinematic_waypoint.angle: absent -> 0<br>light.mangle: 30 -45 0 -> 51 -14 39 |
| rot45-own | yes | 0.707107 -0.707107 0 320 0.707107 0.707107 0 101.49 0 0 1 32 | 5.7e-14 | 0/18 | 2e-12 | 8 / 0 | absent: 0, 0, 0; grid64: 8e-06, 0.053, 5.7; wide128x32: 0, 0.029, 1.4 | 37 | 0.00032 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| rot90 | yes | 6.12323e-17 -1 0 384 1 6.12323e-17 0 128 0 0 1 32 | 0 | 0/18 | 6.4e-14 | 12 / 0 | absent: 0, 0, 0; grid64: 0, 0, 0; wide128x32: 0, 0, 0 | 2.7e-05 | 0 | prop_mesh.angles: absent -> 0 90 0<br>kinematic_waypoint.angle: absent -> 90<br>light.mangle: 30 -45 0 -> 120 -45 0 |
| separate-1-of-3 [1] | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | grid64: 0, 0, 4e-06; wide128x32: 0, 0, 0; absent: 0, 0, 0 | 2.3e-05 | 0 | light.light: 300 -> 450 |
| separate-1-of-3 [2] | yes | 1 0 0 256 0 1 0 384 0 0 1 32 | 0 | 0/18 | 6.4e-14 | 0 / 0 | grid64: 0, 0, 0; wide128x32: 0, 0, 0; absent: 0, 0, 0 | 3.4e-05 | 0 | light.light: 300 -> 450<br>kinematic_waypoint.name: w1 -> sep |
| separate-1-of-3 [3] | yes | 1 0 0 256 0 1 0 640 0 0 1 32 | 0 | 0/18 | 2.1e-13 | 0 / 0 | grid64: 0, 0, 0; wide128x32: 0, 0, 0; absent: 0, 0, 0 | 5.6e-05 | 0 | light.light: 300 -> 450 |

## valve

| file C_… | name kept | transformation (rows 1-3) | point, worst | faces not equal at 1/64 | corner, worst | faces out of order / with points 2,3 swapped | axis, worst | offset, worst (mod size) | offsets not equal at 1/64 | scale | rotation field | texels, worst | origin, worst | keys changed |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| duplicate [1] | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | 0 | 3e-05 | 0 | 0 | 90 | 3e-05 | 0 | light.light: 300 -> 450 |
| duplicate [2] | yes | 1 0 0 256 0 1 0 384 0 0 1 32 | 0 | 0/18 | 6.4e-14 | 0 / 0 | 0 | 3.3e-05 | 0 | 0 | 180 | 3.3e-05 | 0 | - |
| linked-rot45-edit-other [1] | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | 0 | 3e-05 | 0 | 0 | 180 | 3e-05 | 0 | light.light: 300 -> 450 |
| linked-rot45-edit-other [2] | yes | 0.707107 -0.707107 0 320 0.707107 0.707107 0 357.49 0 0 1 32 | 1.1e-13 | 0/18 | 2.7e-12 | 9 / 0 | 1e-16 | 3e-05 | 0 | 0 | 180 | 3e-05 | 0.00032 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.light: 300 -> 450<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| mirror-x | yes | -1 0 0 368 0 1 0 128 0 0 1 32 | 0 | 0/18 | 7.8e-14 | 6 / 18 | 0 | 4.4e-05 | 0 | 0 | 180 | 4.4e-05 | 0 | prop_mesh.angles: absent -> 0 180 0<br>kinematic_waypoint.angle: absent -> 180<br>light.mangle: 30 -45 0 -> 150 -45 0 |
| move-offgrid | yes | 1 0 0 269.37 0 1 0 120.877 0 0 1 32.55 | 1.4e-14 | 0/18 | 6.4e-14 | 0 / 0 | 0 | 5e-05 | 0 | 0 | 180 | 5e-05 | 1.4e-14 | - |
| move16-lockoff | yes | 1 0 0 272 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | 0 | 28 | 14 | 0 | 90 | 28 | 0 | - |
| move16 | yes | 1 0 0 272 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | 0 | 4.3e-05 | 0 | 0 | 180 | 4.3e-05 | 0 | - |
| regroup-inside-then-rot45 | yes | 0.707107 -0.707107 0 320 0.707107 0.707107 0 101.49 0 0 1 32 | 5.7e-14 | 0/18 | 2e-12 | 8 / 0 | 1e-16 | 5e-05 | 0 | 0 | 180 | 5e-05 | 0.00032 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| regroup-inside | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | 0 | 3e-05 | 0 | 0 | 90 | 3e-05 | 0 | - |
| rot45-far577-x8 | yes | 1 6.66134e-16 0 256 -6.66134e-16 1 0 128 0 0 1 32 | 4.5e-13 | 0/18 | 5e-13 | 0 / 0 | 3e-16 | 0.00034 | 0 | 0 | 162.8 | 0.00034 | 0.005 | prop_mesh.angles: absent -> 0 0 0<br>kinematic_waypoint.angle: absent -> 0 |
| rot45-far577-xyz-x8 | yes | -0.140165 0.463388 0.875 901.189 0.519607 -0.71783 0.463388 -124.784 0.84283 0.519607 -0.140165 -468.538 | 0.00087 | 0/18 | 0.054 | 12 / 0 | 4e-16 | 0.00013 | 0 | 0 | 169.1 | 0.00013 | 0.0029 | prop_mesh.angles: absent -> -56 106 105<br>kinematic_waypoint.angle: absent -> 145<br>light.mangle: 30 -45 0 -> -154 54 4 |
| rot45-far577 | yes | 0.707107 -0.707107 0 488.999 0.707107 0.707107 0 -306.51 0 0 1 32 | 0.00087 | 0/18 | 0.063 | 9 / 0 | 1e-16 | 4.9e-05 | 0 | 0 | 180 | 4.9e-05 | 0.00062 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| rot45-own-x | yes | 1 0 0 256 0 0.707107 -0.707107 192 0 0.707107 0.707107 5.49033 | 2.8e-14 | 0/18 | 1e-12 | 8 / 0 | 1e-16 | 2.9e-05 | 0 | 0 | 180 | 2.9e-05 | 0.00032 | prop_mesh.angles: absent -> 0 0 45<br>kinematic_waypoint.angle: absent -> 0<br>light.mangle: 30 -45 0 -> 51 -14 39 |
| rot45-own | yes | 0.707107 -0.707107 0 320 0.707107 0.707107 0 101.49 0 0 1 32 | 5.7e-14 | 0/18 | 2e-12 | 8 / 0 | 1e-16 | 5e-05 | 0 | 0 | 180 | 5e-05 | 0.00032 | prop_mesh.angles: absent -> 0 45 0<br>kinematic_waypoint.angle: absent -> 45<br>light.mangle: 30 -45 0 -> 75 -45 0 |
| rot90 | yes | 6.12323e-17 -1 0 384 1 6.12323e-17 0 128 0 0 1 32 | 0 | 0/18 | 6.4e-14 | 12 / 0 | 0 | 2.5e-05 | 0 | 0 | 180 | 2.5e-05 | 0 | prop_mesh.angles: absent -> 0 90 0<br>kinematic_waypoint.angle: absent -> 90<br>light.mangle: 30 -45 0 -> 120 -45 0 |
| separate-1-of-3 [1] | yes | 1 0 0 256 0 1 0 128 0 0 1 32 | 0 | 0/18 | 8e-14 | 0 / 0 | 0 | 3e-05 | 0 | 0 | 90 | 3e-05 | 0 | light.light: 300 -> 450 |
| separate-1-of-3 [2] | yes | 1 0 0 256 0 1 0 384 0 0 1 32 | 0 | 0/18 | 6.4e-14 | 0 / 0 | 0 | 3.3e-05 | 0 | 0 | 180 | 3.3e-05 | 0 | light.light: 300 -> 450<br>kinematic_waypoint.name: w1 -> sep |
| separate-1-of-3 [3] | yes | 1 0 0 256 0 1 0 640 0 0 1 32 | 0 | 0/18 | 2.1e-13 | 0 / 0 | 0 | 6.5e-05 | 0 | 0 | 180 | 6.5e-05 | 0 | light.light: 300 -> 450 |

`compare.py` matches faces by their points (TrenchBroom re-sorts them). "Points 2, 3 swapped" is the mirror's reversal. Standard numbers are compared after TrenchBroom's own transform by the inverse (`*.back.map`). In `linked-rot45-edit-other` the box was raised by 16 in the other copy, and the original is raised likewise.

Extra (`maps/E`, `run.log`, `compare.md`): lock off, one of two linked copies moved: textures stay locked. Lock off, only copy: 28 texels off (`C_move16-lockoff_*`). Duplicate renews inner link ids. Scaling one linked copy keeps the link.

### Origins of point entities (`maps/E/run.log`)
Saved with six significant digits, so the step is 0.001 below 1000, 0.01 below 10000, 0.1 beyond. After one 45 about the group's own centre, carried back: off by 0.0006 near x 600, 0.0024 near 5300, 0.0321 near 20300 (rounds to another 1/64 step).

### Drift (`maps/C/drift.log`, 20,000 brushes a row, TrenchBroom's `Brush::transform`)
| row | worst corner | brushes with a corner past 1/128 | worst stated point | brushes whose stated points round to other 1/64 steps | failed brushes |
|---|---|---|---|---|---|
| box, one 45 about a far pivot, z | 0.3465 | 1.84% | 0.00123 | 0.00% | 0+0 |
| box, eight 45, any axis, far pivots | 0.8643 | 15.12% | 0.00126 | 0.00% | 0+0 |
| box, forty 45, any axis, far pivots | 1.1846 | 67.26% | 0.00171 | 0.00% | 0+0 |
| cylinder 8-16 sides, two 45, any axis, own centre | 0.0183 | 0.17% | 0.00118 | 0.10% | 0+0 |
| cylinder 8-16 sides, eight 45, any axis, own centre | 0.0279 | 0.93% | 0.00168 | 0.86% | 0+0 |
64 cube at the origin, 45 about 577 0 0: a corner moves 0.0614 (largest single axis 0.0546)

An early run of this table matched faces by place, reported stated points 513 units off, and was thrown away: a transform re-sorts a brush's faces.

## D. Names and links: `maps/D`, `run.log`, `run2.log`, and the nolink part of `maps/B/run.log`
- `prefab:lamp@a1b2c3d4e`, `hall lamp` and a name ending in a blank on three linked copies: all kept through sync, save and reload.
- A trailing `\` is dropped on save. A blank name saves, and the reload then drops the group with an error and puts its members in the default layer; the dialog refuses blank names and `"` (read in source, not run).
- Inner plain groups with no link id: load gives the inner group of every copy the same new id, and leaves its transformation at identity. An edit inside the inner group of copy 2 then puts ALL inner groups at copy 2's place in the world (`D_inner-nolink_edit-inner2_*`: bulbs at 184 136 96 and 392 136 96 both land on 296 168 96). If an outer edit comes first, that sync gives the inner groups transformations relative to each other and the inner edit lands right (`D_inner-nolink_outer-then-inner_*`).
- Copy 2 lacks a member: "Could not restore linked groups: Inconsistent linked group structure". All three copies get ids of their own and lose their transformation, the two that match included (`D_mismatch_*`). The inner groups keep their shared id.

## F. Prefab files, and instances of them: `maps/F` (added later the same day)
`F_door.prefab_*` is a prefab as a file: a group `leaf` (door, two waypoints, lamp, switch scoped to its group, and a group `knob` inside it), then a frame, a slope, a spot light with a `mangle` and a `player_spawn` loose, and a worldspawn `message`. `F_bulb.prefab_*` is one light. The instances start from `F_door-placed_*`, those contents as one group moved by 256 128 32. The versions in the names are made up.
- The prefab file loaded and saved with no edit is byte for byte the same, in both formats (not kept twice). `F_door.prefab-layered_*` has the frame moved to a layer.
- `move16`, `rot90`, `rot45`, `rot45-back`, `mirror-x`, `rot45-at-5300` and `separate-1-of-3` hold no other edit. Carried back, all 30 faces state their points at the same 1/64, and every Valve texture is within 4e-05 texels. A turn at 45 costs Standard up to 9.5 texels, and the turn back leaves 1.4. Origins are off by 0.0034 at most, at 5,300 units.
- A turn or mirror gives `player_spawn` an `angles` and each waypoint an `angle`, which stay as `0 0 0` and `0` after the turn back.
- `linked-leaf-renamed`: the leaf of copy 2 renamed `left_leaf`, then `_falloff_range` set in the leaf of copy 1. The value reaches both copies; the names stay `leaf` and `left_leaf`.
- `linked-rot45-leaf-edited`: an edit in the leaf of one copy reaches the leaf of the turned one, in its own place.
- `separate-1-of-3`: Separate and no other edit. The three leaves still share one link id.
- `light-protected-rot45`: `light` protected in both linked copies, 300 and 450.

## Driver review
Every edit opens the group (checked), selects one entity, and runs in a transaction. Every sync case has a witness key that crossed, and unprotected controls cross too. In-program checks failed: 0 in every run.

## Not run
Qt widgets and clicks, the lock box's visibility rule, the rename dialog.
