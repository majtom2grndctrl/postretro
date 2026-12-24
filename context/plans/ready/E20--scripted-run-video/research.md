# E20--scripted-run-video — research

Read at ecd5d37ad. Claims marked (unverified) were not traced in source.

## Ways to slow down
Between ticks N−1 and N, `k` frames are drawn. The table compares keeping state on the tick with stepping it.

| | State steps once per tick (chosen) | Step presentation `k` times by `1/k` tick (rival) |
|---|---|---|
| Precedent | `EntityRegistry::interpolated_transform` | Windowed play above 60 Hz; the prototype's `TMP_VIDEO_HZ` |
| Dump | Same at any factor | Differs |
| Emitters | Same particles | `EmitterBridge::update` bumps its step and reseeds on every call, so directions differ |
| Spin | Same | `skip_next_spin_advance` skips one sub-step, so spin leads by up to a tick |
| Particles | Same positions on ticks | Explicit Euler with per-step drag (`particle_pool/step.rs`): not step-size invariant |
| Lights, fog, glow | Same | Animation start is set by the first call that sees the change, so a finite animation can settle a tick early |
| Cost | New read-only draw path and kept values | A clock change |

An agent sees something at normal speed, then slows it down to look closer. The rival shows it a different spark pattern, and hides whether a difference came from its change or from the speed.

The prototype recorder (`tools/video-capture-prototype`) uses the rival. It also needs a window, hard-codes its input and runs only on Windows.

Two ways to draw between ticks without stepping state:
- **Blend** what the two ticks presented. Needs kept values per item (next section).
- **Scratch copy** of tick N−1's presentation state, advanced by the fraction and dropped. Particle positions land on the same straight line, because `particle_pool/step.rs` moves position before it changes velocity. The registry, particle pool and bridges do not derive `Clone`, and the copy's cost is unmeasured.

Repeating each tick's frame needs neither, but a 4× span then moves at 15 steps a second.

The sim holds no rocket position between ticks. A slow span shows the straight line between two tick poses, not finer simulation.

## What draws between ticks
| Item | Today | Change |
|---|---|---|
| Entity and mover meshes | Collectors take an alpha; previous transforms hold tick N−1 after the step | Pass the fraction |
| Mover baked lighting | `collect_mover_travel` takes no alpha | Keep the last travel value and blend |
| Player eye | `pawn_eye_position` reads the current transform | Blend position; keep last tick's eye height and pitch |
| Mover-carried lights | Pose read is pure; its entry point, `LightBridge::update`, writes | A repack that writes no state |
| Skinned pose | `AnimationPlayback::scaled_elapsed` goes negative before a state's start. A looping clip then shows its tail, a one-shot holds frame 0. No panic | Keep last tick's sample; if the state changed, advance that one |
| Far skinned instances | Resampled on a frame-count stride; the renderer keeps the last drawn palette | An in-between frame must not store its pose, advance the stride, or use up a state change. Otherwise a tick draws the in-between pose or the old clip (pins V2, V14). Play exempts models with hit zones, body, aim or leg masks, or an item on a skinned socket: those resample on every frame, as every rigged character in `content/dev` does today. |
| Particles | Parallel arrays with `swap_remove` | Parallel previous values, kept through push and remove, and a list of the step's removals |
| Sprite projectiles | `particle_render.rs` draws the unblended pose "on purpose"; no reason is recorded beyond keeping body, light and ghost together | Blend body, `follow_transform_position`'s sprite branch, `ghost_presented_transform` and flipbook age as one |
| Light brightness and colour curves | Evaluated on the GPU from `script_time` | Supply fractional time |
| Light radius, fog values, emissive glow | Computed on the CPU by writers | Keep both ticks' presented values and blend; for glow, after the flash limiter |
| Light-slot fades, fog hysteresis, probe fades, fluid drift | Driven by elapsed or absolute time | Supply fractional time |
| Planar mirror choice | Judged against the previous choice, not on time | Hold the tick's choice |
| Viewmodel actions | `ViewmodelMotion` is `Copy`; `StateTimer::presented_progress` presents behind by `1 − alpha` | Advance a copy and drop it |

- Holding the CPU values for a tick would step visibly at 4×, and a fog halo would disagree with its own wall light, which the GPU animates smoothly.
- An entity removed on tick N is gone from the registry when its in-between frames draw. It needs last tick's draw input kept.
- `set_presentation_transform` collapses the previous transform on respawn and host movement, so those cuts do not smear. Whether every teleport path does is unverified.
- Emitter origins stay at the tick pose, because spawning is state. Fresh trail particles would sit ahead of a blended rocket body, which is why nothing draws before its own tick.
- Unverified: streaming drains under extra frames.

### Renderer history under extra frames
Read in source at ecd5d37ad; the fade figures come from a small model of the step code, not an engine run.

| History | Does tick N's picture change with the factor? |
|---|---|
| Light promotion fades (`renderer_light_slots.rs`) | While a fade runs, by at most one tick's step (1/18). Equal once settled |
| Fluid-eye depth fog (`fluid_presentation/eye.rs`) | While its 0.25 s ramp runs, by less than one tick's step (1/15). Equal once settled |
| Light seats | Only when a pool overflows and the camera moves. The difference can then last 0.5 s or more |
| Fog hysteresis | No with a still camera. With a moving one, a volume the view has left goes up to one tick later |
| Skinned-pose cache, planar mirror choice | Yes, if an in-between frame writes them |
| Shadow depth caches, smooth-interrupt poses, SH compose | No |

So a pixel comparison across factors needs no tolerance once fades have settled, and has no honest pixel tolerance while one runs.

## Runner seams
- `observability/driver.rs` `run_headless_inner` hardcodes `select_slot: None`. The weapon stage it runs already lowers, raises and repoints (`sim/tick.rs`, `sim/weapon_stage.rs`).
- In play, `input/wieldable_selection.rs` ignores an empty slot and declares nothing for the active one. The sim field is zero-based; keys start at 1. The sim stage itself also ignores an empty slot and the weapon in hand.
- `AimCommand { origin, direction }` is a fixed world ray. `docs/agent-runs.md` tells the author to set the origin to the eye by hand, which is wrong as soon as the player moves. `camera_aim_at` derives yaw and pitch from `direction` alone.
- A command entry holds until the next one. `select_slot` is a press, as `fire`'s rising edge is, so it applies on its entry's tick only.
- Offscreen capture tonemaps into an `Rgba8UnormSrgb` target and reads back one blocking frame at a time.

## Aim: the surface and its rivals
```json
{ "aim": { "yaw_deg": 30.0, "pitch_deg": -5.0 } }
```
Chosen. The same words as a capture camera, so one pose reads the same in both places. Aim is where the player faces and shoots. Where the picture is taken from is `video.camera`, which needs no player. The owner needs both views: gameplay work is judged from the player's eye, and renderer work often from outside the player.

```json
{ "aim": { "origin": [1.0, 1.6, 4.0], "direction": [-0.5, -0.1, -0.86] } }
```
Today's form. Kept beside the new one, it lets a script shoot from a place the player is not. No play does that, and nothing found needs it.

```json
{ "aim": { "at": [12.0, 1.0, -8.0] } }
```
Aim at a world point, resolved from the eye. Useful for an agent that reads positions from a dump. It adds a rule for a moving player (once, or every tick), so it is left as a later addition; the chosen form does not block it.

## Video section: the surface and its rivals
- **One `capture.video` object (chosen).** One take per run. Its keys reuse the words of `frames`.
- **A list of videos.** Two cameras in one run would need two renderer histories. Two runs give the same result.
- **A camera path as keyed poses (chosen).** Short enough to write by hand, and in the same file as the commands it films. A camera-route file (`plans/done/camera-path-playback`) holds a pose per 1/60 s, made by a generator or a recorded flight; it can become a second source later without changing these keys.
- **`fps` instead of `slow`.** The prototype's form: one rate for the whole take. It cannot play the approach at speed and slow only the impact.
- **`video` as a sibling of `capture`.** It would repeat `residency`, `reflection_quality` and their rules.

## Encoder options
| Option | Why not |
|---|---|
| ffmpeg from the user (chosen by the owner, 2026-12-24) | — |
| Motion-JPEG AVI written by the engine | Several times larger; whether QuickTime opens it is unverified |
| ffmpeg shipped in the bundle | Adds redistribution duties |
| `openh264` built from source | C++ dependency. Cisco's patent cover applies to its own binary, not a source build |
| `rav1e` (AV1) | Slow; Apple hardware before M3 reportedly does not play it in QuickTime |
| Y4M or a PNG per frame | Hundreds of megabytes; no system player opens them as video |

The Claude API reads only the first frame of an animated GIF, and lists no video input. A contact sheet is what an agent can read.

## Commitments touched
- `plans/done/E20--frame-capture`: video was out of scope, and scripted runs were its named follow-up.
- `E20--scripted-run-capture`: capture tick N shows the state after N ticks. The dump never depends on what is captured. Continuous mode draws every tick at one resolution.
- `plans/done/camera-path-playback`: measures streaming and frame time in a window. It records camera poses, not pictures.
- `context/lib/entity_model.md` §5: sprite bodies present unblended.
- `context/lib/development_guide.md` §6.4: `capture` and `observability` add no dependencies.

## Pins
| Id | Scenario | Ordering | Expected |
|---|---|---|---|
| V1 | Settled residency, still camera, every light fade and fluid ramp finished; one span at factors 1, 4 and 7 | In-between frames draw before the tick's own. Each may touch the resample phase, the cached pose, the mirror choice and the shadow depth caches | Every tick frame is byte-identical at all three factors |
| V2 | An enemy past 40 m walks through a slow span; on tick N its stride phase skips the resample | An in-between frame draws first | Tick N shows the pose factor 1 shows on tick N, never an in-between pose |
| V3 | A teleporter moves and turns the player on tick N inside a slow span | The sim overwrites the previous pose with the new one, so a plain blend shows the new place at every fraction. The view's yaw comes from the aim plus the teleport's turn | Position and yaw both hold tick N−1's values until tick N's frame |
| V4 | A looping light animation starts on tick N; a finite one ends inside a tick | The bridge uploads tick N's state before the in-between frames draw, and the GPU evaluates it at the fractional time | Frames before N show tick N−1's light: the old value before a start, the running curve before an end |
| V5 | Viewmodel on in a slow span; the player runs and turns, then reloads | The weapon is placed from the eye the frame draws with, never from the tick's | No shake in the hand; the reload dip advances by quarter ticks |
| V6 | A promotable light first draws in view on the frame for tick `from` − 5, so `from` is its sixth frame; another well before it | Every tick from 0 draws one frame, recorded or not | A third and full on the first recorded frame. A build that skips to `from` shows both full, or both at 1/18 |
| V7 | No `from`, then `slow` from tick 0 at factor 4 | Tick 0 draws once, as the installed level. The first in-between frame lies between ticks 0 and 1 | `ticks` + 1 frames without `slow`. Movers move between ticks 0 and 1; clips hold still, because the animation clock reads 0 at both |
| V8 | Settled residency, a streamed level; the path runs from a room, through a wall, to outside the hull | Play's demand asks for nothing new from a solid or exterior cell; a settled view must load what it draws on every path | No visible miss on any frame. Crossing the wall may show both rooms at once, which is correct |
| V9 | Both outputs asked for; the encoder fails after the last frame, or the sheet write fails after the encoder succeeds | Both results are complete under temporary names before either takes its final name | Non-zero exit; both final names as they were before the run |
| V10 | `residency: "streamed"`, one runspec at factors 1 and 4 | In-between frames draw what is resident and ask for nothing | Equal step counts. No promise of equal bytes, because reads run in the background |
| V11 | A rocket hits on tick N inside a slow span | The sim removes it during tick N, so it has a tick N−1 pose and a contact point, and no tick N pose | It travels to the contact point over the in-between frames; the flash, sparks and light first draw on tick N's frame |
| V12 | A promotable light first reaches the view on tick N, inside a factor-4 span; one light, a free seat | The gate is tested on each drawn frame, and the frame that first passes adds only its own slice | 1/18 on tick N at factor 1 and 1/72 at factor 4; never more than 1/18 apart; equal and full after 0.3 s plus a tick |
| V14 | An enemy past 40 m changes state with no fade on tick N, whose stride phase skips the resample | A change of state forces a resample once, on the first frame that sees it. An in-between frame draws first | Tick N's frame shows the new clip, as at factor 1. An in-between frame that uses up the change leaves the old pose for up to three more ticks |
| V15 | An aim holds from tick 0; a teleporter turns the player on tick N; the next entry with an aim is at N+30 | The aim is handed to movement again on every tick after the teleport | The turned facing holds from tick N's frame until the aim at N+30 applies. A build that hands over the old aim shows the new facing for one frame |
| V16 | A command on tick c, inside a slow span | Tick c's step runs after the frame for tick c. In this table "on tick N" means the step that ends in the frame for tick N | The effect first shows whole on the frame for tick c+1. Frames between c and c+1 show movement and turning on the way, and nothing new |
| V17 | A script takes a fog volume from zero density to full on tick N | Both ticks' values are known when the in-between frames draw, so a blend starts the fog early | The fog draws on no frame before tick N's |
| V18 | A rocket reaches the end of its range on tick N inside a slow span, touching nothing | The sim removes it with no tick N pose and reports no contact | It flies the rest of its range over the in-between frames and is gone on tick N's frame |
