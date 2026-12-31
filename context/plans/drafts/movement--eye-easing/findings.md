# Eye easing — first measurement after slope-following

The build stopped at the first check in [Path](index.md#path). Using the
support face from the start of a tick for the entire stride counted part
of a smooth ramp as a step. The brief calls for a stop and report here.
It leaves the fallback open. Posture easing can proceed independently.

## Review and reproduce

The Rust diagnostic is on `codex/eye-easing-diagnostic` at `bba5b6d29`,
based on `c561de2f8`. It changes tests only. To inspect the test from main
and run it in a separate worktree, use these commands from the checkout root.

```sh
git fetch origin codex/eye-easing-diagnostic
git show bba5b6d29 -- crates/physics/src/movement
git worktree add --detach ../eye-easing-review bba5b6d29
cd ../eye-easing-review
cargo test -p postretro-physics --lib eye_measure -- --nocapture
```

One test passed. It reproduces the measurement error. It also reports
an uphill approach that stopped short, so a pass alone cannot prove AC 17.
No gameplay change or eye-easing acceptance result came from this run.

## What the test measured

The existing runner takes 100 ticks at 60 Hz in each direction with run
speed 11 m/s. All surfaces are static. Subtract the vertical travel
explained by the grade from the centre's actual rise each tick. Accumulate
the remainder to see how much height a step detector would attribute to
steps before filtering.

| Course | Tick-start support face | Two centre rays |
|---|---|---|
| Smooth ramp rising 2 m over 4 m | Peak uphill remainder 56.07 mm. Largest grade error in one tick 46.77 mm in either direction. | Peak remainder 25.97 mm in both directions, matching capsule rounding. Net remainder below 0.001 mm. |
| Six 0.41 m rises on 0.81 m treads | Total +2.46 m up and −2.46 m down. | Same totals. |
| 0.20 m curb on 10% and 50% grades | Both descents isolated −0.20 m. | Same descents. |

The ramp allowance is `(radius + skin) × (1/cos θ − 1)` with 0.20 m
radius, 0.02 m skin and `tan θ = 0.5`. A stride can cross the foot or
crest partway through a tick. Applying the initial grade for the whole
tick misses that boundary. The result rules out that shortcut on this
course. It leaves the brief's definition of a step intact.

On **both uphill curb runs**, the unchanged controller stopped with its
centre at x = −0.2201 m and the riser at x = 0. Neither run measured an
ascent. Check the fixture and controller before deciding how to prove
the uphill case. Changing step climbing is outside the current brief.

## Questions for redrafting

- The experiment casts down at both endpoints. On equal grades it subtracts
  grade times horizontal travel, preserving a parallel curb. When grades
  differ it assumes a continuous join and uses the difference in surface
  heights. A real step between different grades could disappear under that
  assumption. How should the detector distinguish these cases? Include a
  test for each before choosing a method.
- Which uphill curb fixture can the current controller cross? If a movement
  fix is needed, decide its sequencing and how AC 17 will be demonstrated.
- Specify what to do if the revised measurement again exceeds the rounding
  allowance. The original stop condition supplied no next step.
