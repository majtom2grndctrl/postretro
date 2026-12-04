# phase1-dev

```
label: phase1-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-04 04:15:54 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase1/bin/dev
prl-build sha256: af3a368f243de3cef73c0b90660bb004b0fd7eb00c1333c51da79ec6e413f020
repo HEAD: 9a5d4e1e7
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 2.43 4.66 6.51
```

## campaign-test

Edits: light: entity 30 "light" +10; brush: entity 0 brush 72 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.03 | 0.03 | 0.03 |
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.05 | 0.05 | 0.05 | 0.05 |
| DataScript | 0.66 | 0.07 | 0.05 | 0.05 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.01 | 0.01 | 0.01 | 0.01 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.86 | 0.00 | 0.00 | 0.85 |
| SH Gates | 0.24 | 0.25 | 0.24 | 0.24 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.12 | 0.09 | 0.10 | 0.10 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 20.27 | 0.58 | 18.13 | 18.21 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.72 | 0.14 | 0.15 | 0.14 |
| Direct SH Bake | 0.80 | 0.67 | 0.74 | 0.74 |
| Animated Direct SH Bake | 0.11 | 0.08 | 0.08 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.12 | 0.07 | 0.08 | 0.11 |
| Mover Pose Light | 0.08 | 0.06 | 0.07 | 0.07 |
| SH Analysis | 0.74 | 0.69 | 0.73 | 0.74 |
| Billboard Direct Scatter Bake | 0.17 | 0.13 | 0.13 | 0.15 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Mover Probe Shadows | 0.06 | 0.07 | 0.06 | 0.06 |
| Atlas Preparation | 0.36 | 0.38 | 0.33 | 0.34 |
| Coverage Proof | 0.01 | 0.02 | 0.01 | 0.01 |
| Cell Residency Set | 0.02 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 14.84 | 0.02 | 5.71 | 7.28 |
| · TexelSteps (CPU sum) | 0.59 | 0.00 | 0.36 | 0.45 |
| ShadowmaskAtlas | 3.03 | 0.00 | 1.56 | 1.92 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 3.92 | 0.33 | 0.30 | 0.95 |
| · TexelSteps (CPU sum) | 0.28 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.05 | 0.03 | 0.03 | 0.04 |
| Mover Anim Shadows | 0.25 | 0.03 | 0.03 | 0.25 |
| TextureMips | 0.01 | 0.00 | 0.01 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.07 | 0.02 | 0.07 | 0.06 |
| ClusterDirectory | 0.04 | 0.04 | 0.04 | 0.05 |
| Packing | 0.53 | 0.34 | 0.56 | 0.62 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.03 | 0.04 | 0.03 | 0.04 |
| **Total** | 48.30 | 4.34 | 29.43 | 33.30 |
| **Σ top-level (bounds in Packing)** | 48.26 | 4.29 | 29.39 | 33.26 |
| **residual (Total − Σ)** | 0.04 | 0.05 | 0.04 | 0.04 |
| **residual rounding (±)** | 0.205 | 0.205 | 0.205 | 0.205 |
| **Σ top-level as printed** | 48.26 | 4.29 | 29.39 | 33.26 |
| **wall (time)** | 48.38 | 4.39 | 29.50 | 33.39 |
| **peak RSS** | 1507 MiB | 808 MiB | 1129 MiB | 1462 MiB |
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
light vs nocache-light: identical (113540299 / 113540299 bytes)
brush vs nocache-brush: identical (113522262 / 113522262 bytes)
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
| Cache Open | 0.03 | 0.01 | 0.01 | 0.01 |
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.02 | 0.02 | 0.02 | 0.02 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.14 | 0.00 | 0.00 | 0.14 |
| SH Gates | 0.07 | 0.07 | 0.07 | 0.07 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.03 | 0.02 | 0.02 | 0.02 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 1.95 | 0.10 | 1.31 | 1.43 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 0.10 | 0.06 | 0.07 | 0.08 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.13 | 0.04 | 0.06 | 0.09 |
| SH Analysis | 0.32 | 0.31 | 0.32 | 0.31 |
| Billboard Direct Scatter Bake | 0.04 | 0.01 | 0.01 | 0.03 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Atlas Preparation | 0.15 | 0.15 | 0.15 | 0.15 |
| Coverage Proof | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Residency Set | 0.02 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 14.00 | 0.02 | 6.61 | 9.90 |
| · TexelSteps (CPU sum) | 2.13 | 0.00 | 1.51 | 1.83 |
| ShadowmaskAtlas | 3.66 | 0.00 | 2.97 | 3.47 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.31 | 0.01 | 0.31 | 0.31 |
| ClusterDirectory | 0.00 | 0.00 | 0.00 | 0.00 |
| Packing | 0.24 | 0.10 | 0.23 | 0.25 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.03 | 0.03 | 0.03 | 0.03 |
| **Total** | 21.33 | 1.05 | 12.29 | 16.43 |
| **Σ top-level (bounds in Packing)** | 21.32 | 1.01 | 12.26 | 16.39 |
| **residual (Total − Σ)** | 0.01 | 0.04 | 0.03 | 0.04 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 21.32 | 1.01 | 12.26 | 16.39 |
| **wall (time)** | 22.05 | 1.07 | 12.33 | 16.48 |
| **peak RSS** | 933 MiB | 271 MiB | 822 MiB | 896 MiB |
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
light vs nocache-light: identical (15023655 / 15023655 bytes)
brush vs nocache-brush: identical (14985694 / 14985694 bytes)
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
| Cache Open | 0.02 | 0.07 | 0.07 | 0.07 |
| Parsing | 0.61 | 0.62 | 0.62 | 0.62 |
| Partitioning | 0.40 | 0.41 | 0.40 | 0.41 |
| DataScript | 0.06 | 0.06 | 0.05 | 0.05 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.05 | 0.05 | 0.05 | 0.05 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.02 | 0.02 | 0.01 |
| Cell Visibility | 0.10 | 0.00 | 0.00 | 0.09 |
| NavMesh | 0.05 | 0.00 | 0.00 | 0.05 |
| SH Gates | 0.47 | 0.53 | 0.47 | 0.47 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.13 | 0.14 | 0.12 | 0.12 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 22.38 | 0.82 | 13.77 | 13.92 |
| SH Cost Accounting | 0.01 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.33 | 0.09 | 0.09 | 0.09 |
| Direct SH Bake | 0.92 | 0.74 | 0.74 | 0.72 |
| Animated Direct SH Bake | 0.08 | 0.08 | 0.08 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.43 | 0.15 | 0.16 | 0.18 |
| SH Analysis | 1.93 | 1.93 | 1.95 | 1.94 |
| Billboard Direct Scatter Bake | 0.35 | 0.16 | 0.17 | 0.17 |
| ChunkLightList | 0.04 | 0.00 | 0.04 | 0.04 |
| Atlas Preparation | 1.80 | 1.72 | 1.77 | 1.76 |
| Coverage Proof | 0.13 | 0.13 | 0.13 | 0.14 |
| Cell Residency Set | 5.07 | 0.06 | 0.06 | 0.28 |
| Lightmap Bake | 86.65 | 0.06 | 7.39 | 13.03 |
| · TexelSteps (CPU sum) | 1.85 | 0.00 | 0.51 | 0.58 |
| ShadowmaskAtlas | 9.40 | 0.02 | 2.27 | 2.29 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 1.26 | 0.08 | 0.08 | 0.22 |
| · TexelSteps (CPU sum) | 0.06 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.02 | 0.01 | 0.01 | 0.02 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.07 | 0.07 | 0.07 | 0.08 |
| Packing | 2.59 | 1.41 | 2.81 | 2.76 |
| · SH bound | 0.13 | 0.12 | 0.12 | 0.12 |
| · Lightmap bound | 0.10 | 0.10 | 0.10 | 0.10 |
| Build Finish | 0.03 | 0.04 | 0.03 | 0.03 |
| **Total** | 135.47 | 9.55 | 33.50 | 39.78 |
| **Σ top-level (bounds in Packing)** | 135.41 | 9.50 | 33.45 | 39.72 |
| **residual (Total − Σ)** | 0.06 | 0.05 | 0.05 | 0.06 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 135.41 | 9.50 | 33.45 | 39.72 |
| **wall (time)** | 135.57 | 9.63 | 33.60 | 39.89 |
| **peak RSS** | 1562 MiB | 1098 MiB | 1528 MiB | 1544 MiB |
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
light vs nocache-light: identical (127339626 / 127339626 bytes)
brush vs nocache-brush: identical (127252681 / 127252681 bytes)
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
| Cache Open | 0.03 | 0.21 | 0.21 | 0.20 |
| Parsing | 0.25 | 0.25 | 0.24 | 0.24 |
| Partitioning | 0.32 | 0.31 | 0.32 | 0.32 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.04 | 0.04 | 0.04 | 0.04 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.02 | 0.00 | 0.00 | 0.02 |
| NavMesh | 1.66 | 0.00 | 0.00 | 1.64 |
| SH Gates | 1.79 | 1.77 | 1.89 | 1.80 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.17 | 0.17 | 0.19 | 0.16 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 71.08 | 3.01 | 41.34 | 42.61 |
| SH Cost Accounting | 0.01 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 2.43 | 2.14 | 1.99 | 2.05 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 1.28 | 0.48 | 0.53 | 0.68 |
| SH Analysis | 4.38 | 4.26 | 4.31 | 4.39 |
| Billboard Direct Scatter Bake | 0.51 | 0.22 | 0.23 | 0.29 |
| ChunkLightList | 0.21 | 0.00 | 0.20 | 0.19 |
| Atlas Preparation | 0.25 | 0.26 | 0.24 | 0.24 |
| Coverage Proof | 0.09 | 0.08 | 0.08 | 0.08 |
| Cell Residency Set | 0.17 | 0.01 | 0.01 | 0.08 |
| Lightmap Bake | 243.45 | 0.08 | 35.73 | 104.96 |
| · TexelSteps (CPU sum) | 11.42 | 0.00 | 2.78 | 6.89 |
| ShadowmaskAtlas | 32.19 | 0.02 | 7.05 | 17.89 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.08 | 0.09 | 0.08 | 0.08 |
| Packing | 1.27 | 0.81 | 0.94 | 0.87 |
| · SH bound | 0.01 | 0.01 | 0.01 | 0.01 |
| · Lightmap bound | 0.01 | 0.01 | 0.01 | 0.01 |
| Build Finish | 0.03 | 0.05 | 0.03 | 0.03 |
| **Total** | 361.78 | 14.33 | 95.72 | 178.94 |
| **Σ top-level (bounds in Packing)** | 361.74 | 14.30 | 95.69 | 178.90 |
| **residual (Total − Σ)** | 0.04 | 0.03 | 0.03 | 0.04 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 361.74 | 14.30 | 95.69 | 178.90 |
| **wall (time)** | 361.95 | 14.44 | 95.86 | 179.10 |
| **peak RSS** | 3028 MiB | 2279 MiB | 2502 MiB | 2604 MiB |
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
light vs nocache-light: identical (80813706 / 80813706 bytes)
brush vs nocache-brush: identical (80809485 / 80809485 bytes)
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

