# ui-text-shape-cache — plan of record

mode: compact
status: done
read at: fd2d5cd1c

## Corrections
- Path: the renderer reports a UI frame from `Renderer::record_ui_layer` → it reports from `UiPass::encode`, which `record_ui_layer` calls once per frame, with or without UI. The test rig and the benchmark drive `encode` directly, so the clean-up they see is the shipped one.
- Path: a span takes the depth of any of its texts → `OrderedTextBatch` keeps the slot of the text that opened it, and `UiComposition::text_slots` goes. A text appended to a span then moves no depth.

## Delegated answers
None asked.

## AC-to-proof

Tests are in `text_run_cache_test.rs` unless named otherwise. GPU rows ran on llvmpipe, none skipped.

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 Same pixels as unshared shaping | `text_that_shares_words_draws_the_pixels_of_text_shaped_alone`; the reference empties the cache before each text shapes | achievable as stated | pass |
| 2 A panel hides only the text beneath it | `text_prepare_gate_test.rs`: `a_panel_hides_only_the_text_beneath_it_within_a_layer_and_across_two` | achievable as stated | pass |
| 3 First-frame drawing reuses layout's run | `drawing_reuses_the_run_layout_shaped_at_another_size` | achievable as stated | pass |
| 4 Move, scroll and fade reuse; a new word draws | `texts_that_move_scroll_or_fade_reuse_their_runs_beside_a_word_never_seen` | achievable as stated | pass |
| 5 Registering or replacing a family changes width and letters next frame | `registering_or_replacing_a_family_remeasures_and_redraws_its_text_on_the_next_frame` | achievable as stated | pass |
| 6 Thai character from a family registered later | `a_character_lent_by_a_family_the_text_does_not_name_changes_as_that_family_does`; also covers replacing that family | achievable as stated | pass |
| 7 Unused numbers leave the cache, drawn or only laid out (C1); moving text shapes once | `numbers_drawn_once_leave_the_cache_while_a_moving_text_keeps_its_run`, `numbers_laid_out_off_screen_leave_the_cache_while_nothing_drawn_changes` | achievable as stated | pass |
| 8 Hebrew `>>` (C2) | `crates/ui/src/text/tests.rs`: `a_symbol_two_texts_run_in_opposite_directions_draws_as_it_does_alone_whichever_shapes_first`; no loaded font has Hebrew letters, so they shape as missing glyphs | achievable as stated | pass |
| 9 Registry crates unpatched | `the_text_stack_and_wgpu_come_from_the_registry_unpatched` | achievable as stated | pass |
| M1 `text_shadow_scenarios` on both machines | owner's machines, release run | manual, reported not gated | outstanding |

## Verification

Run at 76e6396f9, merged with `main` at c10f491f3, in the cloud container (llvmpipe).

- fmt, clippy, both release checks, the crate graph and both reducer suites pass.
- Everything but the renderer: 21,134 pass, 126 fail. Renderer, one test thread: 1,844 pass, 293 fail. No failure traces to this change.
  - 418 stop at renderer start-up: llvmpipe binds 128 MiB of storage and the engine asks for 2 GiB. Before the merge, with that limit lowered in the working tree only, the `ui_text_timing`, `render_extent`, `font_weight` and `ui_lifecycle` tests all passed (27). The rest have not run against this change.
  - `a_declared_glow_scales_and_tints_the_glow_alone_on_both_targets` fails with the same figure on the commit this branch started from.
  - `reload_while_a_generation_retires_releases_both_pools_and_refuses_the_old_generation` failed once in an earlier parallel run, then passed three times alone and in this run. It looks like a timing flake.
- Review: one read-only reviewer over four lenses. Approved; two stale comments and six small items, all fixed.

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: the feature, the index out of the metadata with one depth per span, and the layout-then-draw reuse row | integrating executor | — | done: `drawing_reuses_the_run_layout_shaped_at_another_size` |
| 2 | Right-to-left separation, the 120-frame clean-up, and emptying on registration | integrating executor | 1 | done; proven by task 3 |
| 3 | The remaining automated rows | delegated: one worker | 2 | done: 391 UI crate and 141 `render::ui` tests pass on llvmpipe, none skipped; each behaviour, when broken on purpose, failed at least one new test. Only row 6 catches a missing empty-on-registration: in row 5 the new family already changes the cache key |
| 4 | Preflight, review and fixes | integrating executor | 3 | done: see Verification |
