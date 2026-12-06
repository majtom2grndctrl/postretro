# baseline-release

```
label: baseline-release
mode: m1 (exact=0 dumps=0)
date: 2026-12-04 03:13:54 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-baseline/bin/release
prl-build sha256: 33d0ebef259ee438de7b1292160eddc9dac93244b8d385601b7d405e2d420712
repo HEAD: 9a5d4e1e7
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 2.85 4.12 4.37
```

## campaign-test

Edits: light: entity 30 "light" +10; brush: entity 0 brush 72 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Parsing | 0.03 | 0.03 | 0.03 | 0.03 |
| Partitioning | 0.05 | 0.04 | 0.04 | 0.04 |
| DataScript | 0.52 | 0.05 | 0.04 | 0.04 |
| Visibility | 0.01 | 0.01 | 0.01 | 0.01 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.77 | 0.00 | 0.00 | 0.76 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.10 | 0.08 | 0.08 | 0.08 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 15.47 | 0.55 | 13.84 | 14.14 |
| Delta SH Bake | 0.60 | 0.11 | 0.11 | 0.11 |
| Direct SH Bake | 0.37 | 0.34 | 0.34 | 0.36 |
| Animated Direct SH Bake | 0.10 | 0.07 | 0.07 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.11 | 0.07 | 0.07 | 0.10 |
| Mover Pose Light | 0.08 | 0.06 | 0.06 | 0.06 |
| Billboard Direct Scatter Bake | 0.15 | 0.11 | 0.12 | 0.23 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Mover Probe Shadows | 0.06 | 0.05 | 0.06 | 0.06 |
| Atlas Preparation | 0.35 | 0.32 | 0.35 | 0.35 |
| Cell Residency Set | 0.03 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 10.25 | 0.02 | 3.48 | 4.72 |
| · TexelSteps | 0.46 | 0.00 | 0.28 | 0.37 |
| ShadowmaskAtlas | 0.99 | 0.00 | 0.58 | 0.71 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 3.64 | 0.30 | 0.29 | 0.95 |
| · TexelSteps | 0.23 | 0.00 | 0.00 | 0.00 |
| Mover Anim Shadows | 0.25 | 0.07 | 0.07 | 0.23 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.13 | 0.11 | 0.14 | 0.12 |
| ClusterDirectory | 0.02 | 0.02 | 0.02 | 0.02 |
| Packing | 0.43 | 0.26 | 0.40 | 0.47 |
| SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| **Total** | 35.41 | 3.48 | 21.06 | 24.57 |
| **Σ top-level (bounds in Packing)** | 34.54 | 2.68 | 20.22 | 23.70 |
| **residual (Total − Σ)** | 0.87 | 0.80 | 0.84 | 0.87 |
| **residual rounding (±)** | 0.160 | 0.160 | 0.160 | 0.160 |
| **Σ top-level as printed** | 34.54 | 2.68 | 20.22 | 23.70 |
| **wall (time)** | 35.48 | 3.54 | 21.13 | 24.65 |
| **peak RSS** | 1495 MiB | 806 MiB | 1095 MiB | 1445 MiB |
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

### Exactness (cmp)

```
noop vs cold: identical (113531547 / 113531547 bytes)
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
| Parsing | 0.03 | 0.03 | 0.03 | 0.03 |
| Partitioning | 0.02 | 0.02 | 0.02 | 0.02 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.13 | 0.00 | 0.00 | 0.13 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.03 | 0.02 | 0.02 | 0.02 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 1.49 | 0.10 | 0.95 | 1.04 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 0.06 | 0.03 | 0.04 | 0.05 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.19 | 0.04 | 0.05 | 0.08 |
| Billboard Direct Scatter Bake | 0.04 | 0.01 | 0.01 | 0.03 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Atlas Preparation | 0.15 | 0.15 | 0.15 | 0.15 |
| Cell Residency Set | 0.01 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 10.85 | 0.02 | 4.45 | 7.41 |
| · TexelSteps | 1.60 | 0.00 | 1.25 | 1.45 |
| ShadowmaskAtlas | 1.77 | 0.01 | 1.54 | 1.76 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.22 | 0.01 | 0.22 | 0.22 |
| ClusterDirectory | 0.00 | 0.00 | 0.00 | 0.00 |
| Packing | 0.17 | 0.06 | 0.17 | 0.17 |
| SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| **Total** | 15.58 | 0.89 | 8.02 | 11.50 |
| **Σ top-level (bounds in Packing)** | 15.19 | 0.51 | 7.67 | 11.14 |
| **residual (Total − Σ)** | 0.39 | 0.38 | 0.35 | 0.36 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 15.19 | 0.51 | 7.67 | 11.14 |
| **wall (time)** | 16.16 | 0.91 | 8.07 | 11.56 |
| **peak RSS** | 936 MiB | 297 MiB | 919 MiB | 978 MiB |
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

### Exactness (cmp)

```
noop vs cold: identical (14980736 / 14980736 bytes)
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
| Parsing | 0.32 | 0.32 | 0.32 | 0.34 |
| Partitioning | 0.34 | 0.35 | 0.34 | 0.35 |
| DataScript | 0.04 | 0.04 | 0.04 | 0.04 |
| Visibility | 0.04 | 0.04 | 0.04 | 0.04 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.07 | 0.00 | 0.00 | 0.07 |
| NavMesh | 0.05 | 0.00 | 0.00 | 0.05 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.11 | 0.10 | 0.11 | 0.11 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 18.08 | 0.70 | 10.44 | 10.39 |
| Delta SH Bake | 0.30 | 0.07 | 0.07 | 0.08 |
| Direct SH Bake | 0.55 | 0.38 | 0.33 | 0.34 |
| Animated Direct SH Bake | 0.08 | 0.08 | 0.07 | 0.07 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.38 | 0.15 | 0.17 | 0.18 |
| Billboard Direct Scatter Bake | 0.34 | 0.15 | 0.16 | 0.16 |
| ChunkLightList | 0.04 | 0.00 | 0.04 | 0.04 |
| Atlas Preparation | 1.28 | 1.69 | 1.26 | 1.29 |
| Cell Residency Set | 3.82 | 0.05 | 0.05 | 0.22 |
| Lightmap Bake | 74.62 | 0.06 | 4.76 | 10.42 |
| · TexelSteps | 1.52 | 0.00 | 0.41 | 0.47 |
| ShadowmaskAtlas | 3.75 | 0.02 | 0.99 | 0.98 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 1.18 | 0.08 | 0.07 | 0.22 |
| · TexelSteps | 0.05 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.04 | 0.04 | 0.04 | 0.04 |
| Packing | 1.81 | 0.88 | 1.88 | 1.99 |
| SH bound | 0.10 | 0.10 | 0.10 | 0.11 |
| Lightmap bound | 0.05 | 0.05 | 0.05 | 0.05 |
| **Total** | 109.24 | 7.24 | 23.27 | 29.39 |
| **Σ top-level (bounds in Packing)** | 107.27 | 5.23 | 21.21 | 27.45 |
| **residual (Total − Σ)** | 1.97 | 2.01 | 2.06 | 1.94 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 107.42 | 5.38 | 21.36 | 27.61 |
| **wall (time)** | 109.35 | 7.32 | 23.37 | 29.50 |
| **peak RSS** | 1552 MiB | 1129 MiB | 1496 MiB | 1568 MiB |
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

### Exactness (cmp)

```
noop vs cold: identical (127252866 / 127252866 bytes)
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
| Parsing | 0.13 | 0.13 | 0.13 | 0.13 |
| Partitioning | 0.24 | 0.23 | 0.24 | 0.23 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.03 | 0.03 | 0.03 | 0.03 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.02 | 0.00 | 0.00 | 0.02 |
| NavMesh | 1.49 | 0.00 | 0.00 | 1.48 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.15 | 0.14 | 0.14 | 0.14 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 58.18 | 3.02 | 30.62 | 31.61 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 1.29 | 1.11 | 0.97 | 1.02 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 1.01 | 0.47 | 0.53 | 0.60 |
| Billboard Direct Scatter Bake | 0.48 | 0.21 | 0.22 | 0.27 |
| ChunkLightList | 0.18 | 0.00 | 0.18 | 0.18 |
| Atlas Preparation | 0.23 | 0.24 | 0.23 | 0.23 |
| Cell Residency Set | 0.15 | 0.01 | 0.01 | 0.06 |
| Lightmap Bake | 169.32 | 0.07 | 23.38 | 70.94 |
| · TexelSteps | 9.21 | 0.00 | 2.25 | 5.58 |
| ShadowmaskAtlas | 9.83 | 0.02 | 2.32 | 5.57 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.05 | 0.05 | 0.05 | 0.06 |
| Packing | 0.87 | 0.57 | 0.61 | 0.56 |
| SH bound | 0.01 | 0.01 | 0.01 | 0.01 |
| Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| **Total** | 248.54 | 11.29 | 64.67 | 118.11 |
| **Σ top-level (bounds in Packing)** | 243.68 | 6.33 | 59.69 | 113.16 |
| **residual (Total − Σ)** | 4.86 | 4.96 | 4.98 | 4.95 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 243.69 | 6.34 | 59.70 | 113.17 |
| **wall (time)** | 248.72 | 11.41 | 64.83 | 118.26 |
| **peak RSS** | 3025 MiB | 2306 MiB | 2572 MiB | 2659 MiB |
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

### Exactness (cmp)

```
noop vs cold: identical (80820597 / 80820597 bytes)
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

