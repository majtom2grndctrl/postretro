# living-sky--performance

Brief · compact · reads: `context/lib/rendering_pipeline.md` §7.3b §10 §12 · `context/lib/resource_management.md` §4.9 · `context/lib/development_guide.md` §1.4 · `context/lib/testing_guide.md` §3 §Resource bounds · `context/plans/in-progress/living-sky-contract.md` §Conventions §Invariants · `context/plans/in-progress/living-sky/ip-check.md` · `research.md` · `ip-check.md` · read at a67e16b75

**Depends on:** `E25--seamless-seam` checkpoint 2 on `main` (owner, 2026-12-26). Its session reports it built, on a branch not yet pushed: `level-format` sizes a level's sky images from the Sky section (`SkyAtlases`) and prices them (`LoadTerm::SkyImages`). This brief adds textures to that price. Confirm both on `main` before building. The leaner sky shader (`research.md`), same picture, lands first, on its own.

## Problem

Owner-raised, from measurement: the sky costs too much where it fills the view. The rooftop's eleven layers take 4.5 ms at 1080p on the GTX 1660 Super, 3.2 ms with the leaner shader, and a brick wall 1.6. On the owner's Mac a lighter, nine-layer sky took 8.5 ms (`living-sky-contract.md` §Cost gate). The cause: every pixel works out up to four cells of every layer it passes, each from scratch, though a cell spans many pixels and is the same for all of them. The sky passes its cost gate, so this buys room, for heavier skies and for everything else on screen. When this is done each cell's shared work happens once a frame, a sky pixel mostly reads finished cells, and the picture is the same: still cells, patterns sliding smoothly beneath them, blackouts and strikes on the frame they happen.

## Decisions

Placement: engine mechanism, in the renderer. No change to script, the Sky section, the bake or the picture, so authors see nothing but the frame rate.

**What is stored**
- **A sky fills its cells once a frame, before its first draw, whenever the frame records that draw.** The main eye and the water mirror read the same cells: a cell depends on the frame's drift, clock and controls, never on who looks.
- **A horizon layer stores finished cells:** colour with light and glow in it, and how much it hides. Everything that shapes one is fixed to the image or its window.
- **A drifting overhead layer stores only what its image gives a cell:** slid paint, slope, glow and cover. Its light, helpers and `dither` stay per pixel, because they are fixed in the sky while its image repeats under them.
- **A layer whose authored speed is a constant 0, and overhead, stores nothing** and draws from its own image, as now. One whose speed a control can raise from 0 counts as drifting.
- **Every stored layer fills in full, every frame its sky draws** (owner). Redrawing only what changed, stepped drift for far clouds and staggered cells are rejected: together they could save part of a fill guessed at 0.2 ms, and they lean toward claims `ip-check.md` keeps clear of.
- **Horizon layers are built and timed first, on both machines.** If fill and sky pass together save under a quarter of the leaner shader's time in the cloud-bank view on either, the build stops for the owner. Overhead layers are stored only if that lowers the sum again, in the same view, on both; horizon layers alone are an acceptable end.
- **No stored picture of the far layers** (owner). `living-sky-contract.md` proposed one. It softens cells, saves little once cells are stored, and a live patent appears to read on it.

**Limits**
- **One limit caps the cells a level stores, all its skies together.** A layer that does not fit draws as it does today. An image may be 8192 texels a side and sixteen layers may share it, so without a cap a legal sky could ask for a gigabyte.
- **Which layers are stored follows from the Sky section alone.** The build prices a level's memory before any screen or graphics card is known, and a texture it does not count makes a seam's fit guard pass two levels that do not fit.
- **The stored and the live path show one picture,** held to one CPU reference, which does not change. Rounding too small to see is allowed; a solid cell still hides exactly everything and a clear one nothing, or skipping would show.

**Lifetime**
- **The textures live and die with the level's sky,** live preview's swap included, and are made with it, off the frame. A level that waits at a seam fills nothing.
- **A level with no sky costs what it does now, and so does a frame that records no sky draw.**

**Patent rules.** S1–S14 and S23 in `living-sky/ip-check.md` and S24–S31 in this folder's `ip-check.md` bind the build. Hand them to every builder in full.

**Non-goals.** A sky quality setting: the picture is one, and the render-resolution setting already scales the pass. Cells drawn at half size or spread over frames: crisp cells are the look. Filling only the columns in view (S24, S30). Sky light in bakes and baked reflections, which `living-sky`'s second stride owns; the water mirror is in scope.

## Acceptance

### Automated

**The same picture**
- [ ] Every sky frame the shader is tested on today matches the CPU reference with cells stored, and again with none stored: every texel rule, tilt, thinned ends, a ring's seam, a deck's repeat, below a horizon image's last row, cells smaller than a pixel, and drift along one axis and along both. Today's frames gain one they lack: a horizon layer with a `dither`, partly clear in its last row, its cells smaller than a pixel, seen from above that row to below it.
- [ ] The same frames drawn from stored cells and drawn live agree within the gap the reference check allows: at every pixel where horizon layers alone are drawn, and with no more pixels off than that check excuses where a deck is drawn too. The test checks that the first run stored its layers and the second stored none.
- [ ] A level whose layers fall on both sides of the limit matches the reference too.
- [ ] Skipping on equals skipping off, byte for byte, in the main view and the mirror, with cells stored.
- [ ] Moving a control changes the very next frame of a stored layer, as the reference has it: mid-blackout, mid-collapse, mid-strike.
- [ ] Two captures at one moment on the clock with the same controls are byte-identical, however many frames came before, where no control that drives a speed moved on the way and the clock never stepped back (P3).
- [ ] A layer previewed with its speed cut to 0 mid-drift matches the reference where it stopped (P6).

**When it runs**
- [ ] A frame with a sky in both the main view and the mirror fills once. One with a sky in the mirror alone still fills, and matches.
- [ ] With one sky in the main view and two in the mirror, each fills once and both views match the reference (P1).
- [ ] A frame that records no sky draw records no fill. With two skies and one drawn, only that one fills.
- [ ] With every stored cell spoiled between two frames alike in moment, controls and view, the second leaves the same bytes in every cell as the first, in view or not (P2).
- [ ] A level built and waiting records no fill until it is the one drawn (P5).
- [ ] A level with no sky makes no cell texture and no fill pipeline, and claims nothing.
- [ ] The first frame drawn after a level or a previewed sky is installed matches the reference.

**What it holds**
- [ ] The memory a sky's textures claim equals what the device is asked for and what the build prices, and the cells a level stores never pass the limit: for the rooftop, with every layer stored that the Decisions say is; for a sky at the limit, and one past it; for two skies that each fit and together do not; for sixteen layers sharing the largest legal image; and for a sky that loses a layer to a damaged image, which never holds more than the build priced and whose other layers still match the reference.
- [ ] After a previewed sky replaces another, only the new sky's cell textures are held; after the level unloads, none are (P4).
- [ ] The fill builds under DX12's FXC compiler, in the ignored test run by hand on Windows with its log showing it ran, and stays inside the smallest supported device's binding limits.
- [ ] The fill has its own GPU time, covering every fill of the frame whichever eye asked for it, and `tools/measure_sky.py` reports it, the sky pass and their sum.

### Manual

- [ ] Measure and report, before and after, fill and sky pass summed, on the GTX 1660 Super and the owner's Mac: the rooftop's cloud-bank view, the cost gate's view at rest and mid-collapse, and brick beside it, at 1080p; the bank view at the player's Half resolution setting and with a diagonal wind. A bank view that saves under a quarter of the leaner shader's time on either machine goes to the owner, as does any view past the ceiling set from the first timed run.
- [ ] Measure and report two views where the fill serves few pixels: a sliver of sky, and facing away from a sky whose cell is in view. A sum there more than 0.3 ms above the leaner shader's goes to the owner.
- [ ] The owner looks at the rooftop: drift at rest and in a storm, blackout, collapse, strike, the ends of the cloud banks, and the sky in the water.

## Path

- **First slice:** the rooftop's horizon layers stored and read back. It gives the figures nobody has: what a fill costs, and what it costs to read cells written that same frame. Time the leaner shader on the Mac first, for the baseline. Four plain reads leave the fill almost no room under the stop bar, so time the filtered read before stopping. Set the cost ceiling from the slice's run (`testing_guide.md` §Resource bounds).
- **Seams.** Fill where the sky is first drawn: `record_sky_sweep` for the main eye, `record_planar_reflection_pass` for the mirror. `SkyLevel::write_views` already packs every sky once a frame, and `SkyPipelines::build` shows how to make pipelines off the frame. `Painted` in `sky.wgsl` is what a deck stores.
- **Reading a cell.** One filtered read replaces up to four and measured cheaper, but needs a border of neighbours round each layer; the 8-texel blocks the images use have none, and an 8192-wide image leaves no room for one. Four plain reads need nothing. `research.md` times both.
- **Order inside the shader matters as much as reads.** Unused machinery on the path of a layer costs as much as using it (`research.md` §What the probes showed). Give stored layers a short path of their own.
- **Sharing the limit out:** smallest layer first stores the most layers. One function over the section, called by the build and the renderer and summed into `LoadTerm::SkyImages`, keeps price and allocation equal; the decoded skies will not do, since a damaged image drops layers at load.
- **Timing.** `TIMING_PAIR_COUNT` is pinned by a glossy-floor test. A pair holds one pass, so a second fill in a frame overwrites the first. The Mac's figures come from a Metal System Trace, so give the fill a label it can find.
- **Fixtures.** The sky frame fixture draws every range and holds one sky: the mirror-alone, no-draw and two-sky rows need a culled camera (`visible_span_frame_tests.rs`) and a second sky bucket. `measure_sky.py` has no bank, sliver or facing-away view, and `CaptureSky` cannot turn the wind.
- **Rival:** specialise the live shader by kind of layer and store nothing. It gains almost nothing past the leaner shader (`research.md`).
- **Whoever edits `sky.wgsl` second re-reads it:** `living-sky`'s second stride may be building.

## Open questions

- The limit's value: the largest where fill and read together beat drawing live on both machines at 960×540, and no less than the rooftop needs — **delegated**
- Render pass or compute, texture formats, one filtered read or four plain ones: by measurement on both machines — **delegated**
