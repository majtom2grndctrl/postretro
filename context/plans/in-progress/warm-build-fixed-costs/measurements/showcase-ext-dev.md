# showcase-ext-dev

The adjacent-game showcase map (real content from the adjacent game project: ~640 lights, fog, reflection and fluid volumes), measured with the phase 1 and phase 2 dev binaries through `measure.sh --exact` with `EXTRA_MAPS_CONF` (the map's paths and edits live in a scratch conf outside the repository). Same machine, flags and harness as the other labels; single runs. Phase 2 binaries built at 17d40972e. The baseline column comes in Task 22: its run (the baseline binary, same label scheme, `showcase-ext-baseline-dev`) was deferred to that measurement window because other work kept the machine busy.

## Total, phase 1 → phase 2 (seconds; baseline in Task 22)

| | cold | no-op | light | brush |
|---|---|---|---|---|
| Total | 368.57 → 350.89 | 73.44 → 76.79 | 149.42 → 148.16 | 251.57 → 225.83 |
| Lightmap Bake + ShadowmaskAtlas | 95.38 → 75.06 | 0.47 → 1.06 | 6.56 → 3.19 | 46.45 → 17.54 |
| peak RSS (MiB) | 11,786 → 11,827 | 8,722 → 8,720 | 9,442 → 9,503 | 10,330 → 10,272 |

Ceilings (phase 2 Total + 25%, never measured before): cold 438.6, no-op 96.0, light 185.2, brush 282.3 s.

Notes:
- Exactness: 6 of 6 `cmp` identical for each label (no-op vs cold, dumps vs timed, warm light and brush vs `--no-cache`). Phase 1's `nocache-brush` (untimed) was cut off when another session's heavy work started and was rerun alone afterwards; every timed build ran on a quiet machine.
- The light edit hits the whole shadowmask atlas (`shadowmask_atlas hit`, no per-layer line), so its shadowmask row is blank; 0 mask layers changed. The brush edit repacks the atlas (11 → 12 bake layers) and misses every layer.
- Phase 2's Lightmap Bake + ShadowmaskAtlas falls 21–62% on cold, light and brush; Total falls less because SH dominates (cold SH Bake ~132 s, Direct SH ~21 s, Parsing ~19 s). The no-op is 73–77 s, mostly Parsing (~22 s), Direct SH Bake (~15 s, the re-pack phase 3's D2 targets) and SH Analysis (~12 s, phase 3's D1); its Lightmap Bake row carries the inert-verdict probe (2,148 partitions, 0.54 s).
- Peak RSS ~11.8 GB cold in both phases (phase 1 held a fixed 8-partition window); in phase 2 the window admits 2,863 of 7,040 partitions at once, filling its 15,427 MiB share, with 432 MiB peak resident partition bytes.

## phase 1: `showcase-ext-phase1-dev`

```
label: showcase-ext-phase1-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-04 21:25:29 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase1/bin/dev
prl-build sha256: af3a368f243de3cef73c0b90660bb004b0fd7eb00c1333c51da79ec6e413f020
repo HEAD: 1e1d44266
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7200s
load at start: 2.93 7.93 9.37
extra maps conf: /private/tmp/claude-501/s/731747656565/scratchpad/task16/external-maps.conf
```


Edits: light: entity 1098 "light" +10; brush: entity 940 brush 0 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.29 | 0.29 | 0.30 |
| Parsing | 19.10 | 20.57 | 20.37 | 20.07 |
| Partitioning | 4.91 | 5.09 | 5.00 | 5.04 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.22 | 0.23 | 0.22 | 0.22 |
| Geometry | 0.03 | 0.03 | 0.04 | 0.04 |
| BVH Build | 0.04 | 0.04 | 0.04 | 0.04 |
| Cell Visibility | 0.23 | 0.01 | 0.01 | 0.21 |
| NavMesh | 47.94 | 0.00 | 0.00 | 48.76 |
| SH Gates | 2.83 | 2.90 | 2.88 | 2.85 |
| TexValidation | 0.02 | 0.15 | 0.02 | 0.02 |
| Materials | 0.08 | 0.12 | 0.06 | 0.05 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 131.21 | 5.29 | 70.58 | 76.89 |
| SH Cost Accounting | 0.06 | 0.06 | 0.06 | 0.06 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 19.85 | 13.87 | 13.86 | 15.66 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.01 | 0.01 | 0.01 | 0.01 |
| Direct SH Delta Bake | 1.89 | 1.41 | 1.34 | 1.67 |
| SH Analysis | 12.23 | 11.99 | 12.04 | 11.91 |
| Billboard Direct Scatter Bake | 6.71 | 2.08 | 2.14 | 3.58 |
| ChunkLightList | 3.21 | 0.01 | 0.01 | 2.86 |
| Atlas Preparation | 3.22 | 2.83 | 3.00 | 2.93 |
| Coverage Proof | 0.43 | 0.41 | 0.41 | 0.41 |
| Cell Residency Set | 4.81 | 0.07 | 0.06 | 0.47 |
| Lightmap Bake | 91.70 | 0.45 | 6.54 | 43.50 |
| · TexelSteps (CPU sum) | 9.93 | 0.00 | 1.79 | 6.55 |
| ShadowmaskAtlas | 3.68 | 0.02 | 0.02 | 2.95 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 1.91 | 0.20 | 1.80 | 1.79 |
| ClusterDirectory | 0.42 | 0.38 | 0.38 | 0.36 |
| Packing | 11.63 | 4.82 | 8.12 | 8.76 |
| · SH bound | 0.10 | 0.10 | 0.10 | 0.09 |
| · Lightmap bound | 0.03 | 0.03 | 0.03 | 0.03 |
| Build Finish | 0.04 | 0.05 | 0.03 | 0.05 |
| **Total** | 368.57 | 73.44 | 149.42 | 251.57 |
| **Σ top-level (bounds in Packing)** | 368.44 | 73.38 | 149.33 | 251.46 |
| **residual (Total − Σ)** | 0.13 | 0.06 | 0.09 | 0.11 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 368.44 | 73.38 | 149.33 | 251.46 |
| **wall (time)** | 369.12 | 73.78 | 149.82 | 251.99 |
| **peak RSS** | 11786 MiB | 8722 MiB | 9442 MiB | 10330 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 11 |  | 7 of 11 | 0 of 12 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10 |  | 7,8,9,10 | 0,1,2,3,4,5,6,7,8,9,10,11 |
| **shadowmask_atlas** | miss | hit | hit | miss |
| **shadowmask layers hit** | 0 of 11 |  |  | 0 of 12 |
| **gate span (ms, telemetry)** | 0 | 1 | 0 | 0 |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 265481 |
| **SH patch rays re-evaluated / of** | 0 / 77791424 |  | 77791424 / 77791424 | 77528631 / 77794112 |
| **SH patch rays also traced** | 77791424 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 332359 |
| **SH probe rays re-evaluated / of** | 0 / 288022784 |  | 288022784 / 288022784 | 287690425 / 288022784 |
| **SH probe rays also traced** | 288022784 |  |  |  |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 4 of 11 (7,8,9,10) | 4 (7,8,9,10; 91 charts) | 0 |  of  | 0 () |
| brush | 12 of 12 (0,1,2,3,4,5,6,7,8,9,10,11) | 8 (4,5,6,7,8,9,10,11; 13447 charts) | 4 | 12 of 12 | 8 (4,5,6,7,8,9,10,11) |

### Exactness (cmp)

```
noop vs cold: identical (318430109 / 318430109 bytes)
dump-base vs cold: identical (318430109 / 318430109 bytes)
dump-light vs light: identical (318432971 / 318432971 bytes)
dump-brush vs brush: identical (317961004 / 317961004 bytes)
light vs nocache-light: identical (318432971 / 318432971 bytes)
brush vs nocache-brush: identical (317961004 / 317961004 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1215491 samples), 0 re-evaluated of 77791424; also traced: 77791424 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 0 re-evaluated of 288022784; also traced: 288022784 for no baseline record; 0 changed triangles; chunks 36802 written, 0 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 11 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 11 layer(s) hit
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1215491 samples), 77791424 re-evaluated of 77791424; probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 288022784 re-evaluated of 288022784; 0 changed triangles; chunks 0 written, 36802 carried
  shadowmask_atlas hit
  lightmap_section miss
  lightmap layer encode: 7 of 11 layer(s) hit
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 265481 re-traced (re-trace set, 37903 of 1215533 samples), 77528631 re-evaluated of 77794112; probe rays 332359 re-traced (re-trace set, 28305 of 1125089 samples), 287690425 re-evaluated of 288022784; 170 changed triangles; chunks 1276 written, 35526 carried
  shadowmask_atlas miss
  shadowmask layer: 0 of 12 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 12 layer(s) hit
```

</details>

## phase 2: `showcase-ext-phase2-dev`

```
label: showcase-ext-phase2-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-04 20:47:40 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase2/bin/dev
prl-build sha256: 61dedd6ebcf7afe2b27b1293787c7dbb47f6bf6d091cc04af8244eb08c806cae
repo HEAD: 1e1d44266
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7200s
load at start: 2.53 9.54 12.13
extra maps conf: /private/tmp/claude-501/s/731747656565/scratchpad/task16/external-maps.conf
```


Edits: light: entity 1098 "light" +10; brush: entity 940 brush 0 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.32 | 0.31 | 0.32 |
| Parsing | 19.15 | 22.06 | 20.74 | 20.09 |
| Partitioning | 4.81 | 4.92 | 4.85 | 5.03 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.22 | 0.22 | 0.22 | 0.22 |
| Geometry | 0.03 | 0.03 | 0.04 | 0.04 |
| BVH Build | 0.04 | 0.04 | 0.04 | 0.04 |
| Cell Visibility | 0.22 | 0.01 | 0.01 | 0.22 |
| NavMesh | 47.22 | 0.00 | 0.00 | 48.92 |
| SH Gates | 2.83 | 2.89 | 2.88 | 2.93 |
| TexValidation | 0.12 | 0.14 | 0.02 | 0.02 |
| Materials | 0.10 | 0.12 | 0.05 | 0.06 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 132.47 | 5.33 | 71.77 | 78.18 |
| SH Cost Accounting | 0.05 | 0.06 | 0.06 | 0.06 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 20.71 | 14.58 | 14.51 | 16.51 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.01 | 0.01 | 0.01 | 0.01 |
| Direct SH Delta Bake | 1.88 | 1.36 | 1.32 | 1.67 |
| SH Analysis | 12.41 | 12.32 | 12.12 | 12.16 |
| Billboard Direct Scatter Bake | 6.93 | 1.99 | 2.10 | 3.63 |
| ChunkLightList | 3.44 | 0.01 | 0.02 | 3.02 |
| Atlas Preparation | 3.14 | 3.08 | 2.98 | 2.99 |
| Coverage Proof | 0.47 | 0.49 | 0.41 | 0.41 |
| Cell Residency Set | 5.08 | 0.06 | 0.07 | 0.42 |
| Lightmap Bake | 72.01 | 1.04 | 3.17 | 15.15 |
| · TexelSteps (CPU sum) | 12.72 | 0.00 | 3.31 | 10.24 |
| ShadowmaskAtlas | 3.05 | 0.02 | 0.02 | 2.39 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 2.03 | 0.22 | 1.86 | 1.87 |
| ClusterDirectory | 0.39 | 0.40 | 0.36 | 0.36 |
| Packing | 11.89 | 4.94 | 8.07 | 8.95 |
| · SH bound | 0.11 | 0.11 | 0.10 | 0.11 |
| · Lightmap bound | 0.03 | 0.03 | 0.03 | 0.03 |
| Build Finish | 0.04 | 0.04 | 0.05 | 0.04 |
| **Total** | 350.89 | 76.79 | 148.16 | 225.83 |
| **Σ top-level (bounds in Packing)** | 350.77 | 76.70 | 148.06 | 225.71 |
| **residual (Total − Σ)** | 0.12 | 0.09 | 0.10 | 0.12 |
| **residual rounding (±)** | 0.190 | 0.190 | 0.190 | 0.190 |
| **Σ top-level as printed** | 350.77 | 76.70 | 148.06 | 225.71 |
| **wall (time)** | 351.43 | 77.13 | 148.53 | 226.30 |
| **peak RSS** | 11827 MiB | 8720 MiB | 9503 MiB | 10272 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 11 |  | 7 of 11 | 0 of 12 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10 |  | 7,8,9,10 | 0,1,2,3,4,5,6,7,8,9,10,11 |
| **shadowmask_atlas** | miss | hit | hit | miss |
| **shadowmask layers hit** | 0 of 11 |  |  | 0 of 12 |
| **lightmap blocks hit / probed** | 5 / 1644 |  | 399 / 419 | 1619 / 1644 |
| **block memo keying (ms)** | 487.8 |  | 88.7 | 406.3 |
| **inert verdicts read / partitions** | 0 / 2148 | 2148 / 2148 | 2148 / 2148 | 1427 / 2305 |
| **inert / live** | 0 / 0 | 743 / 1405 | 743 / 1405 | 476 / 951 |
| **verdict probe (ms)** | 23.0 | 542.4 | 490.4 | 361.2 |
| **gate span (ms, telemetry)** | 70 | 47 | 41 | 52 |
| **window partitions** | 7040 |  | 2560 | 7680 |
| **window most admitted** | 2863 |  | 2560 | 3029 |
| **window most charged / share** | 15427 MiB / 15427 MiB |  | 13696 MiB / 15427 MiB | 15427 MiB / 15427 MiB |
| **resident partitions peak** | 432 MiB |  | 294 MiB | 494 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 265481 |
| **SH patch rays re-evaluated / of** | 0 / 77791424 |  | 77791424 / 77791424 | 77528631 / 77794112 |
| **SH patch rays also traced** | 77791424 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 332359 |
| **SH probe rays re-evaluated / of** | 0 / 288022784 |  | 288022784 / 288022784 | 287690425 / 288022784 |
| **SH probe rays also traced** | 288022784 |  |  |  |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 4 of 11 (7,8,9,10) | 4 (7,8,9,10; 91 charts) | 0 |  of  | 0 () |
| brush | 12 of 12 (0,1,2,3,4,5,6,7,8,9,10,11) | 8 (4,5,6,7,8,9,10,11; 13447 charts) | 4 | 12 of 12 | 8 (4,5,6,7,8,9,10,11) |

### Exactness (cmp)

```
noop vs cold: identical (318430109 / 318430109 bytes)
dump-base vs cold: identical (318430109 / 318430109 bytes)
dump-light vs light: identical (318432971 / 318432971 bytes)
dump-brush vs brush: identical (317961004 / 317961004 bytes)
light vs nocache-light: identical (318432971 / 318432971 bytes)
brush vs nocache-brush: identical (317961004 / 317961004 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1215491 samples), 0 re-evaluated of 77791424; also traced: 77791424 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 0 re-evaluated of 288022784; also traced: 288022784 for no baseline record; 0 changed triangles; chunks 36802 written, 0 carried
  lightmap inert verdict: 0 of 2148 partition(s) read, 0 inert, 0 live, in 23.0 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 11 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 11 layer(s) hit
  lightmap block memo: 5 of 1644 block(s) hit, keyed in 487.8 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  lightmap inert verdict: 2148 of 2148 partition(s) read, 743 inert, 1405 live, in 542.4 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1215491 samples), 77791424 re-evaluated of 77791424; probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 288022784 re-evaluated of 288022784; 0 changed triangles; chunks 0 written, 36802 carried
  lightmap inert verdict: 2148 of 2148 partition(s) read, 743 inert, 1405 live, in 490.4 ms
  shadowmask_atlas hit
  lightmap_section miss
  lightmap layer encode: 7 of 11 layer(s) hit
  lightmap block memo: 399 of 419 block(s) hit, keyed in 88.7 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 265481 re-traced (re-trace set, 37903 of 1215533 samples), 77528631 re-evaluated of 77794112; probe rays 332359 re-traced (re-trace set, 28305 of 1125089 samples), 287690425 re-evaluated of 288022784; 170 changed triangles; chunks 1276 written, 35526 carried
  lightmap inert verdict: 1427 of 2305 partition(s) read, 476 inert, 951 live, in 361.2 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 12 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 12 layer(s) hit
  lightmap block memo: 1619 of 1644 block(s) hit, keyed in 406.3 ms
```

</details>

