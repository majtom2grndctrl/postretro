# Foot IK off-plane solve — contract

## Goal

The two-bone leg solve puts the ankle on any reachable target, not only targets in the leg's bend plane. A miss shows as a planted foot off its contact height and clip XZ.

## Decisions

- **Bend first, then swing.** `solve_two_bone` measures the bend axis on the unswung chain. Swinging first moves the chain out from under that axis.
- **Swing stays the minimal rotation** from the old ankle direction to the target direction. Bend-plane choice, straight-chain fallback pole and reach clamp do not change, so in-plane poses keep their result.

## Invariants

- glam order: `a * b` applies `b` first. A hip-local delta right-multiplies `hip_local`, with its axes taken into the hip frame by `hip_model_rot.inverse()`.
- Far targets never hyperextend the leg. Near targets fold only to the near limit.
- Failed solves still return the whole leg to its clip pose.

## File ownership

One track: `crates/model/src/pose_modifier.rs`.

## Acceptance

| Row | Proof |
|---|---|
| Off-plane targets land the ankle on the target, or on its ray at the clamped reach. Bent and straight legs | New solver tests: fail on the old order, pass on the new |
| The minimal swing carries the bend plane untwisted | Knee-plane assertion in the bent-leg test above |
| The foot-IK stack plants a splayed leg at its contact height and clip XZ | New stack test: fails on the old order, passes on the new |
| In-plane targets solve as before, within float error | New solver test pins the one valid knee and ankle position and passes on both orders. One-off numeric comparison of old and new rotations |
| Straight-leg, near-limit and far-limit behavior holds | Existing tests pass unedited |
| Suite green | `cargo test -p postretro-model`: 0 failed |

## Known limits

Both predate this change and stay as they are.

- A target exactly opposite the current ankle direction gets no swing, so the ankle misses it. Foot targets keep the clip foot's XZ and do not reach that case.
- Targets nearly along the leg carry 1–2 mm of `f32` error.

## Open questions

None.
