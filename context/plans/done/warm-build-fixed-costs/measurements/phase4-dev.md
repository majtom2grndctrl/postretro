# phase4-dev

```
label: phase4-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-05 07:14:29 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase4/bin/dev
prl-build sha256: 5aed0946643e19435b1fd167409e4042ce179c0e5c36f7bb6106486850f7bf58
repo HEAD: 4fd125b32
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 2.09 4.05 7.11
```

Note: binaries built at 4fd125b32 (Task 24, faces per brush side and pre-collapse pocket; `TRACER_EPOCH` 8), pinned by the sha256 above. From this label on, the log also carries the shadowmask cut groups at debug, so `shadowmask layers re-baked with their cut group` is counted; face counts and the SH grid need `--verbose` and are in `faces-impact.md`.

## campaign-test

Edits: light: entity 30 "light" +10; brush: entity 0 brush 72 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.07 | 0.07 | 0.07 |
| Parsing | 0.06 | 0.04 | 0.05 | 0.04 |
| Partitioning | 0.06 | 0.06 | 0.06 | 0.06 |
| DataScript | 0.73 | 0.06 | 0.06 | 0.05 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.01 | 0.01 | 0.01 | 0.01 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.88 | 0.00 | 0.00 | 0.88 |
| Probe Grid | 0.05 | 0.06 | 0.06 | 0.06 |
| SH Gates | 0.19 | 0.19 | 0.19 | 0.20 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.12 | 0.11 | 0.10 | 0.11 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 21.44 | 0.62 | 19.14 | 18.97 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.78 | 0.16 | 0.16 | 0.16 |
| Direct SH Bake | 0.94 | 0.19 | 0.85 | 0.89 |
| Animated Direct SH Bake | 0.06 | 0.02 | 0.02 | 0.02 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.06 | 0.03 | 0.01 | 0.08 |
| Mover Pose Light | 0.03 | 0.01 | 0.01 | 0.01 |
| SH Analysis | 1.13 | 0.24 | 1.15 | 1.13 |
| Billboard Direct Scatter Bake | 0.05 | 0.02 | 0.02 | 0.04 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Mover Probe Shadows | 0.01 | 0.01 | 0.01 | 0.01 |
| Atlas Preparation | 0.26 | 0.25 | 0.24 | 0.24 |
| Coverage Proof | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Residency Set | 0.03 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 4.74 | 0.03 | 1.03 | 1.72 |
| · TexelSteps (CPU sum) | 1.02 | 0.00 | 0.53 | 0.84 |
| ShadowmaskAtlas | 1.73 | 0.00 | 0.84 | 1.13 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 4.32 | 0.33 | 0.31 | 1.00 |
| · TexelSteps (CPU sum) | 0.28 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.04 | 0.05 | 0.03 | 0.06 |
| Mover Anim Shadows | 0.29 | 0.04 | 0.03 | 0.27 |
| TextureMips | 0.01 | 0.01 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.08 | 0.02 | 0.08 | 0.07 |
| ClusterDirectory | 0.05 | 0.05 | 0.05 | 0.05 |
| Packing | 0.63 | 0.47 | 0.69 | 0.69 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.04 | 0.04 | 0.04 | 0.04 |
| **Total** | 38.90 | 3.20 | 25.36 | 28.12 |
| **Σ top-level (bounds in Packing)** | 38.88 | 3.21 | 25.34 | 28.10 |
| **residual (Total − Σ)** | 0.02 | -0.01 | 0.02 | 0.02 |
| **residual rounding (±)** | 0.210 | 0.210 | 0.210 | 0.210 |
| **Σ top-level as printed** | 38.88 | 3.21 | 25.34 | 28.10 |
| **wall (time)** | 39.04 | 3.27 | 25.46 | 28.23 |
| **peak RSS** | 1895 MiB | 803 MiB | 1231 MiB | 1515 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 15 |  | 12 of 15 | 8 of 17 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14 |  | 0,2,6 | 0,1,2,3,4,5,6,7,8 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 15 |  | 12 of 15 | 8 of 17 |
| **lightmap blocks hit / probed** | 0 / 73 |  | 19 / 27 | 44 / 46 |
| **block memo keying (ms)** | 344.6 |  | 84.9 | 173.2 |
| **inert verdicts read / partitions** | 0 / 48 | 48 / 48 | 48 / 48 | 18 / 61 |
| **inert / live** | 0 / 0 | 13 / 35 | 13 / 35 | 5 / 13 |
| **verdict probe (ms)** | 0.5 | 11.9 | 11.7 | 7.3 |
| **gate span (ms, telemetry)** | 0 | 0 | 0 | 0 |
| **window partitions** | 165 |  | 33 | 115 |
| **window most admitted** | 165 |  | 33 | 115 |
| **window most charged / share** | 1718 MiB / 15655 MiB |  | 662 MiB / 15655 MiB | 1269 MiB / 15655 MiB |
| **resident partitions peak** | 113 MiB |  | 111 MiB | 127 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 29030 |
| **SH patch rays re-evaluated / of** | 0 / 6614464 |  | 2327680 / 6614464 | 6586010 / 6615040 |
| **SH patch rays also traced** | 6614464 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 4286784 (4242240) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 44128 |
| **SH probe rays re-evaluated / of** | 0 / 15892224 |  | 15827200 / 15892224 | 15846560 / 15890688 |
| **SH probe rays also traced** | 15892224 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 65024 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 1222 |  | 733 / 489 | 869 / 353 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 1222 |  | 383 / 839 | 452 / 770 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 1222 |  | 233 / 989 | 352 / 870 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 1222 |  | 10 / 1212 | 107 / 1115 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 1384 |  | 9 / 1375 | 12 / 1372 |
| **sh_ray_chunk entries written** | 6272 |  | 4904 | 4480 |
| **sh_ray_chunk keys (CPU ms, summed)** | 1851.3 |  | 1702.5 | 1719.0 |
| **sh_ray_chunk face sources (wall ms)** | 44.7 |  | 46.2 | 45.6 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 1465 MiB | 1465 MiB | 1465 MiB | 1465 MiB |
| **SH delta gate predicted peak** | 753 MiB | 753 MiB | 753 MiB | 753 MiB |
| **peak RSS in SH Bake (sampled)** | 478 MiB | 133 MiB | 457 MiB | 470 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 672 MiB |  | 615 MiB | 654 MiB |
| **peak RSS in Lightmap Bake (sampled)** | 1512 MiB |  | 979 MiB | 1222 MiB |
| **oversize faces cut (into sub-faces)** | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| **shadowmask layers re-baked with their cut group** | 0 |  | 0 | 0 |
| **shadowmask ownership drops** | 0 | 0 | 0 | 0 |
| **watertight odd spans** | 6 | 6 | 6 | 6 |
| **coplanar conflicts** | 0 | 0 | 0 | 0 |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 8962 | 42 MiB | 69 MiB | 21 MiB / 7 MiB |
| SH Analysis | 16 | 11 MiB | 45 MiB | 43 MiB / 11 MiB |
| Direct SH Bake | 17 | 6 MiB | 135 MiB | 119 MiB / 3 MiB |

**Negative residual: -0.01 s.**

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 3 of 15 (0,2,6) | 3 (0,2,6; 22 charts) | 0 | 3 of 15 | 1 (6) |
| brush | 9 of 17 (0,1,2,3,4,5,6,7,8) | 16 (0,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16; 691 charts) | 1 | 9 of 17 | 14 (0,2,3,4,5,6,7,8,11,12,13,14,15,16) |

### Exactness (cmp)

```
noop vs cold: identical (114329371 / 114329371 bytes)
dump-base vs cold: identical (114329371 / 114329371 bytes)
dump-light vs light: identical (114328101 / 114328101 bytes)
dump-brush vs brush: identical (114328182 / 114328182 bytes)
light vs nocache-light: identical (114328101 / 114328101 bytes)
brush vs nocache-brush: identical (114328182 / 114328182 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 103351 samples), 0 re-evaluated of 6614464, 0 served by the chunk memo; also traced: 6614464 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 0 re-evaluated of 15892224, 0 served by the chunk memo; also traced: 15892224 for no baseline record; 0 changed triangles; chunks 2606 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 1222 missed; later bounce 2 0 hit, 1222 missed; later bounce 3 0 hit, 1222 missed; later bounce 4 0 hit, 1222 missed; probe gather 0 hit, 1384 missed; 6272 entries written; keys 1851.3 ms (CPU, summed over workers), face sources 44.7 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 48 partition(s) read, 0 inert, 0 live, in 0.5 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer 7: memo miss
  shadowmask layer 8: memo miss
  shadowmask layer 9: memo miss
  shadowmask layer 10: memo miss
  shadowmask layer 11: memo miss
  shadowmask layer 12: memo miss
  shadowmask layer 13: memo miss
  shadowmask layer 14: memo miss
  shadowmask layer: 0 of 15 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 15 layer(s) hit
  lightmap block memo: 0 of 73 block(s) hit, keyed in 344.6 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 48 of 48 partition(s) read, 13 inert, 35 live, in 11.9 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 103351 samples), 2327680 re-evaluated of 6614464, 4286784 served by the chunk memo (4242240 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 15827200 re-evaluated of 15892224, 65024 served by the chunk memo; 0 changed triangles; chunks 0 written, 2606 carried
  sh_ray_chunk: later bounce 1 733 hit, 489 missed; later bounce 2 383 hit, 839 missed; later bounce 3 233 hit, 989 missed; later bounce 4 10 hit, 1212 missed; probe gather 9 hit, 1375 missed; 4904 entries written; keys 1702.5 ms (CPU, summed over workers), face sources 46.2 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 48 of 48 partition(s) read, 13 inert, 35 live, in 11.7 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo hit
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo hit
  shadowmask layer 4: memo hit
  shadowmask layer 5: memo hit
  shadowmask layer 6: memo miss
  shadowmask layer 7: memo hit
  shadowmask layer 8: memo hit
  shadowmask layer 9: memo hit
  shadowmask layer 10: memo hit
  shadowmask layer 11: memo hit
  shadowmask layer 12: memo hit
  shadowmask layer 13: memo hit
  shadowmask layer 14: memo hit
  shadowmask layer: 12 of 15 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 12 of 15 layer(s) hit
  lightmap block memo: 19 of 27 block(s) hit, keyed in 84.9 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 29030 re-traced (re-trace set, 8682 of 103360 samples), 6586010 re-evaluated of 6615040, 0 served by the chunk memo; probe rays 44128 re-traced (re-trace set, 15312 of 62073 samples), 15846560 re-evaluated of 15890688, 0 served by the chunk memo; 32 changed triangles; chunks 784 written, 1822 carried
  sh_ray_chunk: later bounce 1 869 hit, 353 missed; later bounce 2 452 hit, 770 missed; later bounce 3 352 hit, 870 missed; later bounce 4 107 hit, 1115 missed; probe gather 12 hit, 1372 missed; 4480 entries written; keys 1719.0 ms (CPU, summed over workers), face sources 45.6 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 18 of 61 partition(s) read, 5 inert, 13 live, in 7.3 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer 7: memo miss
  shadowmask layer 8: memo miss
  shadowmask layer 9: memo hit
  shadowmask layer 10: memo hit
  shadowmask layer 11: memo hit
  shadowmask layer 12: memo hit
  shadowmask layer 13: memo hit
  shadowmask layer 14: memo hit
  shadowmask layer 15: memo hit
  shadowmask layer 16: memo hit
  shadowmask layer: 8 of 17 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 8 of 17 layer(s) hit
  lightmap block memo: 44 of 46 block(s) hit, keyed in 173.2 ms
```

</details>

## e24-environment-test

Edits: light: entity 14 "light" +10; brush: entity 0 brush 34 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.02 | 0.02 | 0.03 |
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.03 | 0.03 | 0.02 | 0.03 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.15 | 0.00 | 0.00 | 0.15 |
| Probe Grid | 0.01 | 0.01 | 0.01 | 0.01 |
| SH Gates | 0.06 | 0.07 | 0.06 | 0.06 |
| TexValidation | 0.04 | 0.01 | 0.01 | 0.01 |
| Materials | 0.03 | 0.03 | 0.02 | 0.03 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 2.20 | 0.14 | 1.38 | 1.38 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 0.13 | 0.03 | 0.11 | 0.13 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.13 | 0.04 | 0.06 | 0.10 |
| SH Analysis | 0.48 | 0.09 | 0.47 | 0.48 |
| Billboard Direct Scatter Bake | 0.04 | 0.01 | 0.01 | 0.02 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Atlas Preparation | 0.08 | 0.07 | 0.07 | 0.07 |
| Coverage Proof | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Residency Set | 0.01 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 9.90 | 0.03 | 1.45 | 2.93 |
| · TexelSteps (CPU sum) | 2.96 | 0.00 | 1.33 | 2.73 |
| ShadowmaskAtlas | 3.82 | 0.00 | 1.16 | 2.56 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.31 | 0.01 | 0.31 | 0.33 |
| ClusterDirectory | 0.00 | 0.01 | 0.00 | 0.00 |
| Packing | 0.29 | 0.14 | 0.28 | 0.29 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.03 | 0.03 | 0.04 | 0.04 |
| **Total** | 17.86 | 0.84 | 5.56 | 8.73 |
| **Σ top-level (bounds in Packing)** | 17.83 | 0.82 | 5.54 | 8.72 |
| **residual (Total − Σ)** | 0.03 | 0.02 | 0.02 | 0.01 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 17.83 | 0.82 | 5.54 | 8.72 |
| **wall (time)** | 17.97 | 0.86 | 5.64 | 8.83 |
| **peak RSS** | 1365 MiB | 243 MiB | 1124 MiB | 1407 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 7 |  | 3 of 7 | 0 of 7 |
| **lightmap layers missed** | 0,1,2,3,4,5,6 |  | 1,2,3,6 | 0,1,2,3,4,5,6 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 7 |  | 3 of 7 | 0 of 7 |
| **lightmap blocks hit / probed** | 0 / 48 |  | 32 / 39 | 47 / 48 |
| **block memo keying (ms)** | 201.0 |  | 84.8 | 153.1 |
| **inert verdicts read / partitions** | 0 / 62 | 62 / 62 | 62 / 62 | 23 / 62 |
| **inert / live** | 0 / 0 | 22 / 40 | 22 / 40 | 8 / 15 |
| **verdict probe (ms)** | 0.6 | 12.4 | 14.1 | 7.2 |
| **gate span (ms, telemetry)** | 0 | 1 | 0 | 0 |
| **window partitions** | 77 |  | 44 | 77 |
| **window most admitted** | 77 |  | 44 | 77 |
| **window most charged / share** | 1822 MiB / 15726 MiB |  | 971 MiB / 15726 MiB | 1822 MiB / 15726 MiB |
| **resident partitions peak** | 180 MiB |  | 228 MiB | 448 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 10924 |
| **SH patch rays re-evaluated / of** | 0 / 3041920 |  | 1940992 / 3041920 | 3031252 / 3042176 |
| **SH patch rays also traced** | 3041920 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 1100928 (1100928) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 6503 |
| **SH probe rays re-evaluated / of** | 0 / 5969408 |  | 5969408 / 5969408 | 5962905 / 5969408 |
| **SH probe rays also traced** | 5969408 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 0 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 508 |  | 235 / 273 | 390 / 118 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 508 |  | 2 / 506 | 208 / 300 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 508 |  | 0 / 508 | 4 / 504 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 508 |  | 0 / 508 | 0 / 508 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 529 |  | 0 / 529 | 0 / 529 |
| **sh_ray_chunk entries written** | 2561 |  | 2324 | 1959 |
| **sh_ray_chunk keys (CPU ms, summed)** | 711.9 |  | 635.3 | 653.6 |
| **sh_ray_chunk face sources (wall ms)** | 20.3 |  | 21.0 | 19.2 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 96 MiB | 96 MiB | 96 MiB | 96 MiB |
| **SH delta gate predicted peak** | 168 MiB | 168 MiB | 168 MiB | 168 MiB |
| **peak RSS in SH Bake (sampled)** | 129 MiB |  | 86 MiB | 106 MiB |
| **peak RSS in Lightmap Bake (sampled)** | 1338 MiB |  | 1100 MiB | 1378 MiB |
| **oversize faces cut (into sub-faces)** | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| **shadowmask layers re-baked with their cut group** | 0 |  | 0 | 0 |
| **shadowmask ownership drops** | 0 | 0 | 0 | 0 |
| **coplanar conflicts** | 0 | 0 | 0 | 0 |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 3636 | 21 MiB | 38 MiB | 8 MiB / 3 MiB |
| SH Analysis | 13 | 6 MiB | 18 MiB | 16 MiB / 5 MiB |
| Direct SH Bake | 12 | 6 MiB | 25 MiB | 10 MiB / 2 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 4 of 7 (1,2,3,6) | 4 (1,2,3,6; 46 charts) | 0 | 4 of 7 | 0 () |
| brush | 7 of 7 (0,1,2,3,4,5,6) | 1 (6; 67 charts) | 6 | 7 of 7 | 1 (6) |

### Exactness (cmp)

```
noop vs cold: identical (14928068 / 14928068 bytes)
dump-base vs cold: identical (14928068 / 14928068 bytes)
dump-light vs light: identical (14970663 / 14970663 bytes)
dump-brush vs brush: identical (14942957 / 14942957 bytes)
light vs nocache-light: identical (14970663 / 14970663 bytes)
brush vs nocache-brush: identical (14942957 / 14942957 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 47530 samples), 0 re-evaluated of 3041920, 0 served by the chunk memo; also traced: 3041920 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 0 re-evaluated of 5969408, 0 served by the chunk memo; also traced: 5969408 for no baseline record; 0 changed triangles; chunks 1037 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 508 missed; later bounce 2 0 hit, 508 missed; later bounce 3 0 hit, 508 missed; later bounce 4 0 hit, 508 missed; probe gather 0 hit, 529 missed; 2561 entries written; keys 711.9 ms (CPU, summed over workers), face sources 20.3 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 62 partition(s) read, 0 inert, 0 live, in 0.6 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
  lightmap block memo: 0 of 48 block(s) hit, keyed in 201.0 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 62 of 62 partition(s) read, 22 inert, 40 live, in 12.4 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 47530 samples), 1940992 re-evaluated of 3041920, 1100928 served by the chunk memo (1100928 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 5969408 re-evaluated of 5969408, 0 served by the chunk memo; 0 changed triangles; chunks 0 written, 1037 carried
  sh_ray_chunk: later bounce 1 235 hit, 273 missed; later bounce 2 2 hit, 506 missed; later bounce 3 0 hit, 508 missed; later bounce 4 0 hit, 508 missed; probe gather 0 hit, 529 missed; 2324 entries written; keys 635.3 ms (CPU, summed over workers), face sources 21.0 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 62 of 62 partition(s) read, 22 inert, 40 live, in 14.1 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo hit
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo hit
  shadowmask layer 5: memo hit
  shadowmask layer 6: memo miss
  shadowmask layer: 3 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 3 of 7 layer(s) hit
  lightmap block memo: 32 of 39 block(s) hit, keyed in 84.8 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 10924 re-traced (re-trace set, 2521 of 47534 samples), 3031252 re-evaluated of 3042176, 0 served by the chunk memo; probe rays 6503 re-traced (re-trace set, 2185 of 23318 samples), 5962905 re-evaluated of 5969408, 0 served by the chunk memo; 38 changed triangles; chunks 216 written, 821 carried
  sh_ray_chunk: later bounce 1 390 hit, 118 missed; later bounce 2 208 hit, 300 missed; later bounce 3 4 hit, 504 missed; later bounce 4 0 hit, 508 missed; probe gather 0 hit, 529 missed; 1959 entries written; keys 653.6 ms (CPU, summed over workers), face sources 19.2 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 23 of 62 partition(s) read, 8 inert, 15 live, in 7.2 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
  lightmap block memo: 47 of 48 block(s) hit, keyed in 153.1 ms
```

</details>

## stress-street

Edits: light: entity 3 "light" +10; brush: entity 2 brush 1 +1 z

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.18 | 0.18 | 0.17 |
| Parsing | 0.62 | 0.64 | 0.65 | 0.65 |
| Partitioning | 0.44 | 0.47 | 0.47 | 0.50 |
| DataScript | 0.12 | 0.06 | 0.05 | 0.06 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.05 | 0.05 | 0.05 | 0.05 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.02 |
| Cell Visibility | 0.10 | 0.00 | 0.01 | 0.10 |
| NavMesh | 0.05 | 0.00 | 0.00 | 0.06 |
| Probe Grid | 0.06 | 0.07 | 0.06 | 0.07 |
| SH Gates | 0.40 | 0.43 | 0.41 | 0.43 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.14 | 0.13 | 0.12 | 0.13 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 23.72 | 0.84 | 14.42 | 14.51 |
| SH Cost Accounting | 0.01 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.34 | 0.08 | 0.09 | 0.09 |
| Direct SH Bake | 1.06 | 0.19 | 0.88 | 0.85 |
| Animated Direct SH Bake | 0.02 | 0.01 | 0.01 | 0.01 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.40 | 0.10 | 0.10 | 0.11 |
| SH Analysis | 2.72 | 0.41 | 2.74 | 2.71 |
| Billboard Direct Scatter Bake | 0.24 | 0.03 | 0.03 | 0.05 |
| ChunkLightList | 0.04 | 0.00 | 0.04 | 0.04 |
| Atlas Preparation | 0.56 | 0.58 | 0.56 | 0.79 |
| Coverage Proof | 0.12 | 0.13 | 0.12 | 0.12 |
| Cell Residency Set | 5.60 | 0.06 | 0.07 | 0.29 |
| Lightmap Bake | 50.40 | 0.16 | 1.12 | 4.47 |
| · TexelSteps (CPU sum) | 3.17 | 0.00 | 0.66 | 0.78 |
| ShadowmaskAtlas | 5.71 | 0.01 | 1.07 | 1.66 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 1.29 | 0.09 | 0.08 | 0.21 |
| · TexelSteps (CPU sum) | 0.06 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.02 | 0.02 | 0.02 | 0.01 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.07 | 0.07 | 0.07 | 0.07 |
| Packing | 2.85 | 1.55 | 2.85 | 2.84 |
| · SH bound | 0.12 | 0.12 | 0.12 | 0.14 |
| · Lightmap bound | 0.11 | 0.11 | 0.11 | 0.11 |
| Build Finish | 0.06 | 0.04 | 0.05 | 0.04 |
| **Total** | 97.33 | 6.49 | 26.43 | 31.21 |
| **Σ top-level (bounds in Packing)** | 97.26 | 6.44 | 26.36 | 31.14 |
| **residual (Total − Σ)** | 0.07 | 0.05 | 0.07 | 0.07 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 97.26 | 6.44 | 26.36 | 31.14 |
| **wall (time)** | 97.47 | 6.56 | 26.55 | 31.34 |
| **peak RSS** | 2100 MiB | 1144 MiB | 1554 MiB | 1593 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 44 |  | 38 of 44 | 33 of 44 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43 |  | 21,26,27,30,31,36 | 15,16,21,26,27,28,29,30,31,32,36 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 44 |  | 38 of 44 | 33 of 44 |
| **lightmap blocks hit / probed** | 161 / 1148 |  | 257 / 317 | 398 / 407 |
| **block memo keying (ms)** | 1114.4 |  | 112.8 | 259.0 |
| **inert verdicts read / partitions** | 0 / 250 | 250 / 250 | 250 / 250 | 229 / 250 |
| **inert / live** | 0 / 0 | 72 / 178 | 72 / 178 | 65 / 164 |
| **verdict probe (ms)** | 2.9 | 86.8 | 76.0 | 56.7 |
| **gate span (ms, telemetry)** | 2 | 2 | 2 | 2 |
| **window partitions** | 1012 |  | 138 | 253 |
| **window most admitted** | 1012 |  | 138 | 253 |
| **window most charged / share** | 6183 MiB / 15504 MiB |  | 1040 MiB / 15504 MiB | 1644 MiB / 15504 MiB |
| **resident partitions peak** | 240 MiB |  | 108 MiB | 75 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 4571 |
| **SH patch rays re-evaluated / of** | 0 / 19518336 |  | 8736384 / 19518336 | 19513637 / 19518208 |
| **SH patch rays also traced** | 19518336 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 10781952 (10781952) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 1158 |
| **SH probe rays re-evaluated / of** | 0 / 61389312 |  | 61389312 / 61389312 | 61388154 / 61389312 |
| **SH probe rays also traced** | 61389312 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 0 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 2979 |  | 1645 / 1334 | 2207 / 772 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 2979 |  | 144 / 2835 | 224 / 2755 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 2979 |  | 0 / 2979 | 0 / 2979 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 2979 |  | 0 / 2979 | 0 / 2979 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 4367 |  | 0 / 4367 | 0 / 4367 |
| **sh_ray_chunk entries written** | 16283 |  | 14494 | 13852 |
| **sh_ray_chunk keys (CPU ms, summed)** | 9831.0 |  | 9781.1 | 9861.9 |
| **sh_ray_chunk face sources (wall ms)** | 46.2 |  | 45.8 | 46.2 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 658 MiB | 658 MiB | 658 MiB | 658 MiB |
| **SH delta gate predicted peak** | 320 MiB | 320 MiB | 320 MiB | 320 MiB |
| **peak RSS in SH Bake (sampled)** | 683 MiB | 214 MiB | 648 MiB | 686 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 942 MiB |  | 888 MiB | 854 MiB |
| **peak RSS in Lightmap Bake (sampled)** | 1958 MiB | 953 MiB | 1317 MiB | 1421 MiB |
| **oversize faces cut (into sub-faces)** | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| **shadowmask layers re-baked with their cut group** | 0 |  | 0 | 0 |
| **shadowmask ownership drops** | 5 | 5 | 5 | 5 |
| **watertight odd spans** | 2 | 2 | 2 | 2 |
| **coplanar conflicts** | 0 | 0 | 0 | 0 |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 23680 | 143 MiB | 188 MiB | 74 MiB / 34 MiB |
| SH Analysis | 1 | 28 MiB | 102 MiB | 102 MiB / 28 MiB |
| Direct SH Bake | 26 | 13 MiB | 157 MiB | 124 MiB / 5 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 6 of 44 (21,26,27,30,31,36) | 6 (21,26,27,30,31,36; 219 charts) | 0 | 6 of 44 | 0 () |
| brush | 11 of 44 (15,16,21,26,27,28,29,30,31,32,36) | 2 (30,31; 33 charts) | 9 | 11 of 44 | 2 (30,31) |

### Exactness (cmp)

```
noop vs cold: identical (126141327 / 126141327 bytes)
dump-base vs cold: identical (126141327 / 126141327 bytes)
dump-light vs light: identical (126211606 / 126211606 bytes)
dump-brush vs brush: identical (126139638 / 126139638 bytes)
light vs nocache-light: identical (126211606 / 126211606 bytes)
brush vs nocache-brush: identical (126139638 / 126139638 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 304974 samples), 0 re-evaluated of 19518336, 0 served by the chunk memo; also traced: 19518336 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 0 re-evaluated of 61389312, 0 served by the chunk memo; also traced: 61389312 for no baseline record; 0 changed triangles; chunks 7346 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 2979 missed; later bounce 2 0 hit, 2979 missed; later bounce 3 0 hit, 2979 missed; later bounce 4 0 hit, 2979 missed; probe gather 0 hit, 4367 missed; 16283 entries written; keys 9831.0 ms (CPU, summed over workers), face sources 46.2 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 250 partition(s) read, 0 inert, 0 live, in 2.9 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer 7: memo miss
  shadowmask layer 8: memo miss
  shadowmask layer 9: memo miss
  shadowmask layer 10: memo miss
  shadowmask layer 11: memo miss
  shadowmask layer 12: memo miss
  shadowmask layer 13: memo miss
  shadowmask layer 14: memo miss
  shadowmask layer 15: memo miss
  shadowmask layer 16: memo miss
  shadowmask layer 17: memo miss
  shadowmask layer 18: memo miss
  shadowmask layer 19: memo miss
  shadowmask layer 20: memo miss
  shadowmask layer 21: memo miss
  shadowmask layer 22: memo miss
  shadowmask layer 23: memo miss
  shadowmask layer 24: memo miss
  shadowmask layer 25: memo miss
  shadowmask layer 26: memo miss
  shadowmask layer 27: memo miss
  shadowmask layer 28: memo miss
  shadowmask layer 29: memo miss
  shadowmask layer 30: memo miss
  shadowmask layer 31: memo miss
  shadowmask layer 32: memo miss
  shadowmask layer 33: memo miss
  shadowmask layer 34: memo miss
  shadowmask layer 35: memo miss
  shadowmask layer 36: memo miss
  shadowmask layer 37: memo miss
  shadowmask layer 38: memo miss
  shadowmask layer 39: memo miss
  shadowmask layer 40: memo miss
  shadowmask layer 41: memo miss
  shadowmask layer 42: memo miss
  shadowmask layer 43: memo miss
  shadowmask layer: 0 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 44 layer(s) hit
  lightmap block memo: 161 of 1148 block(s) hit, keyed in 1114.4 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 250 of 250 partition(s) read, 72 inert, 178 live, in 86.8 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 304974 samples), 8736384 re-evaluated of 19518336, 10781952 served by the chunk memo (10781952 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 61389312 re-evaluated of 61389312, 0 served by the chunk memo; 0 changed triangles; chunks 0 written, 7346 carried
  sh_ray_chunk: later bounce 1 1645 hit, 1334 missed; later bounce 2 144 hit, 2835 missed; later bounce 3 0 hit, 2979 missed; later bounce 4 0 hit, 2979 missed; probe gather 0 hit, 4367 missed; 14494 entries written; keys 9781.1 ms (CPU, summed over workers), face sources 45.8 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 250 of 250 partition(s) read, 72 inert, 178 live, in 76.0 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo hit
  shadowmask layer 1: memo hit
  shadowmask layer 2: memo hit
  shadowmask layer 3: memo hit
  shadowmask layer 4: memo hit
  shadowmask layer 5: memo hit
  shadowmask layer 6: memo hit
  shadowmask layer 7: memo hit
  shadowmask layer 8: memo hit
  shadowmask layer 9: memo hit
  shadowmask layer 10: memo hit
  shadowmask layer 11: memo hit
  shadowmask layer 12: memo hit
  shadowmask layer 13: memo hit
  shadowmask layer 14: memo hit
  shadowmask layer 15: memo hit
  shadowmask layer 16: memo hit
  shadowmask layer 17: memo hit
  shadowmask layer 18: memo hit
  shadowmask layer 19: memo hit
  shadowmask layer 20: memo hit
  shadowmask layer 21: memo miss
  shadowmask layer 22: memo hit
  shadowmask layer 23: memo hit
  shadowmask layer 24: memo hit
  shadowmask layer 25: memo hit
  shadowmask layer 26: memo miss
  shadowmask layer 27: memo miss
  shadowmask layer 28: memo hit
  shadowmask layer 29: memo hit
  shadowmask layer 30: memo miss
  shadowmask layer 31: memo miss
  shadowmask layer 32: memo hit
  shadowmask layer 33: memo hit
  shadowmask layer 34: memo hit
  shadowmask layer 35: memo hit
  shadowmask layer 36: memo miss
  shadowmask layer 37: memo hit
  shadowmask layer 38: memo hit
  shadowmask layer 39: memo hit
  shadowmask layer 40: memo hit
  shadowmask layer 41: memo hit
  shadowmask layer 42: memo hit
  shadowmask layer 43: memo hit
  shadowmask layer: 38 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 38 of 44 layer(s) hit
  lightmap block memo: 257 of 317 block(s) hit, keyed in 112.8 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 4571 re-traced (re-trace set, 811 of 304972 samples), 19513637 re-evaluated of 19518208, 0 served by the chunk memo; probe rays 1158 re-traced (re-trace set, 827 of 239802 samples), 61388154 re-evaluated of 61389312, 0 served by the chunk memo; 42 changed triangles; chunks 314 written, 7032 carried
  sh_ray_chunk: later bounce 1 2207 hit, 772 missed; later bounce 2 224 hit, 2755 missed; later bounce 3 0 hit, 2979 missed; later bounce 4 0 hit, 2979 missed; probe gather 0 hit, 4367 missed; 13852 entries written; keys 9861.9 ms (CPU, summed over workers), face sources 46.2 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 229 of 250 partition(s) read, 65 inert, 164 live, in 56.7 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo hit
  shadowmask layer 1: memo hit
  shadowmask layer 2: memo hit
  shadowmask layer 3: memo hit
  shadowmask layer 4: memo hit
  shadowmask layer 5: memo hit
  shadowmask layer 6: memo hit
  shadowmask layer 7: memo hit
  shadowmask layer 8: memo hit
  shadowmask layer 9: memo hit
  shadowmask layer 10: memo hit
  shadowmask layer 11: memo hit
  shadowmask layer 12: memo hit
  shadowmask layer 13: memo hit
  shadowmask layer 14: memo hit
  shadowmask layer 15: memo miss
  shadowmask layer 16: memo miss
  shadowmask layer 17: memo hit
  shadowmask layer 18: memo hit
  shadowmask layer 19: memo hit
  shadowmask layer 20: memo hit
  shadowmask layer 21: memo miss
  shadowmask layer 22: memo hit
  shadowmask layer 23: memo hit
  shadowmask layer 24: memo hit
  shadowmask layer 25: memo hit
  shadowmask layer 26: memo miss
  shadowmask layer 27: memo miss
  shadowmask layer 28: memo miss
  shadowmask layer 29: memo miss
  shadowmask layer 30: memo miss
  shadowmask layer 31: memo miss
  shadowmask layer 32: memo miss
  shadowmask layer 33: memo hit
  shadowmask layer 34: memo hit
  shadowmask layer 35: memo hit
  shadowmask layer 36: memo miss
  shadowmask layer 37: memo hit
  shadowmask layer 38: memo hit
  shadowmask layer 39: memo hit
  shadowmask layer 40: memo hit
  shadowmask layer 41: memo hit
  shadowmask layer 42: memo hit
  shadowmask layer 43: memo hit
  shadowmask layer: 33 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 33 of 44 layer(s) hit
  lightmap block memo: 398 of 407 block(s) hit, keyed in 259.0 ms
```

</details>

## stress-warren-crates

Edits: light: entity 3 "light" +10; brush: entity 0 brush 557 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.75 | 0.73 | 0.74 |
| Parsing | 0.28 | 0.26 | 0.25 | 0.25 |
| Partitioning | 0.35 | 0.36 | 0.35 | 0.36 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.04 | 0.04 | 0.04 | 0.04 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.02 | 0.00 | 0.00 | 0.02 |
| NavMesh | 1.75 | 0.00 | 0.00 | 1.74 |
| Probe Grid | 0.18 | 0.18 | 0.18 | 0.19 |
| SH Gates | 1.67 | 1.73 | 1.71 | 1.71 |
| TexValidation | 0.01 | 0.06 | 0.04 | 0.02 |
| Materials | 0.18 | 0.22 | 0.19 | 0.14 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 80.97 | 3.69 | 12.69 | 24.19 |
| SH Cost Accounting | 0.01 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 2.82 | 0.54 | 2.44 | 2.49 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 1.14 | 0.35 | 0.40 | 0.52 |
| SH Analysis | 5.82 | 0.82 | 5.56 | 5.57 |
| Billboard Direct Scatter Bake | 0.37 | 0.05 | 0.06 | 0.12 |
| ChunkLightList | 0.20 | 0.00 | 0.18 | 0.19 |
| Atlas Preparation | 0.13 | 0.13 | 0.13 | 0.13 |
| Coverage Proof | 0.08 | 0.07 | 0.07 | 0.07 |
| Cell Residency Set | 0.19 | 0.01 | 0.01 | 0.08 |
| Lightmap Bake | 53.63 | 0.38 | 1.57 | 19.05 |
| · TexelSteps (CPU sum) | 25.69 | 0.00 | 0.48 | 13.55 |
| ShadowmaskAtlas | 17.19 | 0.02 | 0.70 | 8.51 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.10 | 0.09 | 0.09 | 0.09 |
| Packing | 1.41 | 0.87 | 1.09 | 1.16 |
| · SH bound | 0.01 | 0.01 | 0.01 | 0.01 |
| · Lightmap bound | 0.01 | 0.01 | 0.01 | 0.01 |
| Build Finish | 0.09 | 0.10 | 0.09 | 0.09 |
| **Total** | 168.69 | 10.80 | 28.62 | 67.53 |
| **Σ top-level (bounds in Packing)** | 168.67 | 10.75 | 28.60 | 67.50 |
| **residual (Total − Σ)** | 0.02 | 0.05 | 0.02 | 0.03 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 168.67 | 10.75 | 28.60 | 67.50 |
| **wall (time)** | 169.05 | 10.92 | 28.81 | 67.84 |
| **peak RSS** | 4967 MiB | 2233 MiB | 2733 MiB | 4338 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 211 |  | 207 of 211 | 81 of 214 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64,65,66,67,68,69,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,89,90,91,92,93,94,95,96,97,98,99,100,101,102,103,104,105,106,107,108,109,110,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,126,127,128,129,130,131,132,133,134,135,136,137,138,139,140,141,142,143,144,145,146,147,148,149,150,151,152,153,154,155,156,157,158,159,160,161,162,163,164,165,166,167,168,169,170,171,172,173,174,175,176,177,178,179,180,181,182,183,184,185,186,187,188,189,190,191,192,193,194,195,196,197,198,199,200,201,202,203,204,205,206,207,208,209,210 |  | 127,128,129,130 | 4,5,6,7,8,9,10,16,17,18,19,20,21,22,26,27,29,30,33,34,35,36,40,41,45,46,47,48,49,50,51,56,57,58,59,62,63,64,65,66,67,68,69,70,71,74,75,76,77,78,79,80,81,84,85,86,87,88,89,91,92,93,94,95,96,97,98,99,100,101,103,104,105,106,107,108,109,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,127,128,129,130,131,132,133,134,140,142,143,144,145,146,152,153,154,155,156,157,158,160,161,162,163,164,165,166,173,183,184,190,191,193,196,197,201,202,204,205,212 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 211 |  | 207 of 211 | 81 of 214 |
| **lightmap blocks hit / probed** | 74 / 675 |  | 3 / 8 | 452 / 454 |
| **block memo keying (ms)** | 5462.2 |  | 82.1 | 2994.8 |
| **inert verdicts read / partitions** | 0 / 1409 | 1409 / 1409 | 1409 / 1409 | 838 / 1407 |
| **inert / live** | 0 / 0 | 1261 / 148 | 1261 / 148 | 737 / 101 |
| **verdict probe (ms)** | 12.0 | 282.6 | 292.1 | 202.0 |
| **gate span (ms, telemetry)** | 1 | 1 | 1 | 1 |
| **window partitions** | 7174 |  | 136 | 4522 |
| **window most admitted** | 2044 |  | 136 | 1781 |
| **window most charged / share** | 14229 MiB / 14229 MiB |  | 1372 MiB / 14229 MiB | 14229 MiB / 14229 MiB |
| **resident partitions peak** | 1108 MiB |  | 143 MiB | 1090 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 158029 |
| **SH patch rays re-evaluated / of** | 0 / 78647936 |  | 1708544 / 78647936 | 78488499 / 78646528 |
| **SH patch rays also traced** | 78647936 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 76939392 (0) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 141406 |
| **SH probe rays re-evaluated / of** | 0 / 166821120 |  | 2295552 / 166821120 | 166679714 / 166821120 |
| **SH probe rays also traced** | 166821120 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 164525568 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 14648 |  | 14341 / 307 | 14354 / 294 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 14648 |  | 14341 / 307 | 14157 / 491 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 14648 |  | 14341 / 307 | 13211 / 1437 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 14648 |  | 14341 / 307 | 11553 / 3095 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 16654 |  | 16444 / 210 | 13163 / 3491 |
| **sh_ray_chunk entries written** | 75246 |  | 1438 | 8808 |
| **sh_ray_chunk keys (CPU ms, summed)** | 22022.4 |  | 18334.7 | 20671.1 |
| **sh_ray_chunk face sources (wall ms)** | 132.5 |  | 121.6 | 139.5 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 1718 MiB | 1718 MiB | 1718 MiB | 1718 MiB |
| **SH delta gate predicted peak** | 1596 MiB | 1596 MiB | 1596 MiB | 1596 MiB |
| **peak RSS in SH Bake (sampled)** | 1944 MiB | 667 MiB | 1391 MiB | 1977 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 2732 MiB |  | 2103 MiB | 2696 MiB |
| **peak RSS in Lightmap Bake (sampled)** | 4967 MiB |  | 2546 MiB | 4338 MiB |
| **oversize faces cut (into sub-faces)** | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| **shadowmask layers re-baked with their cut group** | 0 |  | 0 | 0 |
| **shadowmask ownership drops** | 0 | 0 | 0 | 0 |
| **coplanar conflicts** | 0 | 0 | 0 | 0 |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 106624 | 369 MiB | 496 MiB | 194 MiB / 73 MiB |
| SH Analysis | 8 | 29 MiB | 104 MiB | 104 MiB / 29 MiB |
| Direct SH Bake | 35 | 25 MiB | 455 MiB | 341 MiB / 14 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 4 of 211 (127,128,129,130) | 4 (127,128,129,130; 34 charts) | 0 | 4 of 211 | 0 () |
| brush | 133 of 214 (4,5,6,7,8,9,10,16,17,18,19,20,21,22,26,27,29,30,33,34,35,36,40,41,45,46,47,48,49,50,51,56,57,58,59,62,63,64,65,66,67,68,69,70,71,74,75,76,77,78,79,80,81,84,85,86,87,88,89,91,92,93,94,95,96,97,98,99,100,101,103,104,105,106,107,108,109,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,127,128,129,130,131,132,133,134,140,142,143,144,145,146,152,153,154,155,156,157,158,160,161,162,163,164,165,166,173,183,184,190,191,193,196,197,201,202,204,205,212) | 114 (76,77,78,103,104,105,106,107,108,109,110,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,126,127,128,129,130,131,132,133,134,135,136,137,138,139,140,141,142,143,144,145,146,147,148,149,150,151,152,153,154,155,156,157,158,159,160,161,162,163,164,165,166,167,168,169,170,171,172,173,174,175,176,177,178,179,180,181,182,183,184,185,186,187,188,189,190,191,192,193,194,195,196,197,198,199,200,201,202,203,204,205,206,207,208,209,210,211,212,213; 2805 charts) | 67 | 133 of 214 | 81 (77,78,104,106,107,108,109,110,111,112,113,114,115,116,117,118,120,121,122,123,124,126,127,128,129,130,131,132,133,134,135,136,137,138,139,140,141,142,143,144,145,146,147,148,149,150,151,152,158,159,160,161,162,163,165,169,170,171,172,173,182,183,184,188,189,190,191,192,193,194,195,196,197,198,200,201,204,205,207,208,211) |

### Exactness (cmp)

```
noop vs cold: identical (79337908 / 79337908 bytes)
dump-base vs cold: identical (79337908 / 79337908 bytes)
dump-light vs light: identical (79331576 / 79331576 bytes)
dump-brush vs brush: identical (79217154 / 79217154 bytes)
light vs nocache-light: identical (79331576 / 79331576 bytes)
brush vs nocache-brush: identical (79217154 / 79217154 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1228874 samples), 0 re-evaluated of 78647936, 0 served by the chunk memo; also traced: 78647936 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 0 re-evaluated of 166821120, 0 served by the chunk memo; also traced: 166821120 for no baseline record; 0 changed triangles; chunks 31302 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 14648 missed; later bounce 2 0 hit, 14648 missed; later bounce 3 0 hit, 14648 missed; later bounce 4 0 hit, 14648 missed; probe gather 0 hit, 16654 missed; 75246 entries written; keys 22022.4 ms (CPU, summed over workers), face sources 132.5 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 1409 partition(s) read, 0 inert, 0 live, in 12.0 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo miss
  shadowmask layer 1: memo miss
  shadowmask layer 2: memo miss
  shadowmask layer 3: memo miss
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer 7: memo miss
  shadowmask layer 8: memo miss
  shadowmask layer 9: memo miss
  shadowmask layer 10: memo miss
  shadowmask layer 11: memo miss
  shadowmask layer 12: memo miss
  shadowmask layer 13: memo miss
  shadowmask layer 14: memo miss
  shadowmask layer 15: memo miss
  shadowmask layer 16: memo miss
  shadowmask layer 17: memo miss
  shadowmask layer 18: memo miss
  shadowmask layer 19: memo miss
  shadowmask layer 20: memo miss
  shadowmask layer 21: memo miss
  shadowmask layer 22: memo miss
  shadowmask layer 23: memo miss
  shadowmask layer 24: memo miss
  shadowmask layer 25: memo miss
  shadowmask layer 26: memo miss
  shadowmask layer 27: memo miss
  shadowmask layer 28: memo miss
  shadowmask layer 29: memo miss
  shadowmask layer 30: memo miss
  shadowmask layer 31: memo miss
  shadowmask layer 32: memo miss
  shadowmask layer 33: memo miss
  shadowmask layer 34: memo miss
  shadowmask layer 35: memo miss
  shadowmask layer 36: memo miss
  shadowmask layer 37: memo miss
  shadowmask layer 38: memo miss
  shadowmask layer 39: memo miss
  shadowmask layer 40: memo miss
  shadowmask layer 41: memo miss
  shadowmask layer 42: memo miss
  shadowmask layer 43: memo miss
  shadowmask layer 44: memo miss
  shadowmask layer 45: memo miss
  shadowmask layer 46: memo miss
  shadowmask layer 47: memo miss
  shadowmask layer 48: memo miss
  shadowmask layer 49: memo miss
  shadowmask layer 50: memo miss
  shadowmask layer 51: memo miss
  shadowmask layer 52: memo miss
  shadowmask layer 53: memo miss
  shadowmask layer 54: memo miss
  shadowmask layer 55: memo miss
  shadowmask layer 56: memo miss
  shadowmask layer 57: memo miss
  shadowmask layer 58: memo miss
  shadowmask layer 59: memo miss
  shadowmask layer 60: memo miss
  shadowmask layer 61: memo miss
  shadowmask layer 62: memo miss
  shadowmask layer 63: memo miss
  shadowmask layer 64: memo miss
  shadowmask layer 65: memo miss
  shadowmask layer 66: memo miss
  shadowmask layer 67: memo miss
  shadowmask layer 68: memo miss
  shadowmask layer 69: memo miss
  shadowmask layer 70: memo miss
  shadowmask layer 71: memo miss
  shadowmask layer 72: memo miss
  shadowmask layer 73: memo miss
  shadowmask layer 74: memo miss
  shadowmask layer 75: memo miss
  shadowmask layer 76: memo miss
  shadowmask layer 77: memo miss
  shadowmask layer 78: memo miss
  shadowmask layer 79: memo miss
  shadowmask layer 80: memo miss
  shadowmask layer 81: memo miss
  shadowmask layer 82: memo miss
  shadowmask layer 83: memo miss
  shadowmask layer 84: memo miss
  shadowmask layer 85: memo miss
  shadowmask layer 86: memo miss
  shadowmask layer 87: memo miss
  shadowmask layer 88: memo miss
  shadowmask layer 89: memo miss
  shadowmask layer 90: memo miss
  shadowmask layer 91: memo miss
  shadowmask layer 92: memo miss
  shadowmask layer 93: memo miss
  shadowmask layer 94: memo miss
  shadowmask layer 95: memo miss
  shadowmask layer 96: memo miss
  shadowmask layer 97: memo miss
  shadowmask layer 98: memo miss
  shadowmask layer 99: memo miss
  shadowmask layer 100: memo miss
  shadowmask layer 101: memo miss
  shadowmask layer 102: memo miss
  shadowmask layer 103: memo miss
  shadowmask layer 104: memo miss
  shadowmask layer 105: memo miss
  shadowmask layer 106: memo miss
  shadowmask layer 107: memo miss
  shadowmask layer 108: memo miss
  shadowmask layer 109: memo miss
  shadowmask layer 110: memo miss
  shadowmask layer 111: memo miss
  shadowmask layer 112: memo miss
  shadowmask layer 113: memo miss
  shadowmask layer 114: memo miss
  shadowmask layer 115: memo miss
  shadowmask layer 116: memo miss
  shadowmask layer 117: memo miss
  shadowmask layer 118: memo miss
  shadowmask layer 119: memo miss
  shadowmask layer 120: memo miss
  shadowmask layer 121: memo miss
  shadowmask layer 122: memo miss
  shadowmask layer 123: memo miss
  shadowmask layer 124: memo miss
  shadowmask layer 125: memo miss
  shadowmask layer 126: memo miss
  shadowmask layer 127: memo miss
  shadowmask layer 128: memo miss
  shadowmask layer 129: memo miss
  shadowmask layer 130: memo miss
  shadowmask layer 131: memo miss
  shadowmask layer 132: memo miss
  shadowmask layer 133: memo miss
  shadowmask layer 134: memo miss
  shadowmask layer 135: memo miss
  shadowmask layer 136: memo miss
  shadowmask layer 137: memo miss
  shadowmask layer 138: memo miss
  shadowmask layer 139: memo miss
  shadowmask layer 140: memo miss
  shadowmask layer 141: memo miss
  shadowmask layer 142: memo miss
  shadowmask layer 143: memo miss
  shadowmask layer 144: memo miss
  shadowmask layer 145: memo miss
  shadowmask layer 146: memo miss
  shadowmask layer 147: memo miss
  shadowmask layer 148: memo miss
  shadowmask layer 149: memo miss
  shadowmask layer 150: memo miss
  shadowmask layer 151: memo miss
  shadowmask layer 152: memo miss
  shadowmask layer 153: memo miss
  shadowmask layer 154: memo miss
  shadowmask layer 155: memo miss
  shadowmask layer 156: memo miss
  shadowmask layer 157: memo miss
  shadowmask layer 158: memo miss
  shadowmask layer 159: memo miss
  shadowmask layer 160: memo miss
  shadowmask layer 161: memo miss
  shadowmask layer 162: memo miss
  shadowmask layer 163: memo miss
  shadowmask layer 164: memo miss
  shadowmask layer 165: memo miss
  shadowmask layer 166: memo miss
  shadowmask layer 167: memo miss
  shadowmask layer 168: memo miss
  shadowmask layer 169: memo miss
  shadowmask layer 170: memo miss
  shadowmask layer 171: memo miss
  shadowmask layer 172: memo miss
  shadowmask layer 173: memo miss
  shadowmask layer 174: memo miss
  shadowmask layer 175: memo miss
  shadowmask layer 176: memo miss
  shadowmask layer 177: memo miss
  shadowmask layer 178: memo miss
  shadowmask layer 179: memo miss
  shadowmask layer 180: memo miss
  shadowmask layer 181: memo miss
  shadowmask layer 182: memo miss
  shadowmask layer 183: memo miss
  shadowmask layer 184: memo miss
  shadowmask layer 185: memo miss
  shadowmask layer 186: memo miss
  shadowmask layer 187: memo miss
  shadowmask layer 188: memo miss
  shadowmask layer 189: memo miss
  shadowmask layer 190: memo miss
  shadowmask layer 191: memo miss
  shadowmask layer 192: memo miss
  shadowmask layer 193: memo miss
  shadowmask layer 194: memo miss
  shadowmask layer 195: memo miss
  shadowmask layer 196: memo miss
  shadowmask layer 197: memo miss
  shadowmask layer 198: memo miss
  shadowmask layer 199: memo miss
  shadowmask layer 200: memo miss
  shadowmask layer 201: memo miss
  shadowmask layer 202: memo miss
  shadowmask layer 203: memo miss
  shadowmask layer 204: memo miss
  shadowmask layer 205: memo miss
  shadowmask layer 206: memo miss
  shadowmask layer 207: memo miss
  shadowmask layer 208: memo miss
  shadowmask layer 209: memo miss
  shadowmask layer 210: memo miss
  shadowmask layer: 0 of 211 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 211 layer(s) hit
  lightmap block memo: 74 of 675 block(s) hit, keyed in 5462.2 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 1409 of 1409 partition(s) read, 1261 inert, 148 live, in 282.6 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1228874 samples), 1708544 re-evaluated of 78647936, 76939392 served by the chunk memo; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 2295552 re-evaluated of 166821120, 164525568 served by the chunk memo; 0 changed triangles; chunks 0 written, 31302 carried
  sh_ray_chunk: later bounce 1 14341 hit, 307 missed; later bounce 2 14341 hit, 307 missed; later bounce 3 14341 hit, 307 missed; later bounce 4 14341 hit, 307 missed; probe gather 16444 hit, 210 missed; 1438 entries written; keys 18334.7 ms (CPU, summed over workers), face sources 121.6 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 1409 of 1409 partition(s) read, 1261 inert, 148 live, in 292.1 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo hit
  shadowmask layer 1: memo hit
  shadowmask layer 2: memo hit
  shadowmask layer 3: memo hit
  shadowmask layer 4: memo hit
  shadowmask layer 5: memo hit
  shadowmask layer 6: memo hit
  shadowmask layer 7: memo hit
  shadowmask layer 8: memo hit
  shadowmask layer 9: memo hit
  shadowmask layer 10: memo hit
  shadowmask layer 11: memo hit
  shadowmask layer 12: memo hit
  shadowmask layer 13: memo hit
  shadowmask layer 14: memo hit
  shadowmask layer 15: memo hit
  shadowmask layer 16: memo hit
  shadowmask layer 17: memo hit
  shadowmask layer 18: memo hit
  shadowmask layer 19: memo hit
  shadowmask layer 20: memo hit
  shadowmask layer 21: memo hit
  shadowmask layer 22: memo hit
  shadowmask layer 23: memo hit
  shadowmask layer 24: memo hit
  shadowmask layer 25: memo hit
  shadowmask layer 26: memo hit
  shadowmask layer 27: memo hit
  shadowmask layer 28: memo hit
  shadowmask layer 29: memo hit
  shadowmask layer 30: memo hit
  shadowmask layer 31: memo hit
  shadowmask layer 32: memo hit
  shadowmask layer 33: memo hit
  shadowmask layer 34: memo hit
  shadowmask layer 35: memo hit
  shadowmask layer 36: memo hit
  shadowmask layer 37: memo hit
  shadowmask layer 38: memo hit
  shadowmask layer 39: memo hit
  shadowmask layer 40: memo hit
  shadowmask layer 41: memo hit
  shadowmask layer 42: memo hit
  shadowmask layer 43: memo hit
  shadowmask layer 44: memo hit
  shadowmask layer 45: memo hit
  shadowmask layer 46: memo hit
  shadowmask layer 47: memo hit
  shadowmask layer 48: memo hit
  shadowmask layer 49: memo hit
  shadowmask layer 50: memo hit
  shadowmask layer 51: memo hit
  shadowmask layer 52: memo hit
  shadowmask layer 53: memo hit
  shadowmask layer 54: memo hit
  shadowmask layer 55: memo hit
  shadowmask layer 56: memo hit
  shadowmask layer 57: memo hit
  shadowmask layer 58: memo hit
  shadowmask layer 59: memo hit
  shadowmask layer 60: memo hit
  shadowmask layer 61: memo hit
  shadowmask layer 62: memo hit
  shadowmask layer 63: memo hit
  shadowmask layer 64: memo hit
  shadowmask layer 65: memo hit
  shadowmask layer 66: memo hit
  shadowmask layer 67: memo hit
  shadowmask layer 68: memo hit
  shadowmask layer 69: memo hit
  shadowmask layer 70: memo hit
  shadowmask layer 71: memo hit
  shadowmask layer 72: memo hit
  shadowmask layer 73: memo hit
  shadowmask layer 74: memo hit
  shadowmask layer 75: memo hit
  shadowmask layer 76: memo hit
  shadowmask layer 77: memo hit
  shadowmask layer 78: memo hit
  shadowmask layer 79: memo hit
  shadowmask layer 80: memo hit
  shadowmask layer 81: memo hit
  shadowmask layer 82: memo hit
  shadowmask layer 83: memo hit
  shadowmask layer 84: memo hit
  shadowmask layer 85: memo hit
  shadowmask layer 86: memo hit
  shadowmask layer 87: memo hit
  shadowmask layer 88: memo hit
  shadowmask layer 89: memo hit
  shadowmask layer 90: memo hit
  shadowmask layer 91: memo hit
  shadowmask layer 92: memo hit
  shadowmask layer 93: memo hit
  shadowmask layer 94: memo hit
  shadowmask layer 95: memo hit
  shadowmask layer 96: memo hit
  shadowmask layer 97: memo hit
  shadowmask layer 98: memo hit
  shadowmask layer 99: memo hit
  shadowmask layer 100: memo hit
  shadowmask layer 101: memo hit
  shadowmask layer 102: memo hit
  shadowmask layer 103: memo hit
  shadowmask layer 104: memo hit
  shadowmask layer 105: memo hit
  shadowmask layer 106: memo hit
  shadowmask layer 107: memo hit
  shadowmask layer 108: memo hit
  shadowmask layer 109: memo hit
  shadowmask layer 110: memo hit
  shadowmask layer 111: memo hit
  shadowmask layer 112: memo hit
  shadowmask layer 113: memo hit
  shadowmask layer 114: memo hit
  shadowmask layer 115: memo hit
  shadowmask layer 116: memo hit
  shadowmask layer 117: memo hit
  shadowmask layer 118: memo hit
  shadowmask layer 119: memo hit
  shadowmask layer 120: memo hit
  shadowmask layer 121: memo hit
  shadowmask layer 122: memo hit
  shadowmask layer 123: memo hit
  shadowmask layer 124: memo hit
  shadowmask layer 125: memo hit
  shadowmask layer 126: memo hit
  shadowmask layer 127: memo miss
  shadowmask layer 128: memo miss
  shadowmask layer 129: memo miss
  shadowmask layer 130: memo miss
  shadowmask layer 131: memo hit
  shadowmask layer 132: memo hit
  shadowmask layer 133: memo hit
  shadowmask layer 134: memo hit
  shadowmask layer 135: memo hit
  shadowmask layer 136: memo hit
  shadowmask layer 137: memo hit
  shadowmask layer 138: memo hit
  shadowmask layer 139: memo hit
  shadowmask layer 140: memo hit
  shadowmask layer 141: memo hit
  shadowmask layer 142: memo hit
  shadowmask layer 143: memo hit
  shadowmask layer 144: memo hit
  shadowmask layer 145: memo hit
  shadowmask layer 146: memo hit
  shadowmask layer 147: memo hit
  shadowmask layer 148: memo hit
  shadowmask layer 149: memo hit
  shadowmask layer 150: memo hit
  shadowmask layer 151: memo hit
  shadowmask layer 152: memo hit
  shadowmask layer 153: memo hit
  shadowmask layer 154: memo hit
  shadowmask layer 155: memo hit
  shadowmask layer 156: memo hit
  shadowmask layer 157: memo hit
  shadowmask layer 158: memo hit
  shadowmask layer 159: memo hit
  shadowmask layer 160: memo hit
  shadowmask layer 161: memo hit
  shadowmask layer 162: memo hit
  shadowmask layer 163: memo hit
  shadowmask layer 164: memo hit
  shadowmask layer 165: memo hit
  shadowmask layer 166: memo hit
  shadowmask layer 167: memo hit
  shadowmask layer 168: memo hit
  shadowmask layer 169: memo hit
  shadowmask layer 170: memo hit
  shadowmask layer 171: memo hit
  shadowmask layer 172: memo hit
  shadowmask layer 173: memo hit
  shadowmask layer 174: memo hit
  shadowmask layer 175: memo hit
  shadowmask layer 176: memo hit
  shadowmask layer 177: memo hit
  shadowmask layer 178: memo hit
  shadowmask layer 179: memo hit
  shadowmask layer 180: memo hit
  shadowmask layer 181: memo hit
  shadowmask layer 182: memo hit
  shadowmask layer 183: memo hit
  shadowmask layer 184: memo hit
  shadowmask layer 185: memo hit
  shadowmask layer 186: memo hit
  shadowmask layer 187: memo hit
  shadowmask layer 188: memo hit
  shadowmask layer 189: memo hit
  shadowmask layer 190: memo hit
  shadowmask layer 191: memo hit
  shadowmask layer 192: memo hit
  shadowmask layer 193: memo hit
  shadowmask layer 194: memo hit
  shadowmask layer 195: memo hit
  shadowmask layer 196: memo hit
  shadowmask layer 197: memo hit
  shadowmask layer 198: memo hit
  shadowmask layer 199: memo hit
  shadowmask layer 200: memo hit
  shadowmask layer 201: memo hit
  shadowmask layer 202: memo hit
  shadowmask layer 203: memo hit
  shadowmask layer 204: memo hit
  shadowmask layer 205: memo hit
  shadowmask layer 206: memo hit
  shadowmask layer 207: memo hit
  shadowmask layer 208: memo hit
  shadowmask layer 209: memo hit
  shadowmask layer 210: memo hit
  shadowmask layer: 207 of 211 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 207 of 211 layer(s) hit
  lightmap block memo: 3 of 8 block(s) hit, keyed in 82.1 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 158029 re-traced (re-trace set, 9934 of 1228852 samples), 78488499 re-evaluated of 78646528, 0 served by the chunk memo; probe rays 141406 re-traced (re-trace set, 7596 of 651645 samples), 166679714 re-evaluated of 166821120, 0 served by the chunk memo; 38 changed triangles; chunks 519 written, 30783 carried
  sh_ray_chunk: later bounce 1 14354 hit, 294 missed; later bounce 2 14157 hit, 491 missed; later bounce 3 13211 hit, 1437 missed; later bounce 4 11553 hit, 3095 missed; probe gather 13163 hit, 3491 missed; 8808 entries written; keys 20671.1 ms (CPU, summed over workers), face sources 139.5 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 838 of 1407 partition(s) read, 737 inert, 101 live, in 202.0 ms
  shadowmask_atlas miss
  shadowmask layer 0: memo hit
  shadowmask layer 1: memo hit
  shadowmask layer 2: memo hit
  shadowmask layer 3: memo hit
  shadowmask layer 4: memo miss
  shadowmask layer 5: memo miss
  shadowmask layer 6: memo miss
  shadowmask layer 7: memo miss
  shadowmask layer 8: memo miss
  shadowmask layer 9: memo miss
  shadowmask layer 10: memo miss
  shadowmask layer 11: memo hit
  shadowmask layer 12: memo hit
  shadowmask layer 13: memo hit
  shadowmask layer 14: memo hit
  shadowmask layer 15: memo hit
  shadowmask layer 16: memo miss
  shadowmask layer 17: memo miss
  shadowmask layer 18: memo miss
  shadowmask layer 19: memo miss
  shadowmask layer 20: memo miss
  shadowmask layer 21: memo miss
  shadowmask layer 22: memo miss
  shadowmask layer 23: memo hit
  shadowmask layer 24: memo hit
  shadowmask layer 25: memo hit
  shadowmask layer 26: memo miss
  shadowmask layer 27: memo miss
  shadowmask layer 28: memo hit
  shadowmask layer 29: memo miss
  shadowmask layer 30: memo miss
  shadowmask layer 31: memo hit
  shadowmask layer 32: memo hit
  shadowmask layer 33: memo miss
  shadowmask layer 34: memo miss
  shadowmask layer 35: memo miss
  shadowmask layer 36: memo miss
  shadowmask layer 37: memo hit
  shadowmask layer 38: memo hit
  shadowmask layer 39: memo hit
  shadowmask layer 40: memo miss
  shadowmask layer 41: memo miss
  shadowmask layer 42: memo hit
  shadowmask layer 43: memo hit
  shadowmask layer 44: memo hit
  shadowmask layer 45: memo miss
  shadowmask layer 46: memo miss
  shadowmask layer 47: memo miss
  shadowmask layer 48: memo miss
  shadowmask layer 49: memo miss
  shadowmask layer 50: memo miss
  shadowmask layer 51: memo miss
  shadowmask layer 52: memo hit
  shadowmask layer 53: memo hit
  shadowmask layer 54: memo hit
  shadowmask layer 55: memo hit
  shadowmask layer 56: memo miss
  shadowmask layer 57: memo miss
  shadowmask layer 58: memo miss
  shadowmask layer 59: memo miss
  shadowmask layer 60: memo hit
  shadowmask layer 61: memo hit
  shadowmask layer 62: memo miss
  shadowmask layer 63: memo miss
  shadowmask layer 64: memo miss
  shadowmask layer 65: memo miss
  shadowmask layer 66: memo miss
  shadowmask layer 67: memo miss
  shadowmask layer 68: memo miss
  shadowmask layer 69: memo miss
  shadowmask layer 70: memo miss
  shadowmask layer 71: memo miss
  shadowmask layer 72: memo hit
  shadowmask layer 73: memo hit
  shadowmask layer 74: memo miss
  shadowmask layer 75: memo miss
  shadowmask layer 76: memo miss
  shadowmask layer 77: memo miss
  shadowmask layer 78: memo miss
  shadowmask layer 79: memo miss
  shadowmask layer 80: memo miss
  shadowmask layer 81: memo miss
  shadowmask layer 82: memo hit
  shadowmask layer 83: memo hit
  shadowmask layer 84: memo miss
  shadowmask layer 85: memo miss
  shadowmask layer 86: memo miss
  shadowmask layer 87: memo miss
  shadowmask layer 88: memo miss
  shadowmask layer 89: memo miss
  shadowmask layer 90: memo hit
  shadowmask layer 91: memo miss
  shadowmask layer 92: memo miss
  shadowmask layer 93: memo miss
  shadowmask layer 94: memo miss
  shadowmask layer 95: memo miss
  shadowmask layer 96: memo miss
  shadowmask layer 97: memo miss
  shadowmask layer 98: memo miss
  shadowmask layer 99: memo miss
  shadowmask layer 100: memo miss
  shadowmask layer 101: memo miss
  shadowmask layer 102: memo hit
  shadowmask layer 103: memo miss
  shadowmask layer 104: memo miss
  shadowmask layer 105: memo miss
  shadowmask layer 106: memo miss
  shadowmask layer 107: memo miss
  shadowmask layer 108: memo miss
  shadowmask layer 109: memo miss
  shadowmask layer 110: memo hit
  shadowmask layer 111: memo miss
  shadowmask layer 112: memo miss
  shadowmask layer 113: memo miss
  shadowmask layer 114: memo miss
  shadowmask layer 115: memo miss
  shadowmask layer 116: memo miss
  shadowmask layer 117: memo miss
  shadowmask layer 118: memo miss
  shadowmask layer 119: memo miss
  shadowmask layer 120: memo miss
  shadowmask layer 121: memo miss
  shadowmask layer 122: memo miss
  shadowmask layer 123: memo miss
  shadowmask layer 124: memo miss
  shadowmask layer 125: memo miss
  shadowmask layer 126: memo hit
  shadowmask layer 127: memo miss
  shadowmask layer 128: memo miss
  shadowmask layer 129: memo miss
  shadowmask layer 130: memo miss
  shadowmask layer 131: memo miss
  shadowmask layer 132: memo miss
  shadowmask layer 133: memo miss
  shadowmask layer 134: memo miss
  shadowmask layer 135: memo hit
  shadowmask layer 136: memo hit
  shadowmask layer 137: memo hit
  shadowmask layer 138: memo hit
  shadowmask layer 139: memo hit
  shadowmask layer 140: memo miss
  shadowmask layer 141: memo hit
  shadowmask layer 142: memo miss
  shadowmask layer 143: memo miss
  shadowmask layer 144: memo miss
  shadowmask layer 145: memo miss
  shadowmask layer 146: memo miss
  shadowmask layer 147: memo hit
  shadowmask layer 148: memo hit
  shadowmask layer 149: memo hit
  shadowmask layer 150: memo hit
  shadowmask layer 151: memo hit
  shadowmask layer 152: memo miss
  shadowmask layer 153: memo miss
  shadowmask layer 154: memo miss
  shadowmask layer 155: memo miss
  shadowmask layer 156: memo miss
  shadowmask layer 157: memo miss
  shadowmask layer 158: memo miss
  shadowmask layer 159: memo hit
  shadowmask layer 160: memo miss
  shadowmask layer 161: memo miss
  shadowmask layer 162: memo miss
  shadowmask layer 163: memo miss
  shadowmask layer 164: memo miss
  shadowmask layer 165: memo miss
  shadowmask layer 166: memo miss
  shadowmask layer 167: memo hit
  shadowmask layer 168: memo hit
  shadowmask layer 169: memo hit
  shadowmask layer 170: memo hit
  shadowmask layer 171: memo hit
  shadowmask layer 172: memo hit
  shadowmask layer 173: memo miss
  shadowmask layer 174: memo hit
  shadowmask layer 175: memo hit
  shadowmask layer 176: memo hit
  shadowmask layer 177: memo hit
  shadowmask layer 178: memo hit
  shadowmask layer 179: memo hit
  shadowmask layer 180: memo hit
  shadowmask layer 181: memo hit
  shadowmask layer 182: memo hit
  shadowmask layer 183: memo miss
  shadowmask layer 184: memo miss
  shadowmask layer 185: memo hit
  shadowmask layer 186: memo hit
  shadowmask layer 187: memo hit
  shadowmask layer 188: memo hit
  shadowmask layer 189: memo hit
  shadowmask layer 190: memo miss
  shadowmask layer 191: memo miss
  shadowmask layer 192: memo hit
  shadowmask layer 193: memo miss
  shadowmask layer 194: memo hit
  shadowmask layer 195: memo hit
  shadowmask layer 196: memo miss
  shadowmask layer 197: memo miss
  shadowmask layer 198: memo hit
  shadowmask layer 199: memo hit
  shadowmask layer 200: memo hit
  shadowmask layer 201: memo miss
  shadowmask layer 202: memo miss
  shadowmask layer 203: memo hit
  shadowmask layer 204: memo miss
  shadowmask layer 205: memo miss
  shadowmask layer 206: memo hit
  shadowmask layer 207: memo hit
  shadowmask layer 208: memo hit
  shadowmask layer 209: memo hit
  shadowmask layer 210: memo hit
  shadowmask layer 211: memo hit
  shadowmask layer 212: memo miss
  shadowmask layer 213: memo hit
  shadowmask layer: 81 of 214 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 81 of 214 layer(s) hit
  lightmap block memo: 452 of 454 block(s) hit, keyed in 2994.8 ms
```

</details>

