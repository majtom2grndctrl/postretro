# phase4-m3-dev

```
label: phase4-m3-dev
mode: m3 (exact=0 dumps=1)
date: 2026-12-05 09:13:53 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase4/bin/dev
prl-build sha256: 5aed0946643e19435b1fd167409e4042ce179c0e5c36f7bb6106486850f7bf58
repo HEAD: 4fd125b32
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7600s
load at start: 2.30 7.19 8.43
```

Note: binaries built at 4fd125b32, pinned by the sha256 above. Hallway plus stress-warren-crates (the crates map's cold Lightmap Bake wall, busy cores and peak resident partition bytes are asked for this phase). Per-stage peaks are sampled process RSS inside each stage's telemetry span; cache entries are sized from the cold cache's inventory by write time. Both builds' coverage proofs proved every edge (hallway 41,826 of 41,826, phase 3 48,058 of 48,058; crates 21,332 of 21,332), so the watertight odd spans are the parity diagnostic only. Phase 3 → phase 4 on the hallway: Total 2004.17 → 2024.71 s, Lightmap Bake 340.56 → 344.31 s, busy cores 14.73 → 14.74, peak RSS 8,364 → 8,763 MiB, peak resident partition bytes 424 → 415 MiB, faces 13,165 extracted / 12,015 drawn → 10,457 / 10,457, odd spans 28 → 372, coplanar conflicts 324 → 283 (faces-impact.md).

## m3-stress-warren-crates

### M3: cold Lightmap Bake CPU

Total 165.59 s, wall 166.02 s, peak RSS 4824 MiB, residual 0.02 s

- Lightmap Bake window: 93.89–147.28 s after launch (53.39 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 12.92 (689.7 CPU-s)
- mean ps %cpu / 100 over 42 samples in the window (ps %cpu is a decaying average): 12.88
- whole build: 10.67 busy cores (1771 CPU-s by the last sample, 166.0 s wall)
- log: lightmap stage predicted peak 16384 MiB: shadowmask fill 16 + encode scratch 40 + chart index 16 + layer plane 168 + closing plane 120 + layer close 208 + partition window 14229 + sections 1560 + key building 1 + metadata 1 + cache metadata 2 + ownership metadata 22 (675 blocks on 211 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 17179869184 bytes, budget 17179869184 bytes, 211 packed bake layers, admitted: other terms 2259647708 bytes, partition window share 14920221476 bytes, largest partition 60087824 bytes (--working-set-max-size)
- faces: 5333 extracted, 5333 drawn (geometry); oversize cut 0 into 0 sub-faces; ownership drops 0; watertight odd spans 0; coplanar conflicts 0
- SH base volume: grid 191x29x224 = 1240736 probes, 651645 valid, 589091 invalid; depth E[d] mean 7.31 m, max 12.71 m
- SH delta working-set gate: predicted peak 1673146368 bytes (1596 MiB)
- SH base working-set gate: predicted peak 1801385109 bytes (1718 MiB)
- peak sampled RSS in SH Bake: 1908 MiB
- peak sampled RSS in Direct SH Bake: 2814 MiB
- peak sampled RSS in Lightmap Bake: 4824 MiB
- cache entries written in SH Bake: 106621, stored 369 MiB, raw 495 MiB; largest raw 194 MiB, stored 73 MiB
- cache entries written in SH Analysis: 8, stored 29 MiB, raw 104 MiB; largest raw 104 MiB, stored 29 MiB
- cache entries written in Direct SH Bake: 35, stored 25 MiB, raw 455 MiB; largest raw 341 MiB, stored 14 MiB
- partition window: 7174 partitions, at most 2044 admitted at once charging 14920214168 bytes (14229 MiB) of a 14920221476-byte share (14229 MiB); peak resident partition bytes 1173903360 (1120 MiB)
- gate span (Lightmap Bake begin to gate line, telemetry): 2 ms

## m3-stress-warren-hallway-inspection

### M3: cold Lightmap Bake CPU

Total 2024.71 s, wall 2025.42 s, peak RSS 8763 MiB, residual 0.29 s

- Lightmap Bake window: 1640.32–1984.63 s after launch (344.31 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 14.74 (5075.4 CPU-s)
- mean ps %cpu / 100 over 269 samples in the window (ps %cpu is a decaying average): 14.63
- whole build: 12.11 busy cores (24528 CPU-s by the last sample, 2025.4 s wall)
- log: lightmap stage predicted peak 16384 MiB: shadowmask fill 16 + encode scratch 40 + chart index 16 + layer plane 168 + closing plane 120 + layer close 203 + partition window 13227 + sections 2153 + key building 2 + metadata 35 + cache metadata 69 + ownership metadata 335 (1591 blocks on 278 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 17179869184 bytes, budget 17179869184 bytes, 278 packed bake layers, admitted: other terms 3310408821 bytes, partition window share 13869460363 bytes, largest partition 62500950 bytes (--working-set-max-size)
- faces: 10457 extracted, 10457 drawn (geometry); oversize cut 0 into 0 sub-faces; ownership drops 0; watertight odd spans 372; coplanar conflicts 283
- SH base volume: grid 199x48x240 = 2292480 probes, 954575 valid, 1337905 invalid; depth E[d] mean 8.63 m, max 19.09 m
- SH delta working-set gate: predicted peak 7538095992 bytes (7189 MiB)
- SH base working-set gate: predicted peak 10823557049 bytes (10322 MiB)
- peak sampled RSS in SH Bake: 3401 MiB
- peak sampled RSS in Direct SH Bake: 7754 MiB
- peak sampled RSS in Lightmap Bake: 6703 MiB
- cache entries written in SH Bake: 167269, stored 1665 MiB, raw 2264 MiB; largest raw 287 MiB, stored 132 MiB
- cache entries written in SH Analysis: 1, stored 191 MiB, raw 608 MiB; largest raw 608 MiB, stored 191 MiB
- cache entries written in Direct SH Bake: 758, stored 215 MiB, raw 2217 MiB; largest raw 1024 MiB, stored 79 MiB
- partition window: 210446 partitions, at most 2558 admitted at once charging 13869460330 bytes (13227 MiB) of a 13869460363-byte share (13227 MiB); peak resident partition bytes 435474944 (415 MiB)
- gate span (Lightmap Bake begin to gate line, telemetry): 16 ms

