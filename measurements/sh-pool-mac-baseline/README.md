# SH pool baseline on the Mac (Metal), `main` at cfbcaad14

Baseline for `streaming-frame-bounds--sh-pool`, measured before any of that brief's work. No code changed.

- Machine: AMD Radeon Pro 5300M, Metal (no TIMESTAMP_QUERY, so no GPU timing). Release build with `dev-tools`, `--present-mode no-vsync`, `--camera-route-hold 60`, `POSTRETRO_CPU_TIMING=1`, frame-locked.
- Maps baked here with the release level compiler: `stress-warren-mini-glossy`, `campaign-test`. Routes from `generate-camera-route` (`far-point`, `smoothed`, seed 0x5eedb10c, 2000 steps): glossy 113,265 / 218,751 poses, campaign-test far-point 100,459.
- `shred.py` reduces a report. The `*.txt` files are its output per run. `sh-streaming-5s-glossy-far-point.txt` holds the engine's 5 s `[SH streaming]` log lines (the only eviction counts available; report rows carry none).
- Env files in `env/` record competing processes, lock state and thermals before each run.
- The glossy far-point run was done twice (the first report was overwritten by a file-name clash). Both agree: p99 4.97 / 5.07 ms, max 72.2 / 74.7 ms. The table uses the second.

| Run | rows | `render_sh_drain` p50 / p99 / p99.9 / max (ms) | >3 ms | >10 ms | >20 ms | zero-admit drains >3 / >10 ms (worst) |
|---|---|---|---|---|---|---|
| glossy far-point | 113,265 | 0.009 / 5.07 / 23.5 / 74.7 | 1,469 | 736 | 189 | 631 / 125 (31.7 ms) |
| glossy smoothed | 218,751 | 0.010 / 1.57 / 18.5 / 64.2 | 1,506 | 759 | 185 | 683 / 146 (35.8 ms) |
| campaign-test far-point | 100,459 | 0.008 / 0.012 / 0.029 / 9.7 | 3 | 0 | 0 | none (hold frame 1 is the worst) |

Zero pool growths in every run. The worst frames on the glossy map are drains that admitted one or two clusters of 7.7-15.5 MB (44-75 ms), not only eviction drains. The held frame shows in the next row's `interval_us` (frame 86444: 72 ms drain, next row's interval 83 ms).

## Admitting drains, glossy far-point (second run)

894 drains admitted at least one cluster: median 12.11 ms, 838 over 3 ms. 420 admitted more than 7 MB (median 16.3 ms); 474 admitted 7 MB or less (median 9.39 ms). Worst four frames: f6770 74.7 ms (15,464,856 B, cold SH install), f58452 66.0 ms (2 clusters, 7,657,736 B), f5577 59.5 ms (same size), f13409 48.1 ms (15,464,856 B). The first run's frame 86444 (72 ms drain, next row's interval 83 ms) is not in these reports; the raw report was overwritten.
