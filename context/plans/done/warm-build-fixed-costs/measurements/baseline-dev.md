# baseline-dev

```
label: baseline-dev
mode: m1 (exact=0 dumps=1)
date: 2026-12-04 02:33:38 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-baseline/bin/dev
prl-build sha256: a63c07beae4ac41a2e734dd904ff8fee42851955b5a634af9dafa8453ccb8be9
repo HEAD: 638146b34
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 8.16 9.83 8.25
```

## campaign-test

Edits: light: entity 30 "light" +10; brush: entity 0 brush 72 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Parsing | 0.04 | 0.04 | 0.04 | 0.05 |
| Partitioning | 0.05 | 0.05 | 0.05 | 0.05 |
| DataScript | 0.09 | 0.05 | 0.05 | 0.05 |
| Visibility | 0.01 | 0.01 | 0.01 | 0.01 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.85 | 0.00 | 0.00 | 0.86 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.10 | 0.09 | 0.10 | 0.10 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 20.47 | 0.57 | 18.31 | 18.35 |
| Delta SH Bake | 0.80 | 0.15 | 0.17 | 0.17 |
| Direct SH Bake | 0.84 | 0.72 | 0.79 | 0.82 |
| Animated Direct SH Bake | 0.12 | 0.08 | 0.08 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.12 | 0.07 | 0.07 | 0.11 |
| Mover Pose Light | 0.08 | 0.06 | 0.07 | 0.07 |
| Billboard Direct Scatter Bake | 0.17 | 0.12 | 0.13 | 0.16 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Mover Probe Shadows | 0.06 | 0.06 | 0.06 | 0.06 |
| Atlas Preparation | 0.38 | 0.36 | 0.36 | 0.36 |
| Cell Residency Set | 0.02 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 14.99 | 0.02 | 5.56 | 7.28 |
| · TexelSteps | 0.58 | 0.00 | 0.36 | 0.45 |
| ShadowmaskAtlas | 3.01 | 0.00 | 1.56 | 1.92 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 3.96 | 0.32 | 0.31 | 1.18 |
| · TexelSteps | 0.30 | 0.00 | 0.00 | 0.00 |
| Mover Anim Shadows | 0.45 | 0.20 | 0.20 | 0.43 |
| TextureMips | 0.01 | 0.00 | 0.01 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.33 | 0.26 | 0.31 | 0.32 |
| ClusterDirectory | 0.05 | 0.05 | 0.04 | 0.04 |
| Packing | 0.82 | 0.63 | 0.85 | 0.80 |
| SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| **Total** | 49.00 | 5.01 | 30.30 | 34.44 |
| **Σ top-level (bounds in Packing)** | 47.84 | 3.92 | 29.15 | 33.30 |
| **residual (Total − Σ)** | 1.16 | 1.09 | 1.15 | 1.14 |
| **residual rounding (±)** | 0.160 | 0.160 | 0.160 | 0.160 |
| **Σ top-level as printed** | 47.84 | 3.92 | 29.15 | 33.30 |
| **wall (time)** | 49.08 | 5.07 | 30.36 | 34.52 |
| **peak RSS** | 1321 MiB | 821 MiB | 1071 MiB | 1472 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 14 |  | 7 of 14 | 6 of 14 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13 |  | 0,2,3,6,7,9,10 | 0,1,2,3,4,5,6,7 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 14 |  | 7 of 14 | 6 of 14 |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 29293 |
| **SH patch rays re-evaluated / of** | 0 / 6714368 |  | 6714368 / 6714368 | 6685651 / 6714944 |
| **SH patch rays also traced** | 6714368 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 44128 |
| **SH probe rays re-evaluated / of** | 0 / 15892224 |  | 15892224 / 15892224 | 15846560 / 15890688 |
| **SH probe rays also traced** | 15892224 |  |  |  |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 7 of 14 (0,2,3,6,7,9,10) | 5 (0,2,3,6,7; 28 charts) | 2 | 7 of 14 | 1 (7) |
| brush | 8 of 14 (0,1,2,3,4,5,6,7) | 2 (0,2; 10 charts) | 6 | 8 of 14 | 2 (0,2) |

### Exactness (cmp)

```
noop vs cold: identical (113531547 / 113531547 bytes)
dump-base vs cold: identical (113531547 / 113531547 bytes)
dump-light vs light: identical (113540299 / 113540299 bytes)
dump-brush vs brush: identical (113522262 / 113522262 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 104912 samples), 0 re-evaluated of 6714368; also traced: 6714368 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 0 re-evaluated of 15892224; also traced: 15892224 for no baseline record; 0 changed triangles; chunks 2606 written, 0 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 14 layer(s) hit
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 104912 samples), 6714368 re-evaluated of 6714368; probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 15892224 re-evaluated of 15892224; 0 changed triangles; chunks 0 written, 2606 carried
  shadowmask_atlas miss
  shadowmask layer: 7 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 7 of 14 layer(s) hit
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 29293 re-traced (re-trace set, 8799 of 104921 samples), 6685651 re-evaluated of 6714944; probe rays 44128 re-traced (re-trace set, 15312 of 62073 samples), 15846560 re-evaluated of 15890688; 32 changed triangles; chunks 790 written, 1816 carried
  shadowmask_atlas miss
  shadowmask layer: 6 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 6 of 14 layer(s) hit
```

</details>

## e24-environment-test

Edits: light: entity 14 "light" +10; brush: entity 0 brush 34 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.03 | 0.02 | 0.02 | 0.02 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.15 | 0.00 | 0.00 | 0.15 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.03 | 0.03 | 0.03 | 0.03 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 2.05 | 0.11 | 1.41 | 1.48 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 0.10 | 0.07 | 0.08 | 0.09 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.14 | 0.05 | 0.06 | 0.10 |
| Billboard Direct Scatter Bake | 0.04 | 0.01 | 0.02 | 0.03 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Atlas Preparation | 0.17 | 0.17 | 0.18 | 0.18 |
| Cell Residency Set | 0.01 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 15.16 | 0.02 | 7.20 | 10.69 |
| · TexelSteps | 2.13 | 0.00 | 1.62 | 1.95 |
| ShadowmaskAtlas | 3.89 | 0.00 | 3.24 | 3.71 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.35 | 0.02 | 0.34 | 0.34 |
| ClusterDirectory | 0.00 | 0.00 | 0.00 | 0.00 |
| Packing | 0.31 | 0.14 | 0.29 | 0.29 |
| SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| **Total** | 22.97 | 1.16 | 13.41 | 17.67 |
| **Σ top-level (bounds in Packing)** | 22.50 | 0.69 | 12.93 | 17.18 |
| **residual (Total − Σ)** | 0.47 | 0.47 | 0.48 | 0.49 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 22.50 | 0.69 | 12.93 | 17.18 |
| **wall (time)** | 23.03 | 1.18 | 13.47 | 17.73 |
| **peak RSS** | 936 MiB | 294 MiB | 826 MiB | 897 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 7 |  | 0 of 7 | 0 of 7 |
| **lightmap layers missed** | 0,1,2,3,4,5,6 |  | 0,1,2,3,4,5,6 | 0,1,2,3,4,5,6 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 7 |  | 0 of 7 | 0 of 7 |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 85709 |
| **SH patch rays re-evaluated / of** | 0 / 3090304 |  | 3090304 / 3090304 | 3008819 / 3094528 |
| **SH patch rays also traced** | 3090304 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 68334 |
| **SH probe rays re-evaluated / of** | 0 / 5969408 |  | 5969408 / 5969408 | 5901074 / 5969408 |
| **SH probe rays also traced** | 5969408 |  |  |  |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 7 of 7 (0,1,2,3,4,5,6) | 5 (1,2,3,4,6; 47 charts) | 2 | 7 of 7 | 0 () |
| brush | 7 of 7 (0,1,2,3,4,5,6) | 1 (6; 95 charts) | 6 | 7 of 7 | 1 (6) |

### Exactness (cmp)

```
noop vs cold: identical (14980736 / 14980736 bytes)
dump-base vs cold: identical (14980736 / 14980736 bytes)
dump-light vs light: identical (15023655 / 15023655 bytes)
dump-brush vs brush: identical (14985694 / 14985694 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 48286 samples), 0 re-evaluated of 3090304; also traced: 3090304 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 0 re-evaluated of 5969408; also traced: 5969408 for no baseline record; 0 changed triangles; chunks 1037 written, 0 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 48286 samples), 3090304 re-evaluated of 3090304; probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 5969408 re-evaluated of 5969408; 0 changed triangles; chunks 0 written, 1037 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 85709 re-traced (re-trace set, 5828 of 48352 samples), 3008819 re-evaluated of 3094528; probe rays 68334 re-traced (re-trace set, 2854 of 23318 samples), 5901074 re-evaluated of 5969408; 90 changed triangles; chunks 252 written, 785 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
```

</details>

## stress-street

Edits: light: entity 3 "light" +10; brush: entity 2 brush 1 +1 z

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Parsing | 0.62 | 0.65 | 0.63 | 0.63 |
| Partitioning | 0.40 | 0.44 | 0.41 | 0.40 |
| DataScript | 0.06 | 0.06 | 0.05 | 0.05 |
| Visibility | 0.05 | 0.05 | 0.05 | 0.06 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.02 | 0.01 | 0.02 |
| Cell Visibility | 0.10 | 0.01 | 0.00 | 0.10 |
| NavMesh | 0.06 | 0.01 | 0.01 | 0.06 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.13 | 0.12 | 0.12 | 0.12 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 21.62 | 0.73 | 13.79 | 13.88 |
| Delta SH Bake | 0.33 | 0.09 | 0.09 | 0.09 |
| Direct SH Bake | 1.17 | 0.78 | 0.74 | 0.76 |
| Animated Direct SH Bake | 0.08 | 0.08 | 0.07 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.45 | 0.15 | 0.16 | 0.18 |
| Billboard Direct Scatter Bake | 0.35 | 0.15 | 0.16 | 0.18 |
| ChunkLightList | 0.05 | 0.01 | 0.09 | 0.05 |
| Atlas Preparation | 1.45 | 1.91 | 1.86 | 1.91 |
| Cell Residency Set | 4.99 | 0.06 | 0.06 | 0.27 |
| Lightmap Bake | 87.89 | 0.06 | 7.37 | 13.26 |
| · TexelSteps | 1.83 | 0.00 | 0.51 | 0.59 |
| ShadowmaskAtlas | 9.46 | 0.02 | 2.28 | 2.32 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 1.27 | 0.09 | 0.08 | 0.28 |
| · TexelSteps | 0.06 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.07 | 0.07 | 0.07 | 0.06 |
| Packing | 2.84 | 1.40 | 2.68 | 2.65 |
| SH bound | 0.12 | 0.12 | 0.12 | 0.12 |
| Lightmap bound | 0.10 | 0.10 | 0.10 | 0.10 |
| **Total** | 136.16 | 9.74 | 33.56 | 40.13 |
| **Σ top-level (bounds in Packing)** | 133.47 | 6.98 | 30.80 | 37.43 |
| **residual (Total − Σ)** | 2.69 | 2.76 | 2.76 | 2.70 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 133.69 | 7.20 | 31.02 | 37.65 |
| **wall (time)** | 136.25 | 9.82 | 33.67 | 40.24 |
| **peak RSS** | 1571 MiB | 1080 MiB | 1551 MiB | 1544 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 44 |  | 35 of 44 | 35 of 44 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43 |  | 20,24,25,26,27,32,33,34,35 | 20,24,25,26,27,32,33,34,35 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 44 |  | 35 of 44 | 35 of 44 |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 4685 |
| **SH patch rays re-evaluated / of** | 0 / 19887232 |  | 19887232 / 19887232 | 19882547 / 19887232 |
| **SH patch rays also traced** | 19887232 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 1158 |
| **SH probe rays re-evaluated / of** | 0 / 61389312 |  | 61389312 / 61389312 | 61388154 / 61389312 |
| **SH probe rays also traced** | 61389312 |  |  |  |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 9 of 44 (20,24,25,26,27,32,33,34,35) | 8 (20,25,26,27,32,33,34,35; 236 charts) | 1 | 9 of 44 | 0 () |
| brush | 9 of 44 (20,24,25,26,27,32,33,34,35) | 1 (33; 42 charts) | 8 | 9 of 44 | 1 (33) |

### Exactness (cmp)

```
noop vs cold: identical (127252866 / 127252866 bytes)
dump-base vs cold: identical (127252866 / 127252866 bytes)
dump-light vs light: identical (127339626 / 127339626 bytes)
dump-brush vs brush: identical (127252681 / 127252681 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 310738 samples), 0 re-evaluated of 19887232; also traced: 19887232 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 0 re-evaluated of 61389312; also traced: 61389312 for no baseline record; 0 changed triangles; chunks 7346 written, 0 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 44 layer(s) hit
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 310738 samples), 19887232 re-evaluated of 19887232; probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 61389312 re-evaluated of 61389312; 0 changed triangles; chunks 0 written, 7346 carried
  shadowmask_atlas miss
  shadowmask layer: 35 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 35 of 44 layer(s) hit
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 4685 re-traced (re-trace set, 814 of 310738 samples), 19882547 re-evaluated of 19887232; probe rays 1158 re-traced (re-trace set, 827 of 239802 samples), 61388154 re-evaluated of 61389312; 44 changed triangles; chunks 311 written, 7035 carried
  shadowmask_atlas miss
  shadowmask layer: 35 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 35 of 44 layer(s) hit
```

</details>

## stress-warren-crates

Edits: light: entity 3 "light" +10; brush: entity 0 brush 557 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Parsing | 0.24 | 0.25 | 0.25 | 0.25 |
| Partitioning | 0.32 | 0.31 | 0.31 | 0.32 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.04 | 0.04 | 0.04 | 0.04 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.02 | 0.00 | 0.00 | 0.02 |
| NavMesh | 1.64 | 0.01 | 0.00 | 1.66 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.21 | 0.15 | 0.17 | 0.15 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 70.96 | 3.16 | 41.19 | 42.90 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 2.49 | 2.10 | 2.13 | 2.16 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 1.28 | 0.46 | 0.55 | 0.66 |
| Billboard Direct Scatter Bake | 0.51 | 0.22 | 0.24 | 0.29 |
| ChunkLightList | 0.21 | 0.01 | 0.20 | 0.20 |
| Atlas Preparation | 0.25 | 0.26 | 0.25 | 0.24 |
| Cell Residency Set | 0.18 | 0.01 | 0.01 | 0.08 |
| Lightmap Bake | 246.12 | 0.07 | 36.17 | 105.79 |
| · TexelSteps | 11.35 | 0.00 | 2.81 | 6.84 |
| ShadowmaskAtlas | 32.19 | 0.02 | 7.19 | 17.89 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.09 | 0.08 | 0.09 | 0.09 |
| Packing | 1.32 | 0.93 | 0.99 | 1.00 |
| SH bound | 0.01 | 0.01 | 0.01 | 0.01 |
| Lightmap bound | 0.01 | 0.01 | 0.01 | 0.01 |
| **Total** | 364.52 | 14.55 | 96.38 | 180.30 |
| **Σ top-level (bounds in Packing)** | 358.10 | 8.11 | 89.81 | 173.77 |
| **residual (Total − Σ)** | 6.42 | 6.44 | 6.57 | 6.53 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 358.12 | 8.13 | 89.83 | 173.79 |
| **wall (time)** | 364.70 | 14.67 | 96.53 | 180.46 |
| **peak RSS** | 3027 MiB | 2285 MiB | 2594 MiB | 2624 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 202 |  | 162 of 202 | 96 of 202 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64,65,66,67,68,69,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,89,90,91,92,93,94,95,96,97,98,99,100,101,102,103,104,105,106,107,108,109,110,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,126,127,128,129,130,131,132,133,134,135,136,137,138,139,140,141,142,143,144,145,146,147,148,149,150,151,152,153,154,155,156,157,158,159,160,161,162,163,164,165,166,167,168,169,170,171,172,173,174,175,176,177,178,179,180,181,182,183,184,185,186,187,188,189,190,191,192,193,194,195,196,197,198,199,200,201 |  | 77,78,79,93,94,97,98,99,100,101,107,108,118,121,122,123,124,126,128,129,130,136,137,143,144,149,151,152,153,157,158,159,160,167,168,169,171,172,173,179 | 4,6,7,8,9,10,16,17,18,19,20,21,22,27,29,30,31,32,33,34,35,36,37,38,40,41,42,44,45,46,47,48,49,53,54,55,56,58,59,62,63,64,65,68,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,90,91,93,94,95,97,98,99,100,101,102,104,105,106,107,108,110,111,112,113,114,117,118,119,120,121,123,124,125,126,128,129,130,134,135,136,137,142,143,144,149,152,153 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 202 |  | 162 of 202 | 96 of 202 |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 317558 |
| **SH patch rays re-evaluated / of** | 0 / 79772928 |  | 79772928 / 79772928 | 79455370 / 79772928 |
| **SH patch rays also traced** | 79772928 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 298650 |
| **SH probe rays re-evaluated / of** | 0 / 166821120 |  | 166821120 / 166821120 | 166522470 / 166821120 |
| **SH probe rays also traced** | 166821120 |  |  |  |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 40 of 202 (77,78,79,93,94,97,98,99,100,101,107,108,118,121,122,123,124,126,128,129,130,136,137,143,144,149,151,152,153,157,158,159,160,167,168,169,171,172,173,179) | 3 (128,129,130; 53 charts) | 37 | 40 of 202 | 0 () |
| brush | 106 of 202 (4,6,7,8,9,10,16,17,18,19,20,21,22,27,29,30,31,32,33,34,35,36,37,38,40,41,42,44,45,46,47,48,49,53,54,55,56,58,59,62,63,64,65,68,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,90,91,93,94,95,97,98,99,100,101,102,104,105,106,107,108,110,111,112,113,114,117,118,119,120,121,123,124,125,126,128,129,130,134,135,136,137,142,143,144,149,152,153) | 2 (70,71; 45 charts) | 104 | 106 of 202 | 2 (70,71) |

### Exactness (cmp)

```
noop vs cold: identical (80820597 / 80820597 bytes)
dump-base vs cold: identical (80820597 / 80820597 bytes)
dump-light vs light: identical (80813706 / 80813706 bytes)
dump-brush vs brush: identical (80809485 / 80809485 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1246452 samples), 0 re-evaluated of 79772928; also traced: 79772928 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 0 re-evaluated of 166821120; also traced: 166821120 for no baseline record; 0 changed triangles; chunks 31302 written, 0 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 202 layer(s) hit
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1246452 samples), 79772928 re-evaluated of 79772928; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 166821120 re-evaluated of 166821120; 0 changed triangles; chunks 0 written, 31302 carried
  shadowmask_atlas miss
  shadowmask layer: 162 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 162 of 202 layer(s) hit
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 317558 re-traced (re-trace set, 13623 of 1246452 samples), 79455370 re-evaluated of 79772928; probe rays 298650 re-traced (re-trace set, 9088 of 651645 samples), 166522470 re-evaluated of 166821120; 48 changed triangles; chunks 540 written, 30762 carried
  shadowmask_atlas miss
  shadowmask layer: 96 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 96 of 202 layer(s) hit
```

</details>

