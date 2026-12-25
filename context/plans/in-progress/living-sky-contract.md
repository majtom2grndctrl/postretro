# living-sky — design contract

Read this first, then your track's rows in `living-sky/index.md` ("the brief"). The brief owns behaviour, names, the wire format and acceptance. This file owns what the brief leaves open, who edits what, and each track's gate. Where the two disagree, stop and report.

## Goal
A brush face wearing a sky texture shows a living pixel sky: layers from script and PNGs, baked into the level, moved by controls every player sees. Both strides are built on branch `living-sky`. The first gets its own pull request; the second follows on top.

The look: games that looked pixelated in the 90s, with pixels that come alive in ways they could not then. Images are small on purpose. A texel is a visible thing.

## Decisions since the brief
| Decision | Consequence |
|---|---|
| Both strides are built here (owner). | Nothing in the first may be shaped so the second must undo it: a sky colour by direction has a CPU form from the start (Track 1). |
| Cost gate (owner): over 3 times a lit brick wall, work pauses. | Method under Cost gate. A track never picks the fallback itself. |
| Screen-space and planar reflections show the live sky (owner). | The sky writes every colour target forward writes, or a glossy floor reflects a hole. |
| Seam rows wait for `E25--seamless-seam` (owner). | The carry is built and tested here as one pure function. Nothing calls it at a swap. |
| An image is at most 8192 texels a side. | It is the GPU's guaranteed limit, not a target. A larger one drops its layer with a warning. Docs teach small images and do not lead with the limit. |
| Characters cast no sun shadow. | Directional lights never promote to the entity shadow pool. The docs say so. Not fixed here. |
| Example art is exported from `mockup.html` once; only PNGs are committed. | Done: `content/dev/textures/skies/`. The generator fills order maps by window. `tools/` ships in every SDK bundle, so a committed generator breaks rule S13. |
| Each sky has an anchor: the centre of the bounds of the faces that wear it, stored in its record. | Layers with a `distance`, overhead heights and overhead order maps are placed from it, not from the map origin. |
| Parallax stops at half a layer's `distance` from the anchor. An overhead sheet comes no nearer than half its distance from the anchor. | Without it a player walks through the skyline. The build warns when a sky's faces reach past that. |
| Overhead layers take a `tilt` (owner, 2026-12-25). | It was added after the brief's reviews, so no reviewer has read it. The sheet is still one flat plane hit analytically (S1). |
| New cyberpunk surface textures are part of this work (owner). | They dress the rooftop level's walls, roof and machinery. A generator in `tools/` writes them; the PNGs are committed. It makes level surfaces only: no sky image, no order map, and no facade with lit or unlit windows (S3, S13, S14). |

## Invariants
Hard constraints. Breaking one breaks the build or the design; turn each you touch into a test.

**Patent rules.** S1–S14 in `living-sky/ip-check.md` bind every track. Read them in full. Two are easy to break here:
- No hash, noise or random function in any sky shader or its CPU reference. `mockup.html` uses `h21` for cloud edges, dust and gradient dither; port none of it.
- No code groups texels into windows, floors or buildings, the skip map and tests' helpers included.

**Layering.** No upward crate edge; `layering_invariants_hold` enforces it. All wgpu stays in `crates/renderer`. No `unsafe`. A shipped engine evaluates no sky and decodes no PNG for one.

**No-sky levels.** A level with no sky bakes the same bytes, apart from the class table's version, and keeps every existing cache key. Sky facts enter a key only when the level has a sky face.

**Class.** Sky is class 3 and is not see-through: `is_see_through` answers false, so its brush stays in the tree. Every `!= Opaque` or see-through test that would catch it is an error.

**Clocks and time.** Ramps run on presentation script time. Drift and blinks run on the peer's own animation clock, so a scripted capture reproduces them. Drift is integrated on the CPU in `f64` and wrapped to the image before upload.

### Conventions
| Thing | Reading |
|---|---|
| Lengths, speeds, time | Metres, metres a second. `periodMs` milliseconds; `seconds` seconds. |
| Bearings (`wind`, `facing`) | Authored degrees, read as TrenchBroom's `angle`, on the wire too. One conversion to engine space, the one entity yaw uses. |
| `wind` | The direction clouds travel toward. |
| `moon.angles` | Parsed as `light_sun`'s: the direction the light travels. |
| Image rows | Row 0 is the top, in PNG, section and skip map. |
| Horizon layer | The bottom edge of the image sits on the horizon seen from the anchor's height. |
| Layer order | Index 0 is farthest, in script, section and shader. |
| Compositing | Farthest first: `c = c × (1 − a) + lit × a + glow`, where `a` is the colour image's alpha after `visible`. Glow adds whatever the alpha is, so stars and a streak show on clear sky. `_e` alpha is ignored. |
| Horizon projection | A cylinder round the anchor. Texels are square at the horizon: a row and a column span the same angle there. Columns run clockwise with bearing. |
| Overhead image | Laid out as a ground plan: its top points along bearing 0, or `facing` for an order map; its right is the right hand of someone facing that way. A layer's `texel` sets one image texel's size. |
| `tilt` | Degrees. With `h` the height, `F` the `facing` direction and `U` up: the sheet's normal is `n = F sin(tilt) + U cos(tilt)` and its distance from the anchor `D = h cos(tilt)`. A ray hits where `n · d > 0`, and draws only above the horizon. |
| On a tilted sheet | Metres are measured along the sheet from the point `h` above the anchor. Ground-plan directions, wind included, turn with the sheet about its level axis and keep their length. |
| Overhead normals | +X image right, +Y image down, +Z toward the ground, square to the sheet. Horizon normals: +Z toward the viewer. |
| An order map with no `span` | Covers one repeat of its layer's colour image, centred over the anchor. |
| Order values | 0 first, 254 last, 255 outside. A texel's place is `t = v / 254`. |
| `drivenBy` | With `p = 1 − control` and a fixed stretch `S = 1/12`: `cut` turns a texel off where `p > t·(1 − S)`. `stutter` and `fade` finish within `S` after that. All off at 0, all on at 1. |
| `streak` | Lit where the control lies strictly inside `t·(1 − width)` to `t·(1 − width) + width`. Nothing at 0 or 1. |
| Colours | Linear RGB in script and section. Colour and glow images are sRGB. Normals follow the world normal-map convention. |
| Counts and indices | 0-based. Absent image 65535, absent control 255. |

## Where code lives
- **`crates/sky`, new, over `level-format` alone.** Descriptors, the one validator, image checks, skip map and section assembly. Compiler and development engine both call it, so they cannot disagree. PNG decode sits behind a feature a release engine leaves off. It is its own crate because `level-format` and `foundation` have over ten dependents each.
- **`crates/level-format`:** the id 65 section and class 3. Bytes only.
- **`crates/render-cpu`:** texel rules as the shader's CPU reference, GPU packing, the control limiter beside `flash_clamp`.
- **`crates/renderer`:** the sweep, pipelines, upload and timing pair.
- **`crates/net`, `netcode`:** the envelope record. **`crates/postretro/src/sky/`:** control state, host apply, client intake, the carry.
- New modules are split at creation (`development_guide.md` §2). `main.rs`, `wire.rs` and `light_membership.rs` are already far too long: add a call or a `mod` line there, never a body.

## Draw
- Sky faces keep the depth pre-pass and draw in forward with depth `Equal`, as a sweep of their own.
- Forward has one, two or three colour targets. The sky has a pipeline for each: colour everywhere, D_static masked off, and the same colour in the highlight-free target.
- At most 16 sampled textures and 8 storage buffers for the stage, whatever a level holds. Sixteen layers with several images each cannot bind one texture apiece, so images share textures and are read by integer fetch.
- The sweep has its own GPU timing pair.

## Cost gate
On a test map, one view filled by a single face, at 1920×1080, on the GTX 1660 Super. Two bakes: the face wears brick, lightmapped, with normal and specular maps and no dynamic light, relief or gloss; then the face wears the full nine-layer rooftop sky. The view is pitched so overhead and horizon layers overlap most. Ratio: the sky pass over forward's brick pass, medians of at least 300 frames after a pilot run, skipping on. Measure at rest and mid-collapse.

- At or under 3 in both: continue.
- Over 3 in either: stop, and report the per-layer cost and the options.
- The Mac repeats it when the owner starts an agent there. The same gate holds. Later tracks do not wait for it.

## Tracks
Sequential, on this branch in this worktree, except Track 0, which compiles nothing and runs beside Track 1. Builds never overlap: the machine is disk-bound. Tracks leave their work uncommitted and list the files they changed; the orchestrator commits. No track stashes, resets or checks out. Files stay LF.

| # | Track | Owns | Brief rows | Model |
|---|---|---|---|---|
| 0 | Cyberpunk surface textures for the rooftop | `tools/` generator and its test, `content/dev/textures/cyberpunk/` | none; owner's eye | sonnet |
| 1 | Cost slice: nine hard-coded layers through the real sweep, layout and CPU reference | `render-cpu` sky, `renderer` sky | none closed; Cost gate | opus |
| 2 | Format, class 3, `crates/sky`, compiler faces and bake, loader | `level-format`, `sky`, `level-compiler` except ray tracing, `level-loader`, `physics` impacts | Faces and build, less script and preview rows | opus |
| 3 | Script surface: `postretro/sky` in both languages, name sugar, evaluator mode | `sdk`, `script-compiler`, `scripting-core`, `sim` typings | script rows of Faces and build; first row of Control | sonnet |
| 4 | Sun through sky faces, in every bake that traces it | `level-compiler` ray tracing and its callers | Sun | opus |
| 5 | Full drawing from the section: helpers, streak light, skip map, mirror | `render-cpu` sky, `renderer` sky, installs | Texels; the skipping rows | opus |
| 6 | Controls: host apply, wire, client, limiter, carry | `net`, `netcode`, `postretro/src/sky`, limiter | Control | opus |
| 7 | Live preview, rooftop content, docs | `postretro` preview, `content/dev`, `docs` | preview row; Manual, made ready | sonnet |
| 8 | Second stride: sky light in probes | `level-compiler` bounce | Second stride, rows 1, 3–5 | opus |
| 9 | Second stride: reflections by direction | `level-compiler` capture, `renderer` probe read | Second stride, rows 2, 3 | opus |

Review runs once before each pull request. Track 9 starts only when its patent screen is recorded in `ip-check.md`.

## Gate for every track
Set `CARGO_INCREMENTAL=0`; build in this worktree's own `target/`.

| Command | Expected |
|---|---|
| `cargo test -p <crate> <filter>`, narrowed to one target, for each crate touched | `ok`, and a count above 0 |
| `cargo test -p xtask layering_invariants_hold` | 1 passed |
| `cargo run -p xtask -- crate-graph --check` | exit 0 |
| `cargo clippy -p <crate> --all-targets -- -D warnings` | exit 0 |
| `rg -n "h21\|hash\|noise\|random" <sky shader and reference files>` | no match |

Each brief row a track owns has a test that fails without the work, named in its report. A row it cannot close is reported open, with the reason.

## Open
- Where an overhead order map with a `facing` sits: the owner decides before Track 5. Track 1 centres it overhead and turns it, as `opening.png` is painted.
- How moon and city glow light a layer: Track 1 settles it against the mockup and writes it into Conventions.
- Skip-map tile size: 8 is assumed; Track 5's on/off measurement settles it.
- Whether sky faces drop their lightmap chart: Track 2 decides, by which is smaller and safer.
- The horizon fade and a streak's reach: tuned in Track 7 against the manual rows.
- `E25--seamless-seam` checkpoint 2 is being built elsewhere and edits the section registry, `pack.rs` and the loader. Merge `main` before Tracks 2, 5 and 8.
