# Mac staging record split (b21176d74)

Same setup as `../README.md` profile runs (seeded stress map, far-point and smoothed, release
`dev-tools`, no-vsync, hold 60, `RUST_LOG=info`, CPU timing off), machine quiet (`env/`).
`staging.txt` is `staging.py` over both logs; `record-over-1ms.txt` lists the `lm_prof` lines with
`record` over 1 ms (timestamps stripped).

Install drains: 1,709. 1,703 reused a buffer: `record` median 20 us, max 366. Six created a
buffer: `record` median 4.49 ms, max 6.26, and `st_acquire` is 95-97% of it (4.29 ms median);
`st_memcpy` 176 us, `st_map` 1 us. Buffer creation cost scales with size: 2 MiB about
2.8-2.9 ms, 4 MiB about 5.7-6.0 ms (1 MiB: 1.47 ms, in a slice drain). In every case the pool
had no free buffer big enough (`st_free_max` 0-2 MiB against 2-4 MiB staged).
`submit` was also 1.8-2.2 ms in two of the creating drains.
