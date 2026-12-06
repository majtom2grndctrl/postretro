# baseline-m3-dev

```
label: baseline-m3-dev
mode: m3 (exact=0 dumps=1)
date: 2026-12-04 03:27:17 PST
bin: /private/tmp/claude-501/s/731747656565/scratchpad/wbfc-baseline/bin/dev
prl-build sha256: a63c07beae4ac41a2e734dd904ff8fee42851955b5a634af9dafa8453ccb8be9
repo HEAD: 9a5d4e1e7
machine: Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, 16 logical CPUs, 32 GiB
jobs: default  nice: none  cache budget: default (4 GiB)  timeout: 7200s
load at start: 7.16 6.70 5.82
```

## m3-stress-warren-crates

### M3: cold Lightmap Bake CPU

Total 366.25 s, wall 366.43 s, peak RSS 3036 MiB, residual 6.48 s

- Lightmap Bake window: 84.87–332.38 s after launch (247.51 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 2.08 (513.7 CPU-s)
- mean ps %cpu / 100 over 220 samples in the window (ps %cpu is a decaying average): 2.11
- whole build: 4.15 busy cores (1519 CPU-s by the last sample, 366.4 s wall)
- log: lightmap stage predicted peak 2424 MiB: shadowmask fill 16 + encode scratch 40 + face map 16 + layer plane 232 + 8 partitions 512 + sections 1566 + metadata 13 + cache metadata 2 + ownership metadata 27 (675 blocks on 202 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 2541753930 bytes, budget 17179869184 bytes, 202 packed bake layers, admitted (--working-set-max-size)
- peak resident partition bytes: not exposed by the baseline's logs (the --verbose predicted peak above prices a fixed window of partitions; no observed figure is logged)

## m3-stress-warren-hallway-inspection

### M3: cold Lightmap Bake CPU

Total 2513.61 s, wall 2514.20 s, peak RSS 8570 MiB, residual 27.53 s

- Lightmap Bake window: 1587.87–2449.93 s after launch (862.06 s wall, begin line plus Summary row)
- average busy cores (prl-build CPU time delta / wall): 4.00 (3449.0 CPU-s)
- mean ps %cpu / 100 over 759 samples in the window (ps %cpu is a decaying average): 4.17
- whole build: 8.91 busy cores (22404 CPU-s by the last sample, 2514.2 s wall)
- log: lightmap stage predicted peak 3494 MiB: shadowmask fill 16 + encode scratch 40 + face map 16 + layer plane 232 + 8 partitions 512 + sections 2166 + metadata 58 + cache metadata 70 + ownership metadata 385 (1591 blocks on 280 bake layers of 2048²)
- log: Lightmap working-set gate: predicted 3663815947 bytes, budget 17179869184 bytes, 280 packed bake layers, admitted (--working-set-max-size)
- peak resident partition bytes: not exposed by the baseline's logs (the --verbose predicted peak above prices a fixed window of partitions; no observed figure is logged)

