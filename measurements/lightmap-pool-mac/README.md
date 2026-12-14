# lightmap-pool: Mac runs (AC 54)

Mac: AMD Radeon Pro 5300M, Metal, windowed 2560x1440 surface (1280x720 scene, divisor 2;
the 1660 Super runs used 1600x900). No GPU timing: the adapter lacks TIMESTAMP_QUERY.
Release with `dev-tools`, `--present-mode no-vsync`, `--camera-route-hold 60`, CPU timing,
`--lightmap-first-generation 2,2`, one `.prl` for all commits, routes generated here
(pose counts match: 8,744 and 12,335). Baseline b2b98088f, M1 ef13d433f, M2 5e8b3e3f6.
Each run started with no other engine or Cargo process, screen unlocked, no thermal warning
(`env/`). Records (~18 MB each) are not committed.

## `lightmap_drain`, ms

| Run | compaction (median / max) | downward (median / max) | max all frames | late block-frames |
|---|---|---|---|---|
| base far-point | 485 / 650 | 11.3 / 12.3 | 650 | 60 |
| base smoothed | 411 / 603 | 11.3 / 12.5 | 603 | 0 |
| M1 far-point | 17.4 / 21.5 | 13.7 / 15.9 | 21.5 | 60 |
| M1 smoothed | 13.2 / 20.4 | 11.5 / 13.2 | 20.4 | 0 |
| M2 far-point | 2.2 / 2.7 (per drain that starts one) | 2.3 / 3.3 | 7.45 | 269 |
| M2 far-point, repeat | 1.9 / 2.3 | 2.1 / 2.5 | 3.14 | 261 |
| M2 smoothed | 1.8 / 2.5 | 2.0 / 3.4 | 3.39 | 0 |
| M2 smoothed, wall-clock | 2.4 / 2.8 | 2.1 / 3.1 | 3.31 | 0 |

## Over the ceiling (M2)

- Holds: 25-26 per run, 3-11 frames. All under 24.
- Frames over 3 ms: far-point 150 (3.34), 153 (3.05), 3910 (7.45), 5585 (3.61), 8617 (3.91);
  repeat 650 (3.14); smoothed 186 (3.12), 6398 (3.39); wall-clock 774 (3.31), 19984 (3.12).
- Frame 3910 (cold install, 1.46 MB uncharged) did not repeat: 0.76 ms on the same frame in
  the repeat. It was the only frame with `lightmap_drain` + `render_sh_drain` over 4 ms.
- Slice drains, all 256 copies at most (`reductions/extra.txt`): median 1.55-1.91 ms,
  p99 2.49-3.61, max 3.91; 6.1-7.7 us/copy at the median, up to 15.3 at the worst. At 15.3,
  3 ms is about 196 copies. That ignores per-drain fixed cost, so it is an estimate.

## Post-hold uncharged bytes

`holds.py` reads the first non-held row, which still carries the last slice, so it always
reports 0 B. The waiting blocks arrive one drain later: every hold in every M2 run has
uncharged bytes there, up to 1,564,536 B (`reductions/summary.txt`). The 1660 records'
"0 uncharged bytes after every hold" likely reads the same row.

## Frame intervals

Medians 4.3-5.0 ms except the M2 far-point repeat, at 11.96 ms. All of its extra time is
`wait_acquire` (8.2 ms against about 1), uniform over the run with CPU work unchanged, so its
intervals are not comparable. Cause not investigated.

## README own-sizing run (M2)

The pool starts at 5 layers and never grows, as `stress-pool-compaction.README.md` says, but
each route shows **1 compaction** (frame 682 far-point, 718 smoothed) besides the 2 downward
repacks; the README says no compaction. Worst `lightmap_drain` 2.23 / 2.44 ms, no late blocks.
Not checked at baseline. Run with `--release` (the README's command omits it), its default
vsync and hold.

The README's growth-run counts (9 and 13 compactions) match baseline; M2 gives 11 and 10, as
on the 1660.
