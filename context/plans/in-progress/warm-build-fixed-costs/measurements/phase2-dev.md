# phase2-dev

```
label: phase2-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-04 19:45:26 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase2/bin/dev
prl-build sha256: 61dedd6ebcf7afe2b27b1293787c7dbb47f6bf6d091cc04af8244eb08c806cae
repo HEAD: 1e1d44266
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 2.58 6.13 7.42
```

Note: binaries built at 17d40972e (Task 15); `repo HEAD` above is the checkout at run time, which later commits moved; the measured binaries are pinned by the sha256 above. e24-environment-test, campaign-test and stress-warren-crates ran in the first run (header below); the batch was paused for the owner during stress-street, whose cut-off run was discarded and rerun whole in the run above.

```
label: phase2-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-04 16:23:36 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase2/bin/dev
prl-build sha256: 61dedd6ebcf7afe2b27b1293787c7dbb47f6bf6d091cc04af8244eb08c806cae
repo HEAD: 17d40972e
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 1800s
load at start: 8.26 7.70 8.37
```

## campaign-test

Edits: light: entity 30 "light" +10; brush: entity 0 brush 72 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.03 | 0.03 | 0.03 |
| Parsing | 0.04 | 0.05 | 0.04 | 0.04 |
| Partitioning | 0.05 | 0.06 | 0.05 | 0.05 |
| DataScript | 0.62 | 0.07 | 0.05 | 0.06 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.01 | 0.01 | 0.01 | 0.01 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.86 | 0.00 | 0.00 | 0.85 |
| SH Gates | 0.24 | 0.24 | 0.24 | 0.24 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.10 | 0.10 | 0.09 | 0.09 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 20.72 | 0.60 | 19.15 | 19.05 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.79 | 0.15 | 0.16 | 0.15 |
| Direct SH Bake | 0.89 | 0.74 | 0.82 | 0.82 |
| Animated Direct SH Bake | 0.12 | 0.08 | 0.08 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.12 | 0.07 | 0.07 | 0.11 |
| Mover Pose Light | 0.09 | 0.07 | 0.07 | 0.07 |
| SH Analysis | 0.77 | 0.72 | 0.77 | 0.78 |
| Billboard Direct Scatter Bake | 0.17 | 0.12 | 0.13 | 0.16 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Mover Probe Shadows | 0.07 | 0.06 | 0.06 | 0.06 |
| Atlas Preparation | 0.35 | 0.33 | 0.35 | 0.34 |
| Coverage Proof | 0.01 | 0.01 | 0.01 | 0.02 |
| Cell Residency Set | 0.03 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 4.47 | 0.05 | 1.04 | 1.67 |
| · TexelSteps (CPU sum) | 1.10 | 0.00 | 0.54 | 0.82 |
| ShadowmaskAtlas | 1.63 | 0.00 | 0.82 | 1.11 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 4.78 | 0.35 | 0.32 | 0.99 |
| · TexelSteps (CPU sum) | 0.27 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.06 | 0.05 | 0.05 | 0.04 |
| Mover Anim Shadows | 0.27 | 0.05 | 0.04 | 0.25 |
| TextureMips | 0.01 | 0.01 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.08 | 0.02 | 0.07 | 0.08 |
| ClusterDirectory | 0.05 | 0.05 | 0.04 | 0.05 |
| Packing | 0.57 | 0.33 | 0.54 | 0.53 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.03 | 0.03 | 0.03 | 0.03 |
| **Total** | 38.08 | 4.49 | 25.20 | 27.82 |
| **Σ top-level (bounds in Packing)** | 38.05 | 4.46 | 25.15 | 27.79 |
| **residual (Total − Σ)** | 0.03 | 0.03 | 0.05 | 0.03 |
| **residual rounding (±)** | 0.205 | 0.205 | 0.205 | 0.205 |
| **Σ top-level as printed** | 38.05 | 4.46 | 25.15 | 27.79 |
| **wall (time)** | 38.22 | 4.55 | 25.29 | 27.93 |
| **peak RSS** | 1874 MiB | 829 MiB | 1214 MiB | 1653 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 14 |  | 9 of 14 | 6 of 14 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13 |  | 0,2,3,6,7 | 0,1,2,3,4,5,6,7 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 14 |  | 9 of 14 | 6 of 14 |
| **lightmap blocks hit / probed** | 0 / 73 |  | 22 / 30 | 44 / 46 |
| **block memo keying (ms)** | 343.3 |  | 89.1 | 175.6 |
| **inert verdicts read / partitions** | 0 / 55 | 55 / 55 | 55 / 55 | 21 / 55 |
| **inert / live** | 0 / 0 | 14 / 41 | 14 / 41 | 5 / 16 |
| **verdict probe (ms)** | 0.7 | 29.6 | 30.0 | 11.3 |
| **gate span (ms, telemetry)** | 0 | 0 | 1 | 0 |
| **window partitions** | 154 |  | 55 | 100 |
| **window most admitted** | 154 |  | 55 | 100 |
| **window most charged / share** | 1649 MiB / 15654 MiB |  | 757 MiB / 15654 MiB | 1194 MiB / 15654 MiB |
| **resident partitions peak** | 113 MiB |  | 110 MiB | 124 MiB |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 104912 samples), 0 re-evaluated of 6714368; also traced: 6714368 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 0 re-evaluated of 15892224; also traced: 15892224 for no baseline record; 0 changed triangles; chunks 2606 written, 0 carried
  lightmap inert verdict: 0 of 55 partition(s) read, 0 inert, 0 live, in 0.7 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 14 layer(s) hit
  lightmap block memo: 0 of 73 block(s) hit, keyed in 343.3 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  lightmap inert verdict: 55 of 55 partition(s) read, 14 inert, 41 live, in 29.6 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 104912 samples), 6714368 re-evaluated of 6714368; probe rays 0 re-traced (re-trace set, 0 of 62079 samples), 15892224 re-evaluated of 15892224; 0 changed triangles; chunks 0 written, 2606 carried
  lightmap inert verdict: 55 of 55 partition(s) read, 14 inert, 41 live, in 30.0 ms
  shadowmask_atlas miss
  shadowmask layer: 9 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 9 of 14 layer(s) hit
  lightmap block memo: 22 of 30 block(s) hit, keyed in 89.1 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 29293 re-traced (re-trace set, 8799 of 104921 samples), 6685651 re-evaluated of 6714944; probe rays 44128 re-traced (re-trace set, 15312 of 62073 samples), 15846560 re-evaluated of 15890688; 32 changed triangles; chunks 790 written, 1816 carried
  lightmap inert verdict: 21 of 55 partition(s) read, 5 inert, 16 live, in 11.3 ms
  shadowmask_atlas miss
  shadowmask layer: 6 of 14 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 6 of 14 layer(s) hit
  lightmap block memo: 44 of 46 block(s) hit, keyed in 175.6 ms
```

</details>

## e24-environment-test

Edits: light: entity 14 "light" +10; brush: entity 0 brush 34 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.01 | 0.01 | 0.01 |
| Parsing | 0.04 | 0.04 | 0.04 | 0.04 |
| Partitioning | 0.02 | 0.02 | 0.02 | 0.02 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| Geometry | 0.00 | 0.00 | 0.00 | 0.00 |
| BVH Build | 0.00 | 0.00 | 0.00 | 0.00 |
| Cell Visibility | 0.00 | 0.00 | 0.00 | 0.00 |
| NavMesh | 0.15 | 0.00 | 0.00 | 0.14 |
| SH Gates | 0.07 | 0.07 | 0.07 | 0.07 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.02 | 0.02 | 0.03 | 0.03 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 1.98 | 0.11 | 1.37 | 1.51 |
| SH Cost Accounting | 0.00 | 0.00 | 0.00 | 0.00 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 0.10 | 0.07 | 0.07 | 0.09 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.13 | 0.05 | 0.06 | 0.10 |
| SH Analysis | 0.33 | 0.34 | 0.32 | 0.34 |
| Billboard Direct Scatter Bake | 0.04 | 0.01 | 0.02 | 0.03 |
| ChunkLightList | 0.01 | 0.00 | 0.01 | 0.01 |
| Atlas Preparation | 0.16 | 0.16 | 0.16 | 0.17 |
| Coverage Proof | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Residency Set | 0.01 | 0.00 | 0.00 | 0.01 |
| Lightmap Bake | 9.65 | 0.03 | 1.73 | 4.18 |
| · TexelSteps (CPU sum) | 2.97 | 0.00 | 1.58 | 2.90 |
| ShadowmaskAtlas | 3.84 | 0.00 | 1.39 | 3.93 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.32 | 0.01 | 0.34 | 0.32 |
| ClusterDirectory | 0.00 | 0.01 | 0.00 | 0.00 |
| Packing | 0.26 | 0.09 | 0.24 | 0.26 |
| · SH bound | 0.00 | 0.00 | 0.00 | 0.00 |
| · Lightmap bound | 0.00 | 0.00 | 0.00 | 0.00 |
| Build Finish | 0.02 | 0.03 | 0.03 | 0.03 |
| **Total** | 17.23 | 1.12 | 5.96 | 11.34 |
| **Σ top-level (bounds in Packing)** | 17.19 | 1.09 | 5.93 | 11.31 |
| **residual (Total − Σ)** | 0.04 | 0.03 | 0.03 | 0.03 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 17.19 | 1.09 | 5.93 | 11.31 |
| **wall (time)** | 17.33 | 1.14 | 6.03 | 11.44 |
| **peak RSS** | 1402 MiB | 285 MiB | 1146 MiB | 1267 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 7 |  | 2 of 7 | 0 of 7 |
| **lightmap layers missed** | 0,1,2,3,4,5,6 |  | 1,2,3,4,6 | 0,1,2,3,4,5,6 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 7 |  | 2 of 7 | 0 of 7 |
| **lightmap blocks hit / probed** | 0 / 48 |  | 37 / 44 | 47 / 48 |
| **block memo keying (ms)** | 214.6 |  | 95.2 | 209.3 |
| **inert verdicts read / partitions** | 0 / 62 | 62 / 62 | 62 / 62 | 23 / 62 |
| **inert / live** | 0 / 0 | 20 / 42 | 20 / 42 | 7 / 16 |
| **verdict probe (ms)** | 0.6 | 12.7 | 33.5 | 11.4 |
| **gate span (ms, telemetry)** | 0 | 0 | 0 | 0 |
| **window partitions** | 77 |  | 55 | 77 |
| **window most admitted** | 77 |  | 55 | 77 |
| **window most charged / share** | 1788 MiB / 15725 MiB |  | 1192 MiB / 15725 MiB | 1789 MiB / 15725 MiB |
| **resident partitions peak** | 170 MiB |  | 270 MiB | 222 MiB |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 48286 samples), 0 re-evaluated of 3090304; also traced: 3090304 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 0 re-evaluated of 5969408; also traced: 5969408 for no baseline record; 0 changed triangles; chunks 1037 written, 0 carried
  lightmap inert verdict: 0 of 62 partition(s) read, 0 inert, 0 live, in 0.6 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
  lightmap block memo: 0 of 48 block(s) hit, keyed in 214.6 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  lightmap inert verdict: 62 of 62 partition(s) read, 20 inert, 42 live, in 12.7 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 48286 samples), 3090304 re-evaluated of 3090304; probe rays 0 re-traced (re-trace set, 0 of 23318 samples), 5969408 re-evaluated of 5969408; 0 changed triangles; chunks 0 written, 1037 carried
  lightmap inert verdict: 62 of 62 partition(s) read, 20 inert, 42 live, in 33.5 ms
  shadowmask_atlas miss
  shadowmask layer: 2 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 2 of 7 layer(s) hit
  lightmap block memo: 37 of 44 block(s) hit, keyed in 95.2 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 85709 re-traced (re-trace set, 5828 of 48352 samples), 3008819 re-evaluated of 3094528; probe rays 68334 re-traced (re-trace set, 2854 of 23318 samples), 5901074 re-evaluated of 5969408; 90 changed triangles; chunks 252 written, 785 carried
  lightmap inert verdict: 23 of 62 partition(s) read, 7 inert, 16 live, in 11.4 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 7 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 7 layer(s) hit
  lightmap block memo: 47 of 48 block(s) hit, keyed in 209.3 ms
```

</details>

## stress-street

Edits: light: entity 3 "light" +10; brush: entity 2 brush 1 +1 z

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.08 | 0.08 | 0.08 |
| Parsing | 0.70 | 0.66 | 0.66 | 0.67 |
| Partitioning | 0.48 | 0.42 | 0.44 | 0.46 |
| DataScript | 0.10 | 0.06 | 0.06 | 0.06 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.05 | 0.05 | 0.05 | 0.06 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.02 | 0.02 | 0.01 | 0.02 |
| Cell Visibility | 0.10 | 0.00 | 0.00 | 0.10 |
| NavMesh | 0.05 | 0.00 | 0.00 | 0.06 |
| SH Gates | 0.49 | 0.52 | 0.49 | 0.51 |
| TexValidation | 0.07 | 0.01 | 0.01 | 0.01 |
| Materials | 0.21 | 0.13 | 0.13 | 0.13 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 22.94 | 0.80 | 14.49 | 15.09 |
| SH Cost Accounting | 0.01 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.34 | 0.08 | 0.09 | 0.09 |
| Direct SH Bake | 1.02 | 0.81 | 0.77 | 0.85 |
| Animated Direct SH Bake | 0.09 | 0.07 | 0.08 | 0.08 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 0.46 | 0.16 | 0.17 | 0.19 |
| SH Analysis | 2.11 | 2.10 | 2.04 | 2.09 |
| Billboard Direct Scatter Bake | 0.38 | 0.17 | 0.16 | 0.19 |
| ChunkLightList | 0.04 | 0.00 | 0.04 | 0.04 |
| Atlas Preparation | 1.86 | 1.93 | 1.87 | 1.69 |
| Coverage Proof | 0.13 | 0.14 | 0.13 | 0.14 |
| Cell Residency Set | 5.04 | 0.07 | 0.07 | 0.30 |
| Lightmap Bake | 49.13 | 0.16 | 1.37 | 4.56 |
| · TexelSteps (CPU sum) | 3.42 | 0.00 | 0.78 | 1.08 |
| ShadowmaskAtlas | 6.43 | 0.02 | 1.17 | 1.89 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 1.27 | 0.08 | 0.08 | 0.22 |
| · TexelSteps (CPU sum) | 0.06 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.02 | 0.02 | 0.01 | 0.02 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.07 | 0.07 | 0.07 | 0.07 |
| Packing | 2.66 | 1.47 | 2.94 | 2.80 |
| · SH bound | 0.13 | 0.13 | 0.12 | 0.13 |
| · Lightmap bound | 0.11 | 0.13 | 0.10 | 0.11 |
| Build Finish | 0.04 | 0.05 | 0.03 | 0.04 |
| **Total** | 96.40 | 10.20 | 27.60 | 32.58 |
| **Σ top-level (bounds in Packing)** | 96.35 | 10.17 | 27.53 | 32.53 |
| **residual (Total − Σ)** | 0.05 | 0.03 | 0.07 | 0.05 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 96.35 | 10.17 | 27.53 | 32.53 |
| **wall (time)** | 96.58 | 10.29 | 27.72 | 32.70 |
| **peak RSS** | 2101 MiB | 1075 MiB | 1594 MiB | 1562 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 44 |  | 36 of 44 | 35 of 44 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43 |  | 20,25,26,27,32,33,34,35 | 20,24,25,26,27,32,33,34,35 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 44 |  | 36 of 44 | 35 of 44 |
| **lightmap blocks hit / probed** | 160 / 1148 |  | 245 / 305 | 328 / 337 |
| **block memo keying (ms)** | 1206.7 |  | 169.7 | 244.9 |
| **inert verdicts read / partitions** | 0 / 264 | 264 / 264 | 264 / 264 | 246 / 264 |
| **inert / live** | 0 / 0 | 66 / 198 | 66 / 198 | 63 / 183 |
| **verdict probe (ms)** | 2.1 | 80.7 | 64.9 | 62.2 |
| **gate span (ms, telemetry)** | 2 | 2 | 1 | 2 |
| **window partitions** | 1012 |  | 184 | 207 |
| **window most admitted** | 1012 |  | 184 | 207 |
| **window most charged / share** | 6168 MiB / 15499 MiB |  | 1333 MiB / 15499 MiB | 1531 MiB / 15499 MiB |
| **resident partitions peak** | 182 MiB |  | 111 MiB | 119 MiB |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 310738 samples), 0 re-evaluated of 19887232; also traced: 19887232 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 0 re-evaluated of 61389312; also traced: 61389312 for no baseline record; 0 changed triangles; chunks 7346 written, 0 carried
  lightmap inert verdict: 0 of 264 partition(s) read, 0 inert, 0 live, in 2.1 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 44 layer(s) hit
  lightmap block memo: 160 of 1148 block(s) hit, keyed in 1206.7 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  lightmap inert verdict: 264 of 264 partition(s) read, 66 inert, 198 live, in 80.7 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 310738 samples), 19887232 re-evaluated of 19887232; probe rays 0 re-traced (re-trace set, 0 of 239802 samples), 61389312 re-evaluated of 61389312; 0 changed triangles; chunks 0 written, 7346 carried
  lightmap inert verdict: 264 of 264 partition(s) read, 66 inert, 198 live, in 64.9 ms
  shadowmask_atlas miss
  shadowmask layer: 36 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 36 of 44 layer(s) hit
  lightmap block memo: 245 of 305 block(s) hit, keyed in 169.7 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 4685 re-traced (re-trace set, 814 of 310738 samples), 19882547 re-evaluated of 19887232; probe rays 1158 re-traced (re-trace set, 827 of 239802 samples), 61388154 re-evaluated of 61389312; 44 changed triangles; chunks 311 written, 7035 carried
  lightmap inert verdict: 246 of 264 partition(s) read, 63 inert, 183 live, in 62.2 ms
  shadowmask_atlas miss
  shadowmask layer: 35 of 44 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 35 of 44 layer(s) hit
  lightmap block memo: 328 of 337 block(s) hit, keyed in 244.9 ms
```

</details>

## stress-warren-crates

Edits: light: entity 3 "light" +10; brush: entity 0 brush 557 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.02 | 0.24 | 0.23 | 0.23 |
| Parsing | 0.26 | 0.26 | 0.26 | 0.25 |
| Partitioning | 0.33 | 0.33 | 0.33 | 0.33 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.04 | 0.04 | 0.04 | 0.04 |
| Geometry | 0.01 | 0.01 | 0.01 | 0.01 |
| BVH Build | 0.01 | 0.01 | 0.01 | 0.01 |
| Cell Visibility | 0.02 | 0.00 | 0.00 | 0.02 |
| NavMesh | 1.66 | 0.00 | 0.00 | 1.70 |
| SH Gates | 1.84 | 1.85 | 1.84 | 1.85 |
| TexValidation | 0.01 | 0.01 | 0.01 | 0.01 |
| Materials | 0.21 | 0.21 | 0.16 | 0.16 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 75.19 | 3.04 | 43.98 | 45.45 |
| SH Cost Accounting | 0.00 | 0.01 | 0.01 | 0.01 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 2.52 | 2.25 | 2.19 | 2.20 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Delta Bake | 1.27 | 0.52 | 0.58 | 0.65 |
| SH Analysis | 4.56 | 4.59 | 4.60 | 4.48 |
| Billboard Direct Scatter Bake | 0.53 | 0.23 | 0.24 | 0.29 |
| ChunkLightList | 0.21 | 0.00 | 0.21 | 0.21 |
| Atlas Preparation | 0.25 | 0.23 | 0.25 | 0.25 |
| Coverage Proof | 0.09 | 0.08 | 0.08 | 0.08 |
| Cell Residency Set | 0.18 | 0.01 | 0.01 | 0.07 |
| Lightmap Bake | 54.49 | 0.41 | 1.56 | 16.12 |
| · TexelSteps (CPU sum) | 25.91 | 0.00 | 0.43 | 12.22 |
| ShadowmaskAtlas | 16.32 | 0.02 | 0.64 | 7.12 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 0.00 | 0.00 | 0.00 | 0.00 |
| ClusterDirectory | 0.09 | 0.09 | 0.09 | 0.09 |
| Packing | 1.27 | 0.79 | 0.94 | 1.04 |
| · SH bound | 0.01 | 0.01 | 0.01 | 0.01 |
| · Lightmap bound | 0.01 | 0.01 | 0.01 | 0.01 |
| Build Finish | 0.04 | 0.05 | 0.03 | 0.03 |
| **Total** | 161.46 | 15.31 | 58.32 | 82.73 |
| **Σ top-level (bounds in Packing)** | 161.42 | 15.28 | 58.30 | 82.70 |
| **residual (Total − Σ)** | 0.04 | 0.03 | 0.02 | 0.03 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 161.42 | 15.28 | 58.30 | 82.70 |
| **wall (time)** | 161.81 | 15.42 | 58.50 | 83.07 |
| **peak RSS** | 4873 MiB | 2214 MiB | 2636 MiB | 4220 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 202 |  | 199 of 202 | 96 of 202 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20,21,22,23,24,25,26,27,28,29,30,31,32,33,34,35,36,37,38,39,40,41,42,43,44,45,46,47,48,49,50,51,52,53,54,55,56,57,58,59,60,61,62,63,64,65,66,67,68,69,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,89,90,91,92,93,94,95,96,97,98,99,100,101,102,103,104,105,106,107,108,109,110,111,112,113,114,115,116,117,118,119,120,121,122,123,124,125,126,127,128,129,130,131,132,133,134,135,136,137,138,139,140,141,142,143,144,145,146,147,148,149,150,151,152,153,154,155,156,157,158,159,160,161,162,163,164,165,166,167,168,169,170,171,172,173,174,175,176,177,178,179,180,181,182,183,184,185,186,187,188,189,190,191,192,193,194,195,196,197,198,199,200,201 |  | 128,129,130 | 4,6,7,8,9,10,16,17,18,19,20,21,22,27,29,30,31,32,33,34,35,36,37,38,40,41,42,44,45,46,47,48,49,53,54,55,56,58,59,62,63,64,65,68,70,71,72,73,74,75,76,77,78,79,80,81,82,83,84,85,86,87,88,90,91,93,94,95,97,98,99,100,101,102,104,105,106,107,108,110,111,112,113,114,117,118,119,120,121,123,124,125,126,128,129,130,134,135,136,137,142,143,144,149,152,153 |
| **shadowmask_atlas** | miss | hit | miss | miss |
| **shadowmask layers hit** | 0 of 202 |  | 199 of 202 | 96 of 202 |
| **lightmap blocks hit / probed** | 73 / 675 |  | 0 / 5 | 381 / 383 |
| **block memo keying (ms)** | 5345.2 |  | 54.1 | 2485.6 |
| **inert verdicts read / partitions** | 0 / 1407 | 1407 / 1407 | 1407 / 1407 | 981 / 1407 |
| **inert / live** | 0 / 0 | 1257 / 150 | 1257 / 150 | 862 / 119 |
| **verdict probe (ms)** | 10.3 | 318.8 | 290.3 | 211.8 |
| **gate span (ms, telemetry)** | 1 | 1 | 2 | 2 |
| **window partitions** | 6868 |  | 102 | 3604 |
| **window most admitted** | 2031 |  | 102 | 1701 |
| **window most charged / share** | 14212 MiB / 14212 MiB |  | 1079 MiB / 14212 MiB | 14212 MiB / 14212 MiB |
| **resident partitions peak** | 1160 MiB |  | 142 MiB | 1219 MiB |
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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1246452 samples), 0 re-evaluated of 79772928; also traced: 79772928 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 0 re-evaluated of 166821120; also traced: 166821120 for no baseline record; 0 changed triangles; chunks 31302 written, 0 carried
  lightmap inert verdict: 0 of 1407 partition(s) read, 0 inert, 0 live, in 10.3 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 202 layer(s) hit
  lightmap block memo: 73 of 675 block(s) hit, keyed in 5345.2 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  lightmap inert verdict: 1407 of 1407 partition(s) read, 1257 inert, 150 live, in 318.8 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1246452 samples), 79772928 re-evaluated of 79772928; probe rays 0 re-traced (re-trace set, 0 of 651645 samples), 166821120 re-evaluated of 166821120; 0 changed triangles; chunks 0 written, 31302 carried
  lightmap inert verdict: 1407 of 1407 partition(s) read, 1257 inert, 150 live, in 290.3 ms
  shadowmask_atlas miss
  shadowmask layer: 199 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 199 of 202 layer(s) hit
  lightmap block memo: 0 of 5 block(s) hit, keyed in 54.1 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 317558 re-traced (re-trace set, 13623 of 1246452 samples), 79455370 re-evaluated of 79772928; probe rays 298650 re-traced (re-trace set, 9088 of 651645 samples), 166522470 re-evaluated of 166821120; 48 changed triangles; chunks 540 written, 30762 carried
  lightmap inert verdict: 981 of 1407 partition(s) read, 862 inert, 119 live, in 211.8 ms
  shadowmask_atlas miss
  shadowmask layer: 96 of 202 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 96 of 202 layer(s) hit
  lightmap block memo: 381 of 383 block(s) hit, keyed in 2485.6 ms
```

</details>

