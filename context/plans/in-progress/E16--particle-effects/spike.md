# E16--particle-effects — performance spike

Ran while the brief was a draft (owner, 2026-12-25), to test what the brief assumes about cost. The tests below are as planned; §Findings says what ran. `context/lib/experimental_spikes.md` governs.

**Out of scope:** shipping code. Prototypes stay on a throwaway branch and never merge. A slow result is a finding, not a failure.

## Hypotheses

In order. Each names the result that would refute it and what the brief does then.

**H1. The recorded 60 ms is shimmer, not the billboard pass.** `done/perf-particle-sim-cost/research.md` §GPU priority: 27 ms with no emitters, 82–89 ms with any live, at any count. Every fixture emitter uses `smoke_puff`, whose normal map selects a per-pixel walk of every static light.
- Cheapest test: the same pose with `smoke_puff_isotropic`.
- The record's other suspect, the scatter compose pass, runs with or without live sprites in today's source (`record_direct_sh_pre_scene_compute`).
- Refuted if most of the cost stays. Then find its pass before anything else: the brief's lighting would not cure it.

**H2. A single hit pays that cost today or would pay it after.** Fights throw bursts in most frames.
- Cheapest test: one short burst near the camera in a level with no map emitters, once with each sprite.
- Refuted if neither moves the frame. Then the cost is a map-smoke matter alone.

**H3. One light direction per sprite, found in the vertex stage, is cheap at 10,000 sprites.** It includes each animated light's live brightness.
- Cheapest test: a prototype that swaps the per-pixel walk for a per-sprite one, on the H1 pose. Report whether live brightness fits the vertex stage's bindings.
- Refuted if it costs a visible share of the frame. Then try fewer lights per sprite, then cost the baked direction (`research.md`, Baked glow direction).

**H4. Cutout sprites cost no more than additive ones of the same coverage.** Alpha testing can defeat early depth rejection; writing depth can win it back.
- Cheapest test: the same overlapping sprites through both draws, close to the camera. Snap to the pixel grid in both.
- Refuted if cutout is clearly dearer. Then the brief needs a coverage limit or a depth pre-draw.

**H5. Tracing paths at spawn fits a fight's worst tick.** Many pellets, several colliding pieces each, a few casts each.
- Cheapest test: a headless timing of casts against a real level's static collision and movers, at 100, 1,000 and 5,000 casts.
- Refuted if a plausible worst tick costs more than about half a millisecond. Then casts per piece drop, or spread over frames.

## Rules for the runs

- State the expected result before each run, then make the fewest runs that separate the outcomes. Check first whether data in hand already answers it.
- Run one pilot per configuration and check it is valid before any batch.
- H1 to H4 need the Mac, a tuned target. Its GPU has no timestamp queries: use a Metal System Trace (`rendering_pipeline.md` §12). Repeat H1 on the GTX 1660 Super if it is free. H5 needs no GPU.
- Compare builds in the same machine state, with the screen awake. Discard a run whose memory clock sits far below its healthy value.

## Findings

Run 2026-12-25. The 60 ms no longer appears. H3 and H4 hold. H5 holds for one shot, not for a crowded tick.

| | Result | Changes in the brief |
|---|---|---|
| H1 | Refuted as written: today's build has no 60 ms to explain | Lighting is no longer justified by that record |
| H2 | Refuted: a nine-sprite burst does not move the frame | None |
| H3 | Holds: no measurable cost at 10,000 sprites; bindings fit with none spare | None; a limit on what else the vertex stage may read |
| H4 | Holds: cutout is cheaper | None; no coverage limit or depth pre-draw |
| H5 | Holds for one shot; fails near 800 casts a tick on the stress map | **Collision Decision changes** (owner, 2026-12-25; see H5) |

**Machine and method.** Intel Mac, Radeon Pro 5300M, 2560×1440 window. Base `c10f491f3`; prototype `5b917baa4` on a local throwaway branch, not pushed. One build switches modes every few frames in one run. GPU figures are the median time of the sprite pass in a Metal System Trace, so they include everything that pass draws. "Third" is an 854×480 scene, "half" 1280×720. The stress map is `stress-env-volumes`, baked coarse (`--sh-probe-spacing 10.0 --lightmap-density 0.25`), at the recorded pose.

**Not covered**
- Native resolution on the Mac. The memory clock swung between 194 and 1,370 MHz in both native runs, so both are discarded. H1 ran at native on the GTX 1660 Super (below).
- H2 to H5 on the GTX 1660 Super. H3 and H4 need the prototype, which stayed on the Mac.
- Cutout's place in the frame. The prototype drew cutout sprites in today's sprite pass, not with the opaque scene.
- How any of it looks.

### H1. The recorded 60 ms

- Same pose, about 10,000 live sprites, third: the frame averages 20.3 and 19.9 ms with emitters, 20.2 and 20.3 ms on a copy of the map with none.
- `smoke_puff` against `smoke_puff_isotropic`, half: the pass takes 0.15 against 0.12 ms.
- Only about 133 of the 10,000 sprites reach the draw at this pose. Whether that was so when the 60 ms was recorded is unknown. The old build was not rerun, so the old figure's cause stays unknown.
- Shimmer is still dear per covered pixel, and grows with resolution. With 64 one-metre puffs at 1.0–1.6 m, the pass takes 1.4 ms at third and 2.7 ms at half. Without shimmer it takes 0.36 ms at third; with one direction per sprite, 0.56 ms at half. Two lights reached those sprites; the map's most crowded cell lists 11.
- Overdraw is what remains: 2,000 one-metre puffs in the same place take 7.1 ms at third without shimmer.

**For the brief.** One direction per sprite is still worth having, for close smoke and not for the recorded pose.

#### H1 on the GTX 1660 Super

Run 2026-12-26 at `a67e16b75`, unmodified: release with `dev-tools`, Vulkan, 2560×1440 native, vsync off, the same coarse bake, about 9,950 live sprites. GPU figures are the engine's own pass timers (`rendering_pipeline.md` §12), as ranges over steady 120-readback windows. One run per row, except the close `smoke_puff` pose, which ran twice.

| Pose | Sprite | Sprite pass | Frame |
|---|---|---|---|
| Recorded | `smoke_puff` | 0.09 ms | 44–48 ms |
| 1.5 m from a plume | `smoke_puff` | 7.4–7.8 ms | 50–51 ms |
| 1.5 m from a plume | `smoke_puff_isotropic` | 2.9–3.0 ms | 45 ms |

- **No 60 ms here either.** The scatter compose pass, the old record's other suspect, takes 0.01 ms at both poses. The timed passes add up to the frame to within about 1 ms, so no untimed pass hides the cost.
- **Close smoke is where shimmer costs.** It takes about 2.6 times the isotropic pass, about 4.6 ms more. That is the most that one direction per sprite could save at this pose; it was not itself run here.
- Overdraw keeps the other 2.9 ms, as on the Mac.
- The two close `smoke_puff` runs agree to within about 0.2 ms once the plume fills.
- At the recorded pose the view changes by itself 70–80 s after launch, with no input. The cause was not traced. The rows above use only earlier windows.
- An earlier run at the recorded pose, with a desktop menu over the window, is discarded. It read 0.16–0.22 ms.
- Model textures were not baked, so models drew placeholders. The sprite pass does not read them, but frame times on this card should not be compared with other records.
- Outside this spike: `fluid_surface` takes 18–20 ms at both poses, the largest pass in the frame.

### H2. A single hit

Nine 0.18 m sprites at 1.4–1.6 m, with map smoke hidden, half: 0.14 ms with today's shimmer, 0.13 ms with one direction per sprite. The rest of the frame costs tens of milliseconds.

### H3. One direction per sprite, in the vertex stage

10,000 sprites of 0.18 m at 2–6 m, third, in `campaign-test`, in a cell where two of three lights are animated:

| Lighting | Sprite pass |
|---|---|
| No highlight (`smoke_puff_isotropic`) | 0.36 ms |
| One direction | 0.37 ms |
| One direction, live brightness | 0.37 ms |
| The same, light list walked eight times | 0.60 ms |

- Each further light in a cell costs about 0.01 ms per 10,000 sprites. No dev map measured lists more than 11 in a cell.
- **Live brightness fits the bindings, with none to spare.** The vertex stage goes from six storage buffers to eight, the limit. Anything more it reads must be a uniform, a texture or a vertex attribute.
- Each static light record must also carry its animation slot. The prototype used the unused `cone_cos.z` lane.

The baked direction is not needed.

### H4. Cutout against additive

Same sprites, same pixel grid, one direction per sprite:

| Sprites | Resolution | Additive | Cutout |
|---|---|---|---|
| 64 one-metre, stacked at 1.0–1.6 m | third | 0.33 ms | 0.16 ms |
| the same | half | 0.56 ms | 0.18 ms |
| 10,000 of 0.18 m at 2–6 m | third | 0.84 ms | 0.84 ms |
| the same | half | 0.91 ms | 0.85 ms |

`smoke_puff` alpha is fully on or off, so both blends cover the same pixels. Snapping to the grid added nothing: 0.36 ms without it, 0.33 ms with it, for the stacked sprites at third.

### H5. Casts at spawn

Median of 200 repeats on the CPU, release build, movers included. Each piece is a falling arc cut into four casts. The range runs from contacts in one place to contacts across the level.

| Level | 100 casts | 1,000 | 5,000 |
|---|---|---|---|
| `campaign-test`, 3 movers | 0.02 ms | 0.25–0.30 ms | 1.2–1.6 ms |
| `stress-env-volumes`, 12 movers | 0.06 ms | 0.63–0.66 ms | 3.3–3.4 ms |

- One shotgun blast of 8 pellets, 7 pieces each, is 224 casts: about 0.06 and 0.15 ms.
- Half a millisecond buys about 1,700–2,000 casts on `campaign-test` and 750–800 on the stress map. Four such blasts in one tick, 896 casts, go over on the stress map.
- Movers more than double the stress map's cost: 1,000 casts take 0.29–0.31 ms without them. Every cast checks every mover's bounds.
- Slow repeats matter: at 1,000 casts the 95th percentile is 0.83–0.84 ms on the stress map.
- Contacts were random points in the level and only 1–8% of casts hit. A real fight against walls may differ.

**What changes in the brief** (owner, 2026-12-25): the collision Decision (`index.md` §Decisions, Motion and collision). Tracing one of four casts at spawn takes four blasts in one tick from 896 casts to 224.

The starting limits in `index.md` §Open questions cost about 0.13, 0.26 and 0.5 ms here, at the stress map's rate.

Untested: staged tracing was not prototyped. It keeps a little state per particle, and later stretches meet movers where they are by then, not where they were at spawn.
