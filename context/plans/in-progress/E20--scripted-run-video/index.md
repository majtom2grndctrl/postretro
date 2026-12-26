# E20--scripted-run-video

Brief · resumable · Epic 20 · reads: `context/lib/rendering_pipeline.md` §7.8 · `context/lib/development_guide.md` §Build and run, §6.4 · `context/lib/entity_model.md` §5 · `context/lib/testing_guide.md` §Resource bounds, §GPU tests · `docs/agent-runs.md` · research: `research.md` · read at ecd5d37ad

**Sequence:** builds after `E20--scripted-run-capture` lands. Its Decisions on continuous mode, residency, settings, the flash limiter and the sim's stages are contracts here.

## Problem
The owner asked for video of scripted runs, to test a new rendering capability or a scripted event in motion. Scripted-run capture writes stills at chosen ticks. A still cannot show flicker, popping, a trail, or an effect that moves wrongly. Agents already improvise video and slow motion to get past that. A runspec cannot switch weapons, and its shots leave a fixed point in the world, not the moving player. When this is done, a runspec records a span of its run to an MP4, plays chosen ticks in slow motion, and writes a labelled contact sheet an agent can read. The camera sits at the player's eye, stands still, or flies free of the player. The script can pick a weapon and aim it. Scripted events that need a trigger, a `wait` or a script command stay out of reach until the play-stages brief (roadmap, Epic 20).

## Decisions
- **Video is a key of the capture section, not a second system.** One runspec, the `--headless` entry, the `capture` feature and the shared presentation step serve stills and video, with no second copy of the collectors. The sim runs the stages a capture run runs.
- **A video run is a continuous run seen through the video's camera.** The renderer draws every tick of the run from that view, so fades and history build up as in play. The camera is the player's held view, a fixed pose, or a path of poses keyed by tick. A fixed or flying camera needs no local pawn, and no gravity or collision holds it. That narrows scripted-run capture's rule, which refuses every continuous run with no pawn.
- **A camera path is straight between its poses.** Position, angles and field of view change evenly from one key to the next, turns taking the short way. Before the first key and after the last, the camera holds still. The camera moves on every frame of a slow span. It only looks: the player, the sim and the dump never read it.
- **`video` and `frames` do not share a run.** A second run with `frames` reproduces the same ticks, so mixing two views in one renderer history earns nothing.
- **Time is tick time.** A frame's place in the video follows from its tick, never from how long it took to draw. The file plays at 60 frames per second, so a tick outside a slow span is one frame.
- **Slow motion is a whole number of frames per tick, over a span of ticks** (owner). A run may have several spans. Frame `i` of `k` between ticks N−1 and N shows the moment `i/k` of the way; the last shows tick N itself.
- **A slow take is the same take.** State steps once per tick at any speed. The frames between ticks write nothing that the sim, the dump or a later tick's presentation reads. The event is the same down to each spark (`research.md` §Ways to slow down). The renderer's own fades follow time through a slow span, so a shadow caught mid-fade may stand up to one tick's step from its normal-speed weight. When more lights want shadows than the pool holds and the camera moves, a different light may win a shadow for half a second or more.
- **Slow motion shows the simulated motion, not a faster display** (owner). Everything that moves takes its place between its two tick poses, sprite projectiles with their light and ghost included. Play above 60 Hz holds a sprite body at its tick pose by design (`entity_model.md` §5). A rocket that hits on tick N flies on to its contact point. A model whose animation play slows with distance keeps that slower animation.
- **Cuts stay cuts.** A teleport, a respawn or a hard animation switch is never smeared between ticks. What appears on tick N first draws on tick N's frame.
- **MP4 through the user's own ffmpeg.** H.264, in the colours a still shows. The engine links no encoder and the bundle ships none: that avoids a C++ dependency, a patent question and redistribution duties. A launch flag names the program; without it the engine looks on `PATH`. A runspec cannot name it, so a shared runspec never chooses a program to run.
- **The contact sheet needs no ffmpeg.** Agents read images, not video, so the sheet is the agent's view of a take and must not depend on an installed program. Its tiles are evenly spaced over the video's frames, first and last included, so a slow span gets more tiles. Tiles are 320 pixels wide. Each is labelled with its tick outside the picture.
- **Failures are loud and early.** A video that needs ffmpeg and cannot use it fails before the map loads. An encoder that dies mid-run ends the run non-zero. A failed run leaves no new file at an output's name.
- **Determinism: the frames and the sheet, not the MP4.** On one adapter, in settled residency, two runs give the encoder the same bytes and write the same sheet. ffmpeg's output varies with its version.
- **Commands gain a weapon slot, and aim comes from the player's eye.** `select_slot` switches to a slot's weapon on its own tick, even where a mod's number key only moves the selection. Aim becomes a yaw and a pitch from the eye, and each weapon launches along it as in play, from its muzzle if it has one. The old fixed-origin aim is replaced, not kept beside it (owner). Until an entry aims, the player keeps the facing they spawned with. A teleporter's turn lasts, in view and in shots, until the next entry that aims; that aim is absolute again. Both apply to every headless run, so the dump of a run that never aims may change.
- **Gating: the `capture` feature, no new dependency.** SDK bundles carry it; player builds do not (`development_guide.md` §6.4).
- **Not this brief:**
  - HUD, screen effects, view feel and sound: the player-view brief (roadmap, Epic 20).
  - `use`, drop and alt fire: the play-stages brief (roadmap, Epic 20). `use` needs the trigger stage; no take here needs the others.
  - Cinematic clips, whose look may differ from play's: their own roadmap item.
  - Changing how play draws sprite projectiles above 60 Hz: windowed play keeps its look.
  - A camera that follows an entity, camera-route files as a path (they can become a second source later without changing these keys), recording a windowed session, a live-socket verb, co-op.

### Scripting surface
The runspec a modder or an agent writes:

```json
{
  "map": "content/base/maps/arena.prl",
  "ticks": 240,
  "commands": [
    { "tick": 0, "select_slot": 5, "aim": { "yaw_deg": 30.0, "pitch_deg": -5.0 } },
    { "tick": 90, "fire": true },
    { "tick": 96 }
  ],
  "capture": {
    "video": {
      "output": "captures/rocket.mp4",
      "sheet": "captures/rocket.png",
      "resolution": [1280, 720],
      "from": 60,
      "to": 200,
      "slow": [{ "from": 88, "to": 120, "factor": 4 }],
      "viewmodel": true
    }
  }
}
```

A camera that flies free of the player replaces `viewmodel` with a path:

```json
"camera": [
  { "tick": 60, "position": [4.0, 9.0, 2.0], "yaw_deg": 170.0, "pitch_deg": -35.0 },
  { "tick": 140, "position": [-6.0, 3.0, -10.0], "yaw_deg": -160.0, "pitch_deg": -5.0 }
]
```

```bash
bin/postretro run --headless runs/rocket.json --ffmpeg /opt/local/bin/ffmpeg
```

## Boundary inventory
Runspec JSON, `snake_case`. No JS, Luau or FGD face.

| Key | Values | Default |
|---|---|---|
| `capture.video` | object; fails parsing beside `capture.frames` or `mode: "isolated"`, named | absent |
| `capture.frames` | as scripted-run capture | required unless `video` is present |
| `capture.mode` | as scripted-run capture; `"continuous"` when `video` is present and `mode` is not | — |
| `capture.residency`, `capture.reflection_quality` | as scripted-run capture | — |
| `video.output` | `.mp4` path | absent; `output`, `sheet` or both |
| `video.sheet` | `.png` path | absent |
| `video.sheet_tiles` | integer, 2–256 | 24 |
| `video.resolution` | `[width, height]`, static capture's limits; both even with `output` | required |
| `video.from`, `video.to` | ticks, `0 ≤ from < to ≤ ticks` | 0, `ticks` |
| `video.slow[]` | `{ from, to, factor }`: each tick after `from`, through `to`, takes `factor` frames; in order, no overlap, inside the recorded span | none |
| `slow[].factor` | integer, 2–60 | required |
| `video.camera` | static capture's pose fields; or a list of them, each with a `tick`, in tick order, at least two, none past `ticks` | the player's held view |
| `video.viewmodel` | bool; `true` beside `camera` fails parsing | `false` |
| `commands[].select_slot` | integer, 1–10, the number key's slot | absent |
| `commands[].aim` | `{ yaw_deg, pitch_deg }`, static capture's units, signs and limits | the last aim, plus any teleporter's turn since; before the first, the spawn facing, level |
| `--ffmpeg <path>` | engine launch flag | `ffmpeg` on `PATH` |

## Acceptance
Rows that read the frames sent to the encoder pass a stand-in program through `--ffmpeg` that saves what it receives.

### Automated
**The take**
- [ ] A run over ticks 60 to 200 with no slow span sends 141 frames: tick 60's first, tick 200's last. With `factor: 4` on ticks 88 to 120 it sends 96 more. With neither `from` nor `to`, a run of 60 ticks sends 61, the first equal to a tick-0 still. A slow span that starts at the recorded span's first tick adds no frame before that tick's own (pin V7).
- [ ] At factor 1, the frame for tick N has the bytes of a scripted-run capture still at tick N, in continuous mode, from the player's pose, at the same resolution and viewmodel setting.
- [ ] Two runs in fresh processes on one adapter send identical frames and write identical sheets, slow span included.
- [ ] One runspec writes the same dump bytes with no slow span, at factor 4 and at factor 7, and the dump of a stills run of it.
- [ ] Slowing the drawing of every frame changes neither the frames sent nor their number.
- [ ] A camera path keyed at ticks 60 and 120 draws tick 90 from half way in position, both angles and field of view, turning the short way across ±180°. It holds the first pose before tick 60 and the last after 120. In a slow span it moves on every frame.
- [ ] A path through a wall and high above the floor plays to its end, and the dump equals that of the same run with the player's view. On a level that streams, with settled residency, no frame of it, in the wall or outside the hull, draws a cell whose lightmap block or SH cluster is missing (pin V8).
- [ ] A fixed-camera video of a level with no local pawn succeeds; a player's-eye video of it fails, naming the video.
- [ ] A light promoted at least 0.3 s before `from` draws at full weight on the first recorded frame, and one whose sixth frame in view is the first recorded frame draws at a third: ticks before the span are drawn (pin V6).

**Between ticks, at factor 4**
- [ ] With the camera still, and no light fade or fluid ramp running, the frame for every tick of a slow span has the same bytes at factor 1, 4 and 7. The view holds a moving mover, a burst, an animated fog volume, a glowing volume, a light with an animated radius, two reflecting planes at `very_high`, and two enemies beyond the far resample distance: one walks, and one changes animation state with no fade on a tick its stride skips (pins V1, V2, V14). Both use a rig whose animation play does slow with distance: no hit zones, no body or leg masks, nothing held in a hand. The test fails if play would update that rig on every tick.
- [ ] A sprite rocket in level flight, seen side on, advances by equal steps over the four frames of a tick. Its light and its ghost sit at the drawn body in each.
- [ ] A rocket that hits a wall on tick N keeps moving toward its contact point on each frame before tick N's, its light and ghost with it. Its explosion first draws on tick N's frame (pin V11). One that runs out of range on tick N also keeps moving until then (pin V18).
- [ ] When a light starts to fade in during a slow span, its weight on each tick frame is within one tick's step of its factor-1 weight. It is full no more than one tick later (pin V12).
- [ ] A mover, an enemy walking within 20 m, a particle and the player's eye each take a pose between their two tick poses, in order. Eye height does too while the player crouches, and the view does while an aim turns it, the short way across ±180°.
- [ ] A light's animated radius, a fog volume's density and an emissive volume's glow change on every frame of the tick, and never leave the range of their two tick values. The fixture's curves only rise across the tick.
- [ ] A light animation a script starts on tick N shows on no frame before tick N's. One that ends between ticks N−1 and N still changes on the frames before its end. A fog volume that a script switches on at tick N does not show early either (pins V4, V17).
- [ ] With the viewmodel on, the weapon keeps its place on screen on every frame while the player runs and an aim turns the view. While it reloads, its dip moves on each of the four frames (pin V5).
- [ ] A burst's particles have the same positions on tick frames at factor 1 and at factor 4. None draws before the tick that spawns it, and one that dies on tick N still draws between N−1 and N.
- [ ] An enemy that changes animation state on tick N with no fade shows only its old clip before tick N's frame. One that a script removes on tick N still draws until then.
- [ ] The frames before a teleport's tick all show the player's view at the old place, still facing the old way. The tick's own frame is the first at the new place, facing the new way (pin V3).
- [ ] Windowed play above 60 Hz still draws a sprite projectile at its tick pose.
- [ ] With streamed residency, a slow take runs to the end, and streaming takes one step per tick at any factor (pin V10).

**Outputs**
- [ ] With a real ffmpeg, the file holds one H.264 stream at 60 frames per second, with the frame count sent. A decoded frame of a flat-coloured view matches the sheet's colour within 3 of 255 per channel.
- [ ] A sheet-only run succeeds with no ffmpeg on the machine. Its first and last tiles are the first and last frames, and every label names its tile's tick, with the fraction for a frame between ticks. On a 141-frame video, 24 tiles stand 6 or 7 frames apart; on 237 frames, 10 or 11. A video shorter than `sheet_tiles` frames writes one tile per frame. Every tile's picture is 320 pixels wide at any resolution, narrower videos included, and holds the whole frame: no label covers any of it.
- [ ] With `output` set, a missing ffmpeg, a path that is not a program and an ffmpeg with no H.264 encoder each fail before the map loads, naming the program tried and `--ffmpeg`.
- [ ] An `output` or `sheet` that names the map or the runspec, repeats the other under a different spelling, or sits in a folder that does not exist fails before tick 0, naming the path.
- [ ] An encoder that fails mid-run, or after it has taken the last frame, ends the run non-zero with its error text. Neither output name holds a new file, and a file already there keeps its bytes. The same holds when the sheet cannot be written after the encoder has succeeded (pin V9).
- [ ] An encoder that stops reading stops the run's drawing after a fixed number of queued frames; memory does not grow with the length of the video.
- [ ] Each rule in the Boundary inventory fails parsing by field name when broken. So do a slow span outside the recorded span, two that overlap, a repeated output path, and the retired `aim.origin` and `aim.direction`. A capture section with neither `frames` nor `video` fails too. Two spans that meet at one tick parse.

**Commands**
- [ ] `select_slot: 5` puts the fifth slot's weapon in hand after the lower and raise play takes. An empty slot, and the slot already in hand, change nothing. An entry held for many ticks selects once: if its slot is empty on its tick and a pickup fills it later, the weapon in hand stays. In a mod whose number key only moves the selection, it still switches.
- [ ] In a batch run with no adapter, a hitscan shot fired while the player runs starts at the player's eye on that tick, along the aim. A rocket with a muzzle offset leaves the muzzle and meets the aim, as in play.
- [ ] A run that never aims keeps the player's spawn facing from tick 0 to its end, unless a teleporter turns them. After a teleport the player keeps the turned facing, in view and in shots, until an entry sets a new aim (pin V15). The dump's player facing agrees with it. A first aim at tick 30 turns the player in that tick's step, so the frame for tick 31 is the first to show it whole.
- [ ] A command on tick c first shows on the frame for tick c+1, as in a still. With an aim and a shot at tick 90, the frame for tick 90 shows neither, and the frame for tick 91 shows both. In a slow span the turn is spread over the frames between them (pin V16).

**Shipping**
- [ ] The Scripting surface runspec, pointed at a fixture map, runs as written, with the player's view and with the camera path.
- [ ] From a bundle copied outside the repository, the command `docs/agent-runs.md` gives writes the sheet with no ffmpeg installed, and the MP4 with one.
- [ ] A build without `capture` rejects the runspec as scripted-run capture does.

### Manual
- [ ] Owner watches a rocket take at normal speed and at 4×, on macOS and Windows, in each system's own player. Motion is smooth, colours match play, and nothing in the slow span jumps once per tick. A second take flies the camera past the action.
- [ ] An agent given only the contact sheet of a take it did not script says when the rocket launches, hits and fades, each within one tile.
- [ ] Measure and report, on both machines: wall time, file size and peak memory for a 10 s 1280×720 take with settled residency, and what share of the time readback and encoding take.

## Path
- **Build in two strides.** Normal speed first: camera, frames, ffmpeg, sheet, commands. It needs no blending and is useful alone. Slow motion second.
- **First slice:** a rocket take at factor 1, on a fixture map, through ffmpeg. The riskiest assumption is in the second stride: that the shared step can draw between ticks and leave no trace. Open that stride with a prototype on particles and one animated fog volume.
- **Seams:** scripted-run capture's continuous tick loop and its shared presentation step; `Renderer::capture_frame_indirect`, whose tonemap already gives stills their colours; `capture/publish.rs` for output checks; `cli_flags.rs` for the flag. `postretro run` passes engine flags through.
- **Between ticks, two candidates.** *Blend:* the step keeps what tick N−1 and tick N presented and draws a mix. *Scratch copy:* copy tick N−1's presentation state, advance the copy by the fraction, draw it, drop it. The copy keeps one code path but needs state that is not copyable today. The prototype picks one; the Decisions hold for both. Item by item: `research.md` §What draws between ticks. It belongs in the shared presentation step; windowed play does not use it. Draw a tick's in-between frames before its own, so renderer time never runs backwards.
- **Rivals not taken:** step presentation `k` times a tick, which is far less code but a different take; repeat each tick's frame `k` times, which changes nothing but shows a 4× span at 15 steps a second.
- **Rocket impacts:** the sim despawns the rocket with no pose for tick N. The impact report carries the contact point. One that runs out of range reports none, but its last flight line is known.
- **ffmpeg:** probe the program for `libx264` before the map loads. Tag the stream BT.709, limited range, and convert explicitly; untagged RGB input is the usual cause of shifted colours. Write to a temporary name beside the output and rename at the end.
- **Commands:** `driver.rs` hardcodes `select_slot: None`. Its post-movement closure already receives the registry, so the eye comes from `pawn_eye_position` there. `camera_aim_at` rebuilds the yaw from the commands on every tick and knows no teleporter's turn; play adds it through `apply_local_camera_turn`. Every runspec in tests, docs and scripted-run capture's fixtures moves to the new aim.
- **Labels:** a small built-in digit bitmap is enough; no text crate reaches this code.
- **Prototype:** `tools/video-capture-prototype` on branch `video-capture-prototype` is input only. Delete the branch at landing, with the owner's word.
- **Docs at landing:** `docs/agent-runs.md` gains the video keys, the new commands, how to install ffmpeg, and that a slow span does not show the step play gives sprite projectiles above 60 Hz. It also tells the author to start a camera path inside a room when reflections matter: a camera that has never stood in one loads no reflection probe. `rendering_pipeline.md` §7.8, `entity_model.md` §5 and `development_guide.md` §Build and run drop their "not yet built" marks for this work.

## Open questions
- Blend or scratch copy between ticks — **delegated**, after the prototype
- How many frames may queue for the encoder, and whether readback is pipelined — **delegated**
- Sheet columns, label height, and which side of the picture the label sits on — **delegated**
