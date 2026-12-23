# see-through-surfaces — plan of record

mode: resumable
status: approved
read at: c611cd973

## Resume state
- Claim: move-only commit `b95ea158a`, pushed to `origin/main` 2026-12-22 with roadmap commit `5b5939d23`. Feature branch: `claude/transparency-translucency-textures-52c79b`.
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
| 1 | Opaque compile byte-equal; one clear texel flips it | compile + baseline | achievable as stated |
| 2 | Scripting-surface fixture parses and classes | unit, compile | achievable as stated |
| 3 | Partial alpha, rules on opaque, bad values warn | unit, `test-log-capture` | achievable as stated |
| 4 | PNG or toml class flip: warm equals cold | compile | achievable as stated |
| 5 | Rule edits re-bake nothing; digest moves for `shots` only | compile + unit | achievable as stated |
| 6 | One PNG, two names, two keys | compile | achievable as stated |
| 7 | All-zero table; malformed tables and flag refused | unit (format, loader) | achievable as stated |
| 8 | Fluid-only alpha texture stays opaque | compile | achievable as stated |
| 9 | Two spellings, one class | compile | achievable as stated |
| 10 | Cutout `switch`: holes, shot, same trigger and reach | frame + sim + unit | achievable as stated |
| 11 | Cutout `light_area`: holes, emitter, baked light | frame + compile | achievable as stated |
| 12 | Author docs state the rules | unit doc-phrase gate, integrator read | achievable as stated |
| 13 | SDK comments, typedefs, weapon-mounts docs | unit (`committed.rs`, phrase gate) | achievable as stated |
| 14 | Build Summary lists each see-through texture | unit | achievable as stated |
| 15 | Refused build bakes no texture; missing and undecodable diffuse | compile | achievable as stated |
| 16 | Floor face under a flush brush | unit | achievable as stated |
| 17 | Water against a glass tank wall | compile + frame | achievable as stated |
| 18 | Pane in a doorway leaves a portal | compile | achievable as stated |
| 19 | Leak names the brush; `map leaks` writes nothing | compile + tool test | achievable as stated |
| 20 | Embedded part emits nothing; one face per cell | unit | achievable as stated |
| 21 | On or 0.5 mm off a split plane: one face, front cell | unit, after the routing fix | achievable as stated |
| 22 | Floor texel, probe, distance field match brush deleted | compile, per-texel and per-probe compare | achievable as stated |
| 23 | Grate texel under a static light is lit | compile | achievable as stated |
| 24 | Light inside a grate; buried when opaque | unit | achievable as stated |
| 25 | Navmesh covers a catwalk; a path resolves | compile + sim | achievable as stated |
| 26 | Clipped pane: no coverage hole, reach cull on | compile | achievable as stated |
| 27 | Probe captures past pane and fence; probe derivation | compile | achievable as stated |
| 28 | Oversize pane and catwalk through the atlas cut | compile + unit bucket sweep | achievable as stated |
| 29 | Switch reach clamps at a pane or fence | unit | achievable as stated |
| 30 | Coverage share at every mip | unit | achievable: ranked texel choice, since scaling alpha misses on ties |
| 31 | Red bar stays red at every mip | unit | achievable as stated |
| 32 | Opaque sidecar key and bytes unchanged | unit + baseline digest | achievable as stated |
| 33 | Mid-gray height map: full sink under clear texels | unit | achievable as stated |
| 34 | Class matrix over hitscan, projectile, splash, movement, sight | sim | achievable as stated |
| 35 | Three fences in line; glass on the line | sim | achievable as stated |
| 36 | Flush grate; fence 2 cm before glass; three shot shapes | sim | achievable as stated |
| 37 | Muzzle convergence through fence and glass | sim | achievable as stated |
| 38 | Eight fence layers | sim | achievable as stated |
| 39 | Foot, item, grounding, vault | sim | achievable as stated |
| 40 | `shots = "stop"` cutout; `sight = "stop"` glass | sim | achievable as stated |
| 41 | NPC fires through a fence, not through glass | sim (AI) | achievable as stated |
| 42 | One count per hold; graph row leaves | sim (AI) | achievable as stated |
| 43 | No count before the attack is due; clip-timed counts | sim (AI) | achievable as stated |
| 44 | Opaque eye line counts nothing | sim (AI) | achievable as stated |
| 45 | Mid-burst pane equals opaque wall | sim (AI) | achievable as stated |
| 46 | Contact strike across pane and fence | sim (AI) | achievable as stated |
| 47 | Held, landed, held counts two | sim (AI) | achievable as stated |
| 48 | No spot while glass covers all; then takes one | sim (AI) | achievable as stated |
| 49 | `shots = "pass"` on translucent | sim + frame | achievable as stated |
| 50 | Cutout with `sight = "stop"` | sim (AI) | achievable as stated |
| 51 | NPC still fires into a far column | sim (AI) | achievable as stated |
| 52 | Host accepts through cutout, rejects through glass | sim (netcode) | achievable as stated |
| 53 | Host splash march through fence and glass | sim (netcode), plus the orphaned march | achievable as stated |
| 54 | Parity on the shot rule | unit | achievable as stated |
| 55 | Forward budget pins unchanged | existing pins | achievable as stated |
| 56 | Pins for the new sweeps | unit | achievable as stated |
| 57 | Fence hole, bar and soft shadow | frame | achievable as stated |
| 58 | Glossy cutout plate; glass joins no overlay | frame + unit | achievable as stated |
| 59 | Glossy grate over glossy floor | frame | achievable as stated |
| 60 | Billboard in front of a pane | frame, in-crate renderer test: scene JSON carries no particles | achievable as stated |
| 61 | Inner walls at hole and crack edges; depth Off | frame, in-crate `PreparedCapture`: scene JSON has no Surface Depth switch | achievable as stated |
| 62 | Opaque `glass` flat at On and Off | frame, as 61 | achievable as stated |
| 63 | No see-through face in shadow draw ranges | unit | achievable as stated |
| 64 | Two panes, pane and water, long and short | unit order + frame | achievable as stated |
| 65 | Railing over a pool | unit order + frame | achievable as stated |
| 66 | S37 scenes; 200 units with rings | unit order + frame | achievable as stated |
| 67 | S38 at both angles; crossing planes | unit order + frame | achievable as stated |
| 68 | Tank wall and water in one plane, moving eye | unit order | achievable as stated |
| 69 | Cutting panes and rings, still eye | unit order | achievable as stated |
| 70 | One fluid volume captures byte-equal | frame + baseline | achievable as stated |
| 71 | Pane without fluid draws; empty stage records no pass | frame + unit | achievable as stated |
| 72 | Level change queues only the new level | unit | achievable as stated |
| 73 | Reflection passes' draws unchanged by a pane | unit draw-list compare | achievable as stated |
| 74 | Wall shows by alpha; highlight and glow full strength | frame | achievable as stated |
| 75 | Final alpha opaque | frame | achievable as stated |
| 76 | Planar fence with holes; no pane in any reflection | frame | achievable as stated |
| 77 | First stride: mover warns, draws opaque, stops all | compile + sim + frame | achievable as stated |
| 78 | See-through door seals no portal | compile + frame | second stride |
| 79 | Probe behind a see-through door | compile | second stride |
| 80 | Door class flip: warm equals cold | compile | second stride |
| 81 | No see-through mover face in shadow draws | unit | second stride |
| 82 | Cutout gate captures, docked and mid-travel | frame, forced travel | second stride |
| 83 | Ghosts of gate, glass door, opaque mover | frame | second stride |
| 84 | Glass door against pane and water | unit order + frame | second stride |
| 85 | Short door across a longer pane | unit order + frame | second stride |
| 86 | Gate passes, glass door stops, on every peer | sim | second stride |
| 87 | Movement, nav link, foot on a cutout lift | sim | second stride |
| 88 | Fence, gate, fence in line | sim | second stride |
| 89 | Gate or glass door closing over a shot or blast | sim | second stride |
| 90 | Infill and frame enclosure; launch-distance sweep | sim | second stride |
| 91 | Frame, cutout and glass panels on one door | sim + unit | second stride |
| 92 | NPC at gate and glass door | sim (AI) | second stride |
| 93 | Mover shot-rule parity | unit | second stride |
| 94 | Host validation still ignores movers | sim (netcode) | second stride |
| 95 | First-stride mover level refused; brush order checked | unit | second stride |
| 96 | Opaque `glass` mover flat | frame | second stride |
| 97 | Mover pipeline pins | unit | second stride |
| 98 | Mover docs | unit phrase gate, integrator read | second stride |
| 99 | Playtest the fixture | owner, in-engine | manual |
| 100 | Co-op at latency: fences and glass | owner, Windows PC and Mac | manual |
| 101 | GPU time, eight fence layers and a glass wall | measure, both machines | manual, report only |
| 102 | CPU time to order 200 units | measure, both machines | manual, report only |
| 103 | Class pass time, cold and warm | measure, largest fixture map | manual, report only |
| 104 | Register screens and `Off` re-measure | Mac: every register screen is Metal-only | manual |
| 105 | Second stride: mover screen and re-measure | Mac | manual |
| 106 | Second stride: playtest and co-op | owner | manual |
| 107 | Second stride: GPU time, gates and doors | measure, both machines | manual, report only |

## Resume here

Every first-stride draft is in. Left before the first stride merges: the playtests, `main`, `/preflight` and `/review-panel`.

- Register screens need a Mac: `fs_pixel_cut` and `fs_smooth_cut` (task 6), `fs_glass` (task 7), which starts from forward's 128 VGPRs. The scripts name all three.
- Offer the co-op playtest once the playtest map runs.
- Merge `main` before preflight. The files both sides change are mostly docs and generated typedefs.
- `POSTRETRO_SEE_THROUGH_BASELINE_DIR` is `target/see-through-baseline`. Never delete it: it holds the pre-change baselines.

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
| 12 | The brief's second first slice: a cutout gate that seals no portal and passes a shot mid-travel. Carries id 43 version 9 with its source brush, and drops versions 1 to 8 with their tests | one worker | first stride merged | |
| 13 | Mover light: probe channel, light gate, dynamic shadow ranges (AC 79–81, 91) | one worker | 12 | |
| 14 | Mover draw: cutout sweep, glass in the sorted stage, mirror, ghosts, pins (AC 78, 82–85, 96, 97) | one worker | 13 | |
| 15 | Enclosure per brush, splash exit walk, host march, movement unchanged (AC 86–90, 94) | one worker | 12 | |
| 16 | NPC (`shots_and_sight_differ` takes mover surfaces), mover digest, refusals, docs (AC 92, 93, 95, 98) | one worker | 14, 15 | |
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
- **Mac:** AC 101, 102 and 104 not measured yet.
## Numbers claimed
Checked free at `c611cd973`: PRL section 64, KinematicGeometry version 9, BVH node flag bit 1. Constants that move: `TRACER_EPOCH` 8 → 9 (task 5), `FINGERPRINT_EPOCH` 4 → 5 (task 8), then again with the mover digest (task 16). `WIRE_VERSION` stays 49 unless a record changes. Recheck each against `main` before using it.
