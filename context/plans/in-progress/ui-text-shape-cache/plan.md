# ui-text-shape-cache — plan of record

mode: compact
status: active
read at: fd2d5cd1c

## Corrections
- Path: the renderer reports a UI frame from `Renderer::record_ui_layer` → it reports from `UiPass::encode`, which `record_ui_layer` calls once per frame, with or without UI. The test rig and the benchmark drive `encode` directly, so the clean-up they see is the shipped one.
- Path: a span takes the depth of any of its texts → `OrderedTextBatch` keeps the slot of the text that opened it, and `UiComposition::text_slots` goes. A text appended to a span then moves no depth.

## Delegated answers
None asked.

## AC-to-proof

| AC | Proof | Status |
|---|---|---|
| 1 Same pixels as unshared shaping | renderer GPU test, reference empties the cache before each text shapes | achievable as stated |
| 2 A panel hides only the text beneath it | renderer GPU test | achievable as stated |
| 3 First-frame drawing reuses layout's run | renderer test, planted run | achievable as stated |
| 4 Move, scroll and fade reuse; a new word draws | renderer test, planted run | achievable as stated |
| 5 Registering or replacing a family changes width and letters next frame | renderer test through the retained tree, with the theme install | achievable as stated |
| 6 Thai character from a family registered later | renderer test | achievable as stated |
| 7 Unused numbers leave the cache, drawn or only laid out (C1); moving text shapes once | renderer test through `encode` | achievable as stated |
| 8 Hebrew `>>` (C2) | UI crate test on glyphs and order | achievable as stated |
| 9 Registry crates unpatched | `the_text_stack_and_wgpu_come_from_the_registry_unpatched`, extended to cosmic-text | achievable as stated |
| M1 `text_shadow_scenarios` on both machines | owner's machines, release run | manual, reported not gated |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | The brief's first slice: the feature, the index out of the metadata with one depth per span, and the layout-then-draw reuse row | integrating executor | — | done: `drawing_reuses_the_run_layout_shaped_at_another_size` |
| 2 | Right-to-left separation, the 120-frame clean-up, and emptying on registration | integrating executor | 1 | done; proven by task 3 |
| 3 | The remaining automated rows | delegated: one worker | 2 | done: 391 UI crate and 141 `render::ui` tests pass on llvmpipe, none skipped; each new test was seen to fail with its behaviour broken |
| 4 | Preflight, review and fixes | integrating executor | 3 | |
