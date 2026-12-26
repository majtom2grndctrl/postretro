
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
