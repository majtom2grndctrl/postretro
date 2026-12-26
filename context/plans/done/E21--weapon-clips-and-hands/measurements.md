# E21 weapon clips and hands: measurements

Row 60: measured and reported, nothing tuned. The row sets no target and no scene size, so none is judged here.

Machine: a cloud VM, 4 cores of an Intel Xeon at 2.10 GHz, no GPU, Linux, rustc 1.101.0. Build: the `dev` test profile (opt-level 2, debug assertions on). A release build was not measured. Both tests are `#[ignore]`d and only print. From the workspace root:

```sh
cargo test -p postretro-engine --bin postretro-engine -- --ignored --nocapture --test-threads=1 weapon_action_snapshot_bandwidth
cargo test --release -p postretro-engine --bin postretro-engine -- --ignored --nocapture --test-threads=1 weapon_clip_sampling_cost
```

Leave out `--release` to repeat the timings below.

## Snapshot bytes

A shotgun reload that never ends, 450 ms a shell, over a perfect link: 600 ticks (10 s, 300 snapshots a client) after 120 to settle. Bytes are encoded snapshots, before transport framing. "Without" is the same snapshots encoded again with the action removed. One run; the byte counts involve no timing.

| Scene, recipient | With action | Without | Action costs |
|---|---|---|---|
| 1 pawn, to its own client | 9,999 B/s (333.3 B each) | 9,790 B/s | 209 B/s, 7.0 B a snapshot |
| 1 pawn, to a watcher | 10,602 B/s (353.4 B each) | 10,393 B/s | 209 B/s, 7.0 B a snapshot |
| 9 pawns all reloading, to a watcher | 51,484 B/s (1,716.1 B each) | 50,736 B/s | 747 B/s, 24.9 B a snapshot |

- Standing and running (17.6 m covered) cost the same.
- The 9-pawn rows are built, not played: the one pawn's record is copied to the session's capacity, with poses and start ticks spread, and encoded again.
- "Without" still holds the empty field. Encoded alone, a column of empty actions takes 1 B for 1 record, 2 B for 9, 4 B for 32 and 8 B for 64.
- An NPC's rate scale takes 4 B in each mesh state sent, whatever its value: 128 B for 32 states in one snapshot. This is the column encoded alone, not a played scene.

## CPU cost of sampling

Per drawn thing per frame, in µs: its collection plus its palette. Median of 15 runs of 5,000 frames, after 2 warmups, with the least and most run in brackets. Three more whole runs put every median within 7% of these, or within 0.02 µs for the rigid weapon. The body has 66 joints, the weapon 7, the arms 49. The driver that picks clips, the upload and the GPU are not in it.

| Action layer | Body | Weapon alone | Weapon with arms and hand IK |
|---|---|---|---|
| Nothing | 14.61 (14.40–15.47) | 0.18 (0.17–0.18), rigid | not drawn |
| Playing | 24.11 (23.80–24.89) | 1.25 (1.21–1.27) | 4.35 (4.29–4.43) |
| Fading | 37.77 (36.58–45.63) | 1.87 (1.85–1.96) | 5.07 (4.98–5.23) |
| Interrupted fade | 28.98 (28.48–40.76) | 1.59 (1.57–1.64) | 4.63 (4.58–4.76) |

- A playing action adds 9.5 µs to a body, a fade 23.2 µs, an interrupted fade 14.4 µs.
- In first person the clip adds 1.1–1.7 µs over a rigid weapon, and the arms 3.0–3.2 µs more.
- Summed from the rows, not measured together: 9 bodies fading at once would add about 208 µs, 1.3% of a 60 Hz frame.
