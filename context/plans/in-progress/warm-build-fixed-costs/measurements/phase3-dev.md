# phase3-dev

```
label: phase3-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-05 01:15:03 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase3/bin/dev
prl-build sha256: c5324f747a01e015ca7dc3dfa4a369fb3dbf21d998920b5b00122da8a3f246df
repo HEAD: fb7e19813
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 2.18 4.76 7.51
```

Note: binaries built at fb7e19813 (Task 21 plus the integration-target repair), pinned by the sha256 above. From this label on, timed builds are also sampled once a second for RSS (the `peak RSS in … (sampled)` rows), and the cold build's cache entries are sized from cache A's inventory by write time.

## campaign-test

Edits: light: entity 30 "light" +10; brush: entity 0 brush 72 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.07 | 0.07 | 0.07 |
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.05 | 0.05 | 0.05 | 0.05 |
| DataScript | 0.64 | 0.05 | 0.06 | 0.05 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.01 | 0.01 | 0.01 | 0.01 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.88 | 0.00 | 0.00 | 0.87 |
| Probe Grid | 0.06 | 0.06 | 0.05 | 0.05 |
| SH Gates | 0.19 | 0.19 | 0.18 | 0.19 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.12 | 0.10 | 0.10 | 0.11 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 20.42 | 0.57 | 18.49 | 18.02 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.76 | 0.14 | 0.17 | 0.18 |
| Direct SH Bake | 0.92 | 0.18 | 0.86 | 0.92 |
| Animated Direct SH Bake | 0.05 | 0.02 | 0.02 | 0.02 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.06 | 0.03 | 0.01 | 0.07 |
| Mover Pose Light | 0.03 | 0.01 | 0.01 | 0.01 |
| SH Analysis | 1.12 | 0.23 | 1.13 | 1.11 |
| Billboard Direct Scatter Bake | 0.05 | 0.02 | 0.02 | 0.04 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Mover Probe Shadows | 0.01 | 0.01 | 0.01 | 0.01 |
| Atlas Preparation | 0.34 | 0.34 | 0.34 | 0.35 |
| Coverage Proof | 0.01 | 0.02 | 0.01 | 0.01 |
| Cell Residency Set | 0.03 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 4.48 | 0.03 | 1.05 | 1.67 |
| · TexelSteps (CPU sum) | 1.11 | 0.00 | 0.56 | 0.82 |
| ShadowmaskAtlas | 1.60 | 0.00 | 0.82 | 1.08 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 4.35 | 0.31 | 0.32 | 0.97 |
| · TexelSteps (CPU sum) | 0.30 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.06 | 0.05 | 0.05 | 0.06 |
| Mover Anim Shadows | 0.26 | 0.04 | 0.04 | 0.26 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.08 | 0.02 | 0.07 | 0.07 |
| ClusterDirectory | 0.05 | 0.04 | 0.05 | 0.05 |
| Packing | 0.58 | 0.49 | 0.68 | 0.65 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.04 | 0.04 | 0.04 | 0.04 |
| **Total** | 37.37 | 3.19 | 24.79 | 27.11 |
| **Σ top-level (bounds in Packing)** | 37.34 | 3.17 | 24.77 | 27.06 |
| **residual (Total − Σ)** | 0.03 | 0.02 | 0.02 | 0.05 |
| **residual rounding (±)** | 0.210 | 0.210 | 0.210 | 0.210 |
| **Σ top-level as printed** | 37.34 | 3.17 | 24.77 | 27.06 |
| **wall (time)** | 37.51 | 3.25 | 24.88 | 27.22 |
| **peak RSS** | 1849 MiB | 816 MiB | 1238 MiB | 1525 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 14 |  | 9 of 14 | 6 of 14 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13 |  | 0,2,3,6,7 | 0,1,2,3,4,5,6,7 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 14 |  | 9 of 14 | 6 of 14 |
| **lightmap blocks hit / probed** | 0 / 73 |  | 22 / 30 | 44 / 46 |
| **block memo keying (ms)** | 337.1 |  | 88.9 | 174.1 |
| **inert verdicts read / partitions** | 0 / 55 | 55 / 55 | 55 / 55 | 21 / 55 |
| **inert / live** | 0 / 0 | 14 / 41 | 14 / 41 | 5 / 16 |
| **verdict probe (ms)** | 0.5 | 10.5 | 16.0 | 9.5 |
| **gate span (ms, telemetry)** | 1 | 1 | 0 | 0 |
| **window partitions** | 154 |  | 55 | 100 |
| **window most admitted** | 154 |  | 55 | 100 |
| **window most charged / share** | 1649 MiB / 15654 MiB |  | 757 MiB / 15654 MiB | 1194 MiB / 15654 MiB |
| **resident partitions peak** | 113 MiB |  | 110 MiB | 128 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 29293 |
| **SH patch rays re-evaluated / of** | 0 / 6714368 |  | 2278016 / 6714368 | 6685651 / 6714944 |
| **SH patch rays also traced** | 6714368 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 4436352 (4253824) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 44128 |
| **SH probe rays re-evaluated / of** | 0 / 15892224 |  | 15462144 / 15892224 | 15846560 / 15890688 |
| **SH probe rays also traced** | 15892224 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 430080 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 1222 |  | 747 / 475 | 863 / 359 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 1222 |  | 409 / 813 | 406 / 816 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 1222 |  | 235 / 987 | 302 / 920 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 1222 |  | 37 / 1185 | 121 / 1101 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 1384 |  | 60 / 1324 | 135 / 1249 |
| **sh_ray_chunk entries written** | 6272 |  | 4784 | 4445 |
| **sh_ray_chunk keys (CPU ms, summed)** | 1876.7 |  | 1718.0 | 1731.0 |
| **sh_ray_chunk face sources (wall ms)** | 45.6 |  | 48.7 | 43.7 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 1465 MiB | 1465 MiB | 1465 MiB | 1465 MiB |
| **SH delta gate predicted peak** | 753 MiB | 753 MiB | 753 MiB | 753 MiB |
| **peak RSS in SH Bake (sampled)** | 499 MiB | 151 MiB | 462 MiB | 500 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 641 MiB |  | 693 MiB | 505 MiB |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 8962 | 44 MiB | 70 MiB | 21 MiB / 7 MiB |
| SH Analysis | 16 | 11 MiB | 45 MiB | 43 MiB / 11 MiB |
| Direct SH Bake | 17 | 6 MiB | 135 MiB | 119 MiB / 3 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 5 of 14 (0,2,3,6,7) | 5 (0,2,3,6,7; 28 charts) | 0 | 5 of 14 | 1 (7) |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 104912 samples), 0 re-evaluated of 6714368, 0 served by the chunk memo; also traced: 6714368 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 0 re-evaluated of 15892224, 0 served by the chunk memo; also traced: 15892224 for no baseline record; 0 changed triangles; chunks 2606 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 1222 missed; later bounce 2 0 hit, 1222 missed; later bounce 3 0 hit, 1222 missed; later bounce 4 0 hit, 1222 missed; probe gather 0 hit, 1384 missed; 6272 entries written; keys 1876.7 ms (CPU, summed over workers), face sources 45.6 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 55 partition(s) read, 0 inert, 0 live, in 0.5 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 14 layer(s) hit
  lightmap block memo: 0 of 73 block(s) hit, keyed in 337.1 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 55 of 55 partition(s) read, 14 inert, 41 live, in 10.5 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 104912 samples), 2278016 re-evaluated of 6714368, 4436352 served by the chunk memo (4253824 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 15462144 re-evaluated of 15892224, 430080 served by the chunk memo; 0 changed triangles; chunks 0 written, 2606 carried
  sh_ray_chunk: later bounce 1 747 hit, 475 missed; later bounce 2 409 hit, 813 missed; later bounce 3 235 hit, 987 missed; later bounce 4 37 hit, 1185 missed; probe gather 60 hit, 1324 missed; 4784 entries written; keys 1718.0 ms (CPU, summed over workers), face sources 48.7 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 55 of 55 partition(s) read, 14 inert, 41 live, in 16.0 ms
  shadowmask_atlas miss
  shadowmask layer: 9 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 9 of 14 layer(s) hit
  lightmap block memo: 22 of 30 block(s) hit, keyed in 88.9 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 29293 re-traced (re-trace set, 8799 of 104921 samples), 6685651 re-evaluated of 6714944, 0 served by the chunk memo; probe rays 44128 re-traced (re-trace set, 15312 of 62073 samples), 15846560 re-evaluated of 15890688, 0 served by the chunk memo; 32 changed triangles; chunks 790 written, 1816 carried
  sh_ray_chunk: later bounce 1 863 hit, 359 missed; later bounce 2 406 hit, 816 missed; later bounce 3 302 hit, 920 missed; later bounce 4 121 hit, 1101 missed; probe gather 135 hit, 1249 missed; 4445 entries written; keys 1731.0 ms (CPU, summed over workers), face sources 43.7 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 21 of 55 partition(s) read, 5 inert, 16 live, in 9.5 ms
  shadowmask_atlas miss
  shadowmask layer: 6 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 6 of 14 layer(s) hit
  lightmap block memo: 44 of 46 block(s) hit, keyed in 174.1 ms
```

</details>

## e24-environment-test

Edits: light: entity 14 "light" +10; brush: entity 0 brush 34 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.02 | 0.03 | 0.03 |
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.02 | 0.02 | 0.02 | 0.02 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.14 | 0.00 | 0.00 | 0.14 |
| Probe Grid | 0.01 | 0.01 | 0.01 | 0.01 |
| SH Gates | 0.06 | 0.06 | 0.06 | 0.07 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.03 | 0.02 | 0.02 | 0.02 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 1.97 | 0.13 | 1.33 | 1.37 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 0.13 | 0.03 | 0.10 | 0.11 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.12 | 0.04 | 0.05 | 0.09 |
| SH Analysis | 0.45 | 0.09 | 0.45 | 0.45 |
| Billboard Direct Scatter Bake | 0.03 | 0.01 | 0.01 | 0.03 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Atlas Preparation | 0.15 | 0.16 | 0.16 | 0.15 |
| Coverage Proof | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Residency Set | 0.02 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 9.46 | 0.04 | 1.64 | 4.12 |
| · TexelSteps (CPU sum) | 3.10 | 0.00 | 1.61 | 2.78 |
| ShadowmaskAtlas | 3.81 | 0.00 | 1.37 | 3.79 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.32 | 0.01 | 0.31 | 0.32 |
| ClusterDirectory | 0.00 | 0.00 | 0.00 | 0.00 |
| Packing | 0.24 | 0.10 | 0.25 | 0.26 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.03 | 0.04 | 0.03 | 0.03 |
| **Total** | 17.11 | 0.87 | 5.94 | 11.12 |
| **Σ top-level (bounds in Packing)** | 17.08 | 0.84 | 5.91 | 11.09 |
| **residual (Total − Σ)** | 0.03 | 0.03 | 0.03 | 0.03 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 17.08 | 0.84 | 5.91 | 11.09 |
| **wall (time)** | 17.21 | 0.90 | 6.03 | 11.22 |
| **peak RSS** | 1370 MiB | 239 MiB | 1168 MiB | 1288 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 7 |  | 2 of 7 | 0 of 7 |
| **lightmap layers missed** | 0,1,2,3,4,5,6 |  | 1,2,3,4,6 | 0,1,2,3,4,5,6 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 7 |  | 2 of 7 | 0 of 7 |
| **lightmap blocks hit / probed** | 0 / 48 |  | 37 / 44 | 47 / 48 |
| **block memo keying (ms)** | 214.8 |  | 94.8 | 204.5 |
| **inert verdicts read / partitions** | 0 / 62 | 62 / 62 | 62 / 62 | 23 / 62 |
| **inert / live** | 0 / 0 | 20 / 42 | 20 / 42 | 7 / 16 |
| **verdict probe (ms)** | 0.5 | 19.6 | 13.4 | 10.3 |
| **gate span (ms, telemetry)** | 0 | 1 | 0 | 0 |
| **window partitions** | 77 |  | 55 | 77 |
| **window most admitted** | 77 |  | 55 | 77 |
| **window most charged / share** | 1788 MiB / 15725 MiB |  | 1192 MiB / 15725 MiB | 1789 MiB / 15725 MiB |
| **resident partitions peak** | 196 MiB |  | 270 MiB | 238 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 85709 |
| **SH patch rays re-evaluated / of** | 0 / 3090304 |  | 1968064 / 3090304 | 3008819 / 3094528 |
| **SH patch rays also traced** | 3090304 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 1122240 (1122240) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 68334 |
| **SH probe rays re-evaluated / of** | 0 / 5969408 |  | 5969408 / 5969408 | 5901074 / 5969408 |
| **SH probe rays also traced** | 5969408 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 0 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 508 |  | 235 / 273 | 370 / 138 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 508 |  | 2 / 506 | 191 / 317 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 508 |  | 0 / 508 | 1 / 507 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 508 |  | 0 / 508 | 0 / 508 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 529 |  | 0 / 529 | 0 / 529 |
| **sh_ray_chunk entries written** | 2561 |  | 2324 | 1999 |
| **sh_ray_chunk keys (CPU ms, summed)** | 660.2 |  | 659.1 | 694.2 |
| **sh_ray_chunk face sources (wall ms)** | 20.0 |  | 19.4 | 18.9 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 96 MiB | 96 MiB | 96 MiB | 96 MiB |
| **SH delta gate predicted peak** | 168 MiB | 168 MiB | 168 MiB | 168 MiB |
| **peak RSS in SH Bake (sampled)** | 102 MiB |  | 86 MiB | 106 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 178 MiB |  |  |  |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 3636 | 22 MiB | 39 MiB | 8 MiB / 3 MiB |
| SH Analysis | 13 | 6 MiB | 18 MiB | 16 MiB / 5 MiB |
| Direct SH Bake | 12 | 6 MiB | 25 MiB | 10 MiB / 2 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 5 of 7 (1,2,3,4,6) | 5 (1,2,3,4,6; 47 charts) | 0 | 5 of 7 | 0 () |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 48286 samples), 0 re-evaluated of 3090304, 0 served by the chunk memo; also traced: 3090304 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 0 re-evaluated of 5969408, 0 served by the chunk memo; also traced: 5969408 for no baseline record; 0 changed triangles; chunks 1037 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 508 missed; later bounce 2 0 hit, 508 missed; later bounce 3 0 hit, 508 missed; later bounce 4 0 hit, 508 missed; probe gather 0 hit, 529 missed; 2561 entries written; keys 660.2 ms (CPU, summed over workers), face sources 20.0 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 62 partition(s) read, 0 inert, 0 live, in 0.5 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
  lightmap block memo: 0 of 48 block(s) hit, keyed in 214.8 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 62 of 62 partition(s) read, 20 inert, 42 live, in 19.6 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 48286 samples), 1968064 re-evaluated of 3090304, 1122240 served by the chunk memo (1122240 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 5969408 re-evaluated of 5969408, 0 served by the chunk memo; 0 changed triangles; chunks 0 written, 1037 carried
  sh_ray_chunk: later bounce 1 235 hit, 273 missed; later bounce 2 2 hit, 506 missed; later bounce 3 0 hit, 508 missed; later bounce 4 0 hit, 508 missed; probe gather 0 hit, 529 missed; 2324 entries written; keys 659.1 ms (CPU, summed over workers), face sources 19.4 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 62 of 62 partition(s) read, 20 inert, 42 live, in 13.4 ms
  shadowmask_atlas miss
  shadowmask layer: 2 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 2 of 7 layer(s) hit
  lightmap block memo: 37 of 44 block(s) hit, keyed in 94.8 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 85709 re-traced (re-trace set, 5828 of 48352 samples), 3008819 re-evaluated of 3094528, 0 served by the chunk memo; probe rays 68334 re-traced (re-trace set, 2854 of 23318 samples), 5901074 re-evaluated of 5969408, 0 served by the chunk memo; 90 changed triangles; chunks 252 written, 785 carried
  sh_ray_chunk: later bounce 1 370 hit, 138 missed; later bounce 2 191 hit, 317 missed; later bounce 3 1 hit, 507 missed; later bounce 4 0 hit, 508 missed; probe gather 0 hit, 529 missed; 1999 entries written; keys 694.2 ms (CPU, summed over workers), face sources 18.9 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 23 of 62 partition(s) read, 7 inert, 16 live, in 10.3 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
  lightmap block memo: 47 of 48 block(s) hit, keyed in 204.5 ms
```

</details>

## stress-street

Edits: light: entity 3 "light" +10; brush: entity 2 brush 1 +1 z

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.18 | 0.18 | 0.18 |
| Parsing | 0.63 | 0.64 | 0.64 | 0.63 |
| Partitioning | 0.41 | 0.43 | 0.43 | 0.42 |
| DataScript | 0.13 | 0.06 | 0.05 | 0.06 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.05 | 0.05 | 0.05 | 0.05 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.02 | 0.01 | 0.01 |
| Cell Visibility | 0.09 | 0.01 | 0.00 | 0.09 |
| NavMesh | 0.05 | 0.00 | 0.00 | 0.06 |
| Probe Grid | 0.07 | 0.07 | 0.07 | 0.07 |
| SH Gates | 0.42 | 0.44 | 0.42 | 0.43 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.14 | 0.13 | 0.13 | 0.13 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 23.12 | 0.92 | 14.21 | 14.51 |
| SH Cost Accounting | 0.01 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.34 | 0.09 | 0.09 | 0.09 |
| Direct SH Bake | 1.05 | 0.19 | 0.89 | 0.87 |
| Animated Direct SH Bake | 0.02 | 0.01 | 0.01 | 0.01 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.38 | 0.09 | 0.10 | 0.11 |
| SH Analysis | 2.70 | 0.41 | 2.71 | 2.73 |
| Billboard Direct Scatter Bake | 0.22 | 0.03 | 0.03 | 0.05 |
| ChunkLightList | 0.04 | 0.00 | 0.04 | 0.04 |
| Atlas Preparation | 1.36 | 1.25 | 1.81 | 1.81 |
| Coverage Proof | 0.13 | 0.14 | 0.13 | 0.13 |
| Cell Residency Set | 5.45 | 0.06 | 0.06 | 0.29 |
| Lightmap Bake | 46.56 | 0.17 | 1.33 | 4.12 |
| · TexelSteps (CPU sum) | 3.32 | 0.00 | 0.73 | 1.01 |
| ShadowmaskAtlas | 5.94 | 0.01 | 1.18 | 1.83 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 1.25 | 0.09 | 0.09 | 0.22 |
| · TexelSteps (CPU sum) | 0.07 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.02 | 0.01 | 0.02 | 0.02 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.07 | 0.07 | 0.07 | 0.07 |
| Packing | 2.59 | 1.47 | 2.90 | 2.81 |
| · SH bound | 0.12 | 0.12 | 0.13 | 0.14 |
| · Lightmap bound | 0.10 | 0.10 | 0.10 | 0.10 |
| Build Finish | 0.05 | 0.05 | 0.06 | 0.04 |
| **Total** | 93.44 | 7.17 | 27.81 | 31.94 |
| **Σ top-level (bounds in Packing)** | 93.35 | 7.12 | 27.74 | 31.91 |
| **residual (Total − Σ)** | 0.09 | 0.05 | 0.07 | 0.03 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 93.35 | 7.12 | 27.74 | 31.91 |
| **wall (time)** | 93.60 | 7.26 | 27.92 | 32.05 |
| **peak RSS** | 2093 MiB | 1146 MiB | 1579 MiB | 1607 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 44 |  | 36 of 44 | 35 of 44 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43 |  | 20,25,26,27,32,33,34,35 | 20,24,25,26,27,32,33,34,35 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 44 |  | 36 of 44 | 35 of 44 |
| **lightmap blocks hit / probed** | 160 / 1148 |  | 245 / 305 | 328 / 337 |
| **block memo keying (ms)** | 1124.8 |  | 156.6 | 221.1 |
| **inert verdicts read / partitions** | 0 / 264 | 264 / 264 | 264 / 264 | 246 / 264 |
| **inert / live** | 0 / 0 | 66 / 198 | 66 / 198 | 63 / 183 |
| **verdict probe (ms)** | 3.0 | 90.2 | 93.2 | 58.7 |
| **gate span (ms, telemetry)** | 3 | 1 | 2 | 2 |
| **window partitions** | 1012 |  | 184 | 207 |
| **window most admitted** | 1012 |  | 184 | 207 |
| **window most charged / share** | 6168 MiB / 15499 MiB |  | 1333 MiB / 15499 MiB | 1531 MiB / 15499 MiB |
| **resident partitions peak** | 217 MiB |  | 111 MiB | 120 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 4685 |
| **SH patch rays re-evaluated / of** | 0 / 19887232 |  | 8894016 / 19887232 | 19882547 / 19887232 |
| **SH patch rays also traced** | 19887232 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 10993216 (10993216) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 1158 |
| **SH probe rays re-evaluated / of** | 0 / 61389312 |  | 61389312 / 61389312 | 61388154 / 61389312 |
| **SH probe rays also traced** | 61389312 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 0 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 2979 |  | 1641 / 1338 | 2244 / 735 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 2979 |  | 144 / 2835 | 223 / 2756 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 2979 |  | 0 / 2979 | 0 / 2979 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 2979 |  | 0 / 2979 | 0 / 2979 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 4367 |  | 0 / 4367 | 0 / 4367 |
| **sh_ray_chunk entries written** | 16283 |  | 14498 | 13816 |
| **sh_ray_chunk keys (CPU ms, summed)** | 10322.0 |  | 10447.9 | 10337.6 |
| **sh_ray_chunk face sources (wall ms)** | 45.5 |  | 43.7 | 48.4 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 661 MiB | 661 MiB | 661 MiB | 661 MiB |
| **SH delta gate predicted peak** | 320 MiB | 320 MiB | 320 MiB | 320 MiB |
| **peak RSS in SH Bake (sampled)** | 683 MiB | 228 MiB | 656 MiB | 698 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 816 MiB |  | 932 MiB | 896 MiB |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 23680 | 146 MiB | 191 MiB | 74 MiB / 34 MiB |
| SH Analysis | 1 | 28 MiB | 102 MiB | 102 MiB / 28 MiB |
| Direct SH Bake | 28 | 13 MiB | 157 MiB | 124 MiB / 5 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 8 of 44 (20,25,26,27,32,33,34,35) | 8 (20,25,26,27,32,33,34,35; 236 charts) | 0 | 8 of 44 | 0 () |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 310738 samples), 0 re-evaluated of 19887232, 0 served by the chunk memo; also traced: 19887232 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 0 re-evaluated of 61389312, 0 served by the chunk memo; also traced: 61389312 for no baseline record; 0 changed triangles; chunks 7346 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 2979 missed; later bounce 2 0 hit, 2979 missed; later bounce 3 0 hit, 2979 missed; later bounce 4 0 hit, 2979 missed; probe gather 0 hit, 4367 missed; 16283 entries written; keys 10322.0 ms (CPU, summed over workers), face sources 45.5 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 264 partition(s) read, 0 inert, 0 live, in 3.0 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 44 layer(s) hit
  lightmap block memo: 160 of 1148 block(s) hit, keyed in 1124.8 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 264 of 264 partition(s) read, 66 inert, 198 live, in 90.2 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 310738 samples), 8894016 re-evaluated of 19887232, 10993216 served by the chunk memo (10993216 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 61389312 re-evaluated of 61389312, 0 served by the chunk memo; 0 changed triangles; chunks 0 written, 7346 carried
  sh_ray_chunk: later bounce 1 1641 hit, 1338 missed; later bounce 2 144 hit, 2835 missed; later bounce 3 0 hit, 2979 missed; later bounce 4 0 hit, 2979 missed; probe gather 0 hit, 4367 missed; 14498 entries written; keys 10447.9 ms (CPU, summed over workers), face sources 43.7 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 264 of 264 partition(s) read, 66 inert, 198 live, in 93.2 ms
  shadowmask_atlas miss
  shadowmask layer: 36 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 36 of 44 layer(s) hit
  lightmap block memo: 245 of 305 block(s) hit, keyed in 156.6 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 4685 re-traced (re-trace set, 814 of 310738 samples), 19882547 re-evaluated of 19887232, 0 served by the chunk memo; probe rays 1158 re-traced (re-trace set, 827 of 239802 samples), 61388154 re-evaluated of 61389312, 0 served by the chunk memo; 44 changed triangles; chunks 311 written, 7035 carried
  sh_ray_chunk: later bounce 1 2244 hit, 735 missed; later bounce 2 223 hit, 2756 missed; later bounce 3 0 hit, 2979 missed; later bounce 4 0 hit, 2979 missed; probe gather 0 hit, 4367 missed; 13816 entries written; keys 10337.6 ms (CPU, summed over workers), face sources 48.4 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 246 of 264 partition(s) read, 63 inert, 183 live, in 58.7 ms
  shadowmask_atlas miss
  shadowmask layer: 35 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 35 of 44 layer(s) hit
  lightmap block memo: 328 of 337 block(s) hit, keyed in 221.1 ms
```

</details>

## stress-warren-crates

Edits: light: entity 3 "light" +10; brush: entity 0 brush 557 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.74 | 0.74 | 0.73 |
| Parsing | 0.25 | 0.26 | 0.25 | 0.25 |
| Partitioning | 0.33 | 0.33 | 0.33 | 0.34 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.04 | 0.04 | 0.04 | 0.04 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.02 | 0.00 | 0.00 | 0.02 |
| NavMesh | 1.70 | 0.00 | 0.00 | 1.69 |
| Probe Grid | 0.18 | 0.17 | 0.18 | 0.18 |
| SH Gates | 1.65 | 1.70 | 1.70 | 1.69 |
| TexValidation | 0.01 | 0.06 | 0.04 | 0.05 |
| Materials | 0.21 | 0.23 | 0.16 | 0.22 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 77.38 | 3.72 | 12.09 | 23.30 |
| SH Cost Accounting | 0.00 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 2.77 | 0.54 | 2.43 | 2.47 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 1.14 | 0.36 | 0.39 | 0.53 |
| SH Analysis | 5.59 | 0.79 | 5.53 | 5.54 |
| Billboard Direct Scatter Bake | 0.36 | 0.06 | 0.06 | 0.11 |
| ChunkLightList | 0.22 | 0.00 | 0.20 | 0.20 |
| Atlas Preparation | 0.26 | 0.26 | 0.26 | 0.24 |
| Coverage Proof | 0.08 | 0.08 | 0.09 | 0.09 |
| Cell Residency Set | 0.25 | 0.01 | 0.01 | 0.08 |
| Lightmap Bake | 54.73 | 0.43 | 1.65 | 16.15 |
| · TexelSteps (CPU sum) | 26.37 | 0.00 | 0.45 | 12.38 |
| ShadowmaskAtlas | 16.54 | 0.02 | 0.65 | 7.14 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.09 | 0.08 | 0.09 | 0.09 |
| Packing | 1.37 | 0.89 | 1.11 | 1.14 |
| · SH bound | 0.01 | 0.01 | 0.01 | 0.01 |
| · Lightmap bound | 0.01 | 0.01 | 0.01 | 0.01 |
| Build Finish | 0.08 | 0.10 | 0.09 | 0.10 |
| **Total** | 165.32 | 10.95 | 28.14 | 62.45 |
| **Σ top-level (bounds in Packing)** | 165.29 | 10.90 | 28.12 | 62.42 |
| **residual (Total − Σ)** | 0.03 | 0.05 | 0.02 | 0.03 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 165.29 | 10.90 | 28.12 | 62.42 |
| **wall (time)** | 165.72 | 11.07 | 28.32 | 62.80 |
| **peak RSS** | 4810 MiB | 2208 MiB | 2644 MiB | 4318 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 202 |  | 199 of 202 | 96 of 202 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64,65,66,67,68,69,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,89,90,91,92,93,94,95,96,97,98,99,100,101,102,103,104,105,106,107,108,109,110,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,126,127,128,129,130,131,132,133,134,135,136,137,138,139,140,141,142,143,144,145,146,147,148,149,150,151,152,153,154,155,156,157,158,159,160,161,162,163,164,165,166,167,168,169,170,171,172,173,174,175,176,177,178,179,180,181,182,183,184,185,186,187,188,189,190,191,192,193,194,195,196,197,198,199,200,201 |  | 128,129,130 | 4,6,7,8,9,10,16,17,18,19,20,21,22,27,29,30,31,32,33,34,35,36,37,38,40,41,42,44,45,46,47,48,49,53,54,55,56,58,59,62,63,64,65,68,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,90,91,93,94,95,97,98,99,100,101,102,104,105,106,107,108,110,111,112,113,114,117,118,119,120,121,123,124,125,126,128,129,130,134,135,136,137,142,143,144,149,152,153 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 202 |  | 199 of 202 | 96 of 202 |
| **lightmap blocks hit / probed** | 73 / 675 |  | 0 / 5 | 381 / 383 |
| **block memo keying (ms)** | 5390.9 |  | 53.1 | 2498.2 |
| **inert verdicts read / partitions** | 0 / 1407 | 1407 / 1407 | 1407 / 1407 | 981 / 1407 |
| **inert / live** | 0 / 0 | 1257 / 150 | 1257 / 150 | 862 / 119 |
| **verdict probe (ms)** | 11.1 | 334.0 | 332.1 | 225.7 |
| **gate span (ms, telemetry)** | 2 | 1 | 1 | 2 |
| **window partitions** | 6868 |  | 102 | 3604 |
| **window most admitted** | 2031 |  | 102 | 1701 |
| **window most charged / share** | 14212 MiB / 14212 MiB |  | 1079 MiB / 14212 MiB | 14212 MiB / 14212 MiB |
| **resident partitions peak** | 1160 MiB |  | 142 MiB | 1219 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 317558 |
| **SH patch rays re-evaluated / of** | 0 / 79772928 |  | 1734080 / 79772928 | 79455370 / 79772928 |
| **SH patch rays also traced** | 79772928 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 78038848 (0) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 298650 |
| **SH probe rays re-evaluated / of** | 0 / 166821120 |  | 2295552 / 166821120 | 166522470 / 166821120 |
| **SH probe rays also traced** | 166821120 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 164525568 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 14648 |  | 14341 / 307 | 14346 / 302 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 14648 |  | 14341 / 307 | 14181 / 467 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 14648 |  | 14341 / 307 | 13209 / 1439 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 14648 |  | 14341 / 307 | 11228 / 3420 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 16654 |  | 16444 / 210 | 12883 / 3771 |
| **sh_ray_chunk entries written** | 75246 |  | 1438 | 9399 |
| **sh_ray_chunk keys (CPU ms, summed)** | 22255.7 |  | 17040.7 | 20776.4 |
| **sh_ray_chunk face sources (wall ms)** | 118.9 |  | 107.0 | 115.0 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 1723 MiB | 1723 MiB | 1723 MiB | 1723 MiB |
| **SH delta gate predicted peak** | 1596 MiB | 1596 MiB | 1596 MiB | 1596 MiB |
| **peak RSS in SH Bake (sampled)** | 1942 MiB | 673 MiB | 1405 MiB | 1934 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 2799 MiB |  | 2163 MiB | 2584 MiB |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 106626 | 379 MiB | 507 MiB | 194 MiB / 73 MiB |
| SH Analysis | 8 | 29 MiB | 104 MiB | 104 MiB / 29 MiB |
| Direct SH Bake | 35 | 25 MiB | 455 MiB | 341 MiB / 14 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 3 of 202 (128,129,130) | 3 (128,129,130; 53 charts) | 0 | 3 of 202 | 0 () |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1246452 samples), 0 re-evaluated of 79772928, 0 served by the chunk memo; also traced: 79772928 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 0 re-evaluated of 166821120, 0 served by the chunk memo; also traced: 166821120 for no baseline record; 0 changed triangles; chunks 31302 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 14648 missed; later bounce 2 0 hit, 14648 missed; later bounce 3 0 hit, 14648 missed; later bounce 4 0 hit, 14648 missed; probe gather 0 hit, 16654 missed; 75246 entries written; keys 22255.7 ms (CPU, summed over workers), face sources 118.9 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 1407 partition(s) read, 0 inert, 0 live, in 11.1 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 202 layer(s) hit
  lightmap block memo: 73 of 675 block(s) hit, keyed in 5390.9 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 1407 of 1407 partition(s) read, 1257 inert, 150 live, in 334.0 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1246452 samples), 1734080 re-evaluated of 79772928, 78038848 served by the chunk memo; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 2295552 re-evaluated of 166821120, 164525568 served by the chunk memo; 0 changed triangles; chunks 0 written, 31302 carried
  sh_ray_chunk: later bounce 1 14341 hit, 307 missed; later bounce 2 14341 hit, 307 missed; later bounce 3 14341 hit, 307 missed; later bounce 4 14341 hit, 307 missed; probe gather 16444 hit, 210 missed; 1438 entries written; keys 17040.7 ms (CPU, summed over workers), face sources 107.0 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 1407 of 1407 partition(s) read, 1257 inert, 150 live, in 332.1 ms
  shadowmask_atlas miss
  shadowmask layer: 199 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 199 of 202 layer(s) hit
  lightmap block memo: 0 of 5 block(s) hit, keyed in 53.1 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 317558 re-traced (re-trace set, 13623 of 1246452 samples), 79455370 re-evaluated of 79772928, 0 served by the chunk memo; probe rays 298650 re-traced (re-trace set, 9088 of 651645 samples), 166522470 re-evaluated of 166821120, 0 served by the chunk memo; 48 changed triangles; chunks 540 written, 30762 carried
  sh_ray_chunk: later bounce 1 14346 hit, 302 missed; later bounce 2 14181 hit, 467 missed; later bounce 3 13209 hit, 1439 missed; later bounce 4 11228 hit, 3420 missed; probe gather 12883 hit, 3771 missed; 9399 entries written; keys 20776.4 ms (CPU, summed over workers), face sources 115.0 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 981 of 1407 partition(s) read, 862 inert, 119 live, in 225.7 ms
  shadowmask_atlas miss
  shadowmask layer: 96 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 96 of 202 layer(s) hit
  lightmap block memo: 381 of 383 block(s) hit, keyed in 2498.2 ms
```

</details>

