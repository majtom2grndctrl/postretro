# shadows-through-cutouts — research

Source read at dd5dde1b6 and, where `living-sky` changed it, again at c8bcf3137. The live experiment (`live-findings.md`, pictures and code on `claude/spike-cutout-shadows`) was built and run; nothing else here was. **[inferred]** marks reasoning; the rest was read in source.

## 1. Live shadows

- **One list, two kinds of light.** `ShadowReachIndex::new` drops leaves flagged `BVH_NODE_FLAG_NO_SHADOW`, then merges each cell's ranges across materials. Every world fill reads it through `ShadowWorldDraws::record`. The call sites in `renderer_dynamic_shadow_passes.rs` know the kind (`RegionWorld::{Promoted, Dynamic, Live}`); the index does not.
- **Who reads promoted world depth.** Only `kinematic_brush.wgsl` and `skinned_mesh.wgsl`, through `sample_*_shadow_with_static`. `forward.wgsl` reads the live pool, entity depth alone, and subtracts it from baked light by the shadow mask.
- **Promotion blend.** A character takes `1 − w` of baked direct probe light plus `w` of the live light. `direct_sh_compose.wgsl` writes base minus delta × `w`. With fences in promoted depth and not in probes, the light's direct part falls, on average, by the texture's solid share as `w` rises **[inferred]**. By texel count the dev fence, grate and lattice textures are 61% solid and the 64-texel metal mesh 45%.
- **Pipelines.** World and mover depth are position-only, no fragment stage, back faces culled, bias 2 and slope 1.5. Spot and cube share them. `WorldVertex` holds the texture coordinate at offset 12, already in the bound buffer. No material group is bound.
- **Movers.** `record_kinematic_movers` culls by box and draws every survivor every frame. No test for *nothing moved* exists. A skip would need the last-drawn casters and light per slot or face, and skinned casters share the layer.
- **Promotion by a see-through mover** already works; it casts nothing. `a_see_through_mover_alone_promotes_the_static_light_on_it_and_casts_nothing`.
- **Fog** reads the live spot pool with one unfiltered load. `collect_fog_spot_lights` skips promoted lights, so only a dynamic spot can throw beams.
- **Weak lights.** `select_entity_shadow_lights` keeps a static light out of promotion under half the intensity of the map's brightest (`entity_shadow_min_intensity_ratio`), under 4 m of range (`entity_shadow_min_range`), or when it is a spot aimed into its own mount. At run time `BRIGHTNESS_SUPPRESSION_THRESHOLD` (0.01) denies a slot to a faded light. The cuts cover steady static lights only: an animated one is a candidate through `AnimatedBakedShadowCandidate`, with no cut for intensity, range or mounting. A `_bake_only` lamp never reaches the run time, so it marks a static fence round it and not a gate. Static highlights have no intensity cut: a surface's four mask owners decide them.
- **Shared sides.** A world fence of one texture all over buries the sides of its neighbours that wear it too (`Buries::Wearing`); a fence of several textures buries none. `extract_kinematic_mover_geometry` keeps every side of a mover.
- **Camera cut.** `depth_prepass_cutout.wgsl` marches relief and fills far holes, both by eye position. It is the wrong text to share with a shadow pass.
- **Fixed costs.** 48 spot layers, 6 cubes, 8 promoted spots, 2 promoted cubes.

### Pattern size
A bar's width in shadow texels is set at the bar, by its distance from the light. The receiver behind it only magnifies the result **[inferred]**:

| Live light | Shadow texel 5 m from the light | At 10 m |
|---|---|---|
| Point, 512² | 20 mm | 39 mm |
| Spot, 60° cone, 1024² | 5.6 mm | 11 mm |
| Spot, 90° cone, 1024² | 10 mm | 20 mm |

Measured, with both sides drawn: a bar of 3.4 texels or more keeps a fully dark core, one of 2 to 3 is soft, and one under 1.5 breaks up. Four texels is safe: 1.6 cm of bar per metre from a point light, 0.5 cm per metre from a 60° spot at high shadow quality. So a 5 cm bar holds to about 3 m and 10 m.

### Baked blur
A light of radius `r` blurs a bar's edge over `2r × (wall behind fence ÷ light to fence)` on the wall. Divided back to the fence, bars closer together than `2r × (wall behind fence ÷ light to wall)` melt into an even grey **[inferred]**. At the default 0.25 m radius:

| Scene | Light to fence | Light to wall | Spacing that melts, at the fence |
|---|---|---|---|
| Caged lamp | 0.3 m | 3 m | 0.45 m |
| Grate before a spot | 2 m | 6 m | 0.33 m |
| Fence near a wall | 2 m | 3 m | 0.17 m |

At `_light_size 0` the edge is about one lightmap texel wide.

## 2. Baked light

**Who traces.** Surface tracers, which gain fences:

| Tracer | Call |
|---|---|
| Lightmap and shadow mask partitions | `chart_walk.rs`, `segment_clear_remembering`, shadow closures |
| Tile skip | `shaft_cull.rs`, its own traversal |
| Shadow mask estimate | `shadowmask_bake/estimate.rs`; its memo walks the tree too |
| Animated weight maps | `face_bake.rs`, `segment_clear` |

Everything else keeps today's tree: probe direct light, area-light probes, bounce and patch layers, probe depth, scatter, mover light gate and probe channel, entity-shadow selection, chunk light lists. A light list that ignores a fence lists a light more often than needed, never less. Reflection captures read the lightmap for static light and trace only SDF lights **[inferred from `reflection_probes/shading.rs`]**.

**Keys today**

| Consumer | Texture shifted | Holes edited |
|---|---|---|
| Lightmap light keys and partitions, then section and shadow mask through layer hashes | stale | stale |
| Shadow mask estimate | stale | stale |
| Animated weight maps, per face and light | stale | stale |

The animated weight maps' section key does fold texture coordinates, so a shift is a cache miss there. The section then re-packs from the per-face entries, which still hit stale **[inferred]**.

- `StableFaceId` folds the side's polygon, the face's corners, the texture *name* and an occurrence number.
- Warm diffs compare triangle id sets (`reach_geometry.rs`). A key change alone would find no changed triangle and serve the baseline.
- `StableFaceId::showing_sky` is the precedent for a change that keys and diffs both see: it re-hashes the variant part, which leaves ray seeds alone.
- Probe keys leave the texture out by design (`occluder_digest`: occluders "never read a texture"). If the owner takes dimmed probes, that stops being true, and those keys must fold the share. Rounded to quarters, an edit inside a step would then keep every probe entry; tracing itself is no faster **[inferred]**. So rounding is not worth an experiment: choose it on paper if dimming wins. Bounce keys already hold every texture's mean colour (`BounceMaterials::fold_key`), so a recoloured fence re-bakes bounce and gets the same bytes **[inferred: fences emit no bounce patches]**.

**Coverage proof.** `occluding_faces()` serves the proof and ray-side code alike (`reach_geometry.rs`, `light_reach.rs`). The reach cull needs every face the proof relies on to be in the traced set. Extra blockers only darken, so fences in the trace and not in the proof stay sound **[inferred]**.

**Early answers.** `texel_footprint.rs`: `FOOTPRINT_PROBES` is 9, a centre and a ring of 8 at 0.6 texel, and its comment names strips under 0.4 texel as able to slip between. Embedded-emitter lights already skip the all-clear exit. A full set is 32 rays by default (`DEFAULT_AREA_SAMPLE_COUNT`).

**Under a sun.** `ShaftCull::new` returns `None` for a directional light, so nothing says which sun texels a fence can shade. Without a test of its own, a single fence would send every lit sun texel of the map from 9 rays to the full set **[inferred]**.

**Texel-step detector.** Warns when two neighbours differ by more than 0.95. Its cone-filter argument says no occluder pattern exceeds 0.78, plus a sampling margin. That should hold for bars; it is a row because nobody has run it.

**When alpha exists.** The class pass decodes each diffuse and keeps one byte. SH gates trace before materials bake. Surface tracers run after both.

## 3. Glass and probe light

- Dev glass textures average 31 to 38% alpha, so one pane would take about a third of the light **[inferred]**.
- Baked dimming costs no frame time. It breaks a promise shadow rays make today: an answer is yes or no, and a dimmed ray needs a fraction.
- Live dimming needs a second value beside depth in every shadow map, read by every receiver. Forward's fragment stage and the mover shader have no room to spare (`rendering_pipeline.md` §7.3, §10).
- `resource_management.md` §4.8 keeps mover brushes with see-through sides out of the mover probe channel. `PosedSolid` answers a start inside a brush from its half-spaces, which knows no holes.
- **Averaged holes.** One lookup over a ray's footprint could replace many yes-or-no rays. With only the sides that face the light blocking, a ray meets one holed side per brush, so averages no longer count a fence's bars twice. What is left against it is the fraction a ray must carry **[inferred]**.

## 4. Outside practice

- **Shadow maps.** Shipped engines clip in the shadow pass at the surface's own threshold: Unity HDRP (default 0.5, with a separate shadow threshold on offer), Unreal masked materials, Godot alpha scissor. No source tested point-sampled art under a small filter.
- **Smaller mips** lose coverage under a fixed cut (Castaño; Wyman and McGuire). Reading the base level avoids that and leaves plain undersampling. If thin bars break up too soon, shadow-only mips that keep the most solid texel hold them, at the price of fatter bars.
- **Hashed alpha** (Wyman and McGuire 2017) keeps coverage and adds noise that needs temporal smoothing. A search shows US application 20180158233 naming both authors; its status was not checked.
- **Bakers.** ericw-tools filters fence textures by name, in a separate geometry set, so solid faces pay nothing. VRAD and q3map2 make it opt-in. No source gives a CPU bake cost.
- **Per-triangle solid, clear or mixed** follows VRAD's opaque flag and GPU opacity micromaps. The CPU form here is a synthesis, not a published recipe.

## 5. What states the old rule

Rewrite, do not delete.

- Compiler, `tests/see_through_light_compile.rs`: `a_grate_and_a_pane_bake_the_light_of_the_room_without_them`, `every_face_of_a_see_through_brush_leaves_the_dynamic_shadow_draws`, `an_oversize_pane_and_catwalk_are_cut_and_still_pass_light`. If dimmed probes extend to gates, its `movers.rs`: `a_see_through_door_bakes_the_mover_light_of_the_rooms_without_it`.
- Compiler, same file: `a_see_through_area_light_lights_the_wall_it_faces` expects the *casts nothing* flag on its cutout panel. `a_light_inside_a_grate_lights_the_room_and_inside_an_opaque_brush_none` reads two lit points that may now fall under a bar: pick points under holes **[inferred]**.
- Level loader: `load_prl_rejects_bvh_node_unknown_flags` uses bit 2 as its unknown flag, and a debug assertion in `prl_loader/spatial.rs` lists the legal flag sets.
- Renderer: `only_the_opaque_frame_of_a_mixed_mover_casts`, `a_mover_of_see_through_brushes_has_no_shadow_run`, `a_see_through_mover_brush_is_in_no_lights_shadow_draws`, `a_see_through_mover_alone_promotes_the_static_light_on_it_and_casts_nothing`.
- `crates/xtask/src/see_through_gates.rs` pins "Casts no shadow," and "Seals no doorway, hides no room and blocks no light,".
- `context/lib/`: `resource_management.md` §4.8 (*Light passes*, *Movers*) and §4.9 (*Unless the brush is see-through*); `rendering_pipeline.md` §5 (*One face per leaf*), §7.1 steps 6 to 8; `build_pipeline.md` step 12 and §Ray traversal (*Sky faces*).
- `docs/level_design.md`: Fences, Grates and Glass; See-through movers; mover lighting; `light_area`.

Keep passing unedited: `see_through_faces_stay_in_the_section_and_leave_the_bake_tree`, `a_geometry_of_see_through_faces_alone_builds_an_empty_bake_tree`, `a_leaf_without_shadow_is_in_no_range_and_no_merge_spans_it`, `no_see_through_byte_identity`, `a_glass_panel_in_an_opaque_frame_blocks_no_light_beside_it`, `a_pane_clipped_by_a_wall_leaves_no_hole_and_the_reach_cull_on`, `rigid_occluder_depth_wgsl_parses_and_is_vertex_only`.

## 6. Earlier numbers

`see-through-movers-perf` against its opaque twin, GPU ms, from `done/see-through-surfaces/plan.md`:

| Stage | GTX 1660 Super | Radeon Pro 5300M |
|---|---|---|
| All labelled passes | 6.6 vs 3.3 | 20.0 vs 11.4 |
| Mover pass | 2.75 vs 2.29 | 7.2 vs 6.8 |
| Cached shadow depth, upper bound | 0.02 vs 0.03 | 0.27 vs 0.30 |

A shaded gate pixel costs 1.9 and 1.7 times a solid mover's, cause unknown. That is colour-pass cost and says nothing about shadow draws. The live experiment timed those. On the GTX 1660 Super, holes add 0.002 to 0.008 ms per light with one side drawn, 0.008 to 0.011 ms with both, on a pass of 0.05 to 0.07 ms. On the Radeon Pro 5300M, both sides add about 0.03 ms on a pass of 0.09 to 0.11 ms, from one trace at low clocks.

Speedups those numbers and this design suggest. They are the performance stride's starting candidates. A skipped lookup must test what the shader lights by: a normal-mapped texel can face a light that its flat surface faces away from. It must also leave highlights alone, since they read the shadow value too, and the mover shader sits at the Mac's register limit.

- Find why a shaded gate or glass pixel costs more than a solid mover's.
- Skip shadow lookups for a light behind the surface it would light, in `forward.wgsl`, `kinematic_brush.wgsl` and `skinned_mesh.wgsl`.
- Skip live shadow maps that hold no mover.
- Redraw a live map only when something in it moved, which replaces clearing empty ones.

Pass labels: `dynamic_spot_depth_upper`, `dynamic_cube_depth_upper`, `promoted_depth_cache_upper`.
