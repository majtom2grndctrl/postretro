# lightmap-pool: Mac slice-drain profile and ceiling runs

Mac, Radeon Pro 5300M, Metal, wgpu-core as pinned by the commits. Release, `dev-tools`,
`--present-mode no-vsync`, `--camera-route-hold 60`, `--lightmap-first-generation 2,2`, the
seeded stress map (same `.prl` and routes as `../lightmap-pool-mac`), 2560x1440 surface.
No other engine, Cargo or build process, screen unlocked, no thermal warning (`env/`).

- Ceiling runs: `streaming-frame-bounds--lightmap-pool` at d60f2babf, CPU timing on
  (needed for per-frame `lightmap_drain`), no profile timers. `ceil.txt`.
- Profile runs: `...--slice-profile` at 18600b641, `RUST_LOG=info`, CPU timing off.
  `prof.txt` is `prof.py` over both logs; `slow-drains.txt` lists every `lm_prof` line over
  2.5 ms.

## Findings

- Full 256-copy slice drain: median 1,526 us (5.96 us/copy), `finish` 1,119 us (4.37 us/copy,
  73%), `model` 171, `copies` 82, `submit` 66. The 1660 medians were 1,284 / 850.
  Both Macs and 1660 spend about two-thirds of a slice in `CommandEncoder::finish`.
- Ceiling runs: slice drains median 1.50-1.52 ms, p99 2.45 / 2.87, max 2.94 / 3.30. Over 3 ms:
  far-point 1 frame (a cold install), smoothed 3 (two slices at 3.30 and 3.27, one cold install).
  A 256-copy slice reaches 3 ms only at the tail; 192 copies would be about 25% shorter.
- The larger overruns are not slices. Install drains after a hold hit 3.6 / 6.5 ms (far-point
  profile) and 3.5 / 6.3 / 6.5 ms (smoothed profile), all in the `record` phase (recording the
  staging-pair copies, 2.5-5.9 ms) with 19-32 upload pairs; the median `record` is 19 us.
  So slicing copies does not bound them, and a smaller copy bound would not help.
  Not diagnosed; a first-use cost on Metal (a freshly created staging buffer or texture) is
  a guess.
