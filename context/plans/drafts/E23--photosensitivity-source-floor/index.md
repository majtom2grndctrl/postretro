# E23--photosensitivity-source-floor

Brief · compact or resumable (session decides) · Epic 23 (U1 follow-up) · reads: `context/plans/ready/E23--accessibility/index.md` (D4, I2), `context/lib/rendering_pipeline.md` §7.8, `context/lib/scripting.md` §12, `context/lib/ui.md` §3 · read at 5be7ca580

> **Seed.** Written when the owner withdrew U1's GPU frame limiter (2026-09-28, `E23--preferences-comfort-floor/plan.md` §Corrections, owner decision C). Nothing below is decided yet. Run `/draft-session` on this problem before the brief is written.

## Problem

A gap U1 leaves open by decision. U1 ships a photosensitivity floor only on the two screen-effect channels: the channel clamp limits `screen.flash` and `screen.vignette` as they pack into the resolve's effect uniform. Every other way content can strobe reaches the screen unlimited: a light animation, a script toggling a light or its intensity, a UI panel's color or visibility, an emissive, a sprite flipbook, a camera cut between bright and dark rooms, a `levelLoad` restart loop through the splash. A mod can author any of them. When this is done, every engine primitive that can make the screen flash is limited at its source by the WCAG 2.2 flash rules, with a negligible CPU cost and no GPU cost, and a player preference switches off engine-owned flash effects (muzzle and impact flash lights) outright.

## Verified facts

- **Why not a frame limiter.** U1 built and withdrew a GPU limiter over the composited frame (16×9 cell means, measure and limit compute passes). A GPU test feeding a textured, panned scene with nothing flashing (`flash_limiter_motion_test.rs`, removed with the limiter; in git at the U1 withdrawal commit) found cell means read camera motion as flashes. At full contrast a quarter-screen-per-second pan was altered on 168 of 240 frames, up to 77 of 144 cells, by up to 0.66 luminance. Turns, look flicks and shake were worse, walk bob and a still view were clean. The pre-review version (`1da7418ca`) misfired about half as much. The misfires came from both the budget hold (pans counted as flashes) and the rate cap (fast turns). A fix needs motion compensation, which no shipped limiter documents. The owner judged it high risk and unsettled for a first-person shooter.
- **Measured cost of that limiter.** Mac Metal: 0.63 vs 0.39 ms at 1080p, 1.69 vs 1.04 ms at 4K, limiter on vs off. The source floor should cost neither.
- **The rules already exist on the CPU.** `crates/render-cpu/src/flash_clamp.rs` implements the transition model (IRIS accumulation, 0.1 threshold, darker state below 0.8, red on chromaticity, six-transition window, 4.0/s rate cap, presented-frame time, hitch ceiling) for the two effect channels. The independent WCAG counter that proved it is reusable as a test oracle.
- **The setting exists.** `accessibility.flashLimiter`, its engine-panel-only toggle and its attribution (D11) landed in U1 and now switch the channel clamp. A source floor extends what that toggle switches; no new setting is needed for the floor itself.

## Candidate direction (not decided)

- Clamp at each primitive a mod can drive: light animation curves and scripted light intensity or color writes, emissive animation, UI color and visibility bindings, sprite flipbook frame rates, and the camera. Each clamp uses the channel clamp's rules. It cannot see screen area, so it assumes the worst: any strobe faster than 3 Hz whose change reaches the threshold is limited.
- Add a "reduce flashing" preference that disables engine-owned flash effects: muzzle flash light, impact flash light, and animated light radius pulses.
- Add a build-time warning in `prl-build` and the asset bake for light animations and flipbooks that strobe faster than 3 Hz.
- In `docs/`, tell mod authors to check captures with EA's IRIS or Harding FPA before shipping.

- One flash budget that every source draws from (owner, 2026-12-24: content and in-game events are unpredictable, so the answer must be durable). Per-source clamps cannot see two sources that flash in turn, and the withdrawn frame limiter could not tell camera motion from flashes. Counting at the sources avoids both. The session must settle what a small or distant source may take from it.
- Within that budget, a limit of three a second for red flashes, apart from the three for brightness. WCAG 2.2 counts the two separately. Judge red by the red light shown, not by luminance, which makes every pure red read as dim. Simulated on single lamps, it caught strobes the current rule misses and altered fewer slow red pulses.

## Already decided elsewhere

- **Area lights** (done; `plans/done/area-lights/`): a `light_area`'s faces glow with its light's live colour and brightness, evaluated in the forward shader from the light's compose descriptor, not packed CPU-side. That brief leaves the glow unlimited, as light animation is. A light-animation clamp here must therefore reach the compose descriptor or its curve inputs, so that glow and room light are limited together; a clamp on CPU-packed values alone misses the glow.

- **Emissive volumes** (built; `rendering_pipeline.md` §7.8): each `emissive_volume` is a per-value clamp source, one `ValueClamp` per volume, judged as model glow is, by the luminance its brightest member texture shows, volume colour included, with glow colour × volume colour as the clamp's colour (owner, 2026-12-24). Left here, per the owner's rulings at its review (2026-11-20) as that one narrows them:
  - colour strobes of equal shown luminance, such as white ↔ blue bright enough that both read white;
  - multi-texture volumes: the clamp judges the brightest member, which is not always the worst case under the dark-state rule;
  - a red refused over budget that cannot be paled, as under model glow below;
  - dim saturated red, as under model glow below. The rule before 2026-12-24 judged the scripted multiplier and caught it;
  - limiter-induced brightening of non-judged members or texels during a held red under a coloured scripted colour;
  - per-texel variation inside one texture, the bloom halo such strobes drive, and any shared budget across sources.

- **Model glow** (built; `rendering_pipeline.md` §7.8): each drawn copy of a model that declares a glow is a per-value clamp source, judged by the luminance it shows, tint included. Left here:
  - a model with several glowing materials: the clamp judges the one brightest before the tint, so a dimmer one, or one the tint favours, can strobe unseen;
  - the same model under a red hold: the strength rises to keep the judged red material bright, so a whiter one beside it strobes (a white material at 0.9 beside a red sign strobing at 6 Hz made 13 transitions a second, 0 ↔ 0.13). Volumes no longer do this;
  - a red refused over budget that cannot be paled: a tint slides from a paler colour toward saturated red and is held, but a strong glow colour short of a channel (orange, magenta) cannot be shown pale enough, so the held colour still reads saturated. In 60,000 random runs, a quarter of them sliding, 49 exceeded the budget, nearly all by one or two transitions. Dimming it below a red swing instead trades it for a brightness flash and cleared few;
  - dim saturated red: a swing is weighed by the luminance shown, and pure red has little, so a red ↔ blue strobe on a lamp of strength 0.9 passes at 10 Hz. Left to one durable rule for every source rather than another rule per lamp (owner, 2026-12-24);
  - a mostly near-black glow texture: its mean is so dark that no swing on its few bright texels reaches the threshold;
  - colour strobes of equal luminance;
  - a light that follows a glow is judged against the greatest strength that glow declares, so a swing small beside that peak counts for nothing on the light. The body's own clamp stops most of them. Deferred here on purpose (owner, 2026-12-24): ordinary animated lights are not limited at all, so one rule should cover both.

- **Particle effects** (drafted; `drafts/E16--particle-effects`): layer glow, colour over life, and bursts thrown by scripts or policies ship unclamped (owner, 2026-12-25). They join the shared budget above, so no clamp is built there first.

- **Voxel models** (drafted; `drafts/voxel-models`): a glowing clip is limited by its frame's total glow and mean glow colour. Left here (owner, 2026-12-27): glow that moves within the grid while the total holds, and lit voxels that swap light and dark colours. The build-time warning above should cover the second.

## Questions for the session

- **Combined sources.** Two sources can each be within limits and strobe together (a light and a UI panel in phase). Is a per-source floor enough, or does a shared CPU budget across primitives earn its cost?
- **Load loops.** A mod `levelLoad` loop presents gameplay ↔ splash edges at load speed. Rate-limit level restarts, or hold the splash?
- **Script camera cuts.** Can they be bounded at the camera primitive without breaking legitimate cutscenes?
- **Scope.** Is "reduce flashing" a separate preference, or the same `flashLimiter` toggle?
- **Clamp position.** Where does each clamp sit so that authored reads (`getState`) keep the authored value and only presentation is clamped (I9)?
