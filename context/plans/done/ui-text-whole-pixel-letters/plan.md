# ui-text-whole-pixel-letters — plan of record

mode: compact
status: done
read at: d8eab11c0

Branch `claude/sweet-gauss-yuguiz` is `main` plus `claude/kind-curie-ts7nei`, which holds the finished `ui-text-shape-cache`. That branch merges to `main` before this one.

## Corrections
- `a_failed_span_that_fits_again_returns_with_its_shadow` failed once letters snapped → its 60 px letters sat at the edge of what a 256 px atlas can pack; they are 64 px now, which passes with snapping on and off. The behavior it covers did not change.
- Three `postretro-ui` tests measured at 32 px and compared with unsnapped widths → they measure below the threshold now. The recorded widths of the static fonts hold at three scales there.

## Delegated answers
None asked.

## AC-to-proof

New GPU tests go in `crates/renderer/src/render/ui/snapped_text_test.rs`.

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 One image per distinct letter at 4K; two sizes store two | `a_4k_screen_of_snapped_text_stores_each_letter_once_per_size` | achievable as stated | pass: 94 images, 349 with snapping off |
| 2 Text below the threshold draws as before, in a tree and in a world-anchored template (W3); text at it is snapped | `text_below_the_threshold_draws_unsnapped_and_text_at_it_does_not`. The reference shapes with snapping off | achievable as stated | pass |
| 3 Measured width × scale = sum of drawn advances, both families, upright and slanted, at 1080p, 1440p and 4K | `layout_measures_a_line_as_wide_as_its_drawn_letters` in `text/shape.rs`, in place of the row that compared reported widths | achievable as stated | pass |
| 4 A resized tree and a resized template lay out as fresh ones (W1, W2) | `a_resized_tree_…` and `a_resized_presentation_template_lays_out_as_one_built_at_that_size` in `tree/tests/snapped_text.rs` | achievable as stated | pass |
| 5 Centered snapped monospace sits within one logical px of center | `a_centered_monospace_line_draws_in_the_middle_of_its_box` there | achievable as stated | pass |
| 6 A drifting world-anchored line uses one image per letter each frame and four over the drift; its shadow keeps its offset (W4) | `a_drifting_world_anchored_line_draws_each_letter_from_one_image_a_frame` | achievable as stated | pass |
| 7 An unchanged frame prepares nothing | `identical_frames_prepare_nothing_and_match_pixels`, which now holds a snapped text | achievable as stated | pass |
| M1 Before and after at 1080p, 1440p and 4K | owner, from screenshots after task 1, then in-engine | manual | screenshots accepted at 32 (owner, 2026-12-25); in-engine look outstanding |
| M2 `text_shadow_scenarios` on both machines | owner's machines, release run | manual, reported not gated | outstanding |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: snapping in `shape_span` alone, with the stored-image row | integrating executor | — | done: the row passes at 94 images, and reports 349 with snapping off; 142 `render::ui` tests pass on llvmpipe (the 4 ignored are measurements), and 391 `postretro-ui` tests pass |
| 2 | The owner judges the look from screenshots, and accepts it, names another threshold, or ends the brief | owner | 1 | done: accepted at 32 device px (owner, 2026-12-25) |
| 3 | Layout measures as drawing draws: one shaping function in the UI crate, width from rounded advances, every text measured again when the scale changes | integrating executor | 2 | done: `text::shape_text` serves both, and `measure_run` takes the scale |
| 4 | The remaining automated rows, and the `ui-text-shape-cache` test that must pick its two sizes itself | integrating executor | 3 | done: 395 `postretro-ui` and 144 `render::ui` tests pass. Rows 3 to 6 failed when run against the defects they name |
| 5 | Preflight, review and fixes | integrating executor | 4 | done, see below |

## Review

One solo reviewer (diff under 2,500 Rust lines) ran the tracer, adversarial and hygiene lenses: nothing that must be fixed, two findings that should be, seven nits.

- Fixed: `docs/scripting-reference.md` promised uniform scaling with no exception; it and the changelog now name the width difference. All seven nits.
- Left: drawing wraps a line at the screen's width, judged on unrounded advances, while its box has room for one line. A monospace line within about 2% of the screen's width can therefore measure as fitting and still wrap. Drawing wrapped the same line before. Removing the bound would cut long lines off instead, and wrapping belongs to `E23--accessibility`.
- Found, older than this work: the same bound makes a right-to-left line start from the screen's width instead of its own, so it draws far to the right of its box (confirmed by shaping one: 1,264 px against 47). Proposed as its own task.

## Preflight

Run in a Linux container on llvmpipe.

- `cargo fmt --check`, both release checks, the crate graph and both reducer suites pass.
- Clippy: nothing in this work. The toolchain's new 1.101 lints flag five spots already on `main`, so `-D warnings` fails there.
- `cargo test --no-fail-fast`: 22,983 passed, 421 failed.
  - 418 need a larger storage buffer than llvmpipe binds, so the renderer cannot start.
  - `renderer_crate_holds_no_auto_row_cap` failed on a literal in a new test. Fixed; it passes.
  - `a_declared_glow_scales_and_tints_the_glow_alone_on_both_targets` fails on the base too.
  - `a_drain_after_the_frames_one_landing_lands_none` failed once under load. It passed five runs alone and the rerun of the whole renderer suite.
- Run again after merging the finished `ui-text-shape-cache` branch, with the storage-buffer requirement lowered to 128 MiB in the working tree only, so the 418 start here. Engine binary: 3,839 passed, 0 failed, 26 ignored. Renderer: 2,139 passed, 33 ignored, and only the glow row failed. The renderer ran in two parts, because the first run was killed for memory.
