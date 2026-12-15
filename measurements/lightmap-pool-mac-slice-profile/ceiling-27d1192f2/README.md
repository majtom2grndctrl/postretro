# Mac ceiling runs after the staging warm-up (27d1192f2)

Seeded stress map, far-point and smoothed, release `dev-tools`, no-vsync, hold 60,
`--lightmap-first-generation 2,2`, CPU timing on (GPU timing unsupported on this adapter).
Machine quiet, screen unlocked (`env/`). `ceiling.txt` is the reduction.

| | d60f2babf far / smoothed | 27d1192f2 far / smoothed |
|---|---|---|
| worst `lightmap_drain` ms | 3.60 / 6.44 | 2.47 / 2.33 |
| frames over 3 ms | 1 / 3 | 0 / 0 |
| rows with `cold_lightmap` | cold installs were the worst frames | none |
| slice p50 / p99 / max ms | 1.52 / 2.45 / 2.94, 1.54 / 2.87 / 3.30 | 1.51 / 2.32 / 2.37, 1.52 / 2.17 / 2.33 |
| compaction / downward | 10 / 10, 10 / 18 | 10 / 10, 10 / 18 |
| holds, longest | 21, 10; 29, 10 | 21, 10; 29, 10 |
| late block-frames | 213 / 12 | 213 / 12 |
