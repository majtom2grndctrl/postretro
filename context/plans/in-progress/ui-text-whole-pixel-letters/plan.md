# ui-text-whole-pixel-letters — plan of record

mode: compact
status: active
read at: d8eab11c0

Branch `claude/sweet-gauss-yuguiz` is `main` plus `claude/kind-curie-ts7nei`, which holds the finished `ui-text-shape-cache`. That branch merges to `main` before this one.

## Corrections
- `a_failed_span_that_fits_again_returns_with_its_shadow` failed once letters snapped → its 60 px letters sat at the edge of what a 256 px atlas can pack; they are 64 px now, which passes with snapping on and off. The behavior it covers did not change.

## Delegated answers
None asked.

## AC-to-proof

New GPU tests go in `crates/renderer/src/render/ui/snapped_text_test.rs`.

| AC | Proof | Status |
|---|---|---|
| 1 One image per distinct letter at 4K; two sizes store two | `a_4k_screen_of_snapped_text_stores_each_letter_once_per_size` | achievable as stated |
| 2 Text below the threshold draws as before, in a tree and in a world-anchored template (W3); text at it is snapped | GPU row in `snapped_text_test.rs`. The reference shapes with snapping off | achievable as stated |
| 3 Measured width × scale = sum of drawn advances, both families, upright and slanted, at 1080p, 1440p and 4K | extends `a_shaped_line_is_as_wide_as_the_layout_measured_it` in `text/shape.rs` | achievable as stated |
| 4 A resized tree and a resized template lay out as fresh ones (W1, W2) | `crates/ui/src/tree/tests/` | achievable as stated |
| 5 Centered snapped monospace sits within one logical px of center | `crates/ui/src/tree/tests/` | achievable as stated |
| 6 A drifting world-anchored line uses one image per letter each frame and four over the drift; its shadow keeps its offset (W4) | row in `snapped_text_test.rs` | achievable as stated |
| 7 An unchanged frame prepares nothing | existing rows in `text_prepare_gate_test.rs`, extended to snapped text | achievable as stated |
| M1 Before and after at 1080p, 1440p and 4K | owner, from screenshots after task 1, then in-engine | manual, stops the build after task 1 |
| M2 `text_shadow_scenarios` on both machines | owner's machines, release run | manual, reported not gated |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: snapping in `shape_span` alone, with the stored-image row | integrating executor | — | done: the row passes at 94 images, and reports 349 with snapping off; 142 `render::ui` tests pass on llvmpipe (the 4 ignored are measurements), and 391 `postretro-ui` tests pass |
| 2 | The owner judges the look from screenshots, and accepts it, names another threshold, or ends the brief | owner | 1 | waiting for the owner: before and after pictures of the panels, dev HUD, text lines and drifting damage numbers are ready |
| 3 | Layout measures as drawing draws: one shaping function in the UI crate, width from rounded advances, every text measured again when the scale changes | integrating executor | 2 | |
| 4 | The remaining automated rows, and the `ui-text-shape-cache` test that must pick its two sizes itself | integrating executor | 3 | |
| 5 | Preflight, review and fixes | integrating executor | 4 | |
