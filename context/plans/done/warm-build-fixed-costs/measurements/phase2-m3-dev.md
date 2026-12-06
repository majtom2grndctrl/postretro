# phase2-m3-dev

```
label: phase2-m3-dev
mode: m3 (exact=0 dumps=1)
date: 2026-12-04 20:08:20 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-phase2/bin/dev
prl-build sha256: 61dedd6ebcf7afe2b27b1293787c7dbb47f6bf6d091cc04af8244eb08c806cae
repo HEAD: 1e1d44266
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7600s
load at start: 2.86 7.25 8.18
```

Note: binaries built at 17d40972e (Task 15); `repo HEAD` above is the checkout at run time, which later commits moved; the measured binaries are pinned by the sha256 above. Timeout 7600 s per build.

## m3-stress-warren-crates

### M3: cold Lightmap Bake CPU

Total 162.90 s, wall 163.28 s, peak RSS 4636 MiB, residual 0.04 s

- Lightmap Bake window: 90.16–145.14 s after launch (54.98 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 12.98 (713.7 CPU-s)
- mean ps %cpu / 100 over 44 samples in the window (ps %cpu is a decaying average): 12.92
- whole build: 11.03 busy cores (1801 CPU-s by the last sample, 163.3 s wall)
- log: lightmap stage predicted peak 16384 MiB: shadowmask fill 16 + encode scratch 40 + chart index 16 + layer plane 168 + closing plane 120 + layer close 215 + partition window 14212 + sections 1566 + key building 1 + metadata 1 + cache metadata 2 + ownership metadata 27 (675 blocks on 202 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 17179869184 bytes, budget 17179869184 bytes, 202 packed bake layers, admitted: other terms 2277295018 bytes, partition window share 14902574166 bytes, largest partition 61584912 bytes (--working-set-max-size)
- partition window: 6868 partitions, at most 2031 admitted at once charging 14902573800 bytes (14212 MiB) of a 14902574166-byte share (14212 MiB); peak resident partition bytes 1216522240 (1160 MiB)
- gate span (Lightmap Bake begin to gate line, telemetry): 2 ms

## m3-stress-warren-hallway-inspection

### M3: cold Lightmap Bake CPU

Total 2026.90 s, wall 2027.68 s, peak RSS 8835 MiB, residual 0.27 s

- Lightmap Bake window: 1639.88–1986.97 s after launch (347.09 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 14.55 (5049.4 CPU-s)
- mean ps %cpu / 100 over 273 samples in the window (ps %cpu is a decaying average): 14.37
- whole build: 12.21 busy cores (24757 CPU-s by the last sample, 2027.7 s wall)
- log: lightmap stage predicted peak 16384 MiB: shadowmask fill 16 + encode scratch 40 + chart index 16 + layer plane 168 + closing plane 120 + layer close 200 + partition window 13166 + sections 2166 + key building 2 + metadata 35 + cache metadata 70 + ownership metadata 385 (1591 blocks on 280 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 17179869184 bytes, budget 17179869184 bytes, 280 packed bake layers, admitted: other terms 3374126011 bytes, partition window share 13805743173 bytes, largest partition 61517766 bytes (--working-set-max-size)
- partition window: 211960 partitions, at most 2581 admitted at once charging 13805743158 bytes (13166 MiB) of a 13805743173-byte share (13166 MiB); peak resident partition bytes 439685120 (419 MiB)
- gate span (Lightmap Bake begin to gate line, telemetry): 18 ms

