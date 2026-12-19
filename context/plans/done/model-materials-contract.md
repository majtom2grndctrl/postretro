# Model materials — design contract

Every track reads this first. Then `context/lib/context_style_guide.md` and
`context/lib/development_guide.md` §2.

## Goal

World faces, movers and billboards shade with normal maps, specular
highlights, per-texel smoothness and tint, and emissive glow that blooms.
Models (characters, weapons, props, the first-person viewmodel) load only
their diffuse slot and shade Lambert. This work brings models onto the same
closed material vocabulary: same sibling files, same `.prm` bundle, same
shared shading snippets. No new vocabulary, no PBR.

## Decisions

Each line: the decision, then the consequence that makes it load-bearing.

1. **A model texture's bundle is the world's bundle.** Siblings sit beside
   the base-color PNG with the world suffixes: `_s`, `_n`, `_e`, `_h`, `_p`,
   `_t`. Same validation, same slot encodings, same content address.
   Consequence: one texture has one look on a brush and on a model, and the
   shared sidecar address stays coherent. The glTF material's own
   `normalTexture`, `metallicRoughnessTexture`, `emissiveTexture` and
   `KHR_materials_specular` stay unread.
2. **One key recipe, one owner.** The bundle digest and filename key move to
   `postretro-level-format`. The compiler, the CLI and the model loader all
   call it. Consequence: the model loader can no longer derive a different
   address than the baker wrote. Today it re-implements the diffuse-only arm
   inline.
3. **Models never march.** Surface Depth stays world- and mover-only. A model
   bundle may carry `_h` (rule 1), and the model ignores it. Consequence: the
   Surface Depth tier still shapes no model upload, so it stays out of the
   shared model cache key.
4. **Highlights follow the mover rule.** A model's specular comes only from
   promoted selected-static light records, shadowed by the pool, fading with
   the promotion weight. The dynamic prefix and the animated-baked tail stay
   diffuse-only, as on every receiver. Consequence: no unshadowed glint
   through a wall, no double count against baked direct SH. Not the billboard
   rule (every static chunk light, unshadowed).
5. **Highlight shape follows the mod's specular style.** `pixel` takes one
   point per albedo texel through the shared specular-point function;
   `smooth` evaluates per fragment. Consequence: a model and the wall behind
   it glint in one style.
6. **Exponent fallback is the Default material's shininess.** Models have no
   texture-name prefix. `_p` overrides per texel as on world faces.
7. **Glow strength lives on the glTF material: `extras.emissive`.** A number,
   same name and range as a `materials.toml` entry. Default 1.0 when the
   bundle has `_e`; 0 without. Consequence: strength stays outside the
   bundle, as PRL id 60 keeps it for world textures, so a strength edit
   rebakes nothing.
8. **The viewmodel blooms.** In the windowed frame, bloom runs after the
   viewmodel pass. Consequence: the weapon in hand glows like every other
   model. Dev-tools wireframe and debug lines now precede bloom too. The
   capture path keeps fog → bloom → stop and still excludes the viewmodel.
9. **Tangents are per vertex.** The loader derives them from UVs when the
   glTF has no `TANGENT`. Consequence: a normal map works on any export; none
   of the dev models ship tangents.

## Invariants

Hard constraints. Each one wants a test that binds later changes.

- **Existing addresses hold.** A diffuse-only model texture keeps
  `blake3(PNG bytes)`. Every world bundle keeps its key and its sidecar
  bytes. No `STAGE_VERSION` bump, no `.prm` wire change. The recipe's
  digest-replay tests moved to `postretro-level-format` with it, assertions
  unedited; `bundle_without_smoothness_or_tint_is_a_cache_hit_and_is_not_rewritten`
  drives the world bake and stays in the compiler, unedited.
- **Sibling lookup for models.** Directory of the base-color PNG; name is the
  base file's stem plus suffix plus `.png`; ASCII case-insensitive, as world
  lookup is. Two files matching one slot: sorted-first wins, with a warning.
- **Normal-map convention is the world's.** Tangent-space +X runs along
  increasing U, +Y along increasing V (image down, UV origin top-left). The
  vertex carries T and a sign with B = cross(N, T) × sign. One `_n.png`
  gives the same relief on a brush and on a model. glTF's own convention is
  +Y image-up: an authored `TANGENT` keeps its direction, and its handedness
  converts to the engine's: sign = −w, since glTF defines the bitangent as
  cross(N, T) × w and its normal maps run +Y up the image. Authored and
  derived tangents must agree on relief for one map.
- **`TANGENT` validation is unchanged.** Present and degenerate still rejects
  the model. Absent derives. A degenerate derived tangent (zero UV area)
  falls back to a unit vector perpendicular to the normal, never an error.
- **`extras.emissive` validation mirrors `materials.toml`.** Negative reads
  0; non-finite or non-number reads the default; above 64 reads 64; each
  warns. A value on a material whose bundle has no `_e` warns and reads 0.
- **Material identity is (bundle key, glow strength).** Two submeshes sharing
  a key and a strength share one bind group; a different strength gets its
  own.
- **A diffuse-only model is unchanged.** No specular term (placeholder R is
  0), no emissive sample (strength 0 skips it), normal within placeholder
  rounding. The zero-key placeholder path still renders silently.
- **Geometric normal for shadow bias.** The perturbed normal feeds SH
  indirect, baked direct SH, runtime Lambert and specular. The interpolated
  vertex normal feeds the pool-shadow receiver offset.
- **Samples sit outside the light loop.** Every material texture read happens
  before the runtime light loop (FXC, `rendering_pipeline.md` §8). No
  dynamically indexed write into an array nested in a struct.
- **No new bindings.** The mesh pipeline keeps its bind-group layouts. The
  material group already carries all four slots. Fragment storage buffers
  stay at their current count.
- **Eye and style ride group 0.** The mesh shader reads the eye position and
  the specular-style bit at forward's group-0 offsets. The viewmodel's
  group-0 buffer is the main frame's bytes with only the view-projection
  replaced. The planar mirror's group 0 then gives its own eye for free.
- **Highlight-free colour excludes specular.** The mesh's second colour
  target, at glossy-floor tiers, is its colour without the highlight.
- **Shared snippets, no copies.** The mesh shader composes
  `material_shading.wgsl` for Blinn-Phong, the specular point, the slot
  decode and TBN. It redeclares none of them.
- **Layering.** No upward crate edge: `layering_invariants_hold` enforces it.
  `postretro-model` stays wgpu-free.
- **Emissive is unconditional.** Outside `LightTermMask`, as on world faces.
  Specular follows the mask bit the mover's specular follows.
- **Slot sampling.** Every slot samples through the character sampler at the
  mesh UV: no texel-grid warp, no anisotropy change.

## Tracks

Sequential, on this branch, one build at a time (the machine is disk-bound).

| Track | Owns | Model |
|---|---|---|
| 1. Bundle | `crates/level-format` (key recipe, model sibling resolution), `crates/level-compiler/src/texture_mips/` and its model-bake callers, `crates/tool` (`bake-model-textures`, `dist` stage 4), `crates/model` (material key, tangents, `extras.emissive`), the shared model cache key's derivation | opus |
| 2. Shading | `crates/render-cpu` (slot policy, material prep, uniform plan), `crates/renderer` (mesh shader and pass, viewmodel group 0, bloom order) | opus |
| 3. Proof and prose | `content/dev/models/` proof assets, a proof map, `tools/` map generators, `docs/`, `context/lib/` | orchestrator |
| 4. Rollout | sibling maps for every dev weapon and character, after the proof slice holds | orchestrator |

Compile-forced edits outside a track's rows are allowed and must be reported.
`crates/model/src/gltf_loader.rs` is past the size threshold: new loader
work lands in new modules.

## Status

Done. Tracks 1–3 landed and passed review and preflight on 2026-12-18. Track 4
landed the same day, after the owner read the proof slice. The owner landed the
work on 2026-12-19; the manual checks below not marked done went with the pull
request.

Track 4: `tools/gen_dev_model_material_maps.py` regenerates every dev model's
sibling maps and reproduces the proof slice's byte for byte, save the
shotgun's `_n`: drawn linework now takes a groove along its whole length,
where a faint outline took stray texels. All 29 dev glTFs bake with no
warning. `content/dev/maps/model-materials-gallery.map` stands every model in
a row; seven captures along it were looked at and no model draws a
placeholder or reads worse than its diffuse. Glow rules are taste: a model's
entry in the dev generator is where to change them.

Results, GTX 1660 Super, Vulkan:

| Row | Result |
|---|---|
| Track 1 tests | level-format `bundle` 15, level-compiler `texture_mips` 65, model `tangent` 9, model `material` 6, cli `model_textures` 4, layering 1 — all pass |
| Track 1 keys | no-sibling rifle key identical before and after; six-sibling key differs, slot mask `0b1111`; cache key tracks a sibling edit |
| Track 2 tests | render-cpu lib 1060, renderer `mesh` 69, `skinned_material` 4, `pipeline_budget` 14, `dx12_fxc` 1 — all pass |
| Track 2 frames | proof capture shows relief, highlight and glow; no-sibling capture byte-identical before and after |
| Track 3 | proof map `content/dev/maps/model-materials.map`; `exo_red` and `shotgun` carry sibling sets; weapon seam normal kept |
| Preflight | fmt, clippy, release check, crate graph, both reducers pass; workspace tests 20804 pass, 17 fail, none from this branch |

The 17 failures: `world_specular_test::smooth_specular_matches_the_frozen_pre_change_function`
(few-ULP float difference, fails on `main`), two xtask `mover_shot_gates`
tests and 14 `postretro-cli` tests (`trenchbroom::install_tests`,
`sdk_dist::readme`, `measure_memory`) in files this branch does not touch.

GPU pass time, before → after:

| View | Pass | Before | After |
|---|---|---|---|
| Proof scene, 1280×720 | skinned mesh | 0.200 ms | 0.258 ms |
| Character filling a third of the frame, 1280×720 | skinned mesh | 0.84 ms | 1.10 ms |
| Windowed, 1600×900 | skinned mesh | 0.39 ms | 0.47 ms |
| Windowed, 1600×900, held weapon with no maps | viewmodel | 0.84 ms | 1.01 ms |

Outstanding manual proof:

- First-person weapon highlight, glow and bloom, by eye in a windowed run.
  Capture excludes the viewmodel; only source tests and pass time cover it.
- Planar-mirror eye for model highlights: read in source, not seen in a frame.

Mac results, Radeon Pro 5300M, Metal, 2026-12-19 (before → deed45ea3):

- Mover register screen holds every tier (VGPRs, ≤128): `fs_pixel` 127 → 126,
  `fs_smooth` 119 → 119, `fs_pixel_highlight_free` 127 → 128,
  `fs_smooth_highlight_free` 119 → 119. `fs_pixel_highlight_free` now has no
  headroom. "Before" screens the whole `d11ae197e~1` tree: the old shader alone
  no longer composes with today's `sh_sample.wgsl`.
- Fluid register screen holds: 72, 72, 55.
- Renderer tests with `POSTRETRO_REQUIRE_GPU=1`: `mesh` 69, `skinned_material`
  4, all pass.
- Gallery capture at 3840×2160 under Metal System Trace, three rounds per arm,
  `origin/main` → `deed45ea3`: skinned mesh 29.85 → 18.15 ms, forward
  41.55 → 42.23 ms (unexplained), whole GPU 78.35 → 65.46 ms. The mesh figure
  includes the one-probe-walk saving, so it does not isolate the material
  work. `POSTRETRO_GPU_TIMING` reports no pass times on this adapter.
- Not measured: the viewmodel on the Mac, the mesh shader's register count.

One probe walk, added after the first landing pass (same adapter, 1280×720,
byte-identical frames):

| View | Pass | Two walks | One walk |
|---|---|---|---|
| Character filling a third of the frame, SH-lit | skinned mesh | 0.84 ms | 0.74 ms |
| Mover filling the frame, SH-lit | mover | 1.41 ms | 1.11 ms |

Billboard fallback removed, at the owner's ask after the one-walk work. A
billboard has one lighting path: baked direct comes from scatter alone, and a
level without a usable scatter volume gives its billboards none
(`rendering_pipeline.md` §4, Billboard direct scatter). The direct-only probe
walk went with it. Not seen in a frame: no baked dev map carries billboards,
and no GPU test draws them with scatter on. The scatter branch's statements
are unchanged; the source tests pin them.

## Acceptance

Record the test count beside each result. A filter matching nothing prints
`0 passed` and still exits `ok`.

### Track 1

| Check | Expected |
|---|---|
| `cargo test -p postretro-level-format --lib bundle` | pass; includes the moved recipe tests and the model sibling-lookup cases |
| `cargo test -p postretro-level-compiler --lib texture_mips` | pass; count not below the count on the starting commit |
| `cargo test -p postretro-model --lib tangent` | pass; covers derived basis on a mirrored-UV pair, authored-versus-derived agreement, zero-area fallback |
| `cargo test -p postretro-model --lib material` | pass; covers key with siblings, `extras.emissive` validation |
| `cargo test -p postretro-cli model_textures` | pass |
| `cargo test -p xtask layering_invariants_hold` | pass |
| Bake a dev model with no siblings, before and after | printed key identical |
| Bake a scratch model with all siblings | key differs from its diffuse-only key; the sidecar declares all four slots; the model loader derives the same key from the same files |
| Edit or add one sibling, reload | shared model cache misses |

### Track 2

| Check | Expected |
|---|---|
| `cargo test -p postretro-render-cpu --lib` | pass |
| `cargo test -p postretro-renderer --lib mesh` | pass; source tests pin the shared-snippet and sample-outside-loop invariants |
| `cargo test -p postretro-renderer --lib pipeline_budget` | pass, unedited limits |
| GPU frame test, model under a promoted static light | specular slot R = 0 draws no highlight, R > 0 draws one; emissive adds strength × texel; a normal slot changes the lit result; highlight-free target excludes the highlight |
| `cargo test -p postretro-renderer dx12_fxc -- --ignored` | pass (Windows only) |
| One rendered frame of a full-bundle model, opened and looked at | highlight, relief and glow all visible; described in the report |
| Windowed frame order | bloom records after the viewmodel pass; capture output byte-identical to before |

### Track 3

| Check | Expected |
|---|---|
| Proof slice: one character (`exo_red`) and one weapon (`shotgun`) carry sibling sets | each renders with relief, highlight and glow in a capture of a proof map |
| Weapon normal map | drawn finer than the texel grid and area-averaged, so a seam arrives as a pale tilt; judged in the capture, dropped if it reads as traced paint |
| `docs/` | model material section; every command runs from an SDK bundle; no `content/dev` path |
| `context/lib/` | `resource_management.md` §3, §4.5, §7, §8; `rendering_pipeline.md` §7.8, §9; `build_pipeline.md` §Baked texture mips; `index.md` router |
| Mesh and viewmodel GPU pass time, before and after, GTX 1660 Super | recorded in the PR body |

### Track 4

Starts only after the owner has seen the proof slice.

| Check | Expected |
|---|---|
| Every dev weapon and character with a suitable source carries sibling maps | each bakes; `bake-model-textures` prints no warning |
| One capture per rolled-out family | looked at; no model reads worse than its diffuse-only frame |

## Non-goals

- Reading glTF material slots. A later converter writes sibling files; it
  never becomes a second runtime path.
- Billboard material changes. They already carry their material path. The
  fallback removal in Status is lighting, taken on later.
- Probe or screen-space reflections on models.
- Specular from dynamic or animated-baked lights, or from area lights.
- The viewmodel as a promotion receiver. It reads the records promoted for
  world receivers, in practice the player's own body.
- Alpha-blended model materials.
- Per-material bloom tiers.

## Open questions

- **Mesh register tier.** The mover shader has a register cliff on the RDNA1
  Metal target. The mesh shader may have one; no screen captures it. Its pass
  time on that target is in Status.
- **Promotion reach for the viewmodel.** A mod with no player body mesh gets
  no highlight on its weapon. Revisit if it bites.
- **Tangents at unsplit mirror seams.** A vertex shared by triangles of
  opposite UV handedness gets a cancelled derived tangent and falls back to
  an arbitrary perpendicular, skewing relief on the triangles that touch the
  seam. The fix splits such vertices, which changes the loader's vertex
  count; held until a dev model shows it. `docs/` tells authors to split
  UVs at mirror seams.
- **Authored `TANGENT` against a real export.** No dev model ships one; the
  handedness conversion is unit-tested and matches the glTF spec, not yet
  seen in a frame.
