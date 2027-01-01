# Live experiment: a gate's shadow with its holes in it

A prompt for one agent. It feeds the draft brief beside it, `index.md`, which waits for the results.

---

Run a throwaway experiment in the PostRetro repo and report what you find. Read `context/lib/index.md` first, then `context/lib/experimental_spikes.md` and `context/lib/development_guide.md` §6.3 (*Hypothesis before run*). Background: `context/plans/drafts/shadows-through-cutouts/index.md` and `research.md` §1.

**Goal.** Today a gate, a moving brush with holes in its texture, casts no shadow. Make one cast its bars and holes under live lights, just well enough to film and time. The findings settle three points in the brief. Your code will not ship.

## What to answer

| # | Question | Prediction | If it holds | If it fails |
|---|---|---|---|---|
| 1 | What does testing holes add to the shadow passes? | One gate that fills a light's view costs at most 0.1 ms more than the same faces drawn solid on the GTX 1660 Super, and 0.3 ms more on the Radeon Pro 5300M | The brief keeps its second depth pipeline | The brief needs a cheaper shape, or a limit on gates per light |
| 2 | How thin can a bar be? | A bar keeps a dark core while it spans 3 shadow-map texels or more, measured at the gate, and breaks up or crawls below about 1.5 | The docs give a bar width per distance, and the owner accepts the break-up or asks for thicker shadows | The rule in the docs changes |
| 3 | Which sides of a gate should block light? | Near sides only, as solid movers do today, leave a light inside a cage with no shadow. Both sides fix the cage and add no stripes to the gate itself | Both sides block, baked and live | The brief needs a rule for a light inside |

The cost limits in row 1 are guesses made before any run; report the figure either way. The texel limits come from arithmetic.

Source already answers one more question, so do not run it: a gate at rest is redrawn every frame like a moving one. Report question 1's cost as what a gate at rest costs too.

## Build

- Branch from the commit that holds this file. Name the branch as a spike. Never merge it, open a pull request, or push to `main`.
- **No compiler change.** Use movers for everything, the cage included: give it a mover that stays at rest. Static fences are baked out of shadows, and that is a later job.
- Draw a gate's holed faces into the spot and point shadow maps through a second depth pipeline that drops holes. Keep the solid pipeline and its draws as they are.
- A hole is a texel of the full-size texture under half alpha. Read mip 0 with no filtering. Do not copy the camera's version (`depth_prepass_cutout.wgsl`): it reads smaller mips and follows the eye.
- Start from `rigid_occluder_depth.rs`, `kinematic_brush/surface_runs.rs` (`shadow_runs`, `material_ranges`) and `renderer_dynamic_shadow_passes.rs`, all under `crates/renderer/src/render/`. Texture coordinates are already in the bound vertex buffer. Keep bind groups contiguous; `ghost_pipeline.rs` says why.
- Add debug switches for: holes tested or drawn solid; near sides only or both sides. Give the two hole settings different pass labels, so one recording can hold both.

## Scene

One small map, written by a Python script beside `tools/gen_see_through_maps.py` and reusing its helpers. Use `light_dynamic` and `light_dynamic_spot`; plain `light` bakes. One map unit is 2.54 cm. A spot's `_cone2` is its half angle, so a 60° cone is `_cone2` 30.

- **Two gates** wearing `test/metal_fence_cutout`, whose bars are 3 texels wide: thick bars at texture scale 1 (7.6 cm), thin bars at scale 1/3 (2.5 cm). Both bob, resting at each end. The fixtures' usual scale of 4 makes 30 cm bars, too wide to test anything.
- **A wall about 1 m behind each gate** to catch the pattern.
- **Distances from light to gate**, where the shadow texel is set:

| Light | Distances | Thin bar, in shadow texels | Thick bar |
|---|---|---|---|
| Point | 2, 5, 10 m | 3.3, 1.3, 0.7 | 9.8, 3.9, 2.0 |
| Spot, 60° full cone, high shadow quality | 5, 10, 20 m | 4.5, 2.2, 1.1 | 13, 6.7, 3.4 |

- **One slanted case**: a spot lighting the thick gate at about 45°.
- **A cage**: one brush with the thick-bar texture on every side, around a `light_dynamic`. Keep its sides at least 25 cm from the light, since live lights ignore anything within 10 cm.
- Give each case its own space, or light only one at a time. No light may reach another case.

## Prove it works before you measure

Automated, and all must pass:

- A gate retextured opaque draws the same frame as before your change.
- At the nearest distance to each light, the middle of a hole's shadow is as bright as with the gate deleted, and the middle of a thick bar's is as dark as behind a solid plate.
- The pattern follows the gate: at rest, moving, and on the tick it turns back.

## Film

Use the headless recorder: `docs/agent-runs.md` §Captures and §Video. It draws live lights and moving gates and opens no window. Fetch `main` first. If that page or the recorder changed, move your branch onto it.

- **Stills** in `isolated` mode, camera facing the wall: each gate, light and distance in the table. Read the brightness across the bars from the pictures. Give each case as sharp, soft or broken, with its bar-to-hole contrast.
- **One video per light** of both gates moving, with a contact sheet, at the distance where the thin bars start to fail. Slow motion helps to show crawl.
- **Stills for question 3**, near sides against both sides: the cage, the slanted gate, and the gate's own lit face.

## Time

Captures record no pass times for live lights, so timing needs in-game playback, which opens a window: `docs/camera-routes.md`, and `context/lib/rendering_pipeline.md` §12 for the method and its traps.

- One scene: the thin gate 2 m from the point light and filling as much of its view as fits, with the spot on it too. A still camera, 1920 × 1080, `no-vsync`.
- Build with `--profile profiling` and `dev-tools`, never the debug build.
- Compare holes tested with both sides drawn, the dearer case, against the same faces drawn solid as an opaque mover draws them today. Switch between the two within one launch, in blocks, so both share one machine state. Enter one setting twice: a difference inside that spread is no result.
- **GTX 1660 Super:** `POSTRETRO_GPU_TIMING=1`, passes `dynamic_spot_depth_upper` and `dynamic_cube_depth_upper`. Windows close every 120 frames, so make each block a whole number of them.
- **Radeon Pro 5300M:** it has no GPU timers. Take one Metal System Trace of 20 seconds or less and split it by your pass labels.
- Pilot one launch per machine, and check the figures are present and sane before you go on. Aim for one good launch per machine, plus one to confirm.

You will have only one of these machines. Do the code, scene, film and that machine's timing. Then push the spike branch to `origin` and say in your report exactly what the other machine must run.

## Rules on the owner's machines

- On the Windows PC, ask the build-slot session for a slot before every build, bake, capture and engine run, and say when you are done.
- In a worktree with a long path on Windows, `postretro-level-compiler` can fail to build with os error 206. Set a short `CARGO_TARGET_DIR`, with a copy of `sdk/lib` beside it.
- Never take desktop screenshots, send input, or pull a window to the front. Ask the owner before the timing run, since its window must stay visible.
- Stop every engine process you start.
- The repository is public. Keep names, home folder paths and machine names out of files and commits.

## Report

Write `context/plans/drafts/shadows-through-cutouts/live-findings.md` on the spike branch. Keep it short:

- A verdict on each question: confirmed, refuted, or not separated. Give the figures and the run that produced them.
- The table of cases with sharp, soft or broken, and the bar width you would tell a level designer to use for each light.
- Adapter, driver, resolution, shadow quality, commit, and exact commands.
- What surprised you, and anything in the brief you now think is wrong.

Commit the script, the runspecs, a contact sheet and a few stills. Leave videos, traces and compiled levels out of git, and tell the owner where the videos are. Then send the owner the branch name, the verdicts and the pictures. Do not edit `index.md` or `research.md`: the drafting session will fold your findings in.
