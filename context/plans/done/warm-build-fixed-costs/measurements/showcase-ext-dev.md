# showcase-ext-dev

The adjacent-game showcase map (real content from the adjacent game project: ~640 lights, fog, reflection and fluid volumes), measured with the baseline, phase 1, phase 2, phase 3 and phase 4 dev binaries through `measure.sh --exact` with `EXTRA_MAPS_CONF` (the map's paths and edits live in a scratch conf outside the repository). Same machine, flags and harness as the other labels; single runs. Binaries: baseline cca34a6df, phase 1 ccde5d7ea, phase 2 17d40972e, phase 3 fb7e19813, phase 4 4fd125b32 (each label's header pins the sha256). The baseline run was deferred from Task 16 to Task 22.

## Total, baseline → phase 1 → phase 2 → phase 3 → phase 4 (seconds)

| | cold | no-op | light | brush |
|---|---|---|---|---|
| Total | 382.89 → 368.57 → 350.89 → 360.93 → 362.26 | 77.01 → 73.44 → 76.79 → 54.93 → 53.16 | 152.99 → 149.42 → 148.16 → 141.30 → 141.65 | 255.87 → 251.57 → 225.83 → 206.40 → 206.15 |
| Lightmap Bake + ShadowmaskAtlas | 95.17 → 95.38 → 75.06 → 73.47 → 75.47 | 0.44 → 0.47 → 1.06 → 0.99 → 0.91 | 6.63 → 6.56 → 3.19 → 3.35 → 3.43 | 46.77 → 46.45 → 17.54 → 17.86 → 17.41 |
| SH Bake | 134.88 → 131.21 → 132.47 → 138.60 → 136.24 | 5.37 → 5.29 → 5.33 → 5.28 → 5.22 | 71.61 → 70.58 → 71.77 → 57.53 → 57.30 | 77.05 → 76.89 → 78.18 → 53.28 → 52.83 |
| SH Analysis | – → 12.23 → 12.41 → 17.58 → 18.63 | – → 11.99 → 12.32 → 2.72 → 2.73 | – → 12.04 → 12.12 → 17.74 → 18.17 | – → 11.91 → 12.16 → 17.63 → 18.11 |
| Direct SH Bake | 22.66 → 19.85 → 20.71 → 22.31 → 22.79 | 14.08 → 13.87 → 14.58 → 4.05 → 4.08 | 14.63 → 13.86 → 14.51 → 16.67 → 18.03 | 16.32 → 15.66 → 16.51 → 18.25 → 18.44 |
| Parsing | 20.35 → 19.10 → 19.15 → 19.70 → 19.99 | 21.40 → 20.57 → 22.06 → 22.20 → 22.09 | 20.79 → 20.37 → 20.74 → 20.52 → 21.24 | 21.01 → 20.07 → 20.09 → 20.02 → 20.24 |
| peak RSS (MiB) | 11,823 → 11,786 → 11,827 → 11,564 → 11,611 | 8,738 → 8,722 → 8,720 → 6,847 → 6,856 | 9,508 → 9,442 → 9,503 → 9,394 → 9,359 | 10,193 → 10,330 → 10,272 → 10,487 → 10,407 |

Ceilings: phase 2 cold 438.6, no-op 96.0, light 185.2, brush 282.3 s (no phase 3 build crossed); phase 3 cold 451.2, no-op 68.7, light 176.6, brush 258.0 s (no phase 4 build crossed). Phase 4 is the last phase.

Notes:
- Exactness: 6 of 6 `cmp` identical for every label (no-op vs cold, dumps vs timed, warm light and brush vs `--no-cache`). Phase 1's `nocache-brush` and the baseline label were rerun after other sessions' heavy work stopped a batch; every timed build ran on a quiet machine.
- The baseline binary predates the SH Analysis row (Task 5); its SH Analysis time sits inside other rows and the residual.
- The light edit serves the whole shadowmask atlas (`shadowmask_atlas hit`, 0 mask layers changed). The brush edit repacks the atlas (11 → 12 bake layers) and misses every layer.
- Phase 2: Lightmap Bake + ShadowmaskAtlas fell 21–62% on cold, light and brush builds.
- Phase 3:
  - The no-op falls 76.8 → 54.9 s: SH Analysis hits (12.3 → 2.7 s) and Direct SH serves its section (14.6 → 4.1 s). What remains is mostly Parsing, about 22 s, which no phase targets.
  - The ray-chunk memo, later bounces 1–4 then the gather, hit / missed per pass:

    | edit | LB1 | LB2 | LB3 | LB4 | gather | SH Bake |
    |---|---|---|---|---|---|---|
    | light | 11,198 / 2,760 | 8,097 / 5,861 | 7,239 / 6,719 | 4,806 / 9,152 | 7,476 / 15,368 | 71.8 → 57.5 s |
    | brush | 13,374 / 584 | 12,873 / 1,085 | 11,794 / 2,164 | 9,718 / 4,240 | 14,646 / 8,198 | 78.2 → 53.3 s |

  - Misses cost more:
    - SH Analysis about 12.2 → 17.6 s on every missed build, the entry's encode and write;
    - Direct SH +1.6–2.1 s;
    - cold SH Bake +6.1 s (78,676 chunk entries written, 60.8 s of key CPU summed over workers).
- Peak RSS is about 11.6–11.8 GB cold in every phase; the phase 3 no-op peak falls 8.7 → 6.8 GB. Phase 2's window admits 2,863 of 7,040 partitions at once, filling its 15,427 MiB share, with 432 MiB peak resident partition bytes; phase 1 held a fixed 8-partition window.
- Telemetry residuals on this map run 87–150 ms in phases 1–3 and 90–120 ms in phase 4, over the 64 ms bound set on the four measurement maps.
- Phase 4 (faces per brush side and pre-collapse pocket):
  - Totals move cold +1.33 s (+0.4%), no-op −1.77 s (−3.2%), light +0.35 s, brush −0.25 s. Faces move nothing past single-run noise on this map.
  - No oversize face is cut, so no shadowmask layer re-bakes with a cut group. No shadowmask ownership drop is logged.
  - The brush edit now packs 11 bake layers, the same count as cold; phase 3 repacked to 12. All 11 still miss.
  - Faces fall: 33,077 extracted and 24,657 drawn → 20,109 and 20,109. Lightmap texels fall 2.5%.
  - Geometry checks on every phase 4 build: watertight odd spans 1,028 → 691, coplanar conflicts 1 → 1. SH probe validity is unchanged (`faces-impact.md`).

## baseline: `showcase-ext-baseline-dev`

```
label: showcase-ext-baseline-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-05 03:17:48 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-baseline/bin/dev
prl-build sha256: a63c07beae4ac41a2e734dd904ff8fee42851955b5a634af9dafa8453ccb8be9
repo HEAD: fb7e19813
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7200s
load at start: 2.09 3.84 5.51
extra maps conf: /private/tmp/claude-501/s/731747656565/scratchpad/task16/external-maps.conf
```


Edits: light: entity 1098 "light" +10; brush: entity 940 brush 0 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Parsing | 20.35 | 21.40 | 20.79 | 21.01 |
| Partitioning | 4.87 | 4.96 | 4.89 | 4.99 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.22 | 0.22 | 0.23 | 0.22 |
| Geometry | 0.03 | 0.04 | 0.04 | 0.03 |
| BVH Build | 0.04 | 0.04 | 0.04 | 0.04 |
| Cell Visibility | 0.21 | 0.01 | 0.01 | 0.21 |
| NavMesh | 49.61 | 0.02 | 0.02 | 48.77 |
| TexValidation | 0.03 | 0.14 | 0.02 | 0.02 |
| Materials | 0.08 | 0.12 | 0.06 | 0.05 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 134.88 | 5.37 | 71.61 | 77.05 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 22.66 | 14.08 | 14.63 | 16.32 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.01 | 0.01 | 0.01 | 0.01 |
| Direct SH Delta Bake | 2.06 | 1.34 | 1.35 | 1.66 |
| Billboard Direct Scatter Bake | 7.18 | 2.08 | 2.05 | 3.59 |
| ChunkLightList | 3.65 | 0.03 | 0.03 | 3.08 |
| Atlas Preparation | 3.17 | 3.21 | 3.16 | 3.24 |
| Cell Residency Set | 5.53 | 0.06 | 0.06 | 0.42 |
| Lightmap Bake | 91.46 | 0.42 | 6.61 | 43.80 |
| · TexelSteps | 9.72 | 0.00 | 1.80 | 6.55 |
| ShadowmaskAtlas | 3.71 | 0.02 | 0.02 | 2.97 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.01 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 2.31 | 0.49 | 2.19 | 2.17 |
| ClusterDirectory | 0.41 | 0.40 | 0.37 | 0.39 |
| Packing | 12.14 | 5.01 | 8.35 | 8.96 |
| SH bound | 0.11 | 0.11 | 0.11 | 0.10 |
| Lightmap bound | 0.03 | 0.03 | 0.03 | 0.03 |
| **Total** | 382.89 | 77.01 | 152.99 | 255.87 |
| **Σ top-level (bounds in Packing)** | 364.62 | 59.47 | 136.54 | 239.00 |
| **residual (Total − Σ)** | 18.27 | 17.54 | 16.45 | 16.87 |
| **residual rounding (±)** | 0.145 | 0.145 | 0.145 | 0.145 |
| **Σ top-level as printed** | 364.76 | 59.61 | 136.68 | 239.13 |
| **wall (time)** | 383.46 | 77.35 | 153.44 | 256.29 |
| **peak RSS** | 11823 MiB | 8738 MiB | 9508 MiB | 10193 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 11 |  | 7 of 11 | 0 of 12 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10 |  | 7,8,9,10 | 0,1,2,3,4,5,6,7,8,9,10,11 |
| **shadowmask_atlas** | miss | hit | hit | miss |
| **shadowmask layers hit** | 0 of 11 |  |  | 0 of 12 |
| **gate span (ms, telemetry)** | 1 | 0 | 0 | 0 |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 265481 |
| **SH patch rays re-evaluated / of** | 0 / 77791424 |  | 77791424 / 77791424 | 77528631 / 77794112 |
| **SH patch rays also traced** | 77791424 |  |  |  |
| **SH probe rays re-traced** | 0 |  | 0 | 332359 |
| **SH probe rays re-evaluated / of** | 0 / 288022784 |  | 288022784 / 288022784 | 287690425 / 288022784 |
| **SH probe rays also traced** | 288022784 |  |  |  |
| **SH base gate predicted peak** | 8795 MiB | 8795 MiB | 8795 MiB | 8795 MiB |
| **SH delta gate predicted peak** | 778 MiB | 778 MiB | 778 MiB | 778 MiB |
| **peak RSS in SH Bake (sampled)** | 4766 MiB | 1282 MiB | 4542 MiB | 4735 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 11751 MiB | 8630 MiB | 9477 MiB | 9931 MiB |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 38087 | 944 MiB | 1208 MiB | 360 MiB / 149 MiB |
| Direct SH Bake | 640 | 358 MiB | 1358 MiB | 47 MiB / 19 MiB |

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

## phase 3: `showcase-ext-phase3-dev`

```
label: showcase-ext-phase3-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-05 02:07:10 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase3/bin/dev
prl-build sha256: c5324f747a01e015ca7dc3dfa4a369fb3dbf21d998920b5b00122da8a3f246df
repo HEAD: fb7e19813
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7200s
load at start: 2.43 5.61 7.36
extra maps conf: /private/tmp/claude-501/s/731747656565/scratchpad/task16/external-maps.conf
```


Edits: light: entity 1098 "light" +10; brush: entity 940 brush 0 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.87 | 0.85 | 0.85 |
| Parsing | 19.70 | 22.20 | 20.52 | 20.02 |
| Partitioning | 4.85 | 5.11 | 5.09 | 5.02 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.22 | 0.22 | 0.22 | 0.22 |
| Geometry | 0.04 | 0.04 | 0.03 | 0.03 |
| BVH Build | 0.04 | 0.04 | 0.04 | 0.04 |
| Cell Visibility | 0.21 | 0.01 | 0.01 | 0.21 |
| NavMesh | 48.68 | 0.00 | 0.00 | 48.90 |
| Probe Grid | 1.01 | 1.01 | 1.03 | 1.01 |
| SH Gates | 1.81 | 1.87 | 1.93 | 1.85 |
| TexValidation | 0.16 | 0.13 | 0.02 | 0.11 |
| Materials | 0.11 | 0.11 | 0.07 | 0.08 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 138.60 | 5.28 | 57.53 | 53.28 |
| SH Cost Accounting | 0.06 | 0.05 | 0.06 | 0.07 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 22.31 | 4.05 | 16.67 | 18.25 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.01 | 0.01 | 0.01 | 0.01 |
| Direct SH Delta Bake | 0.84 | 0.31 | 0.24 | 0.61 |
| SH Analysis | 17.58 | 2.72 | 17.74 | 17.63 |
| Billboard Direct Scatter Bake | 5.02 | 0.45 | 0.50 | 1.96 |
| ChunkLightList | 3.14 | 0.01 | 0.01 | 2.86 |
| Atlas Preparation | 3.06 | 3.08 | 2.90 | 3.03 |
| Coverage Proof | 0.44 | 0.43 | 0.43 | 0.41 |
| Cell Residency Set | 5.20 | 0.06 | 0.06 | 0.44 |
| Lightmap Bake | 70.47 | 0.97 | 3.33 | 15.42 |
| · TexelSteps (CPU sum) | 12.83 | 0.00 | 3.33 | 10.21 |
| ShadowmaskAtlas | 3.00 | 0.02 | 0.02 | 2.44 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 1.94 | 0.22 | 1.87 | 1.91 |
| ClusterDirectory | 0.36 | 0.39 | 0.35 | 0.37 |
| Packing | 11.83 | 5.06 | 9.51 | 9.15 |
| · SH bound | 0.10 | 0.10 | 0.10 | 0.10 |
| · Lightmap bound | 0.03 | 0.03 | 0.03 | 0.03 |
| Build Finish | 0.09 | 0.10 | 0.12 | 0.10 |
| **Total** | 360.93 | 54.93 | 141.30 | 206.40 |
| **Σ top-level (bounds in Packing)** | 360.81 | 54.82 | 141.16 | 206.28 |
| **residual (Total − Σ)** | 0.12 | 0.11 | 0.14 | 0.12 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 360.81 | 54.82 | 141.16 | 206.28 |
| **wall (time)** | 361.46 | 55.18 | 141.70 | 206.86 |
| **peak RSS** | 11564 MiB | 6847 MiB | 9394 MiB | 10487 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 11 |  | 7 of 11 | 0 of 12 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10 |  | 7,8,9,10 | 0,1,2,3,4,5,6,7,8,9,10,11 |
| **shadowmask_atlas** | miss | hit | hit | miss |
| **shadowmask layers hit** | 0 of 11 |  |  | 0 of 12 |
| **lightmap blocks hit / probed** | 5 / 1644 |  | 399 / 419 | 1619 / 1644 |
| **block memo keying (ms)** | 479.3 |  | 90.3 | 417.7 |
| **inert verdicts read / partitions** | 0 / 2148 | 2148 / 2148 | 2148 / 2148 | 1427 / 2305 |
| **inert / live** | 0 / 0 | 743 / 1405 | 743 / 1405 | 476 / 951 |
| **verdict probe (ms)** | 23.7 | 509.2 | 466.1 | 377.5 |
| **gate span (ms, telemetry)** | 64 | 43 | 42 | 42 |
| **window partitions** | 7040 |  | 2560 | 7680 |
| **window most admitted** | 2863 |  | 2560 | 3029 |
| **window most charged / share** | 15427 MiB / 15427 MiB |  | 13696 MiB / 15427 MiB | 15427 MiB / 15427 MiB |
| **resident partitions peak** | 459 MiB |  | 290 MiB | 490 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 265481 |
| **SH patch rays re-evaluated / of** | 0 / 77791424 |  | 16083968 / 77791424 | 77528631 / 77794112 |
| **SH patch rays also traced** | 77791424 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 61707456 (36499328) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 332359 |
| **SH probe rays re-evaluated / of** | 0 / 288022784 |  | 205710592 / 288022784 | 287690425 / 288022784 |
| **SH probe rays also traced** | 288022784 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 82312192 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 13958 |  | 11198 / 2760 | 13374 / 584 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 13958 |  | 8097 / 5861 | 12873 / 1085 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 13958 |  | 7239 / 6719 | 11794 / 2164 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 13958 |  | 4806 / 9152 | 9718 / 4240 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 22844 |  | 7476 / 15368 | 14646 / 8198 |
| **sh_ray_chunk entries written** | 78676 |  | 39860 | 16271 |
| **sh_ray_chunk keys (CPU ms, summed)** | 60766.4 |  | 54701.9 | 56820.8 |
| **sh_ray_chunk face sources (wall ms)** | 103.4 |  | 110.7 | 117.9 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 8807 MiB | 8807 MiB | 8807 MiB | 8807 MiB |
| **SH delta gate predicted peak** | 778 MiB | 778 MiB | 778 MiB | 778 MiB |
| **peak RSS in SH Bake (sampled)** | 5048 MiB | 1343 MiB | 4677 MiB | 5262 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 11322 MiB | 4236 MiB | 9207 MiB | 10218 MiB |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 116763 | 1124 MiB | 1394 MiB | 362 MiB / 152 MiB |
| SH Analysis | 1 | 192 MiB | 523 MiB | 523 MiB / 192 MiB |
| Direct SH Bake | 641 | 472 MiB | 3405 MiB | 2047 MiB / 114 MiB |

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
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1215491 samples), 0 re-evaluated of 77791424, 0 served by the chunk memo; also traced: 77791424 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 0 re-evaluated of 288022784, 0 served by the chunk memo; also traced: 288022784 for no baseline record; 0 changed triangles; chunks 36802 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 13958 missed; later bounce 2 0 hit, 13958 missed; later bounce 3 0 hit, 13958 missed; later bounce 4 0 hit, 13958 missed; probe gather 0 hit, 22844 missed; 78676 entries written; keys 60766.4 ms (CPU, summed over workers), face sources 103.4 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 2148 partition(s) read, 0 inert, 0 live, in 23.7 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 11 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 11 layer(s) hit
  lightmap block memo: 5 of 1644 block(s) hit, keyed in 479.3 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 2148 of 2148 partition(s) read, 743 inert, 1405 live, in 509.2 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1215491 samples), 16083968 re-evaluated of 77791424, 61707456 served by the chunk memo (36499328 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 205710592 re-evaluated of 288022784, 82312192 served by the chunk memo; 0 changed triangles; chunks 0 written, 36802 carried
  sh_ray_chunk: later bounce 1 11198 hit, 2760 missed; later bounce 2 8097 hit, 5861 missed; later bounce 3 7239 hit, 6719 missed; later bounce 4 4806 hit, 9152 missed; probe gather 7476 hit, 15368 missed; 39860 entries written; keys 54701.9 ms (CPU, summed over workers), face sources 110.7 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 2148 of 2148 partition(s) read, 743 inert, 1405 live, in 466.1 ms
  shadowmask_atlas hit
  lightmap_section miss
  lightmap layer encode: 7 of 11 layer(s) hit
  lightmap block memo: 399 of 419 block(s) hit, keyed in 90.3 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 265481 re-traced (re-trace set, 37903 of 1215533 samples), 77528631 re-evaluated of 77794112, 0 served by the chunk memo; probe rays 332359 re-traced (re-trace set, 28305 of 1125089 samples), 287690425 re-evaluated of 288022784, 0 served by the chunk memo; 170 changed triangles; chunks 1276 written, 35526 carried
  sh_ray_chunk: later bounce 1 13374 hit, 584 missed; later bounce 2 12873 hit, 1085 missed; later bounce 3 11794 hit, 2164 missed; later bounce 4 9718 hit, 4240 missed; probe gather 14646 hit, 8198 missed; 16271 entries written; keys 56820.8 ms (CPU, summed over workers), face sources 117.9 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 1427 of 2305 partition(s) read, 476 inert, 951 live, in 377.5 ms
  shadowmask_atlas miss
  shadowmask layer: 0 of 12 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 12 layer(s) hit
  lightmap block memo: 1619 of 1644 block(s) hit, keyed in 417.7 ms
```

</details>

## phase 4: `showcase-ext-phase4-dev`

```
label: showcase-ext-phase4-dev
mode: m1 (exact=1 dumps=1)
date: 2026-12-05 08:33:10 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase4/bin/dev
prl-build sha256: 5aed0946643e19435b1fd167409e4042ce179c0e5c36f7bb6106486850f7bf58
repo HEAD: 4fd125b32
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7200s
load at start: 2.74 5.88 6.14
extra maps conf: /private/tmp/claude-501/s/731747656565/scratchpad/task16/external-maps.conf
```


Edits: light: entity 1098 "light" +10; brush: entity 940 brush 0 +8 x

| row | cold | no-op | light | brush |
|---|---:|---:|---:|---:|
| Cache Open | 0.03 | 0.87 | 0.86 | 0.88 |
| Parsing | 19.99 | 22.09 | 21.24 | 20.24 |
| Partitioning | 5.09 | 5.30 | 5.26 | 5.52 |
| DataScript | 0.00 | 0.00 | 0.00 | 0.00 |
| Light Setup | 0.00 | 0.00 | 0.00 | 0.00 |
| Visibility | 0.22 | 0.22 | 0.23 | 0.23 |
| Geometry | 0.03 | 0.03 | 0.03 | 0.03 |
| BVH Build | 0.03 | 0.03 | 0.03 | 0.03 |
| Cell Visibility | 0.22 | 0.01 | 0.01 | 0.21 |
| NavMesh | 49.13 | 0.00 | 0.00 | 49.04 |
| Probe Grid | 1.02 | 1.02 | 1.02 | 1.02 |
| SH Gates | 1.79 | 1.84 | 1.83 | 1.78 |
| TexValidation | 0.12 | 0.13 | 0.02 | 0.13 |
| Materials | 0.10 | 0.10 | 0.10 | 0.10 |
| · materials.toml | 0.00 | 0.00 | 0.00 | 0.00 |
| SH Bake | 136.24 | 5.22 | 57.30 | 52.83 |
| SH Cost Accounting | 0.06 | 0.05 | 0.06 | 0.06 |
| Delta SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| Direct SH Bake | 22.79 | 4.08 | 18.03 | 18.44 |
| Animated Direct SH Bake | 0.00 | 0.00 | 0.00 | 0.00 |
| EntityShadowLights | 0.01 | 0.01 | 0.01 | 0.01 |
| Direct SH Delta Bake | 0.77 | 0.30 | 0.23 | 0.65 |
| SH Analysis | 18.63 | 2.73 | 18.17 | 18.11 |
| Billboard Direct Scatter Bake | 5.55 | 0.43 | 0.49 | 2.00 |
| ChunkLightList | 3.24 | 0.01 | 0.01 | 2.56 |
| Atlas Preparation | 1.78 | 1.66 | 1.88 | 1.86 |
| Coverage Proof | 0.37 | 0.36 | 0.33 | 0.34 |
| Cell Residency Set | 5.26 | 0.06 | 0.06 | 0.45 |
| Lightmap Bake | 72.49 | 0.89 | 3.42 | 14.71 |
| · TexelSteps (CPU sum) | 12.42 | 0.00 | 3.61 | 12.13 |
| ShadowmaskAtlas | 2.98 | 0.02 | 0.01 | 2.70 |
| Light & Fog Encode | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimLightChunks | 0.00 | 0.00 | 0.00 | 0.00 |
| AnimWeightMaps | 0.00 | 0.00 | 0.00 | 0.00 |
| · TexelSteps (CPU sum) | 0.00 | 0.00 | 0.00 | 0.00 |
| Anim Atlas Layout | 0.00 | 0.00 | 0.00 | 0.00 |
| TextureMips | 0.00 | 0.00 | 0.00 | 0.00 |
| Emissive Membership | 0.00 | 0.00 | 0.00 | 0.00 |
| Reflection Probes | 2.00 | 0.20 | 1.86 | 1.86 |
| ClusterDirectory | 0.38 | 0.39 | 0.37 | 0.37 |
| Packing | 11.74 | 4.90 | 8.57 | 9.79 |
| · SH bound | 0.10 | 0.09 | 0.09 | 0.10 |
| · Lightmap bound | 0.03 | 0.03 | 0.03 | 0.03 |
| Build Finish | 0.10 | 0.10 | 0.10 | 0.11 |
| **Total** | 362.26 | 53.16 | 141.65 | 206.15 |
| **Σ top-level (bounds in Packing)** | 362.16 | 53.05 | 141.53 | 206.06 |
| **residual (Total − Σ)** | 0.10 | 0.11 | 0.12 | 0.09 |
| **residual rounding (±)** | 0.195 | 0.195 | 0.195 | 0.195 |
| **Σ top-level as printed** | 362.16 | 53.05 | 141.53 | 206.06 |
| **wall (time)** | 362.88 | 53.41 | 142.05 | 206.61 |
| **peak RSS** | 11611 MiB | 6856 MiB | 9359 MiB | 10407 MiB |
| **lightmap_section** | miss | hit | miss | miss |
| **lightmap layers hit** | 0 of 11 |  | 7 of 11 | 0 of 11 |
| **lightmap layers missed** | 0,1,2,3,4,5,6,7,8,9,10 |  | 7,8,9,10 | 0,1,2,3,4,5,6,7,8,9,10 |
| **shadowmask_atlas** | miss | hit | hit | miss |
| **shadowmask layers hit** | 0 of 11 |  |  | 0 of 11 |
| **lightmap blocks hit / probed** | 5 / 1644 |  | 495 / 515 | 1619 / 1644 |
| **block memo keying (ms)** | 484.8 |  | 102.3 | 442.5 |
| **inert verdicts read / partitions** | 0 / 2158 | 2158 / 2158 | 2158 / 2158 | 1495 / 2176 |
| **inert / live** | 0 / 0 | 719 / 1439 | 719 / 1439 | 453 / 1042 |
| **verdict probe (ms)** | 26.3 | 498.0 | 479.7 | 356.5 |
| **gate span (ms, telemetry)** | 52 | 35 | 31 | 37 |
| **window partitions** | 7040 |  | 2560 | 7040 |
| **window most admitted** | 2800 |  | 2560 | 2802 |
| **window most charged / share** | 15512 MiB / 15512 MiB |  | 14099 MiB / 15512 MiB | 15512 MiB / 15512 MiB |
| **resident partitions peak** | 480 MiB |  | 301 MiB | 493 MiB |
| **sh_base_volume** | miss | hit | miss | miss |
| **SH patch rays re-traced** | 0 |  | 0 | 255364 |
| **SH patch rays re-evaluated / of** | 0 / 75767616 |  | 15496576 / 75767616 | 75514812 / 75770176 |
| **SH patch rays also traced** | 75767616 |  |  |  |
| **SH patch rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 60271040 (35789632) | 0 (0) |
| **SH probe rays re-traced** | 0 |  | 0 | 327838 |
| **SH probe rays re-evaluated / of** | 0 / 288022784 |  | 198464512 / 288022784 | 287694946 / 288022784 |
| **SH probe rays also traced** | 288022784 |  |  |  |
| **SH probe rays served by chunk memo (re-evaluated later)** | 0 (0) |  | 89558272 (0) | 0 (0) |
| **sh_ray_chunk later bounce 1 hit / missed** | 0 / 13958 |  | 11189 / 2769 | 13377 / 581 |
| **sh_ray_chunk later bounce 2 hit / missed** | 0 / 13958 |  | 8080 / 5878 | 12872 / 1086 |
| **sh_ray_chunk later bounce 3 hit / missed** | 0 / 13958 |  | 7241 / 6717 | 11806 / 2152 |
| **sh_ray_chunk later bounce 4 hit / missed** | 0 / 13958 |  | 4744 / 9214 | 9620 / 4338 |
| **sh_ray_chunk probe gather hit / missed** | 0 / 22844 |  | 7976 / 14868 | 14732 / 8112 |
| **sh_ray_chunk entries written** | 78676 |  | 39446 | 16269 |
| **sh_ray_chunk keys (CPU ms, summed)** | 57357.8 |  | 50866.3 | 52008.4 |
| **sh_ray_chunk face sources (wall ms)** | 105.4 |  | 109.0 | 115.8 |
| **sh_analysis** | miss | hit | miss | miss |
| **direct_sh_section** | miss | hit | miss | miss |
| **SH base gate predicted peak** | 8791 MiB | 8791 MiB | 8791 MiB | 8791 MiB |
| **SH delta gate predicted peak** | 778 MiB | 778 MiB | 778 MiB | 778 MiB |
| **peak RSS in SH Bake (sampled)** | 4997 MiB | 1335 MiB | 4583 MiB | 5028 MiB |
| **peak RSS in Direct SH Bake (sampled)** | 11586 MiB | 4223 MiB | 9170 MiB | 10292 MiB |
| **peak RSS in Lightmap Bake (sampled)** | 6269 MiB | 2400 MiB | 4395 MiB | 5243 MiB |
| **oversize faces cut (into sub-faces)** | 0 (0) | 0 (0) | 0 (0) | 0 (0) |
| **shadowmask layers re-baked with their cut group** | 0 |  |  | 0 |
| **shadowmask ownership drops** | 0 | 0 | 0 | 0 |
| **watertight odd spans** | 691 | 691 | 691 | 691 |
| **coplanar conflicts** | 1 | 1 | 1 | 1 |

### Cache entries the cold build wrote, by stage

From cache A's inventory, matched to telemetry stage spans by write time.

| stage | entries | stored | raw | largest raw / stored |
|---|---:|---:|---:|---:|
| SH Bake | 116763 | 1083 MiB | 1342 MiB | 362 MiB / 152 MiB |
| SH Analysis | 1 | 192 MiB | 523 MiB | 523 MiB / 192 MiB |
| Direct SH Bake | 641 | 472 MiB | 3405 MiB | 2047 MiB / 114 MiB |

### Layers missed vs changed

Changed: bake layers whose dumped chart records (content and placement in the layer) differ from the base dump. Missed: the timed warm run's per-layer lightmap memo lines; the shadowmask logs only a count.

| edit | lightmap missed | lightmap changed | missed but unchanged | shadowmask missed | shadowmask (mask records) changed |
|---|---|---|---|---|---|
| light | 4 of 11 (7,8,9,10) | 4 (7,8,9,10; 73 charts) | 0 |  of  | 0 () |
| brush | 11 of 11 (0,1,2,3,4,5,6,7,8,9,10) | 4 (4,5,6,7; 6220 charts) | 7 | 11 of 11 | 4 (4,5,6,7) |

### Exactness (cmp)

```
noop vs cold: identical (307837495 / 307837495 bytes)
dump-base vs cold: identical (307837495 / 307837495 bytes)
dump-light vs light: identical (307850548 / 307850548 bytes)
dump-brush vs brush: identical (307799255 / 307799255 bytes)
light vs nocache-light: identical (307850548 / 307850548 bytes)
brush vs nocache-brush: identical (307799255 / 307799255 bytes)
```

<details><summary>[cache] lines</summary>

```
cold:
  sh_ray_records: no baseline; patch rays 0 re-traced (re-trace set, 0 of 1183869 samples), 0 re-evaluated of 75767616, 0 served by the chunk memo; also traced: 75767616 for no baseline record; probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 0 re-evaluated of 288022784, 0 served by the chunk memo; also traced: 288022784 for no baseline record; 0 changed triangles; chunks 36802 written, 0 carried
  sh_ray_chunk: later bounce 1 0 hit, 13958 missed; later bounce 2 0 hit, 13958 missed; later bounce 3 0 hit, 13958 missed; later bounce 4 0 hit, 13958 missed; probe gather 0 hit, 22844 missed; 78676 entries written; keys 57357.8 ms (CPU, summed over workers), face sources 105.4 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 0 of 2158 partition(s) read, 0 inert, 0 live, in 26.3 ms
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
  shadowmask layer: 0 of 11 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 11 layer(s) hit
  lightmap block memo: 5 of 1644 block(s) hit, keyed in 484.8 ms
no-op:
  sh_ray_records: volume hit, no SH ray traced or re-evaluated
  direct_sh_section hit
  sh_analysis hit
  lightmap inert verdict: 2158 of 2158 partition(s) read, 719 inert, 1439 live, in 498.0 ms
  shadowmask_atlas hit
  lightmap_section hit
light:
  sh_ray_records: own manifest; patch rays 0 re-traced (re-trace set, 0 of 1183869 samples), 15496576 re-evaluated of 75767616, 60271040 served by the chunk memo (35789632 of the served re-evaluated at a later bounce); probe rays 0 re-traced (re-trace set, 0 of 1125089 samples), 198464512 re-evaluated of 288022784, 89558272 served by the chunk memo; 0 changed triangles; chunks 0 written, 36802 carried
  sh_ray_chunk: later bounce 1 11189 hit, 2769 missed; later bounce 2 8080 hit, 5878 missed; later bounce 3 7241 hit, 6717 missed; later bounce 4 4744 hit, 9214 missed; probe gather 7976 hit, 14868 missed; 39446 entries written; keys 50866.3 ms (CPU, summed over workers), face sources 109.0 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 2158 of 2158 partition(s) read, 719 inert, 1439 live, in 479.7 ms
  shadowmask_atlas hit
  lightmap_section miss
  lightmap layer encode: 7 of 11 layer(s) hit
  lightmap block memo: 495 of 515 block(s) hit, keyed in 102.3 ms
brush:
  sh_ray_records: diffed against the nearest baseline; patch rays 255364 re-traced (re-trace set, 36067 of 1183909 samples), 75514812 re-evaluated of 75770176, 0 served by the chunk memo; probe rays 327838 re-traced (re-trace set, 28263 of 1125089 samples), 287694946 re-evaluated of 288022784, 0 served by the chunk memo; 146 changed triangles; chunks 1271 written, 35531 carried
  sh_ray_chunk: later bounce 1 13377 hit, 581 missed; later bounce 2 12872 hit, 1086 missed; later bounce 3 11806 hit, 2152 missed; later bounce 4 9620 hit, 4338 missed; probe gather 14732 hit, 8112 missed; 16269 entries written; keys 52008.4 ms (CPU, summed over workers), face sources 115.8 ms (wall)
  direct_sh_section miss
  sh_analysis miss
  lightmap inert verdict: 1495 of 2176 partition(s) read, 453 inert, 1042 live, in 356.5 ms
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
  shadowmask layer: 0 of 11 layer(s) hit
  lightmap_section miss
  lightmap layer encode: 0 of 11 layer(s) hit
  lightmap block memo: 1619 of 1644 block(s) hit, keyed in 442.5 ms
```

</details>

