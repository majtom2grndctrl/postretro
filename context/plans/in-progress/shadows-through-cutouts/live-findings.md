# Live findings: a gate's shadow with its holes in it

Results of `live-experiment.md`. The code is on branch `claude/spike-cutout-shadows` and must not merge.

## Verdicts

| # | Question | Verdict |
|---|---|---|
| 1 | What testing holes costs | **Confirmed** on the GTX 1660 Super: about 0.011 ms more for a spot and 0.008 ms more for a point light, against a limit of 0.1 ms. **Confirmed** on the Radeon Pro 5300M: about 0.03 ms more for either light, against a limit of 0.3 ms |
| 2 | How thin a bar can be | **Confirmed**, near enough: every bar under 1.5 shadow texels broke, every bar of 3.4 or more kept a fully dark core, and one of 3.2 was slightly soft |
| 3 | Which sides block light | **Confirmed**, with a cost the prediction missed: both sides narrow the holes of a thick or close gate |

All automated checks passed before anything was measured: 17 of 17 views of opaque gates are byte-identical to the engine before the change. At the nearest distances every hole let through all the light and every thick bar none. The pattern tracked the gate at rest, moving up, at the far stop, on the tick it turned back (128) and on the way down.

## 2. Bar width

Shares are of the light that reaches the wall with no gate: 1 is open, 0 is solid shadow. Both sides drawn, stills at rest. The classes were fixed before the first picture. *Sharp*: bars at 0.10 or less and contrast at least 0.80. *Broken*: contrast under 0.25, or the lightest twentieth of the bar middles losing half of it. *Soft*: the rest.

| Light | Distance | Gate | Bar, in shadow texels | Hole | Bar | Contrast | Class |
|---|---|---|---|---|---|---|---|
| Point | 2 m | thick | 9.7 | 1.00 | 0.00 | 1.00 | sharp |
| Point | 5 m | thick | 3.9 | 1.00 | 0.00 | 1.00 | sharp |
| Point | 10 m | thick | 1.9 | 1.00 | 0.20 | 0.80 | soft |
| Point | 2 m | thin | 3.2 | 0.64 | 0.11 | 0.53 | soft |
| Point | 5 m | thin | 1.3 | 0.63 | 0.36 | 0.28 | broken |
| Point | 10 m | thin | 0.6 | 0.29 | 0.37 | -0.09 | broken |
| Spot | 5 m | thick | 13.5 | 1.00 | 0.00 | 1.00 | sharp |
| Spot | 10 m | thick | 6.8 | 1.00 | 0.00 | 1.00 | sharp |
| Spot | 20 m | thick | 3.4 | 1.00 | 0.00 | 1.00 | sharp |
| Spot | 5 m | thin | 4.5 | 1.00 | 0.00 | 1.00 | sharp |
| Spot | 10 m | thin | 2.3 | 0.98 | 0.33 | 0.65 | soft |
| Spot | 20 m | thin | 1.1 | 0.44 | 0.44 | 0.00 | broken |

**For a level designer.** A bar four shadow texels wide stays dark wherever it falls on the texel grid. That is about **1.6 cm of bar per metre** from a point light, and **0.5 cm per metre** from a 60° spot at high shadow quality. A wider cone or lower quality needs wider bars. Half that width still reads as a soft pattern; a third does not.

**Break-up looks worse moving than still.** A broken pattern turns into false plaid (point light) or one flat grey patch (spot at 20 m). While the gate moves, the grey patch flickers as a whole: over the video it falls to 0.53 of its mean brightness, with 70 frame-to-frame jumps of more than a tenth in 381 frames. The thin gate at 10 m from the spot shimmers too (down to 0.79, 123 jumps). Judge "accept the break-up" from the videos, not the stills.

## 3. Sides

| Case | Near sides only | Both sides |
|---|---|---|
| Lamp in a cage: mean share on a patch of wall | 1.00, no shadow at all | 0.34, clean bars |
| Gate's own lit face: bar pixels changed, of about 1,005,000 | 0 | 0 |
| Thick gate, 10 cm deep, lit at 45°: mean share through it | 0.39, the texture's open area | 0.16, holes become slits |
| Thin gate, 2.5 cm deep, 2 m from a point light: hole middles | 0.98 | 0.64 |

Both sides fix the cage and stripe nothing. But the far side's pattern lands beside the near side's, so the deeper the brush against its holes, the less light gets through. A camera looking through the same gate sees only the near side's bars, since back faces are culled.

An opaque cage has the same gap today: near sides only, a lamp inside a solid moving box lights the walls as if the box were not there.

## 1. Cost

One thin gate, 2 m from a point light and a 60° spot, filling the spot's view and one face of the point light's cube. GPU time of the whole spot or point shadow pass, in ms: median over reading windows, with the two solid blocks averaged. The mean over all samples agrees.

| Pass | Run | Solid | Holes, near sides | Holes, both sides | Added by both | Solid against itself |
|---|---|---|---|---|---|---|
| `dynamic_spot_depth_upper` | main | 0.0512 | 0.0532 | 0.0621 | **+0.0109** | 0.0001 |
| `dynamic_spot_depth_upper` | confirm | 0.0511 | 0.0532 | 0.0621 | **+0.0110** | under 0.0001 |
| `dynamic_cube_depth_upper` | main | 0.0720 | 0.0760 | 0.0795 | **+0.0075** | 0.0017 |
| `dynamic_cube_depth_upper` | confirm | 0.0712 | 0.0788 | 0.0796 | **+0.0084** | under 0.0001 |

Most of a spot's extra comes from drawing the second side, not from the hole test. By source, a gate at rest is redrawn every frame, so it costs the same. Four settings ran in one launch in balanced blocks of 240 frames. This is one gate per light; the figure for many gates in reach of several lights is still to be measured in the real build.

**Conditions, GTX 1660 Super.** GPU at 99% use and 1920 to 1950 MHz throughout. No build, bake or other engine ran; Windows Search was running. The window drew at 2560 × 1440, not the 1920 × 1080 the prompt asks for, since no launch flag sets it. Shadow maps have a fixed size, so these passes do not depend on it.

### Radeon Pro 5300M

One 20 s Metal System Trace of commit 682a280bb, taken and reduced by the session that runs the Mac. GPU ms per frame, mean / median, with 880 to 960 frames for each setting. The spot is one encoder a frame, the point light six.

| Light | Solid, first | Solid, second | Holes, near sides | Holes, both sides | Added by both | Solid against itself |
|---|---|---|---|---|---|---|
| Spot | 0.0856 / 0.0863 | 0.0847 / 0.0861 | 0.0840 / 0.0866 | 0.1167 / 0.1206 | **+0.032 / +0.034** | 0.0009 / 0.0002 |
| Point | 0.1010 / 0.0938 | 0.1124 / 0.1026 | 0.1225 / 0.1144 | 0.1326 / 0.1222 | **+0.026 / +0.024** | 0.0114 / 0.0088 |

The spot figure is clear. The point figure is only two to three times its own noise, so read it as "a few hundredths at most"; either way it is a tenth of the limit. This is one trace with no second to confirm it.

**Conditions.** macOS 26.7.3, no-vsync, about 190 frames a second, engine in front throughout, no other build or engine. Clocks were low and moving (memory mostly 992 MHz, core about 290 to 770 MHz), so the absolute times read high. The settings alternate, so their differences suffer less. Window resolution was not recorded.

The commands, run from the workspace root:

```bash
cargo build --profile profiling -p postretro-engine --features dev-tools,observability,capture
cargo build --profile profiling -p postretro-level-compiler -p postretro-script-compiler
target/profiling/scripts-build --in content/dev/start-script.ts --out content/dev/start-script.js
target/profiling/prl-build content/dev/maps/cutout-shadow-live.map -o content/dev/maps/cutout-shadow-live.prl --no-tui
# The route names the bake it was made for, so make it on the Mac.
cargo run --profile profiling -p postretro-camera-route --example still_route -- \
  content/dev/maps/cutout-shadow-live.prl -265.633 2.083 -0.508 0 0 15360 > target/still-route.txt
# Ask the owner first: the window must stay visible, unlocked and in front.
POSTRETRO_SPIKE_CUTOUT_SHADOWS=blocks caffeinate -diu target/profiling/postretro-engine \
  content/dev/maps/cutout-shadow-live.prl --camera-route target/still-route.txt --present-mode no-vsync &
# Once the gate has been on screen for about 10 seconds, with the engine's own pid:
xcrun xctrace record --template 'Metal System Trace' --attach "$(pgrep -x postretro-engine)" \
  --time-limit 20s --no-prompt --output target/cutout-shadows.trace < /dev/null
```

- Saving the trace can take 11 to 25 minutes. Do not kill `xctrace` while it saves.
- Blocks are 240 frames, so at 100 frames a second a 20 s trace holds each setting twice. If a setting is missing, trace again a few seconds later in the run.
- Reduce it per encoder as `context/lib/rendering_pipeline.md` §12 says. Sum the passes labelled `dynamic_spot_depth_upper.<arm>` and `dynamic_cube_depth_upper.<arm>` per frame, for the arms `solid_a`, `solid_b`, `holes_near` and `holes_both`.
- The answer is `holes_both` less the mean of the two solid arms, per light, against a limit of 0.3 ms. A difference no larger than `solid_a` against `solid_b` is no result.

## What surprised me

- The whole-patch flicker above. The prediction said "crawls"; a spot at a distance where bar and texel nearly match blinks instead.
- How much light both sides take from an ordinary 2.5 cm gate close to a point light.
- A map with no baked light gets a white placeholder lightmap, which lights every room. The first bake hid two thirds of each shadow's contrast. The test map now has one baked light in a sealed room.

## What I would change in the brief

- **The sides decision needs a picture, not only the cage test.** "One rule serves both" holds for either choice, but both sides visibly darken a deep fence under slanted light. That is measured live only; by the brief's own account a bake ray hits both sides too. The brief's other choice, near sides only with an exception for a light inside, would give the cage its bars and leave an ordinary gate's holes open. Both halves were filmed here, near sides on the gates and far sides on the cage, but not the rule that switches between them. Still to design: how it tells that a light is inside, what shows as a light crosses a side, and how the bake follows the same rule, since its rays hit both sides.
- **The thin-bar row should mention flicker in motion**, not only the distance at which bars break up.
- **The spike leaves out a fence brush's opaque trim.** It casts only holed faces, so *its solid sides cast solid* is untested.
- **Two renderer tests pin today's rule and fail on this branch, as they should** (2,406 others pass): `a_see_through_mover_brush_is_in_no_lights_shadow_draws` and `a_see_through_mover_alone_promotes_the_static_light_on_it_and_casts_nothing`. Each holds a mover with a fence brush, which now casts. Their check that the solid draws are unchanged still passes. The real build must rewrite both.

## How it was run

- Adapter NVIDIA GeForce GTX 1660 SUPER, driver 621.47, Windows 11. Shadow quality high: 1024² spot maps, 512² cube faces.
- Stills 1200 × 1200, videos 1920 × 1080.
- Engine: `profiling` profile with `dev-tools,observability,capture`, Vulkan backend. Spike code as committed in 5e8e33252; the engine from before the change is e3df23a66.

```powershell
python tools/gen_cutout_shadow_maps.py
cargo build --profile profiling -p postretro-engine --features dev-tools,observability,capture
cargo build --profile profiling -p postretro-level-compiler -p postretro-script-compiler
cargo build --profile profiling -p postretro-camera-route --example still_route
target/profiling/scripts-build --in content/dev/start-script.ts --out content/dev/start-script.js
# For each of cutout-shadow-live, -opaque, -none:
target/profiling/prl-build content/dev/maps/<name>.map -o content/dev/maps/<name>.prl --no-tui
# Make target/cutout-shadows/{base,opaque-base,opaque,none,near,both,follow,video} first.
# base and opaque-base: the engine built before the spike's change.
# near: POSTRETRO_SPIKE_CUTOUT_SHADOWS=near. Everything else: both.
target/profiling/postretro-engine --headless context/plans/drafts/shadows-through-cutouts/live/<runspec>.json
# Save each follow-<tick> run's stdout as target/cutout-shadows/follow-<tick>.out.json.
python tools/measure_cutout_shadows.py stills target/cutout-shadows
python tools/measure_cutout_shadows.py flicker target/cutout-shadows/video

# Timing. still_route prints the route; save it as UTF-8 with LF line ends.
# still_route content/dev/maps/cutout-shadow-live.prl -265.633 2.083 -0.508 0 0 15360
$env:POSTRETRO_SPIKE_CUTOUT_SHADOWS = 'blocks'; $env:POSTRETRO_GPU_TIMING = '1'; $env:POSTRETRO_TELEMETRY = '<run>.jsonl'
target/profiling/postretro-engine content/dev/maps/cutout-shadow-live.prl --camera-route <route> --present-mode no-vsync
python tools/measure_cutout_shadows.py timing <run>.jsonl
```

Pictures, all in `live/`: `contact-sheet.png` (every gate, light and distance), `sides.png` (near against both), one `video-*-sheet.png` per video, and a few full stills in `stills/`. The videos are not in git; the owner has them.
