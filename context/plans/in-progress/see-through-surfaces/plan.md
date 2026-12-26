# see-through-surfaces — plan of record

mode: resumable
status: approved
read at: c611cd973

## Resume state
- Claim: move-only commit `b95ea158a`, pushed to `origin/main` 2026-12-22 with roadmap commit `5b5939d23`. First stride: `claude/transparency-translucency-textures-52c79b`, merged as pull request 792. Second stride: `claude/see-through-movers`, from `c10f491f3`.
- Owner approved the plan in chat on 2026-12-22, delegated answers and limits included.
- Source verification: five read-only reviewers re-opened every symbol cited by Decisions, Path and `research.md` at `c611cd973`: compiler geometry, textures and classes, renderer, shots and sight, movers. The integrator re-read the split-plane walk, `BuryingBrushes`, parry's filtered cast, `SolidCells`, the NPC proposal order, the scene-alpha path and the static brush-list readers.
- Failures reported on the unchanged base too, not this build's: renderer lib `ui_md_states_the_change_gated_text_contract`, `smooth_specular_matches_the_frozen_pre_change_function`, `sh_install_cost_run_reports_a_drain_larger_than_every_earlier_one_cold`; `postretro-cli` tests do not compile on Windows (`RefusesNewFiles`); `render-cpu/src/frame_budget.rs` fails clippy.
- Every later task reruns `no_see_through_byte_identity` with `POSTRETRO_SEE_THROUGH_BASELINE_DIR` set to `target/see-through-baseline`.
- After approval every task runs through preflight and review with no per-task check-in. Stop only for a false Decision premise or a material change to a Decision or Acceptance row.

## Corrections
No false Decision premise. Claims that moved, or that Path leaves out, each with the approach:

**Compiler**
- Research §3, "one piece per tier leaf it spans", and AC 21 → a side within 1 mm of a tier split plane, but more than 0.1 mm off it, goes whole to **both** children: `classify_plane_vs_node` matches at 1e-4 m, `split_polygon` runs at `SPLIT_EPSILON` = 1e-3 m. An open leaf each side would give two coincident faces, and `emit_into_leaf` dedups within one leaf only. Below the tier, `list_piece` gives one face but breaks the tie by pocket index, not by front. Read, not run. → Task 4 first pins it with a fixture, then routes a near-parallel side whose every vertex is on the plane by its facing, in both walks, for sides of see-through brushes only. Opaque bytes stay put.
- Research §3, `BuryingBrushes::subtract` as a step every side takes → it runs only for a `BspChild::Node` subtree; an open `Leaf` passes the polygon through. → Task 4 calls it in the `Leaf` arm for see-through candidates only.
- Partition input → `partition_with_occluders` feeds one list to every pass, and `brush_assembly`, `brush_source_labels`, `brush_capture_override` and `brush_owner_digests` index by it. → Pass the full list plus a per-brush mask. Never pass a filtered list.
- Occluder readers beyond research §4 → `stamp_encode_stage.rs` buries fluid faces with every static brush: filter it. `prove_coverage` already takes `face_brushes`. `PatchSet::build` would make radiance patches no ray can hit: skip them. The probe-exclusion classifier reads every hull, harmlessly, since see-through faces are not in the tracer.
- One tree, two consumers → the bake tracer and the id-19 section come from one `build_bvh`. The section keeps see-through faces, since they draw; the bake tree drops them. The per-face flag is `brush_flag[face_brushes[f]]`, valid on both sides of the atlas cut.
- SDF bake → it reads pre-cut geometry, but the cut overwrites `face_brushes` in place (`atlas_stage.rs`). → Take the SDF face mask before the cut.
- Path, "`parse.rs` … split first" → the class pass reads side textures from `MapData` after parsing, and the switch reach reads raw hulls, so the first stride needs no edit to `parse.rs`. → No split unless a task has to extend it; then it goes first, behaviour-preserving, in its own commit.
- `materials.toml` loads after the SH gates → move the load ahead of the tree and pass it down. A second load would repeat every warning.
- Name index → built up to three times a build, and each build repeats its warnings. → Build it once and share it.
- Path, `in-progress/E26--map-cli-face-edits` → landed, in `done/`.

**Runtime**
- Path, "Forward's shader can stay as it is for cutouts" → holds for the shader. A passing cutout texel can carry alpha of 0.5 to 1, and forward and the mover pass write it to scene alpha, whose one shader reader is `screen_effects.wgsl`. → Fix it with colour-only write masks over the clear alpha of 1, or in the composite. No forward or mover shader edit, so no register screen.
- Pre-pass → its layout is group 0 only and its vertex output is `clip_position` only; a test asserts it has no fragment stage. → The cutout sweep is a second shader module with the same `@invariant` position expression, group 1 bound. It carries its own `sample_post_retro`, as six shaders do today.
- `ForwardShaded` → emissive is folded into `colour`. Glass needs it apart, to add at full strength. → The glass entry point splits it. A forward shape change needs the forward register screen, which runs only on Metal.
- Sorted-stage visibility → the camera cull's results live in GPU indirect slots. → Panes take their own CPU frustum and visible-cell test, as the planar mirror's runs do.
- Fluid units per plane do not exist → draw ranges are per volume and material. → The collector gains per-plane ranges; the reflection passes keep reading the volume list unchanged.
- Shared queries → `line_of_sight_combined` serves perception and damage (splash, the near path); `cast_ray_combined` serves hitscan and foot probes. → The rule is a caller argument, and the default stops at every class. Combat-slot scoring asks both rules.
- Rejecting inside the cast → confirmed in parry 0.31.1 source: a `TypedCompositeShape` wrapper over the `TriMesh` that maps a passed triangle to `None`, as parry's own `TriMeshWithCulling` does, driven through `CompositeShapeRef` for the ray and the ball. Safe and public.
- NPC hold (S39) → `fire_gate` runs before cooldown and range. → The shot-line test sits after the proposal closure yields an attack, and counts only while sight reads clear, so opaque walls keep counting nothing.
- `AiHost::apply_damage` → now `apply_contact_damage`, behind the allegiance gate.
- A leaving client's splash march → it can now strike bodies too, through `resolve_projectile_impact`. It uses the same cast, so fences follow. → One added test beside S19.
- `mover_shot_gates` on Windows → its path helper gave `\` paths, compared with `/` constants, so gates failed there before this build. → `surface_gates::relative` now gives `/`.
- `ShotAllegiance` → the entity-side pass predicate. The surface rule is separate, per triangle, inside the cast.
- Research §6, `level_content_digest_ignores_environment_surface_texture_and_uv` → that test covers fluid surfaces only. The digest still hashes no static texture. Task 8 bumps `FINGERPRINT_EPOCH` 4 → 5.
- AC 45, "the same shots are held as when it steps behind an opaque wall" → true of the burst in flight. An attack that comes due later counts a hold behind a pane and none behind a wall, as AC 42 and 44 ask. Meaning unchanged.
- The second, shot-line cast → skipped on a level where no static surface stops only one of shots and sight (`CollisionWorld::shots_and_sight_differ`). Sound while every mover stops both. **Task 16 must fold mover surfaces in**, or NPCs fire at a glass door on a level with no static glass.
- **Known limit:** `SolidCells` answers "wholly inside a solid" from the tree, which see-through brushes leave. Every surface still stops movement, but a body placed wholly inside a glass block thicker than itself (a teleport or spawn point) reads as open. The wire format gives the runtime no brush for a static face, so this stays a limit and a line in the docs.

**Movers (second stride)**
- `point_inside_posed_mover` also serves movement's `capsule_overlaps_mover` → restrict the winding sum on the `mover_enclosing_point` path only.
- `mover_surface_distance`, behind `exit_enclosing_movers`, casts the whole mesh → it must skip passed faces too, or they use up `MAX_HULL_EXITS`.
- Pose memo keys → settled: they fold posed geometry, not class. Dropping see-through brushes before posing re-keys them, with no epoch bump. Keep every mover in the list so indices stay aligned.
- Extraction does not know the source brush; its caller does. Number only brushes that emit a face.
- **Second stride re-read at `c10f491f3`** by three read-only reviewers (compiler and format, runtime, renderer). No false Decision premise. The bullets from here to the navmesh one are what they found:
- Research §11, "`mover_light_gate` reports from the same solid" → false. The gate reads `Pose.brushes`; `PosedSolid::new` zips the same list and filters again by bounds alone. → Hand both one filtered mover list: every mover kept, its see-through brushes dropped. Filtering one of the two misaligns them.
- A mover whose every brush is see-through → `PosedMovers::resolve` lists it `not_analysed`, reason "no brush has bounds", and an unnamed one's label moves. → Its own reason, and a label that does not depend on the filter.
- Door recognition (`partition/door_recognition.rs`) reads mover brushes and shapes cells → it reads the movers without their see-through brushes, as the light passes do. First left unfiltered: a see-through door then still split the cells at its doorway, so static faces and bounce there differed from the map with the door deleted, against AC 79, and the docs row's "cut a door seals" was not opaque doors' alone.
- Id 43's face entry is `geometry::FaceMeta`, shared with static Geometry → the mover record takes its own face type, or the static section's bytes move.
- `derive_material_ranges` merges faces across materials' neighbours and across brushes → split by class and by source brush per face, in `install`, before any merge. One index range per mover feeds depth, coverage and shadows alike; each needs its own list.
- **Cutout movers draw as cutout statics do, far fill included.** Static cutouts gained their own colour copies (`cutout_fill`) late in the first stride; `kinematic_brush.wgsl` has none, so a far gate would shimmer beside a steady fence. → A cutout copy of the mover's colour text, made as forward's is, with its pre-pass sharing the static fragment text. The opaque mover text stays byte-equal; the copies join the Mac register screen (AC 105).
- Research §11, "a blended variant per `MoverBeautyPipelines` style and output" → per style only: glass has no highlight-free output.
- The sorted pass binds groups 2 and 3 once → a mover glass run binds its own, and the run after it binds the pass's back.
- Passing is two predicates, not one → a cast filters per triangle; enclosure and the walk out of a hull filter per source brush, by whether every side stops shots. `mover_surface_distance` takes the second set.
- `point_inside_mover` serves far more of movement than `capsule_overlaps_mover` (pins, escapes, carry, agent contact) → same conclusion: only the `mover_enclosing_point` path is filtered.
- Item drops probe static geometry alone and never rest on a mover → unchanged.
- **Open PR 785 (map groups) also claims id 43 version 9 and `FINGERPRINT_EPOCH` 6**, and also drops versions 1 to 8. → It merged first (2026-12-25). Main's version 9 puts path nodes in the mover record; this branch takes id 43 **version 10** and epoch **7**. Rows and tasks that say 9 or 6 mean these.
- **Second-stride byte baseline** → main's mover, trigger and light-membership layouts moved with PR 785, so the frozen first-stride baseline no longer compares. The second stride compares with `prl-build` built from the merged main (`144f68efc`), kept in `target/see-through-baseline-main`; before the merge, task 12 passed 9 of 9 against the frozen one.
- **Promotion asks who receives a light, shadow draws ask who casts** (second-stride review). One list of mover bounds fed both, and dropping see-through movers from it left an all-glass door without its static highlight until something opaque came near. → Every present mover promotes a light, as every face still receives every light term; only a mover with an opaque brush reaches the shadow draws.
- **A mover's brushes bury none of each other's faces**, opaque or see-through, as before this brief. So the delegated answer on touching same-texture brushes holds for world brushes alone, and a glass door of two touching panes shows its joint. → The docs tell authors to build a door's pane as one brush. Its sides must stay in the section whatever is drawn, since enclosure sums a closed hull.
- `main`'s door-gap warning (merged 2026-12-25) skips a mover with any see-through brush, and says so in the docs → unchanged. A mostly opaque door with see-through trim gets no gap warning.
- **The navmesh did not block at a see-through brush** (review). An opaque wall blocks routes only by burying the floor under it, and a see-through one buries none, so research's "walkable and blocking" held for the floor and not for a wall: routes ran through full-height glass and fences. The bake now reads those brushes' hulls. A map with none keeps its navmesh bytes and its key.
- **An attack held at glass takes no attack turn** (review). The hold is counted when its turn would have come, but it starts no refresh and takes no room, so its pool fares as it would with that NPC behind a wall, and it keeps its place in line for when the shot clears. A near-path hold still spends its turn, as before the brief.
- **The sorted stage projects from the eye** (review). From world positions, two pools that only touch rounded to an overlap some 60 m from the origin, and with a pane on their joint two draws swapped on some frames.
- **Between the strides:** a mover wearing a see-through texture draws opaque, but shares the texture's sunk height map, so a cutout with a `_h` shows pits where its holes will be, and translucent `glass` with one is carved a texel deep.

## Delegated answers
- Do touching see-through brushes bury each other? — **Yes, when they wear the same texture.** A side is buried by a see-through brush whose every side wears that side's texture. A long pane built from two brushes then shows no seam. Different textures bury nothing: a fence touching glass must not take away glass that stops a shot. Opaque sides never take a see-through candidate.
- A see-through side coplanar and same-facing with an opaque face — **the opaque face wins** and the build warns, naming both textures. `emit_into_leaf` picks by content order today, so a pane could delete a wall face and leave a hole in the bake's occluders. The rule keys on the brush, so opaque-textured trim yields too.
- `glass` depth and the cut at distance — **start at 1 texel, 1 level, 32 steps, 10 m fade**, under the shallowest carve today (`metal` and `wood`, 2 texels). The cut is one half on the filtered alpha, over coverage-preserving mips. The owner tunes both by eye in the playtest.
- A pane under an SDF-shadowed light — **unshadowed by it**, through forward's existing `sdf_force_lit` path. The wall's factor would slide a shadow across the pane as the eye moves; unshadowed is wrong only in brightness, and steady. Its other light terms are unchanged.
- The author-facing term — **"Fences, Grates and Glass"** for the section; "cutout texture" and "glass texture" in the text. Neither collides with §See-Through Volumes, which is about the editor's view.

Clarifications, same meaning:
- **A strike or shot reduced to nothing by a friendly-fire row still ends the hold** (S40). It counts as a fired attack today, and a launched shot ends a hold whatever it goes on to do.
- **Class resolves by normalised name.** A fluid-only spelling that normalises to a cutout brush texture is that texture and takes its class (S12). A texture on fluids alone stays opaque (S11).

## AC-to-proof
Rows are numbered in the brief's order. Kinds:
- **unit**: a `#[test]` in the owning crate.
- **compile**: a small fixture map through `prl-build`.
- **sim**: headless sim, AI or netcode test.
- **frame**: a GPU frame test, `#[ignore]`d where it compiles a map, run here with `POSTRETRO_REQUIRE_GPU=1`.
- **baseline**: also needs task 0's artefact, and fails without it.

No row needs restatement.

| AC | Row | Proof | Status |
|---|---|---|---|
| 1 | Opaque compile byte-equal; one clear texel flips it | compile + baseline | level-compiler `no_see_through_byte_identity` (nine, baselines required), `a_texture_is_cutout_when_one_texel_falls_under_half_alpha` |
| 2 | Scripting-surface fixture parses and classes | unit, compile | level-compiler `the_authoring_example_yields_each_commented_class_and_rules_silently` |
| 3 | Partial alpha, rules on opaque, bad values warn | unit, `test-log-capture` | level-compiler `partial_alpha_without_a_hole_or_a_surface_key_warns_once_and_stays_opaque`, `a_rule_on_an_opaque_texture_warns_once_each_and_changes_nothing`, `a_bad_surface_value_reads_as_the_key_absent` |
| 4 | PNG or toml class flip: warm equals cold | compile | level-compiler `a_warm_build_after_a_png_or_toml_edit_equals_a_cold_one`, `a_class_flip_over_a_warm_cache_bakes_what_a_cold_build_does` |
| 5 | Rule edits re-bake nothing; digest moves for `shots` only | compile + unit | level-compiler `a_rule_edit_bakes_no_sidecar_and_misses_no_cache_entry`; engine `level_content_digest_follows_each_triangles_shot_rule_and_nothing_else_it_wears` |
| 6 | One PNG, two names, two keys | compile | level-compiler `identical_pixels_under_two_names_bake_by_each_names_class` |
| 7 | All-zero table; malformed tables and flag refused | unit (format, loader) | level-format `surface_class_section_refuses_*`; level-loader `load_prl_refuses_a_surface_class_table_that_does_not_fit_the_level`, `load_prl_rejects_the_no_shadow_flag_on_an_internal_bvh_node` |
| 8 | Fluid-only alpha texture stays opaque | compile | level-compiler `a_texture_no_brush_wears_is_opaque_and_unread`, `the_class_table_follows_the_texture_not_its_spelling_or_a_fluid` |
| 9 | Two spellings, one class | compile | level-compiler `every_spelling_of_a_texture_takes_its_class` |
| 10 | Cutout `switch`: holes, shot, same trigger and reach | frame + sim + unit | in parts: level-compiler `a_switch_wearing_a_cutout_keeps_its_trigger_and_passes_shots_on_every_side`; engine `free_standing_cutouts_show_the_wall_behind_their_holes_as_the_light_leaves_it` (ignored: map capture), `a_loaded_levels_collision_stops_each_line_by_the_surface_its_triangle_wears`. No one test casts a line at a switch |
| 11 | Cutout `light_area`: holes, emitter, baked light | frame + compile | level-compiler `a_see_through_panel_emits_the_polygons_an_opaque_one_does`, `a_see_through_area_light_lights_the_wall_it_faces`; the capture named at 10 |
| 12 | Author docs state the rules | unit doc-phrase gate, integrator read | xtask `docs_state_what_a_see_through_brush_does`, `level_design_shows_the_authoring_example_the_compiler_proves` |
| 13 | SDK comments, typedefs, weapon-mounts docs | unit (`committed.rs`, phrase gate) | xtask `brain_comments_say_glass_holds_an_attack_at_any_distance`, `docs_state_what_a_see_through_brush_does` |
| 14 | Build Summary lists each see-through texture | unit | level-compiler `summary_lines_name_class_source_rules_and_wearers_in_name_order` |
| 15 | Refused build bakes no texture; missing and undecodable diffuse | compile | level-compiler `a_build_an_sh_gate_refuses_has_baked_no_texture`, `a_missing_diffuse_builds_opaque_with_no_word_about_it`, `a_diffuse_that_does_not_decode_fails_in_the_material_stage` |
| 16 | Floor face under a flush brush | unit | level-compiler `a_brush_on_the_floor_buries_the_floor_under_it_only_when_opaque` |
| 17 | Water against a glass tank wall | compile + frame | level-compiler `water_against_a_pane_keeps_the_face_an_opaque_brush_hides`; engine `water_against_a_glass_tank_wall_shows_through_it` (ignored: map capture) |
| 18 | Pane in a doorway leaves a portal | compile | level-compiler `a_pane_filling_a_doorway_leaves_the_rooms_joined_by_a_portal` |
| 19 | Leak names the brush; `map leaks` writes nothing | compile + tool test | level-compiler `a_build_names_the_see_through_brush_a_leak_goes_through_and_the_gate_fails_on_it`; CLI `a_leak_through_a_see_through_brush_names_the_brush_and_its_texture` |
| 20 | Embedded part emits nothing; one face per cell | unit | level-compiler `the_part_of_a_fence_embedded_in_a_wall_shows_no_face`, `a_fence_through_a_doorway_shows_a_face_in_each_rooms_cell` |
| 21 | On or 0.5 mm off a split plane: one face, front cell | unit, after the routing fix | level-compiler `a_side_on_or_beside_a_split_plane_shows_once_in_the_cell_in_front_of_it` |
| 22 | Floor texel, probe, distance field match brush deleted | compile, per-texel and per-probe compare | level-compiler `a_grate_and_a_pane_bake_the_light_of_the_room_without_them`, `a_see_through_face_leaves_the_field_the_scene_without_it_bakes` |
| 23 | Grate texel under a static light is lit | compile | level-compiler `a_grate_and_a_pane_bake_the_light_of_the_room_without_them` |
| 24 | Light inside a grate; buried when opaque | unit | level-compiler `a_light_inside_a_grate_lights_the_room_and_inside_an_opaque_brush_none`, `a_light_inside_a_see_through_brush_is_not_buried` |
| 25 | Navmesh covers a catwalk; a path resolves | compile + sim | level-compiler `a_grate_catwalk_is_walkable_and_a_path_crosses_it` |
| 26 | Clipped pane: no coverage hole, reach cull on | compile | level-compiler `a_pane_clipped_by_a_wall_leaves_no_hole_and_the_reach_cull_on` |
| 27 | Probe captures past pane and fence; probe derivation | compile | level-compiler `a_grate_and_a_pane_bake_the_light_of_the_room_without_them`, `a_cutout_plate_derives_the_probe_an_opaque_one_does_and_a_translucent_none` |
| 28 | Oversize pane and catwalk through the atlas cut | compile + unit bucket sweep | level-compiler `an_oversize_pane_and_catwalk_are_cut_and_still_pass_light`; renderer `headless_cutout_buckets_move_to_a_second_material_bound_depth_sweep`, `level_panes_hold_each_translucent_face_alone` |
| 29 | Switch reach clamps at a pane or fence | unit | level-compiler `a_switch_reaches_a_pane_or_a_fence_and_no_further_as_it_does_an_opaque_brush` |
| 30 | Coverage share at every mip | unit | level-compiler `cutout_mips_hold_the_base_share_of_passing_texels_within_one` |
| 31 | Red bar stays red at every mip | unit | level-compiler `a_red_bar_on_clear_green_stays_red_at_every_mip` |
| 32 | Opaque sidecar key and bytes unchanged | unit + baseline digest | level-compiler `no_see_through_byte_identity`, `one_diffuse_baked_as_each_class_leaves_a_sidecar_per_class` |
| 33 | Mid-gray height map: full sink under clear texels | unit | level-compiler `a_cutouts_height_map_sinks_under_its_holes_alone` |
| 34 | Class matrix over hitscan, projectile, splash, movement, sight | sim | sim `hitscan_passes_a_fence_and_stops_at_glass_and_an_opaque_wall`, its projectile twin, `splash_reaches_past_the_surfaces_shots_pass_and_no_others`; physics `each_query_stops_only_at_the_surfaces_its_rule_names` |
| 35 | Three fences in line; glass on the line | sim | sim `hitscan_crosses_three_fences_and_stops_at_glass_anywhere_on_the_line`, its projectile twin |
| 36 | Flush grate; fence 2 cm before glass; three shot shapes | sim | sim `hitscan_stops_at_a_surface_flush_behind_a_passed_one`, its projectile twin |
| 37 | Muzzle convergence through fence and glass | sim | sim `muzzle_offset_projectile_lands_on_the_crosshair_behind_a_fence`, `projectile_whose_muzzle_is_through_glass_stops_at_the_glass` |
| 38 | Eight fence layers | sim | sim `hitscan_crosses_eight_fence_layers`, its projectile twin; physics `casts_cross_eight_fence_layers_and_reach_the_wall_behind` |
| 39 | Foot, item, grounding, vault | sim | sim `foot_over_a_grate_plants_on_the_grate_not_the_floor_beneath`, `drop_over_a_grate_rests_on_the_grate_not_the_floor_beneath`; physics `player_pressed_against_a_wall_on_a_grate_catwalk_stays_grounded`, `vault_finds_the_top_of_a_fence_as_it_does_an_opaque_block` |
| 40 | `shots = "stop"` cutout; `sight = "stop"` glass | sim | in parts: sim `hitscan_reads_an_authored_shot_rule_over_its_class`, its projectile twin, `splash_reaches_past_the_surfaces_shots_pass_and_no_others`; ai `npc_sees_a_player_past_the_surfaces_that_pass_sight`. No one test runs all four against one surface in one tick |
| 41 | NPC fires through a fence, not through glass | sim (AI) | ai `a_gunner_fires_through_a_surface_that_passes_shots_wherever_it_crosses_the_line`, `glass_on_the_eye_line_holds_the_attack_counting_once_at_any_distance` |
| 42 | One count per hold; graph row leaves | sim (AI) | ai `glass_on_the_eye_line_holds_the_attack_counting_once_at_any_distance`, `a_row_on_the_held_count_leaves_the_activity_while_the_target_is_visible` |
| 43 | No count before the attack is due; clip-timed counts | sim (AI) | ai `a_hold_counts_on_the_tick_the_attack_would_have_started`, `a_clip_timed_attack_counts_one_hold_for_each_moment_it_whiffs` |
| 44 | Opaque eye line counts nothing | sim (AI) | ai `an_opaque_wall_or_a_fence_blocking_sight_holds_fire_and_counts_nothing` |
| 45 | Mid-burst pane equals opaque wall | sim (AI) | ai `a_pane_stepping_in_mid_burst_flies_and_holds_what_an_opaque_wall_does` |
| 46 | Contact strike across pane and fence | sim (AI) | ai `a_contact_strike_is_held_at_glass_and_lands_past_a_fence` |
| 47 | Held, landed, held counts two | sim (AI) | ai `a_landed_contact_strike_ends_its_hold_so_the_next_hold_counts` |
| 48 | No spot while glass covers all; then takes one | sim (AI) | ai `an_npc_with_glass_on_every_line_takes_a_spot_and_fires_once_the_player_leaves_it` |
| 49 | `shots = "pass"` on translucent | sim + frame | sim tests of 40; ai `a_gunner_fires_through_a_surface_that_passes_shots_wherever_it_crosses_the_line`; renderer `the_wall_behind_a_pane_shows_through_by_each_texels_alpha` |
| 50 | Cutout with `sight = "stop"` | sim (AI) | ai `an_npc_behind_a_fence_that_blocks_sight_neither_sees_nor_takes_a_spot` |
| 51 | NPC still fires into a far column | sim (AI) | ai `a_gunner_seeing_over_a_barrier_past_the_near_distance_fires_into_it` |
| 52 | Host accepts through cutout, rejects through glass | sim (netcode) | netcode `client_hits_are_accepted_through_a_fence_and_refused_through_glass` |
| 53 | Host splash march through fence and glass | sim (netcode), plus the orphaned march | netcode `march_passes_a_fence_and_lands_the_blast_at_the_declared_wall`, `march_lands_the_blast_at_glass_whatever_point_the_client_declared`, `leaving_clients_march_passes_a_fence_and_lands_at_glass` |
| 54 | Parity on the shot rule | unit | engine `level_content_digest_follows_each_triangles_shot_rule_and_nothing_else_it_wears` |
| 55 | Forward budget pins unchanged | existing pins | renderer `forward_pipeline_sampled_texture_request_matches_bgl_definitions`, the pins file unedited |
| 56 | Pins for the new sweeps | unit | renderer `cutout_depth_pipeline_bindings_stay_within_device_limits`, `glass_pipeline_bindings_stay_within_device_limits` |
| 57 | Fence hole, bar and soft shadow | frame | engine `a_cutout_fence_shows_its_bars_and_the_room_behind_its_holes` and the capture named at 10 (both ignored: map captures) |
| 58 | Glossy cutout plate; glass joins no overlay | frame + unit | renderer `glossy_cutout_plate_reflects_on_its_bars_and_glass_joins_no_overlay` |
| 59 | Glossy grate over glossy floor | frame | renderer `glossy_floor_under_a_glossy_grate_keeps_its_reflection_through_the_hole` |
| 60 | Billboard in front of a pane | frame, in-crate renderer test: scene JSON carries no particles | renderer `a_billboard_before_a_pane_draws_untinted_by_it` |
| 61 | Inner walls at hole and crack edges; depth Off | frame, in-crate `PreparedCapture`: scene JSON has no Surface Depth switch | renderer `cutout_fence_cuts_the_texels_its_opaque_twin_shades_as_holes`, `cracked_glass_shows_its_cracks_inner_walls_with_surface_depth_on_alone`; engine `dev_map_grate_shows_inner_walls_in_its_holes_with_surface_depth_on_alone` (ignored: map capture) |
| 62 | Opaque `glass` flat at On and Off | frame, as 61 | renderer `opaque_glass_with_a_height_map_draws_flat`; engine `dev_map_opaque_glass_with_a_height_map_captures_alike_at_surface_depth_on_and_off` (ignored: map capture) |
| 63 | No see-through face in shadow draw ranges | unit | level-compiler `every_face_of_a_see_through_brush_leaves_the_dynamic_shadow_draws`; render-cpu `a_leaf_without_shadow_is_in_no_range_and_no_merge_spans_it` |
| 64 | Two panes, pane and water, long and short | unit order + frame | renderer `panes_in_line_blend_far_then_near_from_either_side`, `a_pane_and_water_blend_far_then_near_from_either_side`; render-cpu `long_pane_near_the_eye_draws_over_the_short_one_behind_it` |
| 65 | Railing over a pool | unit order + frame | renderer `a_railing_over_a_pool_draws_over_its_water`; render-cpu `railing_over_a_pool_draws_over_the_water_from_both_banks` |
| 66 | S37 scenes; 200 units with rings | unit order + frame | renderer `a_railing_across_a_pool_draws_over_water_with_a_nearer_pane_in_view`; render-cpu `an_order_of_two_hundred_units_with_rings_settles_and_keeps_its_buffers` |
| 67 | S38 at both angles; crossing planes | unit order + frame | renderer `a_short_pane_before_a_long_ones_end_draws_over_it_at_any_angle`; render-cpu `panes_crossing_each_others_planes_apart_settle_by_depth` |
| 68 | Tank wall and water in one plane, moving eye | unit order | renderer `a_tank_wall_and_the_water_against_it_keep_one_order_as_the_eye_moves` |
| 69 | Cutting panes and rings, still eye | unit order | renderer `panes_that_cut_through_each_other_keep_one_order_under_a_still_eye`, `a_ring_of_panes_keeps_one_order_under_a_still_eye` |
| 70 | One fluid volume captures byte-equal | frame + baseline | engine `one_fluid_volume_and_no_glass_captures_byte_equal_to_its_earlier_frame` (ignored: baselines required) |
| 71 | Pane without fluid draws; empty stage records no pass | frame + unit | renderer `a_pane_alone_opens_the_sorted_pass_and_a_frame_with_no_unit_in_view_opens_none` |
| 72 | Level change queues only the new level | unit | renderer `a_new_level_queues_only_its_own_units_on_its_first_frame` |
| 73 | Reflection passes' draws unchanged by a pane | unit draw-list compare | renderer `a_pane_over_a_pool_changes_no_reflection` |
| 74 | Wall shows by alpha; highlight and glow full strength | frame | renderer `the_wall_behind_a_pane_shows_through_by_each_texels_alpha`, `a_clear_texels_highlight_and_glow_keep_their_full_strength` |
| 75 | Final alpha opaque | frame | renderer `cutout_bars_of_partial_alpha_leave_the_frame_opaque`, `resolved_frame_is_opaque_whatever_alpha_the_scene_holds` |
| 76 | Planar fence with holes; no pane in any reflection | frame | renderer `waterside_fence_reflects_with_its_holes`, `a_pane_over_a_pool_changes_no_reflection`, `a_pane_over_a_glossy_floor_is_absent_from_its_reflection` |
| 77 | First stride: mover warns, draws opaque, stops all | compile + sim + frame | level-compiler `a_mover_wearing_a_see_through_texture_builds_with_one_warning_naming_it`; renderer `mover_wearing_a_see_through_texture_draws_opaque`; sim `a_mover_between_two_fences_stops_shots_and_sight` (a mover's collider carries no texture); xtask `docs_state_what_a_see_through_brush_does` |
| 78 | See-through door seals no portal | compile + frame | level-compiler `a_cutout_gate_seals_no_portal_and_passes_a_shot_shut_and_mid_travel`, `the_same_gate_retextured_opaque_seals_the_doorway_and_stops_a_shot`, `a_gate_with_a_glass_panel_seals_the_doorway_only_behind_its_opaque_frame`, `a_door_cuts_cells_by_its_opaque_brushes_alone`; engine `the_room_behind_a_shut_see_through_gate_draws_and_an_opaque_gate_hides_it` (ignored: map capture) |
| 79 | Probe behind a see-through door | compile | level-compiler `a_see_through_door_bakes_the_mover_light_of_the_rooms_without_it`, `a_level_whose_one_mover_is_glass_holds_no_mover_light`, `a_glass_panel_in_an_opaque_frame_blocks_no_light_beside_it` |
| 80 | Door class flip: warm equals cold | compile | level-compiler `flipping_a_doors_class_over_a_warm_cache_bakes_what_a_cold_build_does` |
| 81 | No see-through mover face in shadow draws | unit + frame | renderer `a_see_through_mover_brush_is_in_no_lights_shadow_draws`, `only_the_opaque_frame_of_a_mixed_mover_casts`, `a_see_through_mover_alone_promotes_the_static_light_on_it_and_casts_nothing` |
| 82 | Cutout gate captures, docked and mid-travel | frame, forced travel | renderer `a_gate_shows_its_bars_and_the_wall_through_its_holes_docked_and_mid_travel`, `a_gate_draws_as_a_fence_in_its_place_does_near_and_far`, `a_waterside_gate_reflects_with_its_holes_docked_and_mid_travel`, `a_glass_door_is_in_no_reflection_docked_or_mid_travel` |
| 83 | Ghosts of gate, glass door, opaque mover | frame | renderer `a_gates_ghost_shows_the_wall_through_its_holes_in_both_modes`, `a_glass_doors_ghost_covers_every_pixel_an_opaque_doors_does`, `an_opaque_movers_ghost_draws_as_it_does_with_the_gate_deleted` |
| 84 | Glass door against pane and water | unit order + frame | renderer `a_glass_door_and_a_pane_blend_far_then_near_docked_and_mid_travel`, `a_glass_door_and_water_blend_far_then_near_docked_and_mid_travel`, `after_a_restart_a_glass_door_sorts_where_it_docks` |
| 85 | Short door across a longer pane | unit order + frame | renderer `a_short_door_sliding_across_a_long_pane_keeps_its_side_all_the_way` |
| 86 | Gate passes, glass door stops, on every peer | sim | sim `hitscan_passes_a_gate_whose_surface_passes_shots_and_stops_at_the_others`, `projectile_passes_a_cutout_gate_and_stops_at_a_glass_door_still_or_rising`, `client_predicted_projectile_passes_a_cutout_gate_and_stops_at_a_glass_door`, `splash_reaches_past_a_cutout_gate_and_not_past_a_glass_door_still_or_rising`; netcode `client_hitscan_declares_the_target_past_a_gate_and_a_world_contact_at_a_glass_door`, `march_flies_on_through_a_gate_shut_or_closing_over_it_and_stops_at_a_glass_door` |
| 87 | Movement, nav link, foot on a cutout lift | sim | physics `a_body_meets_a_see_through_door_as_it_meets_a_solid_one`; sim `a_closed_see_through_door_gates_its_links_and_an_open_one_does_not`, `an_agent_walking_at_a_closed_see_through_door_stops_at_it`, `foot_over_a_see_through_lift_plants_on_the_lift_not_the_floor_beneath` |
| 88 | Fence, gate, fence in line | sim | sim `hitscan_crosses_a_fence_a_gate_and_a_second_fence_to_the_target_or_the_wall`, `projectile_crosses_a_fence_a_gate_and_a_second_fence_to_the_target_or_the_wall` |
| 89 | Gate or glass door closing over a shot or blast | sim | sim `projectile_a_gate_closes_over_flies_on_and_a_door_that_stops_shots_strikes_it`, `blast_inside_a_gate_reaches_both_sides_and_one_inside_a_door_only_its_own`; netcode `march_flies_on_through_a_gate_shut_or_closing_over_it_and_stops_at_a_glass_door`, `march_blast_declared_inside_a_gate_reaches_both_sides_of_it` |
| 90 | Infill and frame enclosure; launch-distance sweep | sim | sim `one_door_strikes_by_its_frame_and_lets_a_shot_fly_on_through_its_infill`, `projectile_fired_square_through_a_gate_passes_from_every_launch_distance`, `projectile_that_enters_by_a_cutout_face_stops_at_the_opaque_edge_it_meets`, `projectile_crossing_an_infill_at_a_slant_stops_at_the_frame_face_beside_it`; physics `a_panelled_door_encloses_by_the_brush_at_the_point`; netcode `march_is_struck_inside_a_doors_frame_and_flies_on_inside_its_infill` |
| 91 | Frame, cutout and glass panels on one door | sim + unit + frame | renderer `a_door_of_three_classes_draws_each_panel_as_that_panel_alone`, `only_the_opaque_frame_of_a_mixed_mover_casts`; sim `hitscan_stops_at_a_doors_frame_and_glass_and_passes_its_cutout_panel`; physics `one_door_answers_shots_and_sight_by_the_brush_they_meet` |
| 92 | NPC at gate and glass door | sim (AI) | ai `npc_sees_through_a_shut_gate_only_where_its_surface_passes_sight`, `a_gunner_fires_through_a_shut_gate_that_passes_shots`, `a_shut_glass_door_holds_the_attack_counting_once_until_it_opens`, `an_npc_with_a_shut_glass_door_on_every_line_takes_a_spot_and_fires_once_it_opens`, `a_glass_door_shutting_mid_burst_flies_and_holds_what_an_opaque_door_does` |
| 93 | Mover shot-rule parity | unit | engine `level_content_digest_follows_each_mover_triangles_shot_rule_and_nothing_else_it_wears`, not yet run |
| 94 | Host validation still ignores movers | sim (netcode) | netcode `a_hit_declared_through_a_door_the_host_has_closed_is_accepted_whatever_it_wears` |
| 95 | First-stride mover level refused; brush order checked | unit | level-format `refuses_every_other_version_and_names_a_recompile`, `source_brushes_start_at_zero_and_repeat_or_step_by_one`; level-loader `load_prl_refuses_an_older_kinematic_geometry_and_names_a_recompile`, `load_prl_refuses_a_mover_whose_source_brushes_skip_one_and_names_a_recompile` |
| 96 | Opaque `glass` mover flat | frame | engine `dev_map_mover_in_opaque_glass_captures_alike_at_surface_depth_on_and_off` (ignored: map capture) |
| 97 | Mover pipeline pins | unit | renderer `see_through_mover_bindings_stay_within_device_limits` |
| 98 | Mover docs | unit phrase gate, integrator read | xtask `docs_state_what_a_see_through_brush_does`, `docs_and_comments_no_longer_call_every_mover_opaque`, not yet rerun on the final text |
| 99 | Playtest the fixture | owner, in-engine | look approved by the owner on Windows; the rest deferred |
| 100 | Co-op at latency: fences and glass | owner, Windows PC and Mac | deferred by the owner past the merge |
| 101 | GPU time, eight fence layers and a glass wall | measure, both machines | measured on both, below |
| 102 | CPU time to order 200 units | measure, both machines | measured on both, below |
| 103 | Class pass time, cold and warm | measure, largest fixture map | measured on Windows, below |
| 104 | Register screens and `Off` re-measure | Mac: every register screen is Metal-only | done, below: no cliff crossed, `Off` cheaper than `main` |
| 105 | Second stride: mover screen and re-measure | Mac | manual |
| 106 | Second stride: playtest and co-op | owner | manual |
| 107 | Second stride: GPU time, gates and doors | measure, both machines | manual, report only |

## Resume here

The first stride is built, merged with `main` and reviewed, with its Mac numbers taken: the AC table names each row's proof. The owner looked at it in motion on the Windows PC, approved how it looks, and gave the word to land on 2026-12-24. The second stride (tasks 12 to 17) is under way on `claude/see-through-movers`.

- Deferred by the owner past this merge: the co-op playtest (AC 100) and what is left of the playtest checklist (AC 99).
- The owner asked during the playtest for a longer Surface Depth range, then for named levels: Off, Low, Medium, High (default), Very High and Ultra, at 1, 1.5, 2.5, 4.5 and 7.5 times each material's fade distance. It is built, outside this brief's rows. The High default is open: far, fine texture picks up dark specks past 1, and at Very High and Ultra regular tile on a far wall turns into curved bands. The owner has yet to judge either in motion. If they bother, start the LOD fade earlier rather than shorten the range; that is a shader edit and needs the Mac register screen.
- Cutout and translucent textures have no distance fade, at any level: `TextureMaterial::surface_depth` gives them a fade distance no view reaches, so only the LOD fade flattens them. The owner saw holes pop on the catwalk. Fading relief slides a hole's walls aside, so a whole hole opens at once, at a distance that varies with gap, depth and slant. Holes that open a few metres ahead as you walk are the walls themselves, not a fade; a shallower `grate` carve or wider holes would move that.
- The owner then cut the levels to three, which replaces the two bullets above where they differ: Off, Low (default) and High, at 3 and 10 times each material's fade distance. Measured on the GTX 1660 Super at 1080p, the march costs up to 0.9 ms of frame GPU time, and reach past 2.5 times adds almost nothing to that, so the levels between saved little. 10 times is past the longest reach measured, 7.5. The aliasing above is still open, and High shows the most of it. A saved `"on"` loads as Low. Translucent textures follow the level again, glass from its 10 m; only cutouts have no distance fade.
- The owner then cut the levels to Off and On (default), which replaces the levels in the bullets above: On is the old High, 10 times each material's fade distance. Measured 2026-12-24 on the Radeon Pro 5300M: at Resolution Third, Off to High is about 0.3 ms, and no reach between them saves more than about 0.1 ms; at native, 2560x1440, High averages 0.15 ms over Low and Low 1.8 ms over Off. Most of the cost is in surfaces a few metres away, which no reach skips. A saved `"low"` or `"high"` loads as On. The owner has seen On in motion and approves it, which closes the aliasing above.
- `POSTRETRO_SEE_THROUGH_BASELINE_DIR` is `target/see-through-baseline` for the water capture (AC 70) and `target/see-through-baseline-main` for the second stride's byte identity. Never delete either: they hold the pre-change baselines.

## Tasks
The integrating executor owns every commit, shared contract, Cargo run and this file. Workers get the whole brief, `research.md`, this plan and the routed docs; they self-review once and neither commit nor edit `plan.md`. One Cargo or bake job at a time; edit-only workers may overlap, in their own worktree when their crates sit under the active worker's. Task 8 is written that way beside task 3, then merged and tested here.

### First stride

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 0 | Baselines from the unmodified build, before any engine edit: a compiled map's section bytes, an opaque sidecar's key and bytes, a capture of a one-fluid-volume map on this machine. Record the commit, commands and digests | integrating executor | — | done: eight maps, one water frame, 20 opaque sidecars. Digests and commands in `baselines.md` |
| 1 | The brief's first slice: one cutout fence brush between two sealed rooms, compiled non-solid with charted faces and drawn through the alpha-tested pre-pass. Carries only what that needs: class from alpha, id 64, the partition mask, the cutout sweep. Falsifies face emission outside the tree | one worker | 0 | done: premise holds, 2 charted faces from a brush outside the tree, rooms joined by a portal. `see_through_compile` 2, `no_see_through_byte_identity` 8 maps, `mover_bounded_bake_goldens` 2, `capture_see_through` 1 passed; frame viewed |
| 2 | Class pass in full: `materials.toml` keys and load order, class by normalised name, memo, warnings, fluid-only names, leak-only mode, every table refusal, Build Summary (AC 2, 3, 7–9, 14, 15) | one worker | 1 | done: `surface_class_compile` 6, `leaks_cli` 5, `surface_classes` and `materials_toml` unit tests, loader refusals 3 passed; eight baseline maps identical. The alpha memo is cache stage `diffuse_alpha`. AC 7's BVH flag clause waits for the flag, in task 5 |
| 3 | Mips and sidecar: alpha-weighted colour, coverage, class in the key, sunk height (AC 1, 4–6, 30–33). `prm::STAGE_VERSION` stays; model and sprite callers pass no class | one worker | 2 | done: `no_see_through_byte_identity` 9 (eight maps, sidecar keys and bytes included), `surface_class_compile` 8, mip and height unit tests 94, bundle key 16 passed; mip sheets viewed. Mips cut at stored alpha over 127, so the draw's cut is one half. AC 5's digest half is task 8's |
| 4 | Projection: near-plane routing, coplanar winner, same-texture burying, fluid burial, leak naming with `postretro map leaks`, buried lights, switch reach (AC 16–21, 24, 29) | one worker | 2 | done: `prl-build` units 3468, lib 428, `leaks_cli` 6, `see_through_compile` 4, `surface_class_compile` 8, `map_leaks` 10, `mover_bounded_bake_goldens` 2, `no_see_through_byte_identity` 9 passed; three mutations (routing, coplanar winner, same-texture burying) each turned their tests red. AC 17's frame half is task 7's. The `leaks` help pins pass, now that the CLI's unit tests compile on Windows (`9d0eb44c5`) |
| 5 | Light passes: filtered bake tree and `TRACER_EPOCH`, distance field, coverage proof, bounce, reflection capture, atlas cut, the no-shadow flag and shadow reach (AC 7's flag clause, 11, 22, 23, 25–28, 63) | one worker | 4 | done: `prl-build` units 3480, lib 429, `see_through_light_compile` 8, `mover_bounded_bake_goldens` 2, `no_see_through_byte_identity` 9, level-format 941, level-loader 457, render-cpu 1136 passed; three mutations (bake tree, keys, reflection exclusion) each turned their tests red. AC 24 now also proven in baked light. The class-flip cache test proves warm equals cold; the digest unit test alone isolates the flag |
| 6 | Cutouts in full: the march in the pre-pass, scene alpha, planar mirror, glossy floor, pins (AC 10, 55–59, 61, 62, 75, 76) | one worker | 3, 5 | done, with AC 77's frame half: renderer lib 1,899 passed and the 3 known failures alone, GPU proofs 13, engine captures 4, `no_see_through_byte_identity` 9; frames viewed. Fence matches its opaque twin pixel for pixel at three views, Surface Depth on and off. Four mutations (pre-pass alpha, floor cut, mirror depth, scene alpha) each turned their tests red. Cracked glass in 61 and the pane half of 76 are task 7's. Mac register screen outstanding |
| 7 | Sorted stage: ordering as a pure `render-cpu` module, fluid units per plane, then the glass pipelines and stage gate (AC 17, 60, 64–74) | ordering, then pipelines | 6 | done, with cracked glass for AC 61 and the pane half of AC 76: renderer lib 1,928 passed and the 3 known failures alone, render-cpu 1,156 and one test added since, engine 3,496, engine captures 4 with the water frame byte-equal, in-crate captures 6, `no_see_through_byte_identity` 9; frames viewed. Seven mutations (ring order, nearer unit, flush pairs, units per plane, alpha with mirror, pre-pass depth, hidden cells with SDF shadow) each turned their tests red; flush pairs had no test until then. The sort has its own CPU stage, `rec_see_through_sort`, for AC 102. `draw_indirect_subset` is pinned at 8 calls, from 7. A frame with every fluid out of view records neither the reflection pass nor the fluid pass. Mac register screen of `fs_glass` outstanding |
| 8 | Shot and sight rules: per-triangle bits, filtered casts, every call site by rule, host validation, march, digest, `mover_shot_gates` (AC 34–40, 49, 52–54) | one worker | 2 | done: lib suites physics 570, sim 2500, ai 716, netcode 1480, xtask 112, engine digest and movers 83 passed; three mutations of the rule, the filter and the digest each turn their own tests red. Opaque levels cast at the same speed; a filtered ray costs about 40 ns more, a ball nothing measurable; no cast allocates. `FINGERPRINT_EPOCH` is 5. The NPC half of AC 49 is task 9's |
| 9 | NPC holds: debounced shot line, counting, contact strikes ending holds, slot scoring (AC 41–48, 50, 51, and an NPC firing through `shots = "pass"` glass for 49) | one worker | 8 | done: ai 735, physics 571, sim 2502, sim integration 20, xtask 112, `map_leaks` 10, `no_see_through_byte_identity` 9 passed; seven mutations (debounce, per-tick counting, landed strike, refused start, scoring by sight alone, by the shot line alone, skip always on) each turned their tests red |
| 10 | First-stride mover warning, author docs, SDK comments and typedefs (AC 12, 13, 77). The warning for an unreadable `materials.toml` names glow strengths only; it must name classes and rules too | one worker | 7, 9 | done: sim 2,503, scripting-core 1,287, ai 735, cli 960, xtask 116, compiler units 103, `surface_class_compile` 9, `no_see_through_byte_identity` 9 passed; the warning removed turned its test red. Every doc claim about glass read against the code; typedefs regenerated. The docs name the fence reflection tiers, and `leaks` naming see-through brushes nearest the seed first |
| 11 | Playtest fixture map, AC audit, co-op build for two machines, measurements (AC 99–104). The co-op playtest is offered as soon as task 9 lands, not held for the end | integrating executor | 10 | map and this PC's measurements done: five maps compile sealed, 19 views of the eight stations captured and viewed, 20 tool tests passed. Captures carry no dynamic light, so the two lamps were viewed in a throwaway bake as fixed lights of the same strength: the wall throws a shadow, the fence none. Headless runs load no weapons, so stations 7 and 8 wait for the playtest. AC audit of rows 1–77 done: every row had a test, and the clauses none pinned now have one (switch reach at a real pane and fence, a cutout switch, collision built from a level, glass that passes shots, glass pipeline counts, a translucent mover, reflection draws, Surface Depth off, water seen from below). A see-through mover stopping shots and sight stays untested end to end: movers carry no surface rule yet. Outstanding: both playtests, the Mac measurements and register screens |

Then `/preflight`, `/review-panel`, fixes, report. The first stride merges on its own and the brief stays in progress.

### Second stride

| # | Task | Owner | Depends on | Status |
|---|---|---|---|---|
| 12 | The brief's second first slice: a cutout gate that seals no portal and passes a shot mid-travel. Carries id 43 version 9 with its source brush, and drops versions 1 to 8 with their tests | one worker | first stride merged | done: premise holds. A compiled cutout gate seals no portal and passes shots and sight shut and mid-travel; retextured opaque it does neither. level-format 928, level-loader 457, physics 634, compiler lib 463 and bin 3,543, sim 2,616, ai 755, render-cpu 1,266, `see_through_compile` 9, engine movers 119 passed; ten mutations each turned their test red. `no_see_through_byte_identity` 9 on `main` as branched and 9 after, id 43 alone allowed to differ, by its version and one `u32` a face. `mover_bounded_bake_goldens` hashes whole levels, so its five pins were recaptured, after the old ones passed with id 43 written in version 8's layout. A projectile whose step begins inside a gate is still struck there, until task 15 |
| 13 | Mover light: probe channel, light gate, dynamic shadow ranges (AC 79–81, 91) | one worker | 12 | done, its shadow half with task 14's renderer run: `prl-build` units 3,599, lib 475, `see_through_compile` 9, `see_through_light_compile` 13, `no_see_through_byte_identity` 9 against `target/see-through-baseline-main`, sim typedefs 63, xtask gates 18 passed. `mover_bounded_bake_goldens`: five pins recaptured, after the old ones passed with id 43 written in version 9's layout. Mutations (pose keys on bounds alone, unfiltered door recognition, unfiltered gate, labels from the filtered list) each turned a test red |
| 14 | Mover draw: cutout sweep, glass in the sorted stage, mirror, ghosts, pins (AC 78, 82–85, 96, 97) | one worker | 13 | done: renderer lib 2,184 passed and one known Windows failure alone (`production_lands_bounded_and_never_waits`), engine captures 5 with the water frame byte-equal, in-crate captures 3, renderer clippy clean; frames viewed. Thirteen mutations (cutout depth order, holes in the opaque depth sweep, groups after a glass door, sorting at rest, alpha over highlight and glow, each ghost's cut, glass depth, unfiltered shadow draws, promotion by casters alone, an encoder off the frame) each turned a test red. A gate matches a fence in its place pixel for pixel under the ambient floor; a fence also takes its lightmap, which no mover has. Mac register screen of the new mover shader copies outstanding |
| 15 | Enclosure per brush, splash exit walk, host march, movement unchanged (AC 86–90, 94) | one worker | 12 | done: physics 644, sim 2,647 and its integration tests 6, netcode 1,527 passed. Seven mutations (enclosure over the whole mesh, and per triangle; the exit walk over the whole mesh, and per triangle; a body inside a mover read by the shot rule; the march without enclosure; body, foot and agent sweeps by the shot rule) each turned a test red |
| 16 | NPC (`shots_and_sight_differ` takes mover surfaces), mover digest, refusals, docs (AC 92, 93, 95, 98) | one worker | 14, 15 | ai 762, level-format 940, level-loader 459 passed. Three mutations (the mover half of `shots_and_sight_differ` dropped, the flag always on, the source-brush gap check off) each turned a test red. The digest and docs gates wait for the engine and xtask run |
| 17 | AC audit, playtest build, measurements, Mac screens (AC 105–107) | integrating executor | 16 | |

## Measurements
Report only; no row sets a limit. Windows PC: GTX 1660 Super, Vulkan, `profiling` profile, 1920 × 1080, reflection quality `high`, 120 warm-up frames and 960 samples. Poses are in `content/dev/maps/see-through-perf.README.md`. Each view was run twice; means in ms, see-through against its opaque twin.

| AC | View | Stage | See-through | Opaque |
|---|---|---|---|---|
| 101 | `see-through-perf` | GPU depth pre-pass | 0.17, 0.17 | 0.04, 0.04 |
| 101 | `see-through-perf` | GPU forward | 3.16, 3.19 | 2.03, 2.03 |
| 101 | `see-through-perf` | GPU sorted stage | 0.03, 0.03 | no pass |
| 102 | `see-through-units` | CPU ordering, 200 units | 0.25, 0.25 | 0.06, 0.06 (72 water planes) |
| 102 | `see-through-units` | CPU recording the pass | 0.02, 0.02 | 0.01, 0.01 |

- **AC 101:** the eight fences and the pane add 1.3 ms. The twin's first layer hides the room, so this is the cost against a solid wall.
- **AC 102:** 2.8 times the units take 4.4 times as long, so ordering grows faster than the units in view. Measured after the review's screen-box reject; 0.89 ms before it.
- **AC 103:** the class pass takes 518 ms on an empty stage cache and 34 to 39 ms warm on `stress-env-volumes`, the largest fixture map; 238 and 20 ms on `campaign-test`. `dev` profile, files already in the system's cache.

Mac: Radeon Pro 5300M, Metal, same views and settings, on the merge with `main` at `90ff03062`, 2026-12-24. GPU times come from Metal System Traces of the captures: medians a frame, overlapping time counted once, for the pass that started first.

| AC | View | Stage | See-through | Opaque |
|---|---|---|---|---|
| 101 | `see-through-perf` | GPU depth pre-pass | 0.36, 0.37 | 0.09, 0.08 |
| 101 | `see-through-perf` | GPU forward | 5.81, 5.85 | 5.15, 4.93 |
| 101 | `see-through-perf` | GPU sorted stage | 0.07, 0.07 | no pass |
| 102 | `see-through-units` | CPU ordering, 200 units | 0.28 | 0.07 |
| 102 | `see-through-units` | CPU recording the pass | 0.02 | 0.01 |

- **AC 104, register screens:** no entry crossed 128 VGPRs. Every count is in `tools/metal_register_screen/README.md`. The smooth mover rose from 119 to 126, inside the same occupancy tier.
- **AC 104, `Off` re-measure:** against `main` at `90ff03062`, both forced to `Off`, two `campaign-test` views. World forward fell from 7.8 and 8.2 ms to 6.5 and 6.9 in an open view; the mover pass from 6.3 and 6.1 to 5.9 and 5.7 with a door filling most of the frame. The saving is the probe lookup's, not Surface Depth's.

## Numbers claimed
Checked free at `c611cd973`: PRL section 64, KinematicGeometry version 9 (now 10, above main's 9), BVH node flag bit 1. Constants that move: `TRACER_EPOCH` 8 → 9 (task 5), `FINGERPRINT_EPOCH` 4 → 5 (task 8), then 7 with the mover digest (task 16), above main's 6. `WIRE_VERSION` moves only if a record changes: this stride changes none, and `main` took it to 51. Recheck each against `main` before using it. Rechecked at the merge with `90ff03062`: no number is claimed twice.
