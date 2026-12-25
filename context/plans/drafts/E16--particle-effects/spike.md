# E16--particle-effects — performance spike

Runs while the brief is a draft (owner, 2026-12-25). It tests what the brief assumes about cost before anyone builds on it. The agent running it chooses how to test each hypothesis, changes any test below that has a cheaper form, and reports. `context/lib/experimental_spikes.md` governs.

**Out of scope:** shipping code. Prototypes stay on a throwaway branch and never merge. A slow result is a finding, not a failure.

## Hypotheses

In order. Each names the result that would refute it and what the brief does then.

**H1. The recorded 60 ms is shimmer, not the billboard pass.** `done/perf-particle-sim-cost/research.md` §GPU priority: 27 ms with no emitters, 82–89 ms with any live, at any count. Every fixture emitter uses `smoke_puff`, whose normal map selects a per-pixel walk of every static light.
- Cheapest test: the same pose with `smoke_puff_isotropic`.
- The record's other suspect, the scatter compose pass, does not depend on live sprites in today's source (`research.md` §Light direction from the list, brightness from the bake).
- Refuted if most of the cost stays. Then find its pass before anything else: the brief's lighting would not cure it.

**H2. A single hit pays that cost today or would pay it after.** Fights throw bursts in most frames.
- Cheapest test: one short burst near the camera in a level with no map emitters, once with each sprite.
- Refuted if neither moves the frame. Then the cost is a map-smoke matter alone.

**H3. One light direction per sprite, found in the vertex stage, is cheap at 10,000 sprites.** It includes each animated light's live brightness.
- Cheapest test: a prototype that swaps the per-pixel walk for a per-sprite one, on the H1 pose. Report whether live brightness fits the vertex stage's bindings.
- Refuted if it costs a visible share of the frame. Then try fewer lights per sprite, then cost the baked direction (`research.md` §Hit mapping, Baked glow direction).

**H4. Solid sprites cost no more than airborne ones of the same coverage.** Alpha testing can defeat early depth rejection; writing depth can win it back.
- Cheapest test: the same overlapping sprites through both draws, close to the camera. Snap to the pixel grid in both.
- Refuted if solid is clearly dearer. Then the brief needs a coverage limit or a depth pre-draw.

**H5. Tracing paths at spawn fits a fight's worst tick.** Many pellets, several colliding pieces each, a few casts each.
- Cheapest test: a headless timing of casts against a real level's static collision and movers, at 100, 1,000 and 5,000 casts.
- Refuted if a plausible worst tick costs more than about half a millisecond. Then casts per piece drop, or spread over frames.

## Rules for the runs

- State the expected result before each run, then make the fewest runs that separate the outcomes. Check first whether data in hand already answers it.
- Run one pilot per configuration and check it is valid before any batch.
- H1 to H4 need the Mac, a tuned target. Its GPU has no timestamp queries: use a Metal System Trace (`rendering_pipeline.md` §12). Repeat H1 on the GTX 1660 Super if it is free. H5 needs no GPU.
- Compare builds in the same machine state, with the screen awake. Discard a run whose memory clock sits far below its healthy value.

## Findings

Not run. Fill in per hypothesis: result, figure, machine, commit, and what it changes in the brief. A finding that changes a Decision goes to the owner.
