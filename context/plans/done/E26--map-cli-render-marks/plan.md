# E26--map-cli-render-marks — plan of record

mode: compact
status: done
read at: cccb42ebb

## Corrections
- No source under `crates/` or `docs/map-agent-guide.md` changed since the brief's read at `a8429e0fd`; every Path seam stands as cited.
- Path omits one consumer of `--descriptors`: `crates/tool/tests/map_render_bundle.rs` renders the whole map with it and reads a descriptor from the SVG text. It moves to a selection with `--marks` and reads a mark label instead.
- E26's pin R-21 test (`render_in_region_windows_the_view_on_the_regions_objects`) asserts the clipped-selection window this brief amends. Its expectation moves to the region's box plus margin.

## Review loop
- Round 1 (solo reviewer, four lenses): drawn decided by clipped area, so a corner graze with no painted pixel took a mark → drawn now follows the rasterizer's coverage rule (`raster::shows`), regression test added. Exit tables and `--json` `counts` undocumented → guide and help name them. A stack of ~30+ marks overflowed the image → shared labels wrap after a `/`. Help omitted `worldspawn`; stale comments, a test name, a vacuous `in:` assertion, and a weak bundle-test check fixed. Changelog entry folded into the Unreleased `render` line.
- Round 2 (solo reviewer, fix commit only): no must-fix. An outline enclosing the whole image counted its interior as shown, against the brief's "shows at least one pixel" → the interior counts only for a fill, test added. Comments on zero-width edge boxes and label height; help wording on what carries text.
- `origin/main` merged at ffddebf1e (E20 memory visibility); clean, tool tests green after.

## Follow-ups from the M1 rerun
For the next read-surface brief; none breaks a Decision here.
- An unselected glyph under a marked one is hidden: `light_spot@-1184,2080,272` sits beneath mark 1, so the image does not show that two lights stack there.
- To name an unmarked glyph, the agent re-rendered with a wider selection instead of reading `--json` `objects`. Text output leaves out drawn-but-unmarked objects, as the brief decides; the guide could point agents at `--json` for that.
- Two class colours were close (`light` #43c6b6, `light_spot` #49818f); class colour is the only cue for an unmarked glyph's class.

## Follow-ups from M2
Owner accepts the collisions for now and may brief a fix when later work needs one.
- Labels collide in a dense cluster (`class:billboard_emitter bounds:-1832,1432,-128..-1520,2744,768 --plan 64` on campaign-test): a later label covers an earlier one, and adjacent labels read as one number. A fix would try each side of the anchor and take the first free spot, which amends the Decision that labels are not moved apart. The guide and `render --help` now say labels can collide.

## Delegated answers
- How a mark is drawn — digits on a small backing box: background fill, text-colour edge, two pixels of padding, the whole box clamped inside the image. A box keeps the digits legible over any fill or outline; plain digits on a mid-tone texture fill are not.
- Legend field names under `--json` — `objects` (every drawn object, in `find`'s order: `descriptor`, `drawn` as `filled` | `outlined` | `glyph` | `note`, `box` as `[left, top, right, bottom]` image pixels, and `mark` when numbered), `unmarked` (descriptors; present with `--marks` only), `colours` (`class`, `colour` as `#rrggbb`, sorted by class). The ceiling refusal's `error` carries `counts`, an object of class to count. `mark` names the number by what it is on the image; `colours` is the key's content.

## AC-to-proof

| AC | Proof | Status | Result |
|---|---|---|---|
| 1 one mark per selected drawn object; 3 lights of many emitters | `marks_number_only_the_selected_lights_among_many_emitters` | achievable as stated | pass |
| 2 numbered in `find` order; descriptor `show`s exactly it | `marks_follow_find_order_and_descriptors_show_their_object` | achievable as stated | pass |
| 3 undrawn selected object unmarked (brush above cut, face, group) | `undrawn_selected_objects_are_listed_unmarked` | achievable as stated | pass |
| 4 pixel boxes clipped, labels inside image incl. edges | `pixel_boxes_clip_to_the_image_and_labels_stay_inside`, `a_stack_too_wide_for_one_line_wraps_inside_the_image` | achievable as stated | pass |
| 5 brush entity of several brushes: one mark, box holds all | `brush_entity_takes_one_mark_and_one_box` | achievable as stated | pass |
| 6 two brushes of an entity via `texture:` → entity mark at first brush, counts once | `brush_selection_marks_its_entity_once` | achievable as stated | pass |
| 7 `map_region` and its brushes unmarked; outline and name draw | `regions_take_no_mark_but_keep_their_name` | achievable as stated | pass |
| 8 entity brushes one above cut: one mark, neither listed apart; above-cut brush alone marks entity | `brush_entity_marks_through_any_selected_brush` | achievable as stated | pass |
| 9 angled brush past window corner: no mark, unmarked, not in object list | `brush_whose_box_meets_the_window_but_shows_no_pixel_is_not_drawn`, `brush_grazing_an_image_corner_with_no_pixel_is_not_drawn`, `outline_around_the_whole_image_is_not_drawn` | achievable as stated | pass |
| 10 two lights same x,y in plan share `a/b` label once; legend lists both | `stacked_lights_share_one_label` | achievable as stated | pass |
| 11 three stacked lights share one label | `stacked_lights_share_one_label` | achievable as stated | pass |
| 12 stacked pair at right edge share one label; two world brushes same outline share one | `stacked_marks_share_a_label_at_the_edge_and_for_brushes` | achievable as stated | pass |
| 13 `class:light in:<r>` window = `in:<r>` window; no `in:` keeps E26 window | `window_with_in_holds_the_whole_region` | achievable as stated | pass |
| 14 two `in:` terms: both regions whole, either order | `render_with_two_in_terms_windows_both_regions_in_any_order` (extended) | achievable as stated | pass |
| 15 `--marks` without selection exits 2; `--descriptors` exits 2 | `marks_need_a_selection_and_descriptors_is_gone` | achievable as stated | pass |
| 16 65 marks exits 1, no image, `-o` file unchanged, counts by class sum to 65, names `class:` `bounds:` `in:`; `--json` counts | `marks_over_the_ceiling_refuse_with_counts` | achievable as stated | pass |
| 17 exactly 64 renders; over ceiling without `--marks` renders and lists all | `marks_at_the_ceiling_render` | achievable as stated | pass |
| 18 64 marks plus undrawn selected objects renders, lists unmarked | `marks_at_the_ceiling_render` | achievable as stated | pass |
| 19 selection draws none: no marks, exit 0, all listed unmarked | `marks_with_nothing_drawn_list_every_selected_object` | achievable as stated | pass |
| 20 SVG/PNG same mark numbers; label place holds text colour; fill centres match | `png_and_svg_show_the_same_marks_and_fills` | achievable as stated | pass |
| 21 reruns identical bytes, legend, object list, key | `render_reruns_write_identical_bytes` (extended) | achievable as stated | pass |
| 22 `--json` lists every drawn object once with box; numbers only with `--marks` | `object_list_is_the_same_with_and_without_marks` | achievable as stated | pass |
| 23 object list in `find` order (R-1) | `object_list_follows_find_order` | achievable as stated | pass |
| 24 colour key once per glyph class; glyph pixel has key colour; note colour | `colour_key_names_each_glyph_class_once` | achievable as stated | pass |
| 25 `--json` legend in one object, golden; text output sections and no full list | `render_json_matches_its_golden`, `render_text_prints_marks_unmarked_and_key` | achievable as stated | pass |
| 26 `render --help` names `--marks` and 64; no help names `--descriptors` | `render_help_names_marks_and_its_ceiling` | achievable as stated | pass |
| 27 help and guide state the window rule | `render_help_and_guide_state_the_window_rule` | achievable as stated | pass |
| 28 SVG text is only mark labels and outlined region names; without `--marks` only region names | `svg_text_is_only_labels_and_region_names` | achievable as stated | pass |
| 29 guide render section uses `--marks`, worked example `class:light in:<region>`, commands exit as stated | `agent_guide_prints_doc_and_its_commands_exit_as_stated`, `agent_guide_states_required_facts` | achievable as stated | pass |
| M1 fresh agent H3 rerun with marks | fresh Sonnet agent, 2026-12-07, only `--help` and `--agent-guide`, on a copy of `campaign-test` with `map_region` `west_hall` around the west room | manual | pass: no failed command, 11 commands plus 2 image reads (H3: 11 tool calls). It found `--marks` from the guide, rendered `class:light in:west_hall`, and named three objects from the image (marks 1 and 4, and one unmarked glyph), confirming each with `show`. Marks 1–5 were legible, with no overprint among ~270 emitters |
| M2 64-mark crowded window legibility | owner, by eye | manual | pass (owner): 62 marks on the densest emitter cluster; 59 read, marks 1 and 4 covered by later labels, 16 and 61 touch as "161" |

## Tasks

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 1 | First slice: `draw` takes the selection; drawn = clipped shape shows pixels; marks, anchors, shared labels on backing boxes; per-object pixel boxes; AC 1 on the H3 scene | integrating executor | — | done |
| 2 | Window follows `in:` | integrating executor | — | done |
| 3 | `render` verb: `--marks` replaces `--descriptors`, no-selection exit 2, ceiling refusal with counts, legend in JSON and text, golden | integrating executor | 1, 2 | done |
| 4 | Remaining automated AC tests; bundle test; existing tests moved off `--descriptors` | integrating executor | 3 | done: `cargo test -p postretro-cli` 488 passed |
| 5 | Help, agent guide, changelog, `build_pipeline.md` §Read surface line, `map-editor-cli.md` render text and Drawing row | integrating executor | 3 | done; `build_pipeline.md` line and index router at landing |
| 6 | Preflight, review panel, fixes | integrating executor | 4, 5 | review rounds 1–2 fixed; `cargo test -p postretro-cli` 521 passed, clippy clean; preflight passed: fmt, clippy, `cargo test` 19,660 passed 0 failed, release check, crate graph, both reducers |
