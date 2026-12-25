# ui-text-shadow — plan of record

mode: resumable
status: approved
read at: fd4372c7

Branch: `claude/kind-curie-ts7nei`. The UI, scripting, SDK, core and docs sources the brief cites are unchanged since 7ff16f83. Every Decision premise holds.

## Corrections
- One mask with two channels at one resolution → a wide blur must drop resolution to hold the sample cap, and a 1 px outline cannot survive that. Planning around it: both channels stay in one tile, each at its own resolution.
- Letters rasterized on one frame need separate scratch regions, because uploads land before any pass → one upload buffer holds every new letter, and the encoder copies it to a small scratch page by page, between passes. Order is explicit, so scratch stays small with no per-frame limit.
- A full atlas clears and rebuilds its live masks → it frees masks no live text uses first, and repacks only when that is not enough and the live set fits. Live masks then rarely move. O1, O2 and O9 hold as written.
- "GPU timing added" → `FrameTiming` averages 120 readbacks, so it cannot isolate a first frame. The checkpoint runs in an ignored test with its own timestamps. It falls back to submit-and-wait time, an upper bound, where the adapter has no timestamps (`sh_eviction_clear_cost` is the precedent). The engine also gains `ui` and `ui_shadow_masks` timing pairs.
- `fontWeight` is the precedent for "warns once per tree build" → `resolve_font_weight` warns once per widget. The shadow resolver dedupes by token name within a build.
- The fade row's "darkness" → the shadow's alpha in the UI layer, which is linear and is what the layer stores. The brief does not name a measure. This is a clarification; the bounds stand.
- "The largest dev title size" → 32 logical px today, so 96 device px at 4K.
- `ui.md` §5 as promoted broke `ui_md_states_the_change_gated_text_contract` → reworded so §2 alone carries the "not yet built" status. Fixed in this commit, and still broken on `main` until it lands there.
- `research.md` rejects a worker thread because its shadows arrive late → they do not when the frame draws whatever the worker has not finished. Mask letters now rasterize on a worker during glyphon's prepare, and same-frame arrival holds. The owner leaned to a worker after the Windows run; no Decision changes.
- The checkpoint's "1 ms of CPU" → frame-thread time, the time a frame can lose. The checkpoint prints the worker's time beside it.

- The brief does not say what an unknown shadow field does → refused everywhere, as serde does for `border`. A misspelt field then fails where an agent can see it.
- A theme object with no `color` is a group, so a shadow that forgot its color is refused by its first field's name. A widget literal says `color` is required.

- "Warns once per tree build" for a presentation template → each live instance builds its own tree, so a bad token warns once per spawn, as an unknown color there already does.

- "Fits" → what the atlas's packer can place, trying tallest first, then widest first. Very near full, another order may place a set this one refuses; that set then counts as a shortage (37 of 6,000 random steps on a tiny test atlas).
- "One warning is logged" → one per shortage. A shortage that returns within 120 encodes is the same one.

- "8-bit channels" hold blur coverage directly → `strength` can multiply faint coverage by 4, which shows 8-bit steps as bands. The blur channel stores the square root of coverage, and the draw shader squares four texels before filtering them. Mask size and sample cap are unchanged.

## Delegated answers
- Atlas size — 2048², two 8-bit channels (8 MiB), or the device's texture limit if smaller. The default shadow on a 4K HUD letter takes about 48×53 texels, which leaves room for over 1,000 letters.
- Mask resolution — halve the blur channel until its sigma is at most 4 texels, and the outline channel until its reach is at most 16 texels. That caps samples at 64 per texel per pass, at any size. Outlines up to 16 device px stay at full resolution. Task 5 checks it by eye against full resolution.

## Design
- **Modules**, all in `crates/renderer/src/render/ui/text_shadow/`: `mask_plan.rs` (tile size, resolution, samples; CPU only), `atlas.rs` (keys, packing, eviction; CPU only), `build.rs` (raster, copies, passes), `draw.rs` (instances, pipeline), `mod.rs` (the per-encode sequence). `text.rs` calls in at two points: after prepare, and before each span draws.
- **Seam**: `UiText` gains an optional shadow in device px and linear color. `UiText::new` keeps its arguments and sets none, so the existing gate tests stay unchanged. `resolve_text_shadow` in `crates/ui` is the one place that decides which text gets which shadow. Task 1 returns the engine constant there; task 3 resolves the real rule.
- **Mask key**: the letter's `CacheKey` with zeroed subpixel bins, font generation, blur in device px, and outline reach in whole device px.
- **Mask letters on a worker**: glyphon rasterizes a new letter inside its prepare and exposes neither the image nor its atlas, so a mask needs its own raster. `TextShadows` owns one named thread with its own `FontSystem`, built from a clone of the font database and resent when the font generation moves. Changed spans shape first, their unknown letters go to the worker, then glyphon prepares. One function turns a mask key into an averaged coverage tile on either thread. Afterwards the frame thread draws every letter the worker has not finished, and never waits. Atlas insertion, packing and all wgpu calls stay on the frame thread in painter order, so placement does not depend on the worker. Small batches, one-core machines and a dead worker draw inline.
- **Placement**: positions come from the same shaped glyphs glyphon reads, through the same `physical` call, with the quarter-pixel snap kept as the quad's offset.
- **Overflow**: a letter that does not fit is marked denied, by key. Denied letters retry only when the whole live set fits a trial packing on the CPU. The trial runs only when the live set changes.
- **Fade**: shadow opacity is the text's opacity cubed. Halfway through a fade, the engine's default shadow darkens a white letter by about 6% of linear light, against 22% at the text's own opacity. The largest of sixteen steps removes about 18%.
- **Drawing**: one quad per letter samples both channels, in the same blend state as UI quads. A span whose letters failed to prepare skips its shadows too.

## AC-to-proof

Rows are numbered in the brief's order. GPU rows run here on a software Vulkan adapter (`mesa-vulkan-drivers`) with `POSTRETRO_REQUIRE_GPU=1`.

| AC | Row | Proof | Status | Result |
|---|---|---|---|---|
| 1 | Example in both runtimes | fixture mod in TS and Luau, run as the font-weight fixture is | achievable as stated | pass: `text_shadow_fixture_gives_the_same_theme_and_descriptors_in_both_runtimes` |
| 2 | Neither name used | serialized theme and trees equal goldens taken before the change | achievable as stated | pass: `a_theme_and_widgets_without_text_shadows_keep_their_old_data` |
| 3 | Refusals and limits | SDK tests in both runtimes, boundary values and NaN | achievable as stated | pass: `sdk_refuses_every_bad_shadow_literal_naming_the_field`, `sdk_theme_refuses_names_that_would_hide_a_shadow`, `sdk_widgets_refuse_what_is_neither_a_shadow_token_nor_a_shadow_nor_none` |
| 4 | Bad raw data | drain tests in both runtimes, serde tests for JSON trees | achievable as stated | pass: `a_bad_raw_theme_shadow_is_skipped_alone_and_named`, `a_bad_raw_widget_shadow_rejects_its_tree_and_template_naming_the_field` |
| 5 | Where the default draws | `crates/ui` build tests over `UiText`, one per case | achievable as stated | pass: `bare_text_and_labels_take_the_theme_default`, `a_fill_reaches_text_at_any_depth_through_every_container`, `a_fill_with_zero_alpha_leaves_text_bare`, `a_border_with_no_fill_leaves_text_bare`, `a_tree_background_image_leaves_text_bare` |
| 6 | `"none"`, token, literal, unknown | build tests, glyph resolution tests, log capture | achievable as stated | pass: `none_removes_the_shadow_from_bare_text_and_labels`, `a_token_draws_its_shadow_bare_or_on_a_fill`, `an_unknown_token_draws_the_default_and_warns_once_per_build`, `a_glyph_drawing_art_ignores_its_text_shadow` |
| 7 | Layout identical | layout comparison with and without | achievable as stated | pass: `shadows_leave_layout_and_focus_data_alone` |
| 8 | Scale at two sizes | collect tests for a tree and a presentation template | achievable as stated | pass: `shadow_lengths_double_with_the_device_scale` |
| 9 | White on white | pixel test | achievable as stated | pass: `white_bare_text_on_white_shows_only_with_a_shadow` |
| 10 | Stacked rows, covering panel | pixel test | achievable as stated | pass: `stacked_rows_keep_the_upper_rows_letter_color`, `a_panel_painted_over_text_covers_its_shadow` |
| 11 | Offset, scroll clip | pixel test | achievable as stated | pass: `offset_moves_the_blur_and_leaves_the_outline`, `a_scroll_viewport_cuts_a_shadow_at_its_edge` |
| 12 | Halfway fade | pixel test with a control at the text's own opacity, which must fail | achievable as stated | pass: `a_fading_letter_keeps_its_color_over_its_shadow` |
| 13 | Sixteen fade steps | pixel test on layer alpha | achievable, clarified above | pass: `a_fade_lightens_its_shadow_at_every_step` |
| 14 | 1 px outline at blur 4 and 32 | pixel test | achievable as stated | pass: `a_thin_outline_keeps_its_width_and_darkness_under_any_blur` |
| 15 | Failed prepare | pixel test on the pinned-atlas rig | achievable as stated | pass: `a_span_whose_letters_fail_to_prepare_draws_no_shadow`, `a_failed_span_that_fits_again_returns_with_its_shadow` |
| 16 | First frame has its shadow | pixels against a fresh pass: boot, font reload, theme reload, resize | achievable as stated | pass: `new_text_matches_a_fresh_pass_on_its_first_frame`, `letters_after_a_font_reload_cast_the_new_face`, `a_restyle_and_a_resize_draw_whole_shadows_on_their_first_frame` |
| 17 | What builds a mask | mask counter per change | achievable as stated | pass: `a_change_builds_only_the_masks_it_needs`, `known_digits_build_no_mask_across_a_letter_atlas_reclaim`, `changing_how_a_shadow_draws_builds_no_mask` |
| 18 | Outline 1 beside 8 | mask counter, tile sizes, pixels, both orders | achievable as stated | pass: `outlines_of_two_widths_share_a_letter_and_settle_in_any_order` |
| 19 | Drift | counter and pixels at sixteenth-pixel steps, both axes | achievable as stated | pass: `drifting_text_builds_no_mask_and_keeps_its_shadow`, `a_thin_outline_stays_even_as_its_text_drifts` |
| 20 | Settled | mask, upload and span counters all zero | achievable as stated | pass: `a_settled_frame_builds_uploads_and_prepares_nothing` |
| 21 | Long passage, shared glyph | mask counter | achievable as stated | pass: `a_long_passage_builds_one_mask_per_distinct_letter`, `a_glyph_two_texts_share_builds_one_mask` |
| 22 | Menu returns | pixels against a fresh pass, mask counter | achievable as stated | pass: `a_menu_that_returns_rebuilds_only_what_it_lost` |
| 23 | Empty and zero cases | pixels, with device validation errors failing the test | achievable as stated | pass: `text_with_no_ink_builds_no_mask`, `styles_and_letters_with_parts_missing_leave_their_neighbors_alone` |
| 24 | Cycling masks | pixels against a fresh pass on every frame, atlas size held | achievable as stated | pass: `text_cycling_past_the_atlas_matches_a_fresh_pass_on_every_frame` |
| 25 | Live set over the atlas | pixels, counters, one warning, on a small device limit | achievable as stated | pass: `a_shortage_draws_every_letter_as_it_draws_with_no_shadow`, `a_shortage_holds_still_and_ends_on_the_frame_the_text_fits`, `text_that_hovers_at_the_limit_warns_once_until_it_has_long_fit` |
| 26 | Small texture limit | pinned-atlas rig; existing gate tests with no test body changed (`encode` gained an argument) | achievable as stated | pass: `atlas_size_takes_a_smaller_device_limit`; every existing gate test body unchanged |
| 27 | Sample cap | CPU sweep over every size; shader loop bounds read from the same constant | achievable as stated | pass: `samples_per_texel_stay_under_the_cap_for_every_allowed_style`, `the_mask_shaders_loops_stop_at_the_sample_caps_radii` |
| 28 | Every limit at once | pixel test at 96 px letters, 4K scale | achievable as stated | pass: `a_shadow_at_every_limit_draws_or_falls_back` |
| 29 | Memory ledger | ledger rows under UI, after a growth during play | achievable as stated | pass: `shadow_memory_reads_under_ui_and_follows_growth` |
| 30 | Docs advice | grep gate | achievable as stated | pass: `the_reference_tells_authors_to_put_long_passages_on_a_filled_container` |
| 31 | Look, default tuning | owner, in-engine | manual | put off by the owner, 2026-12-25: style tuning comes later |
| 32 | Moving 1 px outline, wide corners | owner, in-engine | manual | put off by the owner with row 31. Corners checked in offscreen images here |
| 33 | Combat, before and after | engine run, CPU stage window | manual, measure and report | not run, owner's choice, 2026-12-25. The benchmark's moving damage numbers stand in: shadows add 0.02 ms CPU and 0.01 to 0.02 ms GPU per frame on Windows, with one text span prepared per frame either way |
| 34 | Checkpoint | the task 1 test, Mac and Windows | passes on both: Windows 0.23 to 0.26 ms CPU, 0.075 ms GPU; Mac 0.17 to 0.21 ms CPU, 0.31 ms GPU traced | pass on both machines; figures at left |
| 35 | Finished costs | the same test with the brief's three screens, Mac and Windows | manual, measure and report | measured on both machines, tables below; settled 1,000-letter screen on Windows, 0.19 ms GPU at the default and 3.3 ms at the widest. Landed code measured on Windows 2026-12-24 (*Last Windows run*) |
| 36 | Letter atlas starts large | pixel and atlas-size tests, one past the starting size, one on the pinned-atlas rig | achievable as stated | pass: `three_hundred_new_hud_letters_do_not_grow_the_atlas`, `text_that_outgrows_the_starting_size_draws_every_letter`, `a_small_texture_limit_is_the_starting_size` |

## Tasks

Every task after the first waits for the checkpoint, except tasks 2 and 3, which do not depend on how masks are built. The owner started task 2 on 2026-12-24 with Windows passed and the Mac outstanding. If it fails, the way masks are built may change, and only the owner picks the way out.

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: a hard-coded shadow on bare HUD text, on the real mask path and span gate, with GPU timing and the checkpoint test. A mask that does not fit is skipped. AC 34 | one worker; integrating executor owns the `UiText` seam | — | built, mask letters on a worker, 92 renderer UI tests pass; first Windows run, before the worker, sat on the 1 ms CPU limit; the second passes, and so does the Mac |
| 1b | Letter atlas starts at 2048², or the device limit if smaller: grow it once while empty with a throwaway custom glyph, then trim. Every prepare passes a rasterizer that returns blank coverage for that glyph, since glyphon panics if a later growth asks for it and gets nothing. The glyph fills the whole atlas: a smaller one leaves a shelf that halves the room for letters. Before the machine runs, so they measure the finished text path. AC 36 | same worker as 1 | 1 | done, 5 tests, 97 renderer UI tests pass |
| 2 | Shadow types and limits, theme category, widget prop on four widgets, both runtimes, SDK factories, generated types, fixture mod. AC 1–4 | one worker | 1, Windows passing | done; tests in both runtimes and the serde path, goldens taken before the change |
| 3 | `resolve_text_shadow`: the bare-text rule, tokens, literals, `"none"`, labels, glyph labels, presentation, scale. AC 5–8 | one worker | 2 | done, 18 tests; no golden changed |
| 4 | Atlas under pressure: eviction, repack, denied letters, returning menus, failed prepares, small devices, ledger, letters refused by a full atlas rasterizing again on each change. Letters look their masks up before glyphon's prepare and use them after it, so eviction must spare every mask the encode gathered. AC 15–22, 24–26, 29 | one worker | 1 passing | done, 119 UI tests; near-limit repacks measured below |
| 5 | Every allowed style: outline and blur ranges, offset, clip, fade, zero and color-glyph cases, sample cap, and the blocky banding the slice shows at blur 32, `strength` 4 on 4K. AC 9–14, 23, 27, 28 | same worker as 4 | 4 | done, 129 UI tests; bands gone here, still to be seen on a real GPU |
| 6 | Finished-screen measurements, `docs/scripting-reference.md` (a `Panel` behind text is not a fill above it), changelog, and splitting any file the change pushed past its size guidance. AC 30, 33, 35; hand AC 31 and 32 to the owner | integrating executor | 3, 5 | done; `ui/mod.rs` stays at 852 lines, since upload tests anchor `encode` there; AC 33 not run |

Tasks 2 and 4 share no files and run at the same time in separate worktrees.

## Memory held

After the finished-cost screens, from the memory ledger (`text_shadow_scenarios`):

| Resource | Bytes |
|---|---|
| Shadow atlas, 2048², two channels | 8,388,608 |
| Shadow scratch | 1,572,864 |
| Shadow upload buffers | 2,113,536 |
| Shadow instance buffers | 131,072 |
| Letter atlas at its starting size, monochrome part | 4,194,304 |

## Changing text near the atlas's limit

The full 2048² atlas with 54 px letters holds 2,177 distinct default masks, or 2,135 of the widest style. Each case ran 300 frames with a changing counter, on this container's CPU, `--release` (`text_shadow_limit_checkpoint`).

| Atlas filled by text on screen | Counter reuses known digits | Counter shows new letters every frame |
|---|---|---|
| Default, 80, 85 and 90% | no repack | no repack |
| Default, 95% | 38 repacks, median 1,202 masks and 41 ms CPU (4 to 62) | 10 repacks, median 390 masks and 12 ms CPU (2 to 64) |
| Widest, 80 to 95% | no repack | no repack |

At 95% about 2,000 different shadowed letters are on screen at once. No remedy built.

## Settled block of wide shadows

2026-12-24, at `f5b789955`, i5-9400F and GTX 1660 SUPER (Vulkan, driver 621.47), `--release`, pass timestamps, Balanced plan with the Best performance overlay. Hypothesis: a settled 1,000-letter block at the widest style adds more than 1 ms of GPU time per frame. The 1 ms is a yardstick; the brief sets no limit for this case.

A temporary test, not committed, drew the finished-cost tracker screen (20 rows of 50 letters at HUD size, 4K) for 320 frames, shadow on and off, and dropped the first 20. Styles are `SHADOW` and `WIDEST` from `text_shadow_checkpoint`.

| Added per frame | Default | Widest |
|---|---|---|
| GPU UI pass, median | 0.186 ms | 3.334 ms (p10 3.303, p90 3.651) |
| CPU encode, finish and submit, median | under 0.01 ms | under 0.01 ms |
| Masks built | none | none |

Confirmed. A first run, before the machine was known to be quiet, read 0.187 and 3.316 ms. The GPU clock read about 1,950 MHz near the end of each run. The cost is in drawing; the likely cause, not measured, is overlap between wide shadow quads. No remedy built.

The quad sizes bear that out. Worked out afterwards from the mask plan and the font's letter boxes, not measured:

| Style on this screen | Margin around a letter | Pixels shaded | 4K screens' worth |
|---|---|---|---|
| Default, blur 4, outline 1 | 20 px | 5.5 M | 0.7 |
| Blur 6, outline 2 | 32 px | 9.7 M | 1.2 |
| Blur 16, outline 2 | 80 px | 38 M | 4.6 |
| Widest, blur 32, outline 8 | 160 px | 124 M | 15 |

The widest shades 22 times the default's pixels for 18 times its GPU time, so cost follows shaded area, at about 0.03 ms per million pixels. By that rate blur 16 costs about 1 ms here, and a 40-letter HUD line at the widest about 0.13 ms. A cheaper shader would save little; only fewer pixels would. The style is far outside what the docs advise for a passage, so the remedy is advice: `docs/scripting-reference.md` now gives the two figures.

## Review panel

Eight reviewers read the branch at `bb3347852`: six depth lenses (frame encode, worker hand-over, atlas policy, mask math, theme to renderer, authored surface) and two breadth passes. No must-fix finding. All fixed:

- Authored surface: TypeScript, Luau and docs mismatches. A misspelled field on a theme's shadow still type-checks; the docs say so.
- Outlines came out thicker above and below a letter than beside it, by up to 0.74 px at outline 8 and 1.63 px at 24. Now within 0.04 and 0.36. A gently sloping top can still be up to about 0.5 px thick at wide outlines, and a stem under 2 px wide up to 0.12 px thin on top.
- The horizontal blur pass now stores square roots too; the faint end of medium blurs steps less.
- A letter larger than the atlas no longer evicts cached masks or hides a later shortage warning.
- Weak tests now fail when the rule they name is undone. The UI text tests share `render/ui/text_test_fixtures.rs`.

The fixes add no measurable cost on the software adapter. A second, single reviewer of the fix commit found three nits, all in comments or this note.

If `a_wide_strong_blur_falls_off_without_bands` fails on a real GPU, suspect its limit first: the reviewer's model of the shader sits close to it.

`ui.md` §2's token categories, required set, unknown-token bullet and `defineTheme` groups gained text shadows at landing.

## Final gate in the container

At `56a9bc9ea`, merged with `main` on 2026-12-25, on a software Vulkan adapter. A later merge from `main` changed only plans and docs.

- Formatting, clippy, both Python reducers, both release checks and the crate graph pass.
- Workspace without the renderer: 20,646 pass, 126 fail. Every failure needs more storage-buffer space than the adapter has, as before this change.
- Renderer: 1,808 pass, 261 fail, all 134 UI tests among the passes. All but two failures need that same space.
  - `a_declared_glow_scales_and_tints_the_glow_alone_on_both_targets` came with 0.4.0 and fails on `main` alone with the same figures (1.344 against 1.358).
  - `a_growth_behind_a_retired_generation_creates_nothing_until_its_drop` depends on timing: it passes alone and fails about one run in three beside other work. This branch does not touch that code.
- `ui_md_states_the_change_gated_text_contract` failed on `main` once the text cost briefs put planned work in `ui.md` §5. It now checks the bullets that state the contract, not the whole section.

The last Windows run predates this merge, so the renderer tests want one more run there before merging.

## Last Windows run

What needed a real GPU. Work on this branch's head with no engine running, one step at a time. Commands are PowerShell.

An agent runs steps 1 to 4, saves each full log, and commits them beside this file with the driver version and power plan. It fixes nothing and moves no limit: a failure comes back as its log.

1. The renderer's tests, most of which cannot run on the container's software adapter:

   `$env:POSTRETRO_REQUIRE_GPU = "1"; cargo test -p postretro-renderer --no-fail-fast -- --test-threads=1`

2. The engine's tests:

   `cargo test -p postretro-engine --no-fail-fast`

3. The DirectX 12 shader check. The line "DX12 FXC test ran" must show; "skipped" proves nothing:

   `cargo test -p postretro-renderer --lib dx12_fxc -- --ignored --nocapture`

4. AC 35's last figures: the command under *Running the checkpoint*.

Step 5 was not run and step 6 was put off (rows 31 to 33).

**Steps 1 to 4 ran on 2026-12-24** at `8bd03029c`: i5-9400F, GTX 1660 SUPER (Vulkan, driver 621.47), Balanced plan with the Best performance overlay. Full logs are beside this file as `windows-final-*.txt`, home paths replaced.

| Step | Result |
|---|---|
| 1. Renderer, GPU required | 2,033 passed, 0 failed, 34 ignored |
| 2. Engine | 3,658 passed, 0 failed, 24 ignored |
| 3. DX12 | "DX12 FXC test ran", passed |
| 4. Shadow measurements | 4 passed. Checkpoint, 40 new letters: +0.23 ms CPU, +0.08 ms GPU |

The first pass of step 4 read 2.39 ms of added GPU time for 300 new letters at the default style, against 0.58 ms in the 2026-12-23 runs. The same case without shadows also read about six times higher. One rerun of the screen scenarios read 0.57 ms (`windows-final-step4-rerun-scenarios.txt`), so the high figure is a one-off. The clock samples at the end of the first pass's log point to the cause: while the screen scenarios ran, the GPU spent about four seconds at 360 to 435 MHz with its memory at 405 MHz, against 1,530 and 7,000 MHz when busy. The rerun was not sampled.

Near the atlas limit, default style at 95%, a repack frame added a median 56 ms of CPU with known digits and 16 ms with new letters (up to 82 ms), with the same repack counts as *Changing text near the atlas's limit*.

5. AC 33, steady combat, before and after. Build `main` at `717ed6ba7` and this branch in separate worktrees, and use one baked `combat-demo.prl` in both. In each, with `$env:POSTRETRO_CPU_TIMING = "1"` and `$env:RUST_LOG = "info"`:

   `cargo run -p xtask -- run --release -- content/dev/maps/combat-demo.prl`

   Shoot the dummies without a pause for 30 seconds, so numbers stay on screen. From the `[CpuTiming]` lines of those seconds, record `rec_ui` and `ui_text_spans_prepared`, average and max. Compare averages: the Balanced power plan inflates the max.

6. AC 31 and 32, by eye, in this branch's build:
   - The HUD and damage numbers over bright, dark and busy scenes, still, moving and fading.
   - The on-screen keyboard and both fallback menus.
   - Damage numbers in a 1280×720 window: the thin outline stays even as they drift.
   - Whether the default's `outline`, `blur`, `strength` and color need tuning.

## Running the checkpoint

On an idle machine, with no build, bake or engine running. The same command works in PowerShell and zsh, and takes about three minutes after the build:

`cargo test --release -p postretro-renderer --lib text_shadow_ -- --ignored --nocapture --test-threads=1`

It runs four measurements. The first three print a verdict line for 40 letters:

- `text_shadow_checkpoint`: 40 letters at 4K HUD size, shadow on and off. Each repeat nudges the font size, so no letter was seen before, and pipelines are warm.
- `text_shadow_scenarios`: the finished-cost screens of AC 35.
- `text_shadow_stages`: added frame-thread time by step, with the raster worker and without, idle and with every other core busy, plus the first text frame with a small and a large letter atlas.
- `text_shadow_limit_checkpoint`: a changing counter on a screen near the shadow atlas's limit.

Each names its GPU timing source, so an upper bound is never read as a timestamp. Record the GPU clock, the power plan and the full output. On the Mac, confirm a submit-and-wait figure near the limit with an Instruments trace (`rendering_pipeline.md` §12).

## Windows measurements, 2026-12-23

Taken before mask letters moved to a worker and before the letter atlas started large.

Intel(R) Core(TM) i5-9400F CPU @ 2.90GHz, GeForce GTX 1660 SUPER (Vulkan, driver 621.47), Balanced power plan, `--release`, idle machine. Times are what the shadow adds, as medians of on minus off.

**AC 34, the checkpoint: on the 1 ms CPU limit, not clearly under it.** GPU is far under (about 0.08 ms).

| 40 new letters, CPU encode + finish + submit | Added |
|---|---|
| Checkpoint test, six runs on this branch merged with `main` and `claude/confident-lovelace-7xhq5e` | 0.92 to 1.00 ms |
| Scenario test's 40-letter screen, three runs on the same merge | 1.00 to 1.05 ms |
| Both, one run each on this branch alone | 0.97 and 0.99 ms |

The p90 runs about 1.08 to 1.28 ms. About 0.6 ms of the encode is rasterizing the letters. Whether this passes is the owner's call.

**AC 35, finished costs** (`text_shadow_scenarios`, this branch alone, one run; three runs on the merge agree). The surfaces of tasks 2 to 5 are not built, so the widest style is passed to the renderer directly.

| First frame, every letter new | Masks built | CPU | GPU, mask and UI passes |
|---|---|---|---|
| 40 letters, default | 40 | 0.99 ms | 0.08 ms |
| 1,000 letters, default | 94 | 2.36 ms | 0.31 ms |
| 300 distinct, default | 294 | 8.13 ms | 0.58 ms |
| 300 distinct, outline 24 and blur 96 device px | 294 | 7.93 ms | 7.89 ms |

| Later frames, no masks built | CPU | GPU |
|---|---|---|
| 40 letters, unchanged | under 0.01 ms | 0.04 ms |
| 1,000 letters, unchanged | under 0.01 ms | 0.19 ms (0.16 to 0.42 on the merge) |
| 30 damage numbers moving | 0.02 ms | 0.02 ms |

GPU clock while busy had a median of 570 MHz in the last run (300 to 1530), and 435 to 1200 MHz on the merge, because each frame waits for the GPU. Read the small GPU figures as rough. It was not recorded for the six checkpoint runs.

In engine, on the merge's dev build, standing in `movement-feel` with its few bare labels, shadows on and off gave the same UI CPU time (0.12 ms) and UI pass time (0.02 ms).

Not measured: atlas memory, AC 33's steady combat, and the Mac.

## Windows measurements, second run, 2026-12-23

At `809355ce5`, with mask letters on a worker and the letter atlas starting large. Full output, with the GPU clock samples: [`windows-run2-output.txt`](windows-run2-output.txt).

Intel(R) Core(TM) i5-9400F CPU @ 2.90GHz, GeForce GTX 1660 SUPER (Vulkan, driver 621.47), `--release`, pass timestamps. Power plan: Balanced, with the Windows power mode set to Best performance (AC overlay `ded574b5-45a0-4f42-8737-46345c09c238`). GPU clock, sampled each second across each run: 300 to 1530 MHz, median 375 MHz in all three. Read the small GPU figures as rough.

Three runs, each started after two minutes with no cargo, rustc, linker, bake or engine process, and none seen during the run. Other desktop apps stayed open. Four further runs were set aside: the script's overlap check flagged one `cargo.exe` in each, probably its own child, and the check was fixed before runs 2 and 3. Their 40-letter verdicts were in line with these.

**AC 34, the checkpoint: within 1 ms on both CPU and GPU in every run.** Medians of what the shadow adds.

| 40 new letters | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| `text_shadow_checkpoint`, CPU encode + finish + submit | 0.243 ms | 0.230 ms | 0.256 ms |
| `text_shadow_checkpoint`, GPU mask and UI passes | 0.075 ms | 0.075 ms | 0.075 ms |
| `text_shadow_scenarios`, CPU | 0.230 ms | 0.227 ms | 0.218 ms |
| `text_shadow_stages`, frame thread, idle, with the worker | 0.303 ms | 0.324 ms | 0.286 ms |
| `text_shadow_stages`, frame thread, idle, without it | 0.940 ms | 0.977 ms | 0.970 ms |
| `text_shadow_stages`, frame thread, 5 busy threads, with the worker | 0.310 ms | 0.639 ms | 0.842 ms |
| `text_shadow_stages`, frame thread, 5 busy threads, without it | 1.055 ms | 1.236 ms | 1.047 ms |

With 5 busy threads and the worker, the p90 was 0.55, 1.68 and 1.85 ms, so it passed 1 ms in two of the three runs.

**AC 35, finished costs** (`text_shadow_scenarios`, runs 1 / 2 / 3). As before, the widest style is passed to the renderer directly.

| First frame, every letter new | Masks built | CPU added | GPU added |
|---|---|---|---|
| 40 letters, default | 40 | 0.23 / 0.23 / 0.22 ms | 0.07 to 0.08 ms |
| 1,000 letters, default | 94 | 0.49 / 0.53 / 0.53 ms | 0.31 / 0.31 / 0.31 ms |
| 300 distinct, default | 294 | 2.30 / 2.63 / 2.57 ms | 0.58 / 0.58 / 0.58 ms |
| 300 distinct, widest | 294 | 1.85 / 2.21 / 2.25 ms | 6.25 / 7.62 / 8.18 ms |

| Later frames, no masks built | CPU added | GPU added |
|---|---|---|
| 40 letters, unchanged | under 0.01 ms | 0.04 / 0.04 / 0.06 ms |
| 1,000 letters, unchanged | under 0.01 ms | 0.19 / 0.45 / 0.50 ms |
| 30 damage numbers moving | 0.02 to 0.03 ms | 0.02 ms |

**Past 40 letters** (`text_shadow_stages`, runs 1 / 2 / 3). For 300 distinct letters the frame thread added:

| 300 distinct letters | With the worker | Without it |
|---|---|---|
| Idle | 3.56 / 3.06 / 3.98 ms | 9.15 / 8.74 / 9.69 ms |
| 5 busy threads | 5.84 / 7.34 / 6.12 ms | 9.43 / 9.93 / 9.40 ms |

Starting the letter atlas large cut the first text frame with no shadow from about 1.8 to 1.2 ms for 40 letters, and from about 8.7 to 6.4 ms for 300.

Not measured: atlas memory, AC 33's steady combat, and anything in engine.

## Mac measurements, 2026-12-24

At `d3235ff03`. The renderer's shadow code and the checkpoint tests are unchanged since the second Windows run. Full output, with the GPU clock samples and the trace figures: [`mac-run2-output.txt`](mac-run2-output.txt).

Intel(R) Core(TM) i9-9980HK CPU @ 2.40GHz, AMD Radeon Pro 5300M (Metal), macOS 26.7.3, `--release`. On AC power with Low Power Mode off, automatic graphics switching on, and no thermal or CPU speed limit recorded before or after any run. GPU core clock, sampled about each second across each run: 2 to 458 MHz, medians 213, 195 and 198 MHz. Memory clock: 192 to 1406 MHz, medians 434, 528 and 514 MHz.

Three runs, each started after two minutes with no cargo, rustc, linker, bake or engine process, and none seen during the run. The screen stayed unlocked. Other desktop apps stayed open.

This adapter has no pass timestamps, so the test's GPU figure is submit-and-wait time, an upper bound.

**AC 34, the checkpoint: within 1 ms on both CPU and GPU in every run.** Medians of what the shadow adds.

| 40 new letters | Run 1 | Run 2 | Run 3 |
|---|---|---|---|
| `text_shadow_checkpoint`, CPU encode + finish + submit | 0.213 ms | 0.172 ms | 0.205 ms |
| `text_shadow_checkpoint`, GPU, upper bound | 0.588 ms | 0.512 ms | 0.587 ms |
| `text_shadow_scenarios`, CPU | 0.209 ms | 0.155 ms | 0.170 ms |
| `text_shadow_scenarios`, GPU, upper bound | 0.445 ms | 0.459 ms | 0.563 ms |
| `text_shadow_stages`, frame thread, idle, with the worker | -0.080 ms | 0.198 ms | 0.297 ms |
| `text_shadow_stages`, frame thread, idle, without it | 1.168 ms | 1.366 ms | 0.892 ms |
| `text_shadow_stages`, frame thread, 15 busy threads, with the worker | 0.235 ms | 0.387 ms | 0.371 ms |
| `text_shadow_stages`, frame thread, 15 busy threads, without it | 1.179 ms | 1.021 ms | 1.182 ms |

The upper bound's p90 was 1.11, 1.24 and 1.29 ms in the checkpoint test, so an Instruments trace checked it.

**GPU time from the trace.** One Metal System Trace of `text_shadow_checkpoint` alone, 60 pairs of frames, the mask passes and the UI pass only. The GPU stayed in its minimum performance state throughout.

| 40 new letters, GPU added | Median | p90 | Largest |
|---|---|---|---|
| Mask passes | 0.304 ms | 0.332 ms | 0.675 ms |
| UI pass | 0.009 ms | 0.087 ms | 0.128 ms |
| Both | 0.313 ms | 0.412 ms | 0.730 ms |

No frame added 1 ms. The coverage copies between passes are not in these figures. The same run's submit-and-wait figure was 0.759 ms.

**CPU spread.** The medians are steady, but single frames vary more than on Windows, mostly inside glyphon's own prepare. In the stages test with the worker, the p90 was 1.32, 2.22 and 1.90 ms idle, and 0.76, 0.83 and 1.10 ms beside 15 busy threads. The idle p10 was -1.59, -1.45 and -1.16 ms, so most of that spread is noise between frames, not shadow cost. In the checkpoint test the p90 was 0.61 to 0.68 ms.

**AC 35, finished costs** (`text_shadow_scenarios`, runs 1 / 2 / 3). The widest style is passed to the renderer directly. GPU figures are upper bounds and were not traced.

| First frame, every letter new | Masks built | CPU added | GPU added, upper bound |
|---|---|---|---|
| 40 letters, default | 40 | 0.21 / 0.16 / 0.17 ms | 0.45 / 0.46 / 0.56 ms |
| 1,000 letters, default | 94 | 0.64 / 1.03 / 0.70 ms | 1.96 / 1.45 / 1.42 ms |
| 300 distinct, default | 294 | 1.46 / 1.41 / 1.50 ms | 3.37 / 2.01 / 3.74 ms |
| 300 distinct, widest | 294 | 1.30 / 1.05 / 0.53 ms | 9.04 / 5.76 / 10.23 ms |

The GPU figures past 40 letters are rough: their p10 to p90 spread is 12 to 28 ms.

| Later frames, no masks built | CPU added | GPU added, upper bound |
|---|---|---|
| 40 letters, unchanged | under 0.01 ms | 0.02 ms |
| 1,000 letters, unchanged | under 0.01 ms | 0.50 / 0.51 / 0.51 ms |
| 30 damage numbers moving | 0.02 ms | 0.06 ms |

**Past 40 letters** (`text_shadow_stages`, runs 1 / 2 / 3). For 300 distinct letters the frame thread added:

| 300 distinct letters | With the worker | Without it |
|---|---|---|
| Idle | 4.23 / 2.82 / 2.07 ms | 7.32 / 9.03 / 9.97 ms |
| 15 busy threads | 4.06 / 3.48 / 3.32 ms | 11.19 / 10.55 / 10.52 ms |

Starting the letter atlas large cut the first text frame with no shadow from about 5.4 to 3.4 ms for 40 letters, and from about 24.6 to 17.7 ms for 300.

Not measured: atlas memory, AC 33's steady combat, and anything in engine.
