# phase3-m3-dev

```
label: phase3-m3-dev
mode: m3 (exact=0 dumps=1)
date: 2026-12-05 03:58:15 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase3/bin/dev
prl-build sha256: c5324f747a01e015ca7dc3dfa4a369fb3dbf21d998920b5b00122da8a3f246df
repo HEAD: fb7e19813
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7600s
load at start: 2.52 6.60 7.90
```

Note: binaries built at fb7e19813, pinned by the sha256 above. Hallway only this phase (stress-warren-crates' cold build is in phase3-dev.md). Samples now carry RSS, so the per-stage peaks below are sampled process RSS inside each stage's telemetry span; cache entries are sized from the cold cache's inventory by write time.

## m3-stress-warren-hallway-inspection

### M3: cold Lightmap Bake CPU

Total 2004.17 s, wall 2004.84 s, peak RSS 8364 MiB, residual 0.30 s

- Lightmap Bake window: 1626.73–1967.29 s after launch (340.56 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 14.73 (5017.8 CPU-s)
- mean ps %cpu / 100 over 266 samples in the window (ps %cpu is a decaying average): 14.55
- whole build: 12.11 busy cores (24275 CPU-s by the last sample, 2004.8 s wall)
- log: lightmap stage predicted peak 16384 MiB: shadowmask fill 16 + encode scratch 40 + chart index 16 + layer plane 168 + closing plane 120 + layer close 200 + partition window 13166 + sections 2166 + key building 2 + metadata 35 + cache metadata 70 + ownership metadata 385 (1591 blocks on 280 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 17179869184 bytes, budget 17179869184 bytes, 280 packed bake layers, admitted: other terms 3374126011 bytes, partition window share 13805743173 bytes, largest partition 61517766 bytes (--working-set-max-size)
- SH delta working-set gate: predicted peak 7538095992 bytes (7189 MiB)
- SH base working-set gate: predicted peak 10823557049 bytes (10322 MiB)
- peak sampled RSS in SH Bake: 3399 MiB
- peak sampled RSS in Direct SH Bake: 7704 MiB
- peak sampled RSS in Lightmap Bake: 6693 MiB
- cache entries written in SH Bake: 167269, stored 1695 MiB, raw 2300 MiB; largest raw 287 MiB, stored 132 MiB
- cache entries written in SH Analysis: 1, stored 191 MiB, raw 608 MiB; largest raw 608 MiB, stored 191 MiB
- cache entries written in Direct SH Bake: 758, stored 215 MiB, raw 2217 MiB; largest raw 1024 MiB, stored 79 MiB
- partition window: 211960 partitions, at most 2581 admitted at once charging 13805743158 bytes (13166 MiB) of a 13805743173-byte share (13166 MiB); peak resident partition bytes 445055488 (424 MiB)
- gate span (Lightmap Bake begin to gate line, telemetry): 25 ms

