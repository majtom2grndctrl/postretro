# see-through-surfaces — research

Source read at `447e48475`. Symbols, not line numbers. The brief concludes; this file holds what it concluded from.

## 1. Texture alpha today

- Diffuse slot: `PrmFormat::Rgba8UnormSrgb`, uncompressed. `decode_png_rgba` keeps source alpha.
- Mips: `build_diffuse_chain_impl` → `downsample_2x_f32` filters each channel alone. Straight alpha, no coverage weighting; clear texels' colour bleeds into their neighbours. `encode_diffuse_into` clamps the filter's overshoot.
- No validation or warning on a non-opaque diffuse.
- `forward_shade` lights `.rgb` and writes `base_color.a` to scene-colour alpha (`blend: None`). The mover and skinned passes do the same. `screen_effects.wgsl` carries scene alpha to the final alpha. So a texture with holes already changes output alpha today; no consumer of that was traced past the composite.
- Readers of diffuse alpha: the fluid shader (`albedo.a × opacity`) and the billboard shader (coverage on an additive colour). Bake stats ignore it (`mean_uses_full_resolution_linear_texels_and_ignores_coarser_mips_and_alpha`).
- `done/specular-texel-sharpness/` left diffuse alpha unread as the cutout candidate. `resource_management.md` §4.7 names it the next per-texel input.

## 2. Opaque pass structure

- Depth pre-pass: vertex-only, draws every bucket (`record_depth_and_sdf_passes` → `cull.draw_indirect(.., None)`). Forward tests `Equal`, writes none. The half-res SDF shadow dispatch reads the pre-pass depth.
- Buckets are per texture: `BvhLeaf.material_bucket_id = face.texture_index`; `BvhTree::derive_bucket_ranges` → `BucketRange`.
- Per-bucket pipeline selection exists: `LevelResourceSet::bucket_is_glossy` → `ComputeCull::draw_indirect_subset(keep)` → `IndirectDrawPlan::visit_buckets`; forward already runs two sweeps (`ForwardGlossySweeps`).
- Budget pins: `forward_pipeline_sampled_texture_request_matches_bgl_definitions` (16/16), `FORWARD_SAMPLED_TEXTURE_BUDGET`.
- Glossy: `specular_slot_reflects` over the specular slot's mip-0 bytes is the one verdict, shared by `reflection_probes/glossy_materials.rs` and `LoadedTexture.reflects`. Forward never reads a probe; a glossy bucket writes D_static and is redrawn by the glossy overlay at depth `Equal`, adding W·(R − D_static). A hole holds the far surface's depth, so the overlay fails there with no alpha read; `glossy_overlay.wgsl` has no discard. Probe placement reads polygon area and centroid, blind to holes. Glass has no depth for the overlay's `Equal` and no opaque D_static, so probe reflections on it need probe sampling inside the blended pipeline. The glossy floor layer is a second consumer: it rasterises glossy buckets into its own depth with no alpha test (`renderer_glossy_floor_frame.rs`, `glossy_floor_march.wgsl`), so uncut, a glossy grate floor reflects into its own holes and takes those texels from a glossy floor beneath. Its fragment stage already binds the world material and already discards, on facing and mask, and `glossy_floor_register_screen_test.rs` screens its pipelines. It and water's screen-space reflection sample scene colour before the sorted stage, so neither shows glass.
- One `BvhPrimitive` per face (`collect_primitives`): a BVH leaf is one face today, with bounds, bucket, cell and index range, and `FaceMeta`'s doc gives the `Bvh` section the face-to-range mapping. `drafts/bvh-leaf-clustering` would end that.
- The fluid pass opens only when `fluid_surface.has_draws` is true; the screen-space reflection pass, the planar mask and the planar resolve read the same fluid draw list. `FluidSurfaceRenderCollector` caches bounds by slice address and is cleared at unload.
- Movers bind the same `GpuMaterial` (`KinematicBrushPass::record_draws`) and sit in the pre-pass. "No mover material discards" is prose in `rendering_pipeline.md` §7.3, enforced by nothing.
- Blended precedent: `FluidSurfacePass` — `fluid_blend_state` (straight alpha), depth `Less` no write, `cull_mode: None`, volumes sorted far to near by `FluidSurfaceRenderCollector::collect`, faces within a volume unsorted. Fluid faces are flat and stay flat: the wave warps texture coordinates (`fluid_warp_uv`), never positions.
- Dynamic shadows: `ShadowWorldDraws::record`, `fragment: None`, no material group. Ranges come from `ShadowReachIndex::reach`, per cell, abutting leaf ranges merged whatever their bucket. The index buffer is cell-major. Skipping a face needs leaf-level filtering before the merge. An opaque-textured side of a see-through brush shares its bucket with solid walls, so no per-bucket test can skip it: the BVH node flags word has 31 spare bits, `ShadowReachIndex::new` reads the nodes, `validate_bvh_structure` refuses unknown bits, and `serialize_bvh_nodes` masks the word before upload.
- Planar mirror: its own depth prepass and forward, over CPU-culled direct runs, not `draw_indirect_subset`. `MirrorDraws::depth_runs` merges abutting leaves whatever their bucket, as the shadow reach does; the forward list keeps one run per bucket. A cutout sweep there splits before that merge.

## 3. Compiler: who is solid

- Static world brush set (`world_brush_ids`, `parse.rs`): worldspawn, `func_group`, `switch`, `light_area`. All solid in the tree. A brush entity of any other unrecognised class is dropped.
- An area light resolves its emitter from the drawn world faces by brush index and `_e` texture (`resolve_area_lights`), a side split but never trimmed emitting as its one unsplit winding; its glow table (id 62) reads the final faces the same way (`build_area_glow_section`). Neither reads tree solidity, so a brush that leaves the tree still emits. Its centroid is buried only inside solid leaves (`BuriedLights`), which such a brush has none of.
- Occluder classification (`occluder_classify.rs`) reads geometry only. `TierRole::Exempt` brushes shape no cell but stay solid: they bury faces and no portal passes through them.
- Face emission: `extract_world_faces` → `partition::pocket_faces` → `extract_pocket_faces(tree, brushes, scope)`. Tree and brush list are separate parameters, but one list serves three roles: tree build (`partition_with_occluders`), sides to project (`collect_side_records`), burying candidates (`BuryingBrushes::new`). `Face::brush_index` indexes it, aligned with `brush_assembly`, `brush_capture_override`, `brush_source_labels`.
- Per side: `clip_side_by_tier` (tier planes only) → `BuryingBrushes::subtract` (every other brush, content order) → `list_piece` (one pocket per piece, or Exterior/Buried) → `emit_into_leaf` (coplanar dedup by containment and texture, blind to brush kind).
- So a side of a brush the tree never saw projects into open leaves and gets pockets, one piece per tier leaf it spans. Three things follow from leaving the tree:
  1. It seals nothing. A pane that is the only seal against the void lets the exterior flood in; its faces list `Listing::Exterior` and drop.
  2. In the burying list it still buries neighbours; out of it, nothing clips it where it enters a wall.
  3. Coplanar dedup can pair it with a wall face.
- No seam appends faces after projection: `run_geometry` reads `result.faces` only.
- Two more readers of the static brush list. A switch's use reach clamps against every world brush hull (`apply_switch_use_reach` over `build_brush_volumes_with_ids(.., &world_brush_ids, ..)`): "a grown face never extends past the near side of any occluder". Its trigger resolves from the switch's own raw hull, not from the tree, so leaving the tree changes neither. Fluid faces are buried by the static brush set (`stamp_encode_stage.rs`, `environment_volumes/surface.rs`): one within a millimetre of a solid face is removed.
- The atlas stage cuts oversize faces after emission and rebuilds face identity; `face_remap` carries per-face tables taken before the cut (`pipeline/atlas_stage.rs`).
- Other peeled brushes, for contrast. Movers (`extract_kinematic_mover_geometry`): raw sides, no clip, no cell, no chart, own section, lit by the mover probe channel. Fluids (`fluid_surface_pieces`): own subtract against `SolidWorld`, own section (id 52), position + uv only, lit per vertex.

## 4. Readers that treat every Geometry face as an occluder

| Reader | Symbol | Effect of an unfiltered see-through face |
|---|---|---|
| Bake tracer | `build_bvh` → `pad_bake_tree`; `segment_clear`, `ray_clear`, `TraceRay` | Blocks light. Occlusion entry points take no mask; only `SceneTracer` does (`FaceMask`, `closest_hit_masked`), for primary rays. |
| SDF | `sdf_bake.rs::collect_triangles` | Distance shrinks near the face; sign (from tree solidity) never goes negative. Soft slab shadow at runtime. |
| Coverage proof | `prove_coverage`, `warn_coverage_holes` | A cut edge with no partner warns a hole and switches the reach cull off for the whole map. |
| Watertightness | `check_watertight`, `log_parity` | Info line only. |
| Navmesh | `navmesh_bake.rs::collect_triangles` | Walkable and blocking, which is wanted: a grate is a floor. |
| SH bounce | `RaytracingCtx`, `BounceMaterials` | Bounces the texture mean as if opaque. |
| Reflection capture | `SceneTracer`, `SurfaceMaterials` | Captured as an opaque quad. |
| Dynamic shadows | `ShadowWorldDraws::record` | Solid shadow. |
| Collision | `CollisionWorld::from_level` | Stops everything. |
| Buried lights, `SolidCells` | `BuriedLights::classify`, `solid_cells.rs` | None: both read tree or cell solidity. |

The tracer tree and the id-19 runtime tree are one build over all of Geometry, rebuilt after the atlas cut (`pipeline/atlas_stage.rs`); `pad_bake_tree` copies it for the bakes.

## 5. Reading a texture before the tree

- Resolver: `normalize_map_texture_name`, `build_name_to_path_map(texture_root)`, `resolve_texture_bundle_paths`. Inputs are the map path alone (`resolve_texture_root` → `content_root_for_map`), so they exist after parse. The index is rebuilt per call (`bake_materials_into`) and is `pub(super)` to `texture_mips`.
- Stage order (`run_after_parsing`): partition → lights → data script → namespaces → visibility → geometry → BVH → cell visibility → navmesh → light-animation validation → probe grid → SH gates → texture validation → materials.
- "A refused build reads no texture" is pinned: `lightmap_working_set_contract.rs::assert_before_sh_work`, `planned_stage_contract_pins_order_labels_and_sdf_and_mover_prediction`, `material_stage_rejects_bad_saturation_before_baking_any_texture`.
- `MaterialsToml::load` has one production caller, `run_materials`. Entries are one table per normalised texture name; `read_table` takes `emissive` and warns on any other key.
- No per-PNG memo exists. `filename_key_for` / `bundle_hash_for` hash raw bytes before decode. `validate_sibling_color_spaces` reads PNG metadata with no pixel decode.
- No bake key folds PNG content for brush class. A class flip reaches keys only through the changed tree, faces and geometry (`GeometryDigests`).

## 6. Collision and co-op

- One parry `TriMesh` of every Geometry triangle. No query filter, no groups. The one subset mechanism is `CombinedCollisionWorld { static_world, movers, poses }` with `static_only()`; each `MoverCollider` owns a `TriMesh`, hits combine by `choose_nearest`.
- `CollisionWorld.surfaces` (`overlap::SurfaceTable`) already maps triangle → bucket at runtime; only the overlap warning reads it.
- Query families: movement (`cast_capsule_combined_parry`, `overlaps_static`, `capsule_fits_combined`), hitscan (`cast_ray_combined`), projectile (`cast_sphere_exact_combined`), sight and splash occlusion (`line_of_sight_combined`), probes (`cast_ray`). `xtask` `mover_shot_gates.rs` pins which call sites use combined versus static queries.
- NPC fire gate: `perception::fire_gate` is perception's own debounced verdict (three ticks of loss grace), asked once when an attack is proposed, contact strikes included. A due burst shot re-tests only the two near paths (`NpcShooter::decide`, `ShotLaunch::Held`). `attacksHeldInActivity` counts near-path holds, once per hold; a failed eye gate counts nothing. Only a launched projectile shot ends a hold (`end_held_hold`); contact strikes run no near-path test, so none has ever held.
- NPC slot scoring (`CombatQuery::slot_sees_target`) also calls `line_of_sight_combined`: a sight query that picks where to fire from. The fire gate stays authoritative for damage.
- Host hit validation (`apply_valid_hit_record`, `valid_hitscan_world_contact`) calls static `line_of_sight`.
- Parity: `runtime_movers::level_content_digest` hashes world positions and indices. A retexture alone keeps the digest (`level_content_digest_ignores_environment_surface_texture_and_uv`). A class derived from texture content is therefore invisible to admission today.
- `EntityRegistry::rays_pass` (corpses, allegiance rows) is the entity-side "shots pass" precedent.

## 7. Surface Depth

- `Material::surface_depth` is per prefix; `glass` resolves flat "by intent" (`resource_management.md` §3). A material with no `_h` skips the march whatever its prefix.
- `test/glass_gloss_tiles` is opaque, carries a `_h` map and is flat today by prefix alone. `stress-warren-lit-glossy`, `stress-warren-mini-glossy`, `specular-texel-sharpness` and `glossy-reflections-test` wear it. A `glass` depth keyed on prefix alone would start its march; keyed on the translucent class it leaves these fixtures flat.
- The march returns a marched UV and one of five face normals before any other slot is sampled, so an alpha test at the marched texel needs no change to the march itself.
- Forward's never-list (`frag_depth`, `discard`) comes from `Equal` shading. A sweep that owns its depth state is not bound by it, but it shares `surface_depth.wgsl` and `material_shading.wgsl`, so the register-cliff screen applies if either changes shape.

## 8. Rivals weighed

- **Fluid-style side section.** Peel the brushes into their own section and pass. Cheapest compiler change; no charts, so a catwalk loses baked shadows on its own surface, and culling, streaming and cell assignment are rebuilt.
- **Brush entity class.** `func_wall`-style. Parse-time class, no early texture read. Two facts that must agree; a fence texture on a plain brush stays solid and silent.
- **Stay solid, exempt only.** Force `TierRole::Exempt`. No portal passes through a solid, so a pane in a doorway hides the room behind it.
- **A cutout sweep owning its depth.** Test `Less`, write depth, discard in the colour shader, after the opaque passes. No pre-pass fragment stage; but every overlapping fence layer pays full forward shading, forward gains a discard, and the half-res SDF shadow factor never sees the fence. Chosen instead: an alpha-tested pre-pass sweep with forward under `Equal`, at the price of the march running twice per pixel on carved cutouts.
- **`switch` and `light_area` kept solid.** Needs a per-use exception the per-texture table cannot say: the sweep and the shot rule are read per bucket. Neither brush needs the tree (§3), so the exception buys nothing. Refusing the build was weighed too, and blocks a placement that works.
- **Sorting by nearest point alone, or by centre.** Water the eye stands over is nearer than a railing in front of it, and a long fixed pane nearer than a short door sliding across its face; both keys draw the front unit first. The test is pairwise over the units in view, hence the measured row, and a ring of panes has no right order under any whole-unit key.
- **Plane side as the whole rule.** It settles pairs that share no pixel, and those false orders close rings: a railing over a pool, the water over a pane beneath it, that pane over the railing. The nearest-bounds fallback then draws the water over the railing (pin S37).
- **One enclosure verdict per mover, striking.** No format change, but most real doors are an opaque frame round a see-through panel, and their panels would strike any projectile whose step begins inside them.
- **One enclosure verdict per mover, flying on.** Faces alone decide in any mover with a side that passes shots. No source brush. But a rocket the frame closes over is struck at the frame's far face, not where it is, and may splash nobody.
- **A brush flies on only when every side passes.** A trimmed gate then strikes at random: an 8-unit gate is 0.2 m thick, a 40 m/s projectile steps 0.67 m a tick and a 16 m/s one 0.27 m, so about 30% to 75% of shots begin a step inside it.
- **Cutouts kept out of the glossy floor layer.** Cheaper by one alpha test, and it costs the headline case: a wet or polished catwalk grate.
- **Dithered glass.** Draw glass through the cutout path as a screen-door dither at texel alpha, as ghosts may (`rendering_pipeline.md` §7.9). Buys: no translucent sweep or sort, correct order against water, smoke, ghosts and fog, glass in the planar mirror, one shade per pixel. Costs: a clear texel discards, so its highlight is lost; a stippled depth buffer feeds the half-res SDF shadow dispatch; and the request was translucency. No budget triggers it: the owner reopens it, or not, from the measured GPU-time rows.
- **A per-texture `light` rule beside `shots` and `sight`.** `light = "stop"` would keep a brush a solid slab for light with no alpha tracing, so a plate with a few holes casts a plate's shadow. The bake tracer and the dynamic shadow draws take it cheaply: each already selects faces. The distance field and the coverage proof do not: an unsigned thin shell in the field, and unpaired cut edges that switch the reach cull off map-wide (§4). Those are the shadows follow-on's problems, and the key's vocabulary should be chosen there, beside an alpha-traced value. Until then a see-through brush casts no shadow, whatever its holes.

## 9. Census of shipped textures

From the direction review, read-only. Of 467 diffuse PNGs, 391 are RGBA, so the class pass decodes nearly all of them; the header settles few. Four world-style diffuses have a texel under half alpha; no `.map` references any. None has partial alpha with no hole.

## 10. Pins

| id | scenario | ordering | expected outcome |
|---|---|---|---|
| S1 | hitscan, then a projectile, across three fence brushes in line (six faces), a target, then a wall | nearest face first, each passed in turn | both reach the target; a miss draws one impact, on the wall; no fence face draws one |
| S2 | fence then glass then target; glass then fence then target | either order on one ray | the shot stops at the glass with one impact there; the target is untouched |
| S3 | muzzle-offset projectile, fence between eye and far wall; muzzle pushed through a fence; through glass | eye-ray hit, muzzle obstruction test, then launch | aims at the crosshair point on the first surface that stops shots; through a fence launches from the muzzle; through glass launches from the eye and stops at the glass |
| S4 | cutout with shots = "stop" between a blast and a target, an NPC eye looking through it the same tick | splash occlusion and perception on one surface in one tick | hitscan, projectile and splash stop; the NPC still sees |
| S5 | NPC, glass 6 m off, player beyond; then a second slot with a clear shot | shot line and sight line read together, slot scoring, near path, then launch | no shot while the glass is on the line, one count held per hold while sight reads true; the slot behind the glass is rejected; from the clear slot the NPC fires |
| S6 | free-standing fence brush, opaque diffuse; warm build; one texel's alpha set to 0; warm build | PNG edit between two warm builds | second build equals a cold build of the edited map in every section |
| S7 | same brush; warm build; materials.toml gains surface = "translucent", PNG untouched; warm build | toml edit between two warm builds, class memo hits on the PNG | class flips; second build equals cold; warnings repeat |
| S8 | cutout texture; warm build; materials.toml gains shots = "stop"; warm build | rule edit, class unchanged | class table and level digest change; no sidecar re-bakes; no lighting, SDF or navmesh entry misses. The same edit with sight = "stop" changes the table and leaves the digest |
| S9 | two texture names over byte-identical PNGs, one with surface = "opaque" | one content hash, two names | each name takes its own class; two sidecar keys, the opaque one today's |
| S10 | map with no see-through texture; a level with the table removed; one with a wrong count, a class byte of 3, an opaque entry holding a rule bit, an unused bit set or another version; one with the no-shadow flag on an internal BVH node | load | the table is emitted all-zero and loads; the others are refused by name |
| S11 | fluid-only texture whose diffuse has alpha holes | name appended after the class pass ran | entry present: opaque, rules 0; sidecar unchanged; count equals TextureNames |
| S12 | one brush, sides named textures/fences/chain and fences/chain | two verbatim names, one normalised key | both entries carry one class and one rule pair |
| S13 | leak-only run, the only seal a fence, texture root present, no class memo on disk | class pass, partition, flood | names the brush; creates and changes no file |
| S14 | two levels with identical triangles: one texture's shots rule flipped; equal tables with the cutout texture on a different one of two brushes; only sight flipped; cutout against translucent under one shots rule | admission, digest over each static triangle's shot rule | the first two fail parity; the last two pass |
| S15 | cutout gate between shooter and target, docked and mid-travel; a glass door likewise; a static fence, a cutout gate and a second fence in line | static table lookup and mover contact on one ray, nearest first, each passed by its rule, host and predicting client | the gate passes hitscan, projectile and splash; the door stops them with one impact; the three-surface line reaches the target; a miss draws one impact, on the wall beyond |
| S16 | NPC standing on a grate over a floor 1 m below; an item dropped there | downward probe ray meets the grate first | the foot plants on the grate; the item rests on it |
| S17 | long pane near the eye, short pane behind it; a pane and a water surface, eye on either side; two panes cutting through each other; a ring of panes each overlapping the next | front at the shared pixel; inside a tangle, nearer bounds, then a stable index | the far unit draws under the near one in each view; a tangle's order is the same on every still frame |
| S18 | client projectile hit declared past glass | host validation, no world sight test for projectiles | accepted as today; an honest client never declares it |
| S19 | client splash projectile through a static fence, then through a cutout gate mid-travel, declared on the wall beyond; the same with glass on the path and a point declared past it | host march each tick, nearest world contact against the declared point | fence and gate pass and the blast lands at the declared point; glass is the host's contact and takes the blast |
| S20 | projectile in flight; a gate of cutout faces and opaque edges, thicker than one tick's travel, moves so its hull encloses the projectile's centre between two steps; a blast set off inside that hull; each again with a glass door, and in a host-marched client splash shot; one door of a cutout infill brush and an opaque frame brush, a projectile enclosed by each; the trimmed gate docked, fired through square from launch distances spread across one tick's travel, and once at a slant into an edge | mover step, then the projectile step's enclosure test, before its sweep | in the gate the projectile flies on with no impact and the blast reaches targets on both sides; in the glass door it is struck where it is and the door shields the far side, as today; the infill lets it fly on and the frame strikes it; every square shot through the docked gate reaches the target, and the slanted one stops at the edge |
| S21 | one mover of an opaque frame brush, a cutout panel brush and a glass panel brush; a shot, a sight line and a shadow-casting light at each | rule read per triangle of one mover collider; shadow range per class inside one mover | the frame stops shots and sight and casts; the cutout panel passes both and casts none; the glass panel passes sight, stops shots and casts none |
| S22 | two levels with identical mover triangles: the shots rule of a mover's texture flipped; equal tables with the cutout texture on a different one of the mover's two brushes; only sight flipped | admission, digest over each mover triangle's shot rule | the first two fail parity; the third passes |
| S23 | translucent pane and cutout catwalk, each larger than one lightmap chart | face emission, then the atlas stage's cut and face-identity rebuild, then every per-face table taken before the cut | every cut face draws in its class's sweep; no cut piece occludes; the level loads |
| S24 | player in a glass booth, every candidate spot's shot line crossing glass; then the player steps out, or a glass door on those lines opens | slot scoring on decide ticks, the incumbent hold, then the fire gate | no spot is held and no shot fires; on the first decide after a line clears the NPC takes that spot and fires |
| S25 | map with one pane and no fluid volume; a map with both, neither in view | the stage's own gate, read before the pass opens | the pane draws; with no unit in view no pass records |
| S26 | player on a grate catwalk pressed into a wall; player vaulting a fence-topped ledge | movement's floor fallback and ledge probe cast the ray hitscan casts | both stop at the see-through face: the player stays grounded and the vault finds the ledge |
| S27 | eight fence brushes in line (sixteen faces), a target behind | sixteen passed faces on one ray or sweep | hitscan, projectile and sight reach the target; no pass count stops them |
| S28 | level A with panes unloaded, level B loaded; a same-map restart with a glass door mid-travel | unload, load, the first frame's collection | no unit of A is queued; the door's unit sorts at its rest pose |
| S29 | one pane, one reflecting pool, the planar and the screen-space tier in turn | one queue feeds the sorted stage and the reflection passes | the reflection passes read fluid units only; the pane changes none of their draws |
| S30 | NPC standing on a cutout lift over a floor 1 m below, docked and mid-travel | downward probe ray, static and mover layers on one ray | the foot plants on the lift |
| S31 | glass railing over a pool the eye also stands over; a short glass door sliding across a longer fixed pane, seen from each side | the unit in front at the shared pixel, on every frame of the travel, though the other's bounds come nearer | the railing draws over the water; the door draws over the pane from its own side and under it from the other, with no flip mid-travel |
| S32 | level compiled in the first stride, its cutout gate sealing a portal and occluding in the mover channel | compiled before the second stride, loaded after | refused, naming a recompile, before the gate can draw holes onto a hidden room |
| S33 | NPC mid-burst on a clear line; the target steps behind a pane, or a glass door closes across the line, beyond the near distance and then within it | shot line read when the attack is proposed, under the loss grace; due shots re-test the near paths alone | shot for shot what an opaque wall or door gives: beyond the near distance the burst flies on into the glass, within it each due shot is held |
| S34 | melee NPC in contact range of a player across a pane, then across a fence | fire gate at the strike's moment | no damage through the pane, and one hold counted; the strike lands through the fence |
| S35 | glossy grate over a glossy floor, at a tier that runs the floor layer, both reflecting a wall the grate does not cover on screen | the march's own depth, nearest glossy face first, then the overlay reading it by screen position | mid-hole holds the lower floor's reflection, a bar holds the grate's; hole edges mix, since the layer runs below scene resolution |
| S36 | ghost of a cutout gate before a wall, then of a glass door with clear texels, blend and dither | depth-only draw, then colour under `Equal` | both ghost modes show the wall through a hole; the glass door's ghost has none |
| S37 | eye over a pool, a glass railing across its far end, 5 m off, and 3 m off a pane: hung under the water, then beside the pool and crossing its level; then two hundred units with rings of panes among them | only units that share a pixel constrain each other; no total order assumed of the pairs | first scene draws the pane, the water, the railing; second the water, the railing, the pane; the large set orders without a panic and the same on every still frame |
| S38 | short static pane in front of a longer one, off to its side; the pair square to the axes, then turned 45°; two panes that share a pixel and each cross the other's plane without touching | front read from the faces themselves, not their axis-aligned boxes, with slack for a touching edge | the short pane draws over the long one at both angles; of the crossing planes, the pane in front at the shared pixel draws over |
| S39 | NPC seeing its player through glass from beyond the attack's range, then facing away, then inside its cooldown, then with the attack due; a clip-timed attack whose moment comes round twice | range, facing and cooldown first, then the shot line, then the count | nothing counts until the attack is due, then one; the clip-timed attack counts two |
| S40 | melee NPC, no clip moment, under one parent activity: held at a pane, strikes in the open, held at the pane again | hold, landed strike, second hold | the parent counts two |

## 11. Movers

- Emission: `encode_kinematic_geometry_section` → `extract_kinematic_mover_geometry`, raw sides as triangle fans, no clip. KinematicGeometry, id 43: per vertex position, uv, normal, tangent; per face `FaceMeta { leaf_index: 0, texture_index }`, no index range and no brush: the section flattens every brush into one mesh. It decodes versions 1 to 8, so nothing marks a level stale today. The renderer rebuilds face boundaries from each fan's base vertex (`derive_material_ranges`). Mover-only texture names append to TextureNames, so the class pass can class them.
- A mover is in no tree, portal, cell, Geometry, BVH, static collider, lightmap, distance field or walkable surface.
- Sealing: `sealed_portal_ids_for_mover` covers a portal with the union of the mover's closed brushes (`portal_fully_covered_by_brush_union`). At runtime `rebuild_blocked_portals` marks those portals while `mover_is_docked_closed`; the camera portal walk and `mirror_visibility` read them. No opt-out flag exists; `done/E17--doors-as-occluders` left a per-mover override as "an additive KVP if a real need appears".
- Light: a mover occludes in the mover probe channel (id 57; every posed trace goes through `mover_probe_channel::PosedSolid`, which keeps a texture index per side; `mover_light_gate` reports from the same solid) and in dynamic shadows (`RigidOccluderDepthPass::record_kinematic_movers`, one index range per mover). Whether the pose memo keys fold texture class is unconfirmed.
- Draw: `KinematicBrushPass` owns its pipelines. Colour draws per mover, per material range; depth draws one range per mover through a vertex-only stage in the pre-pass; the mirror view reuses both. `coverage_pipeline` masks the glossy overlay at depth `Equal`. A glass mover needs a blended variant per `MoverBeautyPipelines` style and output.
- `rendering_pipeline.md` §7.3: "No mover material discards, which `Equal` shading relies on", and every edit to the mover shader or a snippet composed into it screens each beauty pipeline's register count and re-measures `Off`.
- Ghosts: `KinematicGhostPass::record_ghost` draws one range per material span in both steps, material bound, over the mover pass's buffers; `kinematic_ghost.wgsl` reads no alpha and skips the Surface Depth march. A cut in the depth-only step reaches the colour step through `Equal`.
- Enclosure: `mover_enclosing_point` → `point_inside_posed_mover`, a winding number over the whole mover mesh. Three readers: `enclosed_step_impact`, `blast_sightline_origin`, the host's client splash march. Once a cutout passes the sweep, a shot routinely starts its next step inside the slab.
- Collision: `MoverCollider` is a bare `TriMesh`, no triangle-to-texture table. `choose_nearest` keeps one hit across the static and mover layers. Host hit validation ignores movers by rule (`networking.md` §World-LOS-only validation).
- Digest: `level_content_digest` hashes mover positions and indices, not face textures; adding them bumps `FINGERPRINT_EPOCH`.
- Navigation gates (`NavMoverGate`) test a capsule against posed brushes; no class changes that. E25 defines a sealing mover by its sealed portals.
- No shipped mover wears an alpha texture. `specular-texel-sharpness.map` has a mover wearing `test/glass_gloss_tiles`, opaque today.
