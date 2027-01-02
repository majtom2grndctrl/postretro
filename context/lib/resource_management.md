# Resource Management

> **Read this when:** loading textures, working with materials, adding billboard sprites, or changing how the engine consumes visual assets.
> **Key invariant:** authored visual assets are PNGs. World-material textures are baked into per-texture `.prm` mip sidecars at compile time; UI textures load PNGs directly at runtime. PRL stores texture names plus a `blake3` cache key per name — never pixel data. Renderer owns GPU textures, samplers, bind groups, and buffers; other subsystems use opaque handles and never call wgpu.
> **Related:** [Architecture Index](./index.md) · [Build Pipeline](./build_pipeline.md) · [Rendering Pipeline](./rendering_pipeline.md) · [Entity Model](./entity_model.md)

---

## 1. Texture Pipeline

Visual assets are authored as PNG files. World-material textures bake into `.prm` mip sidecars at compile time; UI textures (splash, HUD) load PNGs directly at runtime. No WAD files. No embedded pixel data in PRL.

### 1.1 Authoring Layout

Textures live under the mod root's `textures/` directory with one required subdirectory level:

```
<mod root>/textures/<collection>/<name>.png
```

The mod root is two `/`-separated components (`build_pipeline.md` §Baked texture mips) — `content/dev` for engine test fixtures, and whatever a project's `postretro.toml` declares (a distribution keeps that name; `content/base` is the recommended convention for a downstream game). Example path: `content/dev/textures/metal/panel.png`.

TrenchBroom requires the collection subdirectory structure for texture browsing. Collections group related textures (e.g., `concrete/`, `metal/`, `trim/`). The texture root is not accessed at runtime for world materials — source PNGs are consumed by `prl-build` only.

### 1.2 PRL Texture References

PRL stores a deduplicated texture name list (`TextureNames` section) plus a parallel `TextureCacheKeys` section — one 32-byte `blake3` hash per name entry, same ordering. No pixel data.

**Compile time.** `prl-build` resolves each `TextureNames` entry to its PNG bundle: `{name}.png` (diffuse), `{name}_s.png` (specular), `{name}_n.png` (normal-map), `{name}_e.png` (emissive), `{name}_h.png` (height, packed into the specular slot — see §4.6), and `{name}_p.png` (smoothness) and `{name}_t.png` (tint), packed likewise (§4.7), discovered by suffix via case-insensitive lookup. `TextureNames` entries are stored verbatim from the `.map`. A map names a texture by its **collection-qualified** name (`collection/stem`), its path relative to the textures root, as TrenchBroom does; a bare stem does not resolve. The resolver indexes each PNG under its collection-relative key only (lowercased, forward-slashed, no extension). Incoming names are normalized (lowercase, `\`→`/`, leading `textures/` stripped) and looked up under that key alone; a collection holding no such file never falls back to another collection. All slots resolve from that one key. All are optional — a bundle is baked whenever at least one is found; when none are found, a zero key signals the runtime to substitute placeholders without warning. The Mitchell-Netravali baker (B = C = 1/3) produces full mip chains in linear space — sRGB diffuse and emissive color decode to linear before filtering and re-encode on output; R8 specular filters linearly; a two-channel `Rg8Unorm` surface map (specular plus height, §4.6) filters both channels through the same path with per-output-texel clamping, and the four-channel form (§4.7) filters likewise, then holds B and A at each mip: an authored map's channel off its absent-map marker, an absent map's channel on it; Rgba8 normal filters linearly with per-output-texel renormalization. Output is one `.prm` sidecar per content-addressed bundle under `<baked root>/materials/<blake3-hex>.prm` (runtime-required compiled output, not the disposable `.build-caches/` stage cache — see `build_pipeline.md` §Build Cache). If no PNG is found for a name, the compiler writes a zero key (`[0u8; 32]`) and emits no `.prm`.

**Level load.** For each `TextureCacheKeys[i]`, the engine opens `<hex>.prm` under the materials root it derives from the content root (`build_pipeline.md` §Baked texture mips) and parses it with `PrmFile::from_bytes_partial`. Legacy world and model loaders upload present slot mip chains only from single-layer sidecars. A valid layered sidecar logs a `warn!` and replaces the full material with placeholders until a `D2Array` PRM upload path exists. A zero key produces a silent placeholder. A corrupt or missing single-layer sidecar logs a `warn!` and substitutes per-slot placeholders; cleanly parsed slots from a partially-corrupt file are used. The runtime never opens a PNG for world materials. Model materials address the same bundle a world material does (§7), so a model and a brush carrying the same files share one sidecar.

**Model helper.** `postretro bake-model-textures <scene.gltf>` bakes the material bundle of every glTF base-color texture without compiling a map. Output is `<project>/baked/materials/*.prm` — the project being the directory holding the nearest `postretro.toml` (`build_pipeline.md` §Distribution packaging): gitignored, regenerable, runtime-required.

**UI textures.** `postretro_ui::UiTexture` (`crates/ui/src/ui_texture.rs`, package `postretro-ui`) loads PNGs directly at runtime via the splash and HUD paths. CPU-side only; no wgpu handles.

### 1.3 Sprite Animations

Animated sprites use sequentially-named frames within a collection directory. Each frame's name starts with the directory's own:

```
textures/fireball/fireball_00.png
textures/fireball/fireball_01.png
textures/fireball/fireball_02.png
```

Frame ordering derives from the numeric suffix. Playback rate is defined by the entity or particle system consuming the animation, not by the texture data.

**Sprite names.** An effect, an emitter and a projectile name a collection by its path under a texture root, at any depth: `gore/blood_drop`. Letter case is ignored. A mod's collection replaces the engine's of the same name whole; the two never mix. The build bakes every collection in the mod and engine roots, because no map names them. Names are checked when a mod loads and after a script reload, so an effect's wrong one warns before anything throws it. One resolver, `postretro-level-format::sprite_collection`, serves the build, the runtime and the check, so all three find the same frames.

A folder with no matching frame is no collection and replaces nothing. Names that differ by case alone have one fixed winner and a warning. A sprite with no art draws nothing: no other sprite and no placeholder stands in for it.

---

## 2. Texture Binding

World textures use individual bind groups — one per unique material. Draw calls batch by material to minimize bind group switches. No atlas; atlas packing is an unscheduled optimization.

### 2.1 Irradiance Probe Volume

Indirect lighting is carried by a DDGI-style octahedral irradiance probe atlas over a 3D probe grid, not by per-face lightmaps. The probe sections load from PRL (id 34 base, plus streamed residency). Sampling blends the 8 neighbouring probes, one hardware-bilinear atlas tap each: invalid (in-wall) probes drop via a baked validity bit, backfacing probes are rejected on world surfaces and down-weighted, never below 0.03, on movers, baked depth moments weight each probe by Chebyshev visibility (per direction for a probe with an id-59 tile), never below 0.03, and weights renormalize. See `rendering_pipeline.md` §4.

---

## 3. Material System

Texture name prefix determines material type. The engine derives a material enum from the first token of the texture name (delimited by `_`).

Texture names may be **collection-qualified** (`collection/stem`, or root-inclusive `textures/collection/stem`) because TrenchBroom identifies materials by their path relative to the textures root. The collection path is not part of the material identity: material prefix derivation lives in `postretro-render-data` (`crates/render-data/src/material.rs`). It first strips any leading path (taking the substring after the last `/`), then splits the stem on its first `_`. So `50-free-textures/concrete_pavement_036` derives `concrete`.

The engine provides the mechanism: prefix lookup, material enum, and per-material behavior hooks (footstep sounds, ricochet). Which prefixes exist and what they map to is a game content concern — the prefix table grows as content requires it. The engine does not aim for a complete material table; it aims to make adding new materials trivial.

Example prefixes (illustrative, not exhaustive):

| Prefix | Material |
|--------|----------|
| `metal` | Metal |
| `concrete` | Concrete |
| `grate` | Grate |
| `glass` | Glass |
| `wood` | Wood |

The material enum and prefix derivation are implemented. Behavior hooks are planned for later phases:

| Behavior | Status |
|----------|--------|
| **Emissive surfaces** | Implemented — world and kinematic-brush `_e` texels add self-illumination to HDR scene color, scaled by a strength baked per texture from `materials.toml` (default 1.0 for any texture with an `_e` map, whatever its prefix), and on static world faces by an `emissive_volume`. They never replace or inject into direct/indirect lighting; bright values bloom in the renderer compositor. A `light_area` face's glow follows its light instead. See §4.5. |
| **Shininess** | Implemented (Epic 5) — specular exponent on enum variant. Fallback for texels without a `_p` smoothness map (§4.7). |
| **Surface Depth** | Implemented — per-prefix depth (each direction), terrace count, march step cap, and fade distance for the signed texel-space parallax march. `glass` resolves to flat by intent, not by omission. See §4.6. |
| **Footstep sounds** | Planned. |
| **Bullet impact particles** | Implemented. A declared surface picks them, not the prefix (below). |
| **Ricochet behavior** | Planned. |
| **Decal selection** | Planned. Joins the declared surface. |
| **Environment-mapped reflections** | Fluid surfaces, and glossy static world faces through their own overlay pass (§5, §5.4); a level built with `--no-glossy-reflections` reflects water only. The forward pass has no free sampled-texture binding for probes and never reads one. |

Each behavior the prefix drives is a property of the material enum variant. Which prefixes carry which flags is a content concern — the engine provides the mechanism.

**Declared surfaces.** A mod declares a surface once, naming the textures it covers and its response to a hit. A texture belongs to the surface whose entry starts its name, collection path dropped and letter case ignored. The longest entry wins, and a mod's beats the engine's at equal length. Every response to a hit joins the surface; the prefix keeps shading. The two differ because a prefix ends at the first `_` and cannot tell variants of one material apart. Textures resolve to surfaces once, at level install and after a reload that changes a surface or an impact default, so a hit looks its texture up by index. Each time, one log block and one `texture_surfaces` event list every texture but the skies with its surface and what a hit there throws, and those no surface claims.

Mappers use the naming convention; no special tooling or workflow required on the authoring side.

Unknown prefix maps to a default material. Engine logs a warning at load time identifying the unrecognized prefix and the texture name. `neon` is no longer a prefix: a former `neon_` name derives Default (and carves as Default under an `_h` map), warning once per prefix. `tools/migrate_neon_prefix.py` renames such textures and carries their glow into `materials.toml` (§4.5).

---

## 4. Surface Map Convention

Optional sibling textures provide per-texel surface properties. Suffixes are appended to the diffuse texture name (e.g., `wall.png` → `wall_s.png`). Siblings are discovered by `prl-build` at compile time, not by the runtime.

### 4.1 Specular Maps (Epic 5)

Per-texel specular intensity modulates the direct lighting highlight. It also masks and scales glossy reflection: a texel reflects where it highlights, and a material without `_s` never reflects (§5.4).

- **Naming:** `{name}_s.png` suffix.
- **Format:** R8Unorm (sampled as `.r` in shader). The slot widens to two-channel `Rg8Unorm` when a `{name}_h.png` height sibling is present (§4.6), and to four-channel `Rgba8Unorm` when a `{name}_p.png` smoothness or `{name}_t.png` tint sibling is present (§4.7). Specular is `.r` in every form.
- **Color Space:** Linear.
- **Dimensions:** Must match the diffuse texture.
- **Fallback:** Absent or missing sibling bakes to `NotPresent` in the `.prm`; the runtime substitutes a shared 1×1 black texture (zero specular response). A `_h`, `_p` or `_t` with no `_s.png` still bakes the slot, with R all zero — same zero specular response, but the slot is present because it carries depth, smoothness or tint.

### 4.2 Generation Tool

`tools/gen_specular.py` generates specular maps from diffuse textures using material-prefix heuristics.

- **Heuristics:** `metal_` (high intensity, low gamma), `concrete_` (low intensity, high gamma), `wood_` (moderate).
- **Dependency:** `Pillow`, managed via `uv`. Setup and invocation: `tools/README.md`.
- **Linear-output guarantee:** outputs are written without `sRGB`, `gAMA`, or `iCCP` PNG chunks, so they pass `prl-build`'s linear color-space validation (see §4.1, §4.3). The script strips any color-management metadata that Pillow would otherwise carry forward from the diffuse source.

### 4.3 Normal Maps (Phase 5+)

Optional per-texture normal maps for fine surface detail.

- **Naming:** `{name}_n.png` suffix alongside the diffuse texture.
- **Format:** `Rgba8Unorm` (linear). Must not be sRGB-tagged — prl-build rejects sRGB-tagged siblings at compile time.
- **Encoding:** Tangent-space RGB. Decode: `n = sample.rgb * 2.0 - 1.0`. Dimensions must match the diffuse texture.
- **Axes:** +X runs along increasing U and +Y along increasing V, down the image. That is the "DirectX" convention; a glTF or "OpenGL" map has +Y up the image and needs its green channel inverted. World faces and models share the convention (§7).
- **Baking:** Filtered linearly in `f32`; per output texel the result is renormalized to unit length (degenerate normals below `1e-4` substitute `(0, 0, 1)`).
- **Placeholder:** Shared 1×1 neutral-normal texture encoding `(127, 127, 255)` — decodes to approximately `(0, 0, 1)` (tangent-space +Z). Engine-lifetime; survives level unload. Used when `_n.png` is absent or baking fails.
- **Fallback:** Missing sibling bakes to `NotPresent`; the runtime substitutes the placeholder silently. Flat mesh-normal shading is preserved — the placeholder is a true no-op through the TBN path.

### 4.4 Normal Map Generation Tool

`tools/gen_normal.py` generates `_n.png` siblings from diffuse textures via Sobel filtering on luminance. Material-prefix strength heuristics: `metal_` (1.5), `stone_` (1.2), `concrete_`/`wood_` (1.0), `plaster_` (0.8).

- **Dependencies:** `Pillow` + `numpy`. Managed via `uv`. Setup and invocation: `tools/README.md`.
- **Fallback:** without `numpy`, emits flat `(127, 127, 255)` maps with no surface detail.
- **Linear guarantee:** no `sRGB`, `gAMA`, or `iCCP` chunks — passes `prl-build` validation.

### 4.5 Emissive Surfaces

Optional emissive color maps add per-texel self-illumination to world and
kinematic-brush surfaces. Glow is static except on faces an `emissive_volume`
holds, which scripts drive, and on `light_area` faces (Strength, below).
They do not emit light into lightmaps, SH irradiance or neighboring surfaces,
and do not create dynamic lights. Glow texels are excluded from the per-texture
diffuse mean used by SH bounce when non-glowing texels remain; an all-glowing
texture uses its full average (`build_pipeline.md` §Compiler pipeline). The
mean's glow test is whether the texture has an `_e` map, whatever its strength
(0 included); a `light_area` face's `_glow` never enters it. To light a scene, an
author places a light entity. A `light_area` is such an entity: its `_e` faces
form its emitter and glow with it, and its cast light takes the entity's `light`
and `_color`, never the emissive map or its strength (`build_pipeline.md`
§Custom FGD).

- **Naming:** `{name}_e.png` beside the diffuse texture.
- **Format:** `Rgba8UnormSrgb`, sampled as linear color by hardware. Dimensions
  must match the diffuse texture; `prl-build` rejects a mismatch at compile time.
- **Color space:** sRGB content. `prl-build` accepts `_e` regardless of its PNG
  color-space tag, so the untagged output from `tools/gen_emissive.py` is valid.
  `_e` is an RGB color map; black is zero glow. Alpha is reserved for a future
  per-texel channel: author it opaque. No shader reads it.
- **Baking:** the fourth optional `.prm` slot (slot-mask bit 3), after diffuse,
  specular, and normal. It uses the same sRGB decode → linear filter → sRGB
  encode path as diffuse.
- **Strength:** content, never the prefix. prl-build bakes one strength per
  texture into PRL id 60 (`build_pipeline.md` §PRL section IDs), beside the
  linear mean of its non-black `_e` texels; the runtime reads only those baked
  values and never opens the source file, so bake and runtime see one number.
  - Source: `<mod root>/materials.toml`, one table per texture with an
    `emissive` value. Only prl-build reads it. The file is the home for
    content-owned material properties.
  - Default: 1.0 for a texture with an `_e` map and no entry; 0 for one
    without `_e`, which samples no emissive texture.
  - Keys are texture names as TrenchBroom shows them (`collection/name`),
    normalized as the material stage normalizes map texture names. A face's
    entry is read under its map texture name normalized the same way, so
    every spelling of one name shares one strength. A bare-stem key matches
    no face: it warns, naming file and line, and is dropped. Two keys that normalize alike warn once, naming both lines; the
    later wins.
  - A broken file never stops the compile. A syntax error warns, naming file
    and line, and every texture takes its default; an unknown key warns and is
    ignored; a non-number warns and reads its default. A negative value reads
    0, a non-finite one its default, and one past the ceiling (64) the
    ceiling, each warning. An entry for a texture with no `_e` map warns and
    is ignored. A mod with no file compiles silently at defaults.
  - A strength edit re-runs only reflection capture and id 60; lightmap, SH and
    `.prm` caches stay warm.
  - A `light_area` face instead takes its light's `_glow` × the light's live
    colour and brightness, whatever its texture's strength (0 included), so
    its glow follows its light frame for frame and never scales with
    `light`. A static light's faces glow at `_glow` × `_color`. PRL id 62
    carries each light's faces (`rendering_pipeline.md` §7.3, Area glow). No
    `emissive_volume` claims it. Reflection capture shows it at `_glow` × the
    light's reference colour (§5) and counts it in that light's
    live-lighting share. A `light 0` light keeps its compose slot, so its
    glow still follows its state, at `_glow` × `_color`; capture shows it
    static at its reference glow (§5.2). A `_glow` edit re-runs only
    reflection capture and id 62.
- **Emissive volumes:** an `emissive_volume` brush scales and tints the static
  world faces it holds. Glow = texture strength × (min + brightness × (max −
  min)) × color. Membership is per final face, fixed at compile time
  (`build_pipeline.md` §Custom FGD).
  - The map owns `emissive_min`, `emissive_max` and the default color; scripts
    own brightness ([0, 1], 1 with no script) and color, never the range
    (`scripting.md` §10.2a). Its keys take the same ceiling as strength.
  - Faces outside every volume, movers and fluids take texture strength only.
    Models glow at their material's strength times their `glow` (§7); no volume scales them.
  - The photosensitivity limiter judges each volume by what it shows
    (`rendering_pipeline.md` §7.8).
- **Composite and fallback:** forward rendering writes `lit + emissive` into the
  renderer-owned HDR scene target. An absent `_e` uses a shared 1×1 black sRGB
  placeholder, an additive no-op. Bloom is a screen-space effect after this
  composite, not light emitted onto neighbors.

`tools/gen_emissive.py` creates a bright-texel starting point from a diffuse
texture. Its output is deliberately untagged: PNG metadata does not determine
the authored sRGB-content convention for this sibling.

### 4.6 Height Maps (Surface Depth)

Per-texel signed height for texel-space parallax. Height does **not** get a `.prm` slot
of its own — the forward pass is at its 16/16 sampled-texture budget — so it
rides in the **G channel of the specular slot**, which becomes a two-channel
"surface map" (`PrmFormat::Rg8Unorm`, wire tag 4): R specular, G height.

- **Naming:** `{name}_h.png` suffix.
- **Format:** the authored PNG is grayscale; the baker reads its R channel.
  **Mid-gray (128) is the true surface plane.** Darker sinks, lighter rises,
  linear in the byte: `(h − 128) / 128` of the material's depth, so black
  sinks the full depth and white reads 127/128 of it before terracing. Every
  prefix terraces, and the terrace rule carries white up to the full depth.
  128 is the plane because 127.5 is unrepresentable.
- **Color Space:** Linear. An `sRGB` or `iCCP` tag fails the build, as does a
  `gAMA` not approximately 1.0, exactly like `_s` and `_n`.
- **Dimensions:** Must match the diffuse, and must match `_s.png` when that
  sibling exists. Both are hard compile-time bails — unlike `_s`/`_n` versus
  diffuse, which is documented but unenforced — because `_h` and `_s` are
  interleaved into one texture.
- **Inversion at bake time:** `prl-build` stores `G = 255 - height`. The
  mid-gray zero point is applied at runtime, not baked: the shader and its CPU
  reference recover the byte and re-center it, so the `.prm` encoding carries
  no notion of the plane. `G = 0` therefore means **maximum raise**, and the
  has-depth gate (below) is the only thing keeping a single-channel slot from
  marching as fully raised.
- **Slot mask:** the SPECULAR bit is set if **any** of `_s`, `_h`, `_p` or
  `_t` is present. With `_h` and no `_s`, R bakes to 0 — the same zero
  specular response the shared black placeholder gives.
- **Fallback:** no `_h.png` bakes the single-channel `R8Unorm` specular slot,
  unless `_p` or `_t` widens it (§4.7).
  Content addressing folds height in only when it is present, so a material
  without one keeps its sidecar key.
- **Runtime:** the absent-specular placeholder is a 1×1 black `R8Unorm` texel.
  WGSL expands it to `(r, 0, 0, 1)`, whose `.g == 0` would read as maximum
  raise, so the march runs only when the loaded slot is `Rg8Unorm` or
  `Rgba8Unorm` (§4.7) — a has-depth bit decided from the slot that actually
  loaded, never from the prefix. The relief reader takes the slot's stride, so
  it reads G at byte 1 of 2 or of 4. Every slot format binds
  through the same group-1 texture entry (`Float { filterable: true }`), so no
  bind-group layout changes. The surface map costs exactly twice the
  single-channel specular slot it replaces and nothing else; a 1024×1024
  bundle's specular payload goes from 1,398,101 to 2,796,202 bytes across its 11
  mip levels.
- **Shading:** the forward and kinematic-mover passes march the G channel with
  an exact texel-grid DDA before sampling any other slot; see
  `rendering_pipeline.md` §7.3 (Surface Depth) for the algorithm, the lighting
  integration, and the hard renderer constraints it honors.
- **Per-material tuning:** depth (texels or meters, applied **in each
  direction**), terrace count per direction, march step cap, and fade distance
  are derived from the material name **prefix**, exactly like `shininess`
  (`postretro-render-data::material::Material::surface_depth`). Surface Depth
  adds no author-facing material file: authoring is still "drop a
  correctly-named PNG". `materials.toml` (§4.5) carries
  glow strength, not depth. The four values ride in the per-material uniform's
  second 16-byte row. A material whose loaded specular slot has no height
  channel (`R8Unorm`) gets an all-zero row and skips the march entirely.
  `tools/texture-tool` derives its default height terrace count from the same
  prefixes (twice the engine's count per direction, so its terraces land on
  engine plateaus); a test in `postretro-render-data` keeps the two tables in
  step.
- **Relief band:** at load, the renderer measures each uploaded mip's highest
  raise and lowest sink separately on the CPU (filtering can overshoot the
  base level). The uniform packs the band of the mip the march reads — the
  clamped base mip — quantized to the material's terraces, in its first row
  beside shininess and emissive strength. That band bounds every texel the
  march can fetch, so a coarser mip's overshoot never lifts the start. The base
  mip and its band are resolved together, so a change of base mip repacks the
  band. The march starts at the band's top, so a map that never exceeds
  mid-gray pays nothing for raise; an empty band (all mid-gray) uploads the
  same bytes as no map.
- **Player on/off switch:** the renderer RETAINS each world/mover material's
  uniform buffer handle alongside its bind group (`GpuMaterial`), plus the
  GPU-free `MaterialUniformPlan` that produced its contents, so
  `Renderer::set_surface_depth` can rewrite those 32 bytes in place. The
  setting is **off/on** — no middle tier; see `player_options.md` §4. The plan
  stores the material's own per-prefix tuning, unmodified by the switch, and the
  facts taken from the slot that actually loaded (does it carry a height
  channel, how many mips, its relief band), so a rewrite can turn the effect
  back on as well as off and can never resurrect a march for a material with no
  height sibling. The buffers live in the level's `gpu_textures` vector and die
  with the level (§8.2).

### 4.7 Smoothness and Tint Maps

Two per-texel highlight inputs, so one texture mixes matte and glossy texels,
or white-glinting stone and tinted metal. Like height, both ride the specular
slot rather than slots of their own.

- **Smoothness:** `{name}_p.png`, one minus roughness (Unity's Smoothness).
  With r = 1 − p/255, exponent = 2/r⁴ − 2, clamped to 1–8192. Bytes 0–24 all
  shade at 1, and every byte from 224 shades at the cap. The cap sits where
  neither a pixel-style highlight nor a probe texel can show more, so it reads
  as a mirror. Absolute, not a scale on the prefix. `_g` is taken: dev texture
  packs name diffuse maps `*_G.png`, and lookup is case-insensitive.
- **Tint:** `{name}_t.png`. With `_t`, specular leaves the albedo multiply and
  takes intensity × a mix from white (t = 0) to the albedo's hue at full
  brightness (t = 1): albedo over its largest channel, white where that is at
  or below 1e-4. Hue rather than raw albedo lets an author dim a metal's
  diffuse without dimming its glint. A grey albedo's hue is white, and the
  epsilon sits below sRGB byte 1's linear value, so of 8-bit albedos only black
  takes the white fallback. Without `_t`, specular multiplies raw albedo.
  Diffuse never changes: tint is a metallic map's specular half, without its
  diffuse suppression (`rendering_pipeline.md` §13). On a glossy face tint
  also raises the reflection's strength, from 0.04 head-on untinted to 1 at
  full tint, and the reflection weight fades static diffuse (§5.4).
- **Color space and dimensions:** as for `_h` (§4.6): an `sRGB` or `iCCP`
  chunk, or a non-unit `gAMA`, fails the build. `_p` must match the diffuse,
  `_s` and `_h`; `_t` must match those and `_p`. Each mismatch is a hard bail
  naming both files. `_s` and `_n` against the diffuse stay unenforced, so a
  mismatched `_s` still builds when none of `_h`, `_p` or `_t` is present.
- **Slot encoding:** `_p` or `_t` widens the specular slot to `Rgba8Unorm`:
  - R: specular, 0 with no `_s`.
  - G: inverted height, `255 − h`; with no `_h`, the stored mid-gray plane
    (127), an empty relief band, so the slot uploads the same Surface Depth row
    as no height map.
  - B: smoothness as max(p, 1); 0 with no `_p`.
  - A: tint as min(t, 254); 255 with no `_t`.

  B = 0 and A = 255 are the markers. They are the values a one- or
  two-channel slot and the placeholder already read (WGSL expands a missing B
  to 0 and a missing A to 1), so every narrower slot reads as neither.
- **Per-mip markers:** the Mitchell-Netravali filter's negative lobes ring a
  hard 0–255 edge, and the [0, 1] clamp can land a texel on a marker. After
  filtering, each mip holds B at or above 1 for a `_p` material and A at or
  below 254 for a `_t` material. An absent map's channel is forced onto its
  marker at every mip.
- **Runtime read:** one sample of the slot gives R, B and A; G is the march's.
  - Has-depth comes from the loaded format: any two- or four-channel slot.
  - Has-sharpness and has-tint come from the sampled bytes: B at or above
    0.5/255 and A below 254.5/255, half a step inside each marker, so filter
    rounding never crosses one. No header flag or material-uniform bit carries
    either, so both are facts of the bundle's bytes, never of the texture's
    name, and survive content addressing and every Surface Depth state (Off
    rewrites the material uniform, not the slot).
  - On the unorm sample the shader decodes r = 1 − B and t = A·255/254 (A/254
    in bytes), capped at 1: exact for every stored byte.
  - r⁴ is floored just past the cap before the divide, so byte 255 (r = 0)
    never divides by zero and an approximate GPU divide still clamps to
    exactly 8192. No authored byte changes: every r⁴ below the floor already
    decodes past the cap.
  - A `_t`-only slot (B = 0) shades at its prefix exponent, so two materials
    with identical bundles under different prefixes share one sidecar and each
    shades at its own exponent.
  - Forward and mover share one decode, mirrored by a GPU-free render-cpu
    reference. Shading: `rendering_pipeline.md` §4 (Texel-centre highlight).
- **Content addressing:** each map folds into the bundle hash only when
  present, as height does, with its own mask bit and tag after height's. A
  bundle with neither keeps its format, sidecar bytes and key, so existing
  sidecars stay cache hits. `_p` or `_t` alone gets its own single-input key.
  Changing either encoding, marker or marker clamp bumps `STAGE_VERSION`
  (`build_pipeline.md` §Baked texture mips).
- **Cost:** four bytes per texel at every mip, paid only by materials with
  `_p` or `_t`: a 1024×1024 slot across 11 mips is 5,592,404 bytes, against
  2,796,202 for `Rg8Unorm` and 1,398,101 for `R8Unorm`.
- **Full slot:** all four channels are spent. Emissive alpha is reserved
  (§4.5) and see-through textures claim diffuse alpha (§4.8), so the next
  per-texel input takes a binding consolidated out of the forward pass. A
  mip-aware exponent for specular antialiasing still fits, baked into B.
- **Fallback:** no `_p` keeps the prefix `shininess` (§3, within 1–256); no
  `_t` keeps the raw-albedo highlight; neither keeps the slot's narrower form.
- **PBR conversion:** `_p` is one minus roughness and `_t` is metallic, each
  copied per texel. `docs/level_design.md` states the rule, so every converter
  lands on the same bytes. No tool generates either map: both are artistic
  choices. A converted material reflects its room only with an `_s` too
  (§5.4).

### 4.8 See-Through Textures

A texture's class decides whether the brush wearing it is see-through. A static or mover brush with any see-through side is see-through as a whole. No entity class or editor flag says so: one fact for an author to get right.

| Class | Declared by | Shots | Sight |
|---|---|---|---|
| Opaque | No diffuse texel under half alpha, or `surface = "opaque"` | Stop | Stop |
| Cutout | A base-level diffuse texel under half alpha; no key forces it | Pass | Pass |
| Translucent | `surface = "translucent"` in `materials.toml`, never alpha alone | Stop | Pass |

- **Rules.** `shots` and `sight` override a see-through class per texture. Damage paths read `shots`, perception reads `sight`, and every other query, movement first, stops at every class.
- **One baked table.** The compiler derives class and rules, and every peer reads them from the level (`build_pipeline.md` §PRL section IDs, id 64). Each triangle's shot rule joins the level content digest, because clients predict from it. Class and `sight` stay out.
- **Structure.** A see-through brush leaves the BSP tree. It buries no face, seals no portal and holds back no leak, so opaque brushes must seal the space behind it. Its faces are still world faces: charted, lit and streamed.
- **Light passes.** A see-through brush casts no shadow, baked or dynamic, its opaque-textured sides included, and appears in no baked reflection.
- **Drawing.** Cutouts cut their holes in the depth pre-pass, so forward shades them under `Equal` and every depth reader sees them. A far cutout whose relief walls would hide what is behind its holes draws them filled with one shade, so it never shimmers. Translucent faces and fluid surfaces share one sorted pass, where the unit in front draws over. Glass takes no probe reflection. Translucent `glass` takes a shallow Surface Depth; opaque `glass` stays flat (§3).
- **Movers.** Movers take the same classes, rules and whole-brush rule, judged brush by brush: an opaque frame around a glass panel still seals, shades and stops shots by itself. A see-through mover brush seals no portal, cuts no cell, and drops out of the mover probe channel and shadow draws. It still collides, carries riders and gates navigation. A shot or blast that starts inside a mover brush is struck there only when every side of that brush stops shots. Mover brushes never bury each other's faces, so a pane built from two shows its joint.

**Shadows through fences (decided, not yet built).** A fence is a brush with a cutout side and no translucent side. Until this lands, *Light passes* and *Movers* above describe it.

- **A fence casts what it shows,** with no key to set (owner): bars, holes, and its solid sides solid. Static lights bake a static fence, and live shadow maps draw static and moving ones. A brush with a translucent side goes on casting nothing.
- **Shadows cut holes from the full-size texture.** Smaller mips lose thin bars; relief and the far-hole fill follow the eye. So thin bars break up far from a light. That is the shadow map's resolution, and the engine does no work to hide it (owner). Random or hashed holes are out: they shimmer without temporal smoothing.
- **A fence blocks a light only on the sides that face it,** baked and live alike, as the eye never sees its far sides. Each light is judged alone. Blocking on both sides would close a deep fence's holes under slanted light.
- **A light strictly inside a fence makes it block on both sides,** under every light, so a caged lamp throws bars. Where both start decides it, once. A `light_area` never counts for its own brush. Touching static fences of one texture all over have lost the sides they share, so they count as one fence (owner). Mover brushes keep theirs and are judged singly.
- **Fences are never walls.** The coverage proof, light burial and the distance field ignore them, and so does probe light, until a trial shows whether dimming it is worth the cost.
- **No light threshold of their own** (owner). A moving fence casts under the lights an opaque mover casts under, and under no others.

### 4.9 Skies

Built, but for the second and third strides. Controls cross a seamless seam (`entity_model.md` §7e).

A texture's `sky` key in `materials.toml` makes every static brush face wearing it a window onto a named sky. The rule is per face: a brush can wear sky on one side and brick on the rest. A mover wearing one draws the texture's own PNG and warns.

- **Still a wall.** The brush stays in the tree and stops movement, shots and sight as opaque does. A shot that ends on it leaves no impact. Its face keeps a lightmap chart, so a sky that is dropped falls back to a lit wall. `sky` wins over `surface`, `shots` and `sight` (§4.8), with a warning.
- **Unless the brush is see-through.** A brush that also wears a fence or glass texture follows §4.8: it seals nothing, and no sunlight enters through its sky side. That side still draws the sky and stops movement, shots and sight. The build warns.
- **Content is script and PNGs.** A sky is an ordered list of layers, farthest first, defined in script (`scripting.md` §2) and baked into the level. A shipped game draws the baked sky only. Layer kinds are engine-owned and closed: overhead (a flat sheet at a height) and horizon (an image round the horizon).
- **Failure never stops a build.** A missing or broken sky draws the texture's PNG as a wall. A bad layer is dropped alone. Both warn. A shipped level follows the same rule: a damaged image costs its layers, not the level.
- **One validator.** `crates/sky` holds the descriptors, their bounds, the skip map and section assembly, and runs no script. The compiler reads a mod's skies through it, and so must a development engine, or preview and bake would disagree. PNG decoding sits behind a feature a release engine leaves off.
- **Live preview.** A development engine watches the sky module, its imports and its images, and swaps the running level's sky on a save, through the compiler's own check and assembly. Controls keep their values. A save that breaks or drops anything warns and changes nothing. It writes no `.prl`, touches no other peer, and is compiled out of a release engine. Which faces are sky, and baked light, still need a build.
- **Glow** is a layer's `_e` image scaled by its `emissive`, under the rules of a world texture's strength (§4.5).
- **Order maps.** A grayscale image holds when each texel switches, black first, white last, transparent never. On and off are decided per texel, then blended, so no filter invents a time nobody painted. Sky images therefore stay lossless and uncompressed on the GPU, outside `.prm`. A horizon order map of any size stretches over its image; bake and shader pick its texel by the same integer arithmetic, or the skip map would lie.
- **`dither` frays soft edges.** A small painted tile, on either kind of layer, says which cells of partly clear paint go first. It stays on the layer's still cells, so grain belongs to the sky: painted into the cloud image, it would drift and pulse. How far it frays is the engine's fixed number. It leaves clear and solid cells alone, so the skip map ignores it.
- **A drifting horizon layer thins toward its ends.** Its image slides through a window that stays put, so without this it ends in a hard upright edge. The thinning belongs to the window, is a fixed share of its width, and applies even while a control holds the speed at 0. It comes before the dither, so solid paint frays there. A tile the skip map calls solid therefore hides only in part near an end: never drop a layer for standing behind one.
- **Patent-avoidance rules.** Clouds are flat sheets or images: no ray march, volume or runtime noise. Switch times come only from painted maps. No code finds or generates windows, floors or facades, and none switches texels at random. Order maps drive sky images only; using one on a level surface needs a new check.
- **Sunlight enters through a sky face; every other light meets a wall** (`build_pipeline.md` §Ray traversal). A capture ray that meets one stores a miss, distance 0 (§5.2). A light probe stores the real distance, or light would leak into rooms beyond the sky.
- **Second stride, not built: sky faces light the level as area lights.** Each flat side of a sky is one light in one colour. Its radiance is the sky's mean over π: a lit surface draws albedo × irradiance, so an open white floor draws at the sky's own colour. That light is baked with every control at its start value, and no control changes it. A script may fade a sky light's direct part; its bounce stays, since baked bounce is never scaled by a live value.

Drawing: `rendering_pipeline.md` §7.3b. Controls: `scripting.md` §10.4, `networking.md` §Current contract.

---

## 5. Reflection Probes

A reflection probe is a compile-time capture of the static world, stored for distance-corrected, box-projected lookup. The record is reflector-agnostic: a capture point, a world-space projection box, a full-sphere octahedral colour tile and a distance tile beside it. Both tiles share one tile size per class and the SH atlas's direction mapping and border convention (`rendering_pipeline.md` §4, Indirect). prl-build's `--reflection-probe-tile` authors the capture size (128, 256 or 512; default 128). Water stores tiles at that size, glossy world faces at half of it (§5.4, Colour mips); the section header carries each class's size, and the runtime reads it from there, never from an engine constant. Water and glossy static world faces read it (`rendering_pipeline.md` §7.3a); glossy faces at an engine-owned base reflectance until a `materials.toml` override exists (§5.4). §5.1–§5.3 state water's rules; §5.4 states what glossy faces change.

### 5.1 Placement

- **Derived by default.** prl-build gives a probe to every up-facing fluid face no authored box claims, so existing maps' water reflects after a rebuild. Each face fits a box, clamped to the hull, to what its water sees: a pool sunk below its room's floor fits the room. Faces of one fluid entity at one height whose boxes match share a probe, stored with their union box. The fit is a heuristic over upper-hemisphere rays from each face's area centroid, and its limits are accepted: a wrong fit is fixed with an authored box, not another fit rule. Known: under an overhanging lip with a tray below, a side the pool lies toward can snap to the tray riser; an opening spanning a room's whole side under a lintel lets the box reach the far room's wall (the distance search still finds the lintel); a broad full-height pillar beside a ring pool splits it into a probe per side.
- **Authored override.** A `reflection_volume` brush's AABB is its projection box and influence region (`build_pipeline.md` §Custom FGD). An up-facing face binds the smallest authored box containing its area centroid, ties going to the earlier box in map entity order; volumes within a small relative tolerance tie, so float rounding of equal boxes never decides. Side and sloped faces bind nothing.
- **Capture point.** Stored, 2 mm above a water plane at or below every plane its probe binds, so lookups stay in the upper hemisphere. A derived probe's point is the horizontal area centroid of its group's water; an authored box's is that of the up-facing water on the lowest plane inside the box, fixed before binding so it sits over real water even when a smaller box claims that basin. Either moves onto the water when the centroid falls off it. `_capture_offset` shifts an authored point horizontally, clear of a pillar standing in the water or toward a better vantage. A box binding planes at more than one height keeps its probe and warns, naming the heights.
- **Drops and cap.** A point within 1 cm of a wall moves 1 cm clear of it when it can stay inside its box and over its water, so no capture ray starts on a wall. A probe drops with a warning naming the entity when its point lies in solid, inside any fluid or outside the hull, or lies in open space but cannot clear a wall: crowded (the move would leave its box or its water) or wedged (walls within 1 cm on both sides of an axis, or under 2 cm apart). Only a point in a solid leaf reports as in solid. An authored box binding no face drops too, warning. A dropped box's faces bind as if it were absent; a dropped derived probe's faces bind nothing. Order: authored capture points, then binding among the kept boxes, then boxes left binding no face, then derived probes for unclaimed faces and their drops, then the fit, so a dropped probe never takes a slot. Where id 51 is usable, the per-cell fit keeps probes per class (§5.3, Per-cell fit). A level without one keeps the level-wide cap, 256: authored probes binding water past it refuse the build, and derived water probes past the room they leave drop, largest bound surface area kept (equal within the same tolerance, the earlier kept), with one warning naming each dropped probe's faces. Probes binding world faces alone take only the slots water leaves (§5.4, Cap).

### 5.2 Capture

Captured in its own cached prl-build stage against the static world (`build_pipeline.md` §Compiler pipeline): movers never appear, `switch` brushes do, and small brushes may be excluded (Exclusion, below). Mover state lighting (`rendering_pipeline.md` §4) does not reach a capture, so water behind a closed mover door still mirrors the lit doorway; mover-aware captures are planned, not built. Load-time GPU capture would be runtime texture generation (§9). Shading is albedo × (direct + indirect) + emissive, as the runtime would draw it at a reference state: the static lightmap, every animated light's weight map, the SDF-shadowed lights the runtime's per-fragment selection picks at each hit, and SH indirect with every animated light's delta. An animated light enters at the cycle mean of its runtime clamped curve, a curveless one at its authored colour, whether or not it starts active. No specular, no dynamic lights. Emissive enters at the no-script state: the baked texture strength (§4.5) × the face's volume max × its authored colour, strength alone outside a volume. A `light_area` face shows its `_e` × `_glow` instead, whatever its strength: × `_color` for a static light, or, for an animated one, × the light's reference value ÷ its intensity inside that light's unit term, so its share moves glass and room together and `light` never scales the glass. A `light 0` light keeps its compose slot but has a zero reference, so its glass is static at its reference glow. The capture key gains id 62 only on a map that has it. Coupled to the renderer by parity: the indirect weight and the baked emissive strengths must equal the renderer's production values, and the SDF light selection and shading mirror the forward pass's as drawn, quirks included: point and directional SDF lights draw at half brightness (a zero aim meets the cone term), and an animated SDF light's direct is static (only its delta SH animates). Tests pin each, so a runtime change there updates the capture and bumps the capture stage's cache epoch (`build_pipeline.md` §Build Cache); the key hashes no shader text, so without the bump warm builds keep stale tiles. A runtime-tuned dev indirect weight mismatches the bake. The SH depth visibility reads id 59 through the runtime's reference decode, and the key hashes id 59, so the capture loses a thin-wall leak exactly when the live view does (`rendering_pipeline.md` §4, Direction-aware probe visibility).

- **Colour tile.** BC6H, each texel the mean of four rotated-grid rays.
- **Distance tile.** R16F, each texel the mean over the same rays of 1/|hit − capture point|₁. Inverse L1 is affine across an octahedral octant on a plane, so bilinear filtering reconstructs a wall exactly. 0 means the ray hit nothing, and no finite hit stores 0, so a miss is never mistaken for a wall.
- **Light share.** Each probe stores its top four animated lights by contribution, each with its roster index, RGB reference value and RGB share of the capture per direction lobe (up, four horizontal, down), over the hemisphere in front of the faces it binds, the only directions their lookups read. Water's is the upper hemisphere, so its down share is 0 and light on a pool floor never moves the reflection; the runtime scales the capture by them live (`rendering_pipeline.md` §7.3a). A light's identity is its animated-light roster index, the same in compiler and runtime. The compiler logs each probe's covered share.
- **Exclusion.** Each up-facing probe's primary rays skip static brushes small relative to its bound reflector. The rule is size-keyed and runtime-blind: an excluded brush is absent from the probe term, and a screen-space layer, where one runs, marches every gated fragment whatever was excluded. Probes facing any other way classify nothing and capture every static brush, `never` ones too (§5.4). Shadow rays and the box fit still see every brush, so placement and captured shadows are unchanged.
  - **Rule, per probe.** W = √(bound reflector area: its water and glossy floor). A brush is excluded when its longest extent in the reflector's plane is below t = p(W)·W: p = 0.85 up to 10 m, then a power law through 0.33 at 50 m, continuing. These anchors are initial values, tuned visually.
  - **Always kept:** a brush thinner along the reflector normal than one coarsest screen-space march stride at view distance W; a brush with a downward face above and over the probe's water or glossy floor, since the camera never sees an underside; a brush set to `always` (`build_pipeline.md` §Custom FGD). `never` excludes.
  - **No leaks.** A ray through an excluded brush reads what lies behind it, the kept surface CSG removed where they touched (filled from that surface's material and lighting), or the excluded brush itself. It never misses or ends outside the projection box, whose floor the test ignores. Known leaks, below, are the exceptions.
  - **Constants.** The floor is f = W · 2·tan(θv/2) / D, with θv the vertical FOV at the default HFOV 100° and 16:9, and D the smallest stride divisor among tiers that run SSR (180 today): f ≈ 0.0074·W. A glossy-floor probe keys D to the floor layer's tiers instead (180 today), and a probe binding both to the smaller divisor, the coarser stride, so a thin brush leaves neither layer. Each D is a compiler copy that a test pins to render-cpu's preset table, as θv is to the binary's `camera::HFOV`. Retuning water's coarsest stride moves water's floor and re-keys every fluid capture; retuning the floor layer's re-keys only captures of probes binding a glossy floor, whose stride enters the key only on a level that has one. Classification is per probe, over brushes whose hulls touch its projection box (floor ignored), widened by the box's 1 mm plane tolerance plus 2τ, the tracer tolerance (`build_pipeline.md` §Ray traversal), so no tolerance hit lands in the box from a brush left out: a brush wholly outside it captures the same kept or excluded.
  - **Contact.** Brush-side projection treats a gap of 1 mm or less as contact and removes both facing faces, so the capture's contact tests use the same perpendicular rule, off the excluded hull's planes at 1.5× that epsilon: a fill or a neighbouring hull counts when the ray meets it there, at any ray angle. A change to the CSG contact epsilon needs a capture-stage version bump.
  - **Exit.** Where a ray leaves an excluded hull, a kept side it crosses inside the hull or in contact fills first. Otherwise the neighbours that hold the exit decide, kept and excluded alike: the nearest, measured at the first point at or past the exit inside it, wins, and kept solid wins an exact tie. Kept solid takes the leak guard, which shows the first excluded surface the ray skipped. An excluded neighbour is gone on through, its own exit classified in turn. Kept solid passed over for it bounds the rest of the ray: any kept hit, fill or exit into open space more than τ past that depth takes the leak guard. With neither, the ray traces on from the exit.
  - **Tolerance hits.** A tolerance hit on an excluded face whose hull the ray's line misses is a pass beside the hull. Outside the projection box it takes the leak guard. Inside, it classifies exactly as a crossing would, with the hit as its exit (Exit, above): it fills, goes on through an excluded neighbour, or takes the leak guard into kept solid. CSG removed the kept faces in that contact gap, so passing on would go through the hole. Only when none applies is the brush dropped for the rest of the ray, and the trace resumes from the same distance, so another brush's face there still counts.
  - **Ties.** Hits at one distance go to the smaller stable triangle id (`build_pipeline.md` §Build Cache, Stable identity), kept and excluded faces alike, so a kept and an excluded capture agree at coplanar seams. Exclusion does not trust a tie's winner: at a skipped hit it crosses every excluded hull met within τ, carries every kept depth any crossing passed over, and reads the leak guard if any crossing takes it, else the nearest reflector-plane read, else the nearest fill, else open space past the farthest exit, else passes beside them all.
  - **Accepted limits.** One body of water split across probes can show an object on one side and not the other. Where a projection box reaches past an excluded or `never` seal, the reflection shows what lies beyond; `always` fixes it. An excluded brush is absent from the probe term at every tier.
  - **Known leaks.** Four constructions still read through kept solid, past a face CSG removed. All are grazing rays in sub-millimetre gaps, finer than a probe texel. The generated no-leak test names each case and fails when one closes.
    - *Coplanar pass stepped over.* One excluded brush's back and another's front are coplanar, and the ray's tolerance hit on that front lands one `f32` step before its exit from the first. The re-trace starts past the hit, so the pass beside is never classified.
    - *Excluded neighbour passed over.* Two excluded neighbours hold an exit and the nearer is taken. The ray later enters the other through a face CSG removed, unseen, and leaves it into kept solid through another.
    - *Unseen excluded hull.* The ray enters an excluded hull through a face CSG removed, taking no hit, so the trace never classifies it, and leaves it into kept solid through another.
    - *Exposed hole.* With an excluded hull gone, the ray reaches a kept face CSG removed against an excluded neighbour it passes without a hit.
  - **Behind read (glossy probes).** A glossy floor is in the static world, so a ray through an excluded brush standing on it would otherwise fill or guard its way back onto the floor under the brush. A glossy probe's ray heading behind its frontmost transparent reflector plane, reaching that plane inside or past an excluded hull, reads on from the plane, within 0.5 mm of it (a quarter of the capture lift), with excluded and transparent faces absent: no fill and no leak guard. Kept solid passed over earlier still bounds it, by the leak guard. It changes only what a capture stores.
  - **Runtime-blind.** Exclusion is a compile-time size rule and changes only what the capture holds: an excluded brush is absent from the probe. No section format, runtime input or camera dependence follows.

### 5.3 Residency

PRL id 54 carries probes, tiles, face bindings and a cell→probe relation (`build_pipeline.md` §PRL section IDs); absent means no probes. Probes stream from the open PRL as SH clusters and lightmap blocks do; demand, reads, drain and settle are `rendering_pipeline.md` §4 (Reflection-probe residency). The CPU keeps records, bindings and the relation, never tiles. Each load's resource set owns its pools, whatever surfaces read them: built off the frame when id 54's records and bindings are readable and bind any face, fluid or world, swapped in with the set and freed at its unload. Fluid and glossy passes borrow them. A section binding no face allocates nothing.

- **Pools by class.** One pool per class; a slot holds one probe's whole record in that class: its tiles and its table row. The water pool holds the authored tile at mip 0, one per array layer. The world-face pool holds colour and distance tiles at the authored edge halved per minimum-blur mip (64² at a 128 capture), with the colour chain from there down, four per layer in a 2×2 grid, each mip with its own wrapped border. A probe binding both holds a slot in each, and each reader binds one pool: fluid and the fluid reflection pass the water pool, the glossy overlay and floor march the world pool. A class with no probes has no pool.
- **Ceilings.** Each class has a fixed slot ceiling, independent of tile size, so the authored size never changes which probes a level keeps. Water's is 256, one array's portable layer limit; world-face's is 1024, four tiles per layer of one array. Both hold at least the level cap (§5.1, Drops and cap), so a level without a usable id 51 always fits all-resident.
- **Per-cell fit.** A camera cell's fit set per class is the probes bound to faces in its id-51 cells at the section's maximum lead and in every pinned cell, a pin widened to its whole cluster as id 49 widens it. A world-face probe counts only with a bound face within the reflection distance of the camera cell's bounds (§5.4). The relation and that test are one level-format source, so the compiler's fit and the runtime's demand cannot disagree. Each set fits its class's ceiling. An over-full cell drops within its class, smallest bound area first, the earlier probe kept on a tie: derived water from the water class, world-only probes, authored or derived, from the world class. One warning per class names the count and the worst cell. Authored water past a cell's water ceiling refuses the build, naming the cell and the ceiling; a probe binding both never drops, so a cell held past either ceiling by such probes refuses too. A probe whose bound faces touch no runtime cell drops first, warning: no camera cell would demand it. Drops are level-wide, deterministic and independent of worker count.
- **Pool size.** Section 54 stores each class's bound, its largest fit set. A streamed pool's slots are its bound times a 5/4 margin, rounded up, capped at the ceiling and at the class's probe count; the margin holds drawn demand the bound does not model, and band probes. Sized once at load, a pool never grows: the fit already guarantees mandatory demand. Seam windows never resize probe pools; a seamless seam's two levels each keep theirs at whole-map size (`rendering_pipeline.md` §4, Seam windows). Compiler and runtime share the sizing and byte functions in level-format, so the Build Summary's pool bytes are the bytes stream mode allocates.
- **Slot-indexed state.** Tiles, table rows and sums are indexed by slot. Each pool also holds a flat map keyed by level probe id, 8 B per entry: its resident flag and slot, and the install time its fade starts from. Readers keep level probe ids, written once at install, and resolve id to slot in their vertex stage, as the lightmap block table does. A face whose probe is not resident renders as a face bound to no probe, and an install fades its reflection in (`rendering_pipeline.md` §7.3a, Probe streaming).
- **Modes.** `POSTRETRO_REFLECTION_PROBE_STREAMING=stream|all-resident`, a dev and test seam: unset streams, any other value fails the load. `all-resident` is the parity baseline: each pool sized to its class's probe count, every probe installed at load and never faded. A class past its ceiling cannot be all-resident: that request warns once, naming the count, and streams both pools. A level without a usable id 51 (empty relation, zero bounds) kept the level-wide cap, so it loads all-resident in either mode; so does one not read through a retained file, with a warning.

| Record | Form |
|---|---|
| Colour array | BC6H `texture_2d_array` at the class's edge and mip count: water one tile per layer, world-face four |
| Distance array | R16Float `texture_2d_array`, the colour array's layers and mip-0 edge, one level |
| Share table | Per slot its box, capture point and slot, then its light entries with shares packed unorm10 RGB per lobe, under a 32 B header (tile layout, slot count, the class's first authored mip, and the reflection distance with its fade start, which water leaves 0). A slot's row uploads with its tiles. Water: one uniform laid out at the water ceiling, 61 472 B, the fluid fragments' binding. World-face: storage sized to the pool |
| Live-lighting sums | One RGB sum per lobe per slot, storage and, for water, uniform usage: water's laid out at its ceiling (24 576 B), world-face's sized to the pool. A compute pass rewrites every resident slot's sums each frame with a probe-term draw; reflecting fragments read them. Never written into the share table or tiles (`rendering_pipeline.md` §7.3a Live lighting) |
| Slot map | VERTEX-only storage, one entry per level probe (above), cleared when an eviction lands and set when an install's batch lands, by the frame thread (`rendering_pipeline.md` §4, Reflection-probe residency) |
| Fluid probe index | Third fluid vertex buffer, owned by the fluid surfaces: one level probe id per vertex, written once at install from the fluid bindings, never by an install or eviction |
| World probe index | One level probe id per world vertex, owned by the level's glossy state, written once at install from the world bindings (`rendering_pipeline.md` §7.3a Glossy world faces) |

A slot costs, borders included, 49 152 B for water and 13 648 B for world-face at the default 128 capture; each doubling of the authored edge quadruples both. A world pool allocates whole 2×2 layers. Each pool's colour (every mip), distance, share table, sums and slot map have a memory-ledger row, five per pool (`probe_colour`, `probe_distance`, `probe_share_table`, `probe_sums`, `probe_slot_map` for water; `probe_world_*` for world-face), so probes count against the 2 GiB floor. The index streams belong to the fluid and glossy meters; the probe byte meter lists them outside its total (`rendering_pipeline.md` §7.8). A pool of no slot binds a 1×1 one-layer dummy for each array, a free table, zeroed sums and an all-non-resident map, and no face samples them; the sums pass never dispatches over it. A level with fluid surfaces and no probes binds such dummies too.

### 5.4 Glossy World Faces

Probes bind static world faces whose material reflects. Runtime: `rendering_pipeline.md` §7.3a Glossy world faces.

- **Default on.** `prl-build` places glossy probes on every build. Streaming is what makes that safe at production scale: a level holds any number of probes, and each pool is sized to its worst camera cell. `--no-glossy-reflections` opts out (`build_pipeline.md` §Build Cache, CLI flags): every map, glossy materials included, then bakes id 54 with −Y shares zero, water tiles at mip 0 alone and no world class or world binding, reads no specular slot, binds no world face, records no overlay and allocates no glossy resource. The switch enters the probe stage's cache key.
- **Fixtures.** In `content/dev/maps/`: `glossy-reflections-test` exercises every facing, capture shadow, a freestanding monument and art direction through `_p` and `_s`; `glossy-reflections-showcase` judges detail and blur by eye. Each README gives the commands.
- **Opt-in.** A material reflects when some texel of its specular slot's mip 0 has `_s` above 0 and a `_p` exponent above the sharpness floor (n = 8). Unless the build opts out, the compiler reads each used material's baked slot once per build and keys the verdicts into the probe stage; the loader applies the same function to the same bytes (`rendering_pipeline.md` §7.3a, Who reflects). A layered sidecar never reflects: the loader binds it a placeholder. A material without `_p` or `_s` never reflects, so rough PBR conversions stay free.
- **Facings.** Facings are assigned map-wide over faces in content order (centroid, then area, then normal), never id order: a face within 1° of up is Up, by water's test; any other joins the first facing seen within 1° of it, or starts its own in its own normal's frame. So each facing takes the frame of its content-least face, and a re-save that renumbers faces moves none. A probe binds faces of one facing and lifts its capture point along that facing's normal; the frame also enters its capture's cache key. An edit that changes which face leads a facing, even far from its probes, re-frames every probe on it, and chains of normals under 1° apart can carry that to a facing the edited face never joins: those probes re-capture, and the bytes still equal a cold build's.
- **Derived probes.** World faces no authored box claims place after water's derived probes. They group as water's do: one facing, one plane height along its normal, fitted boxes matching (a connected component), so faces on other planes or facing the other way never share, and a matte strip or a non-glossy surround never splits a probe. The box fits in the signed axis permutation nearest the facing (a slope fits as its nearest of floor, wall or ceiling, Y winning ties), then grows to hold its faces. The capture point is the group's in-plane area centroid, 2 mm in front of the plane, moved clear of a wall as water's is.
- **Authored probes.** A `reflection_volume` claims glossy faces as it claims water. A box makes one probe per facing of the reflector faces inside it, its box the authored box. A face binds the probe of its facing in the smallest kept box holding its area centroid. A probe binding any world face captures 2 mm in front of the frontmost plane it binds, along the normal, never one a smaller box claims; a probe binding only water captures over the lowest water inside its box, as §5.1. Binding precedes fixing the point: when a probe's point fails to settle, its box drops, the box's faces rebind as if it were absent, and points are fixed again, the smallest such box dropping first. `_capture_offset` (x, 0, z) moves the point within each probe's plane: unchanged on a floor or ceiling, along the wall on a wall. An offset leaving the box is a build error naming the box and facing. A box keeping more than 6 probes warns, naming it and its count; a box room is 6.
- **Front side.** A probe binding world faces serves only faces whose front its capture point lies on, by at least 1 mm along each face's own normal. The rest bind nothing, stay claimed, and one warning names them; a probe left with no face drops. Water-only probes skip the check.
- **Self-transparency.** A glossy probe's primary rays skip every static face lying in one of its bound planes and facing the same way, bound or not, as water is absent from captures. So the reflector, a flush inlay's surround and a coplanar matte strip cast no capture shadow. Faces between two bound planes stay opaque. Shadow rays and the box fit see them all. The transparent set enters the stage key.
- **Capture.** As §5.2, over the probe's facing hemisphere: six-lobe shares, and a non-up probe's facing normal in the stage key. Captures hold no fluid surface, so a glossy wall over a pool shows its bed. Exclusion classifies only up-facing probes, water's and glossy floors'; probes binding walls, ceilings or slopes capture every static brush (§5.2, Exclusion and Behind read).
- **Colour mips.** A probe binding any world face prefilters its colour tile to a chain down to 4²; a probe binding only water keeps mip 0 alone, on any level. Mip m is the solid-angle-weighted mean of the capture's mip-0 radiance over the probe's facing hemisphere alone, under the lobe whose exponent the shared exponent → mip function maps to m, each mip with its own wrapped 1-texel border, then BC6H. A glossy probe's rays pass through its reflector plane, reading black under a floor and the next room through a wall; weighting those texels would darken the horizon, where Fresnel weight is highest, and leak that room. Only mip 0 holds them. The section stores each class its slice: water the authored mip 0, which it reads alone; the world-face class the chain from the minimum blur, mip 1, down, so its tile edge is half the authored edge and no glossy face can read mip 0. The world distance tile is resampled to that edge from the full one, exact for affine fields, so inverse-L1 walls still reconstruct.
- **Reflection distance.** Engine-owned, 24 m, world-face probes only: past it a glossy face's reflection is imperceptible, so its probe costs no slot. A world-face probe whose bound faces all lie farther than that from a camera cell's bounds is outside that cell's fit set (§5.3) and never demanded from it. A glossy face's probe and floor screen-space weight fade to 0 over the distance's last quarter, 18–24 m, by camera-to-fragment distance (`rendering_pipeline.md` §7.3a, Probe streaming). The compiler writes the distance into section 54's header and folds it into the placement memo's key; the runtime reads the header's value, never the constant, so a level's fit and its drawing always agree. No per-probe capture key folds it: a new distance captures only the probes it newly keeps. Water has no reflection distance.
- **Cap.** With a usable id 51 the per-cell fit holds glossy probes (§5.3): over-full world fit sets drop world-only probes, authored or derived, smallest bound area first, and a probe binding water never drops from the world class. Without one, probes binding water, authored then derived, keep their slots of the level cap first; probes binding world faces alone, authored or derived, share what is left, smallest bound area dropping first, and authored probes refuse the build only when those binding water pass the cap alone, the error counting them and naming each box. Either way the drop warning names each dropped probe's faces, and for an authored one its box and facing.
- **Visibility warning.** The capture-point warning (`build_pipeline.md` §Compiler pipeline step 14) covers glossy faces too: a probe whose point sees under half of what it binds, water and glossy faces together, warns, naming what it binds.
- **Art direction.** Every glossy orientation reflects; which surfaces reflect is the author's budget, chosen per texel through materials alone. `_p` above the floor opts a texel in, its exponent sets the blur, and `_s` masks and scales the weight, so grout or worn patches can stay matte on one texture. Strong reflection needs `_t`: an untinted texel reflects 0.04 head-on, rising only at grazing angles. Probe boundaries go behind occluders, never across open floor: probes never blend. A brush standing on a glossy floor takes `_reflection_capture` as on water. Sharpening a material spends probe budget.
- **Player cost.** `reflection_quality` (`player_options.md` §4) is the player's lever: Off draws no overlay and forward writes its one output, byte-identical to a level without glossy faces; Low draws the probe term alone; Medium and above add the floor screen-space layer.

---

## 6. Billboard Sprites

Camera-facing textured quads used for pickups, projectiles, and decorative elements. Characters (enemies, player, NPCs) may use either billboard sprites or 3D models.

### 6.1 Asset Format

Sprite sheets are not used: each frame is an individual PNG, in a collection named by its folder (§1.3).

Every collection loads from a content-addressed layered `.prm` sidecar, whatever
names it: every frame is one `D2Array` layer with its own mip chain. The renderer
re-hashes diffuse/specular/normal frame sets through the shared sprite-collection
key, so the PNGs ship beside the sidecar, and validates that the sidecar
`layer_count` matches the shared directory frame count. A missing or invalid
sidecar warns and decodes the PNGs into a renderer-owned `D2Array`, whose mips the
renderer builds as the bake does (`rendering_pipeline.md` §7.4, Sprite mips), so an
author sees new art before the next build. A sprite named by one `.png` file, which
nothing bakes, takes that path unwarned. A baked normal array gives cutout sprites their glint, and
the specular array masks it.

### 6.2 Lighting

A sprite's light is worked out once per sprite; only a cutout's glint is per pixel. Lighting behavior and fallback paths are defined in `rendering_pipeline.md` §7.4.

---

## 7. Model Geometry

Skinned or static 3D models are the character/prop alternative to billboard sprites (§6). Authored as external glTF under `content/<mod>/models/<name>/` (`.gltf` + `.bin` + sibling textures), referenced by a `MeshComponent` model path (`entity_model.md`). Model glTF loader: `crates/model`.

Weapon `viewmodel` assets and `mesh.mounts` models resolve through the same content-root join as mesh models. Their descriptor paths must be non-empty, use forward slashes, remain relative, and contain no `..` segment. Windows drive, UNC, and backslash forms are invalid on every platform.

**Geometry renders at its authored glTF scale.** The loader consumes vertex POSITION as world-space geometry — no node-transform bake into vertices, no import-time normalization or fit-to-size. World units are meters (idTech2 map geometry converts at 1 unit = 0.0254 m; models are authored directly in meters). Author characters at final size (~2 m tall), facing glTF +Z (`entity_model.md` §4), with the origin between the feet (`y = 0`) — the standing foot-level pivot the reference enemy fixture uses. Skinned meshes render their rest (bind) pose at raw POSITION too, so bind-pose geometry must already be final-scale; a model left in a large export coordinate space renders at that raw scale until baked down.

**One mesh node per model.** The loader loads a single glTF mesh — sibling mesh nodes are ignored, so a multi-mesh export renders only its first chunk. Multiple primitives within that mesh are supported: each becomes a submesh drawn with its own material (the reference models pack several). Exports that split geometry across mesh nodes — one per material, common from Sketchfab/Rodin — must be merged into one mesh whose primitives carry the per-material split. TANGENT is optional and strictly validated: one degenerate tangent rejects the whole model, so omit tangents rather than ship near-degenerate ones.

**Every model vertex carries a tangent in the world's normal-map convention** (§4.3): the tangent runs along increasing U, and the bitangent, `cross(N, T) × sign`, along increasing V, down the image. A model with no TANGENT gets one derived from its UVs; a vertex whose triangles have no UV area takes a unit vector perpendicular to its normal. So does a vertex shared by triangles of opposite UV handedness, whose tangents cancel; authors split UVs at mirror seams. An authored TANGENT keeps its direction and has its handedness converted: glTF's bitangent runs up the image, so the engine sign is `−w`. Authored and derived tangents give the same relief, so one `_n.png` reads alike on a brush and a model. A normal map exported for glTF has its green channel inverted before it becomes an `_n.png`.

**A model material is the sibling bundle beside its base-color PNG.** The siblings are the world's (§4): `_s`, `_n`, `_e`, `_h`, `_p`, `_t`, named `<base-color stem><suffix>.png` in the base-color PNG's own directory. The match is ASCII case-insensitive; two files matching one slot warn and the sorted-first wins. Validation, slot encodings and the bundle address are the world bake's, so the key the loader derives is the key the bake wrote. One key recipe and one sibling lookup serve the compiler, the CLI and the loader; both live in `postretro-level-format`. The glTF's own `normalTexture`, `metallicRoughnessTexture`, `emissiveTexture` and specular extension stay unread: a model enters the closed material vocabulary through sibling files or not at all. A material with no resolvable base-color PNG keys to the all-zero sentinel; an unreadable sibling warns and does the same.

**Glow strength is the glTF material's `extras.emissive`.** It is a number with `materials.toml`'s name, range and warnings (§4.5): `1.0` by default when the bundle has an `_e` map, `0` without one, whatever the value says. Strength stays outside the bundle, so two materials sharing files and differing in strength share a sidecar. A model material's identity is the bundle key and glow strength. The glTF authors a steady strength alone. Animating it is a script's `glow`, which multiplies this strength per drawn instance (`rendering_pipeline.md` §7.8, Model glow).

**Materials must be metallic-roughness glTF.** The loader reads one thing from a glTF material's textures: which PNG is its base color. The loader rejects any glTF that lists an unsupported extension in `extensionsRequired` — notably `KHR_materials_pbrSpecularGlossiness` (common in Sketchfab exports). Convert spec-gloss materials to metallic-roughness (base color = diffuse) before import.

**Unreadable accessors fail the load.** A mesh or skin accessor must be readable before it is read: a short stride, a zero count, a sparse count outside its elements, or a range past its view or buffer is a load error, for optional vertex streams too. A sparse accessor with no buffer view is refused despite being valid glTF, because its `count` sizes an allocation whatever the file's size. Animation samplers take the same check but skip the channel, so that one track holds rest.

**Malformed documents fail the load.** The glTF crate panics on some input it should reject, so every document read parses through one shared entry point that reports those inputs as ordinary validation errors. A new read path must use it, and must not trust a value validation never reaches. Animation channel targets are one: a malformed target skips its channel.

Placed mesh entities carry `Transform.scale = 1`; no FGD or descriptor scale override exists (`entity_model.md` §4). On-screen size is entirely the authored geometry.

**Sockets (named attachment points).** A model node may carry a glTF `extras` socket tag naming an attachment point — the same per-node extras channel as hit-zone and pose tags. On skinned models the tag rides a skin joint (resolved to that joint and posed with the skeleton). On rigid models it rides the mesh node itself (identity transform) or a descendant (static rest transform in the mesh node's local frame). A descriptor's `attachments` map assigns socket names to content-relative prop-model paths. At spawn, it resolves into the `MeshComponent` attachment list (`entity_model.md`), whose entries mount loaded prop model handles at resolved socket bindings. Attachments render as rigid instances at the holder's posed socket. `mesh.mounts` adds a per-item attachment map of models baked for the character's rig; an entry mounts over the base map only while its item is carried (`entity_model.md` §2, Weapon mounts). Each entry names its own sockets; no socket is hard-coded. Presentation-only, with one exception — sockets never participate in collision, hit-zone raycasts, or gameplay queries. An entry mounts while its item is carried: a pawn's active weapon; for an NPC, the wielded weapon's `attachments`, each holstered weapon's `holstered` map, and each worn gear item's entry (`entity_model.md` §2, Equipment sets). One gameplay query reads sockets: the host NPC shot's origin and near-path gate read the fired weapon's posed `muzzle` socket, or the entry's `muzzleSocket` on the body (`entity_model.md` §2, Weapon mounts). Collision and hit zones still ignore sockets.

**Socket-mounted weapons and props.** Verify mount orientation in the engine frame, never a Blender render. Engine reads raw glTF joint matrices; Blender imports reorient bones and flip the up-axis. Normal workflow: `postretro solve-weapon-mount` declares raw-frame weapon barrel/up axes, emits a `prop_to_gltf.py` bake, then checks the baked asset. `extras.mount` persists the axes and baked Euler correction, so checks reuse declared intent. Bake scale must be finite and positive.

**One bake per weapon and rig.** A rigid mount fits only rigs whose hand frames match its solve; each rig gets its own bake. `--check` measures orientation only; scale and grip are proven by eye.
- Each character names the bake fitted to its own rig in `mesh.mounts`.
- A bake lives in its weapon's folder as `<rig>.gltf`, with its own `<rig>.bin`, sharing the folder's textures. `<rig>` is the character model's folder name. Characters on one rig share the file.
- A bake never replaces or edits the folder's viewmodel, its buffer or its textures. `prop_to_gltf.py` rewrites textures in its output folder, so export to a scratch folder and copy in only `<rig>.gltf` and `<rig>.bin`.
- A weapon folder whose raw source lives outside the repo holds bakes only. No unfitted `model.gltf` remains there.
- The bake of a weapon an NPC fires carries a rigid `muzzle` socket at its barrel tip. Art is gameplay: re-baking or moving that node moves where the NPC's shots start and which cover blocks them. `--check` proves neither, so a bake edit re-runs the shot-origin and near-path checks.

Solver uses a rigid, proper socket frame at its reference pose. Invalid, sheared, or reflected frames are rejected. Geometric barrel/up detection is an unverified assist, never authoring truth. `socket_dump` is a diagnostic/parity tool, not a required author workflow.

**Shared clip libraries.** A clip library is a mesh-less glTF of named joints, their rest TRS, and clips. A skinned model names one through document-level `extras.clipLibrary`, a path relative to the model. Characters then ship as mesh and skeleton: adding a clip is one library edit, not a per-character rebuild. Authoring: `docs/character-animation.md`.

- **Binding.** The model loader binds at load, into ordinary per-model clips in the mesh's joint order. Runtime consumers never see a library.
- **Contract.** Joints match by exact name. Library tracks are deltas from the library's rest, composed with the mesh's rest; a rig whose clips are not rest-relative cannot use a library. Root translation scales by the ratio of root rest heights. Non-root translation and all scale drop, so proportions stay the mesh's. Composition keeps the mesh's rest offset in every frame, so a mesh posed unlike its library (an A-pose on a T-pose library) plays every clip off by that difference. Matching rests is content work, not a load-time retarget: `tools/rest_to_library.py` re-rests a bound mesh onto its library's rotations, re-skinning the mesh into that pose. One mismatch is allowed: a root-only yaw. Composition carries it as a whole-body turn, root motion included, so a +Z mesh may bind a library authored facing −Z. The turn pivots about the root's rest point, not the model origin.
- **Precedence.** Embedded clips stay valid and list first. A same-named embedded clip overrides the library's, silently.
- **Clip events.** A glTF animation's `extras.events` lists `{ name, time }`, seconds from the clip's start. An `end` makes the event a span. Names start with a letter or underscore and hold letters, digits and underscores. They are case-sensitive and unique within a clip. Descriptor `action.at` checks the same rule. Events belong to the clip, never the descriptor, so every character on a library shares them, and an overriding embedded clip replaces them with its own. `mixamo_to_gltf.py --event` writes them before trims run. Each trim keeps the events inside its half-open span, `[start, end)`, shifted by its start key. So an event on a cut's key belongs to the trim starting there, at time 0, never to the windup ending there. A malformed list warns, and the clip loads with no events. Gameplay reads them on the host alone, because clips stay outside the compatibility digest (`networking.md`). Consumers: `entity_model.md` §7c, Clip-timed attacks; and weapon clips (§Components), which read them for presentation on every peer.
- **Weapon viewmodels and arms.** Authoring contract for weapon clips (`entity_model.md` §Components).
  - A viewmodel with clips is skinned: the loader drops animation on a model with no skin. Its travel is keyed on a joint below the root, because the loader removes net sideways and forward travel from the root joint.
  - A weapon offers sockets `grip_r` and `grip_l`; an arms model offers `palm_r` and `palm_l` on leaf joints under the hands. Both frames match: origin at the palm's centre, −Z toward the fingertips, +Y out of the back of the hand.
  - An arms model tags each arm chain with `poseMask` `armL` or `armR` and `handL` or `handR`, and carries a looping clip `hold` that poses the fingers. A span `release_l` or `release_r` on a view clip frees that hand.
- **Raw data.** A model's joints and rest stay raw on load. Only two rewrites touch tracks: binding composes library tracks, and root-motion neutralization rewrites a model's own root tracks.
- **Mechanism vs policy.** The engine names no rig. Joint names are a content contract between a library and its meshes; Mixamo policy lives in the conversion tool.
- **Clip use.** Shipped characters play each clip as what it shows: walk for walking, run for running. Use the clips a character has, and never stand one in for another when the right one exists.
- **Failure.** A character stuck in rest pose is the worse outcome, so these fail the load: an unreadable library, a mesh root absent from it, no selected locomotion root, root rest heights with no finite positive ratio, and a library with no clips on a model with none of its own. A malformed reference (backslashes and non-UTF-8 escapes included) warns and reads as absent; a static model ignores its reference. Binding warns once per model on parent mismatches, unbound non-leaf joints and repeated library node names. `dist` stage 4 refuses a skinned model under `models/` whose library is missing or outside the mod root.

**Mixamo licence.** Mixamo assets may live in a project's repo and ship in its game. They may not be offered as downloads for other creators. The SDK bundle ships no game content (`build_pipeline.md` §SDK bundle), so it carries no Mixamo assets.

---

## 8. Resource Ownership

The renderer owns all GPU-side resources: wgpu buffers, textures, samplers. CPU-side decoded data (UI textures) lives outside the renderer. At level load, baked `.prm` bytes are parsed and uploaded to the GPU; the renderer returns opaque handles. Other subsystems borrow these handles — they never call wgpu directly.

### 8.1 Texture Types

| Type | Location | Description |
|------|----------|-------------|
| `postretro_ui::UiTexture` | `crates/ui/src/ui_texture.rs` (`postretro-ui`) | CPU-side `{ data, width, height }`. RGBA8 decoded from PNG. Used for splash and HUD blits. No wgpu handles. |
| `LoadedTexture` | `crates/renderer/src/render/loaded_texture.rs` | World- and model-material GPU resources: wgpu handles for diffuse, specular, normal, and emissive slots plus `mip_count`. World and model loading consume every slot the sidecar declares and bind neutral or black placeholders for the rest. A model never reads the surface map's relief or reflection channels. Model textures dedupe by bundle key and model materials by (bundle key, glow strength). Lives inside the renderer module to preserve the "Renderer owns GPU" invariant. |

### 8.2 Lifecycle

| Phase | Action |
|-------|--------|
| Level load | Parse PRL `TextureNames` and `TextureCacheKeys`. Off the main thread (`boot_sequence.md` §2): open and parse each `.prm` sidecar on the engine load pool, then upload mip chains into the load's renderer set on the upload thread (`rendering_pipeline.md` §3). Predict the level's models, key each by content, and parse and upload only the ones the shared cache lacks; a model upload resolves each glTF-derived content key, loads only the diffuse slot from its `.prm`, and binds neutral specular and normal placeholders. The set builds the samplers the renderer's pools lack. The commit publishes the set and distributes handles. |
| Gameplay | Material and model handles are stable; none are allocated or released during gameplay. Baked lighting residency is the exception (below). Live graphics settings that must reach a per-material uniform rewrite that buffer's CONTENTS (`queue.write_buffer`) — see the Surface Depth on/off switch in §4.6 — rather than rebuilding a bind group. |
| Debug descriptor reload | Visual asset path additions or changes stay deferred in the installed descriptor snapshot. The latest authored snapshot promotes at the next level's commit, and that load predicts its models from it at dispatch. Gameplay never uploads a model or sprite collection. |
| Level unload | Release the level's renderer set: its textures, geometry and every other per-load resource. Its handles become invalid. Shared models stay in the cache. |

Material textures and models load once at level load, with no incremental loading during gameplay. Each load owns its renderer resources as one set, dropped whole at release; release creates nothing and frees no shared entry (`rendering_pipeline.md` §3).

**Shared model cache.** Uploaded models, with the hit-zone and clip source built from the same parse, outlive the load that made them: a level change that keeps a model pays no re-parse or re-upload.

- **Key.** A versioned digest over the content of every file that shapes the result — the `.gltf`, every buffer it references (external or data URI), the clip library a skinned model names with every buffer it references, the base-color texture each material keys with every sibling map beside it, and each referenced `.prm` sidecar — plus every install-time parameter, never a path. A hit is indistinguishable from a fresh load, and an edited file always misses. The level load derives keys on its pool; the renderer only compares them. A parameter that stops shaping models, as Surface Depth does while model materials resolve flat at every tier, stays out of the key, so changing it still hits. A change to the derivation bumps the key version, so every older entry misses.
- **References.** Every resident set and uncommitted build that draws a model holds its entry, so at most one copy of a shared model is resident across two levels.
- **Entry.** Only a commit adds entries: it enters its set's new models at publish, and its synchronous miss fallback adds the model it loads. A build only offers its uploads; a failed or cancelled load leaves the cache as it found it, even when its upload finishes after the cancel.
- **Free.** A release frees none. Each commit sweeps once, after its model install, freeing every entry no resident set or uncommitted build references, so its miss fallback can still hit an entry only the released level held. Over-predicted models leave the published set at commit and free in that sweep.
- **Suspend** drops the cache with the renderer; the first load after resume uploads every model it uses.

**Baked lighting residency is the exception.** Baked lighting streams during play from a file handle the level retains. Cluster SH (id 50) installs and evicts per cluster. The static lightmap and shadowmask (ids 22/42) install and evict per cell block, as a pair, across renderer-owned lightmap and mask pools sized at load, which repack at a drain and grow only as a logged safety net. Both share one read issuer, one decode pool that takes each queued item by its live class, and one per-drain budget, and level unload releases the pools, the handle and the workers. A level without usable portals or a usable residency set (id 51), or one run with lightmap streaming set to all-resident, loads its lightmap blocks whole; SH `off` mode loads SH whole. See `rendering_pipeline.md` §4, *Cluster SH residency* and *Lightmap cell-block residency*.

**Mover probe channel residency (id 57).** Each payload block, direct and bounce, is placed by the compiler: resident in id 57 up to its 8 MiB bar, streamed with id 50's cells past it (`build_pipeline.md` §PRL section IDs). Indexes, records, masks, mover entries, depth and ramps always load whole.
- *Tables.* Each block has one level table: `mover_channel_table` (direct, read by both direct compose passes) and `mover_bounce_table` (bounce, read by the indirect pass), each also holding the per-frame t′ block. A resident block's table holds its payload at a fixed base per cell, written at load after the same checks a streamed arrival runs. A whole load (SH streaming `off`) reads a streamed block's payload from id 50 at load, so it is resident the same way.
- *Streamed.* A streamed level gives each listed cell of a streamed block a fixed range of its table's pool, at the cell's prefix offset among the listed cells. Every cluster covering a listed cell carries that cell's row and holds one `(57, cell)` storage reference under the install journal, as a sparse row does. Every arriving row is checked where its chunk is decoded, on the read/decode workers, by the checker the renderer names for the level: run lengths, finite halves, and, for the direct block, each record's mask tight against its q bytes, every record of the cell whether the table gates it or not, as the whole load checks it, and each borrowed id-41/45 term present and finite, for every cell the row can write. The chunk carries the verdict to the drain, and a failing row refuses the cluster there; placement reads record headers only (`rendering_pipeline.md` §4, Write stream). The first reference makes the cell resident; the stream thread builds its payload from the cluster's rows and publishes the cell's base in the same install batch, after the payload. The last release frees the range and marks the cell not resident in the eviction's batch, before any install can reuse it; a cell referenced again before that flush stays placed. A cell not resident composes as with no section: residency, never a light- or mover-driven switch.
- *Sizing.* Each pooled table holds its block's whole payload from load (owner decision): a table is never created, grown or copied in play, and no install waits on its room. The load's `MoverProbeChannel` info line reports both tables' pool bytes. Pooled bytes join the SH pools' active capacity; the memory ledger reports them as their own pool, `sh_mover_tables`, in physical bytes (`rendering_pipeline.md` §12).
- *Depth.* Closed-pose tiles stay on the CPU for the level, checked finite and decoded once, with one base tile per probe carrying mover depth (the blend runs through it), in the host row `mover_closed_pose_depth_tiles` outside the GPU total. Live tiles sit in the whole-resident depth-tile texture, priced in `depth_tiles` with id 59's, and never enter a pool. Unload drops all of it; the next load has no live tile.

**GPU-only baked payloads leave the CPU at upload.** The lightmap's irradiance and direction blocks and the shadowmask's mask blocks have no CPU reader after upload. A streamed load never holds them whole: it keeps only the id-22 and id-42 indexes, and each drain reads just the block ranges it installs. An all-resident install — the game's and the capture harness's — moves them out of the loaded level into the upload, which drops them once the pool holds the texels. Either way the loaded level keeps only the block indexes (header, block records, the shadowmask slot table); index types carry no payload, so nothing can re-validate or re-upload from a retained level. An install with no renderer uploads nothing and keeps the payloads. This is safe because every load and reload re-reads the level from disk; a future path that rebuilds GPU lighting from a retained level must re-read instead. Blocks are stored raw or zstd-coded: a pair's stored frames drop once it decodes and its decoded planes once they upload, so a pair holds at most one coded and one decoded copy.

### 8.3 Material Sampler Pools

The renderer maintains two sampler pools for the full renderer's lifetime, each with one sampler per distinct `mip_count` and `lod_max_clamp = (mip_count - 1) as f32`. World and mover materials select from the world pool: fully linear filtering with 16× anisotropy, seeded with `{1}` for placeholders. Skinned-model materials instead select from the character pool, also seeded with `{1}`. A load's set build creates, into the set, a sampler for each mip count its textures or models need and neither pool holds; publish merges them into the pools. A lookup miss is a logic error. Its sampler uses nearest magnification, linear minification and mip filtering, and anisotropy `1`, keeping close character texels crisp while retaining mip-filtered distance stability. Both pools accumulate entries across level reloads but never shrink. Each material binds its selected sampler at the existing group-1 binding 5, so the separate pool does not consume another shader sampler binding.

### 8.4 Renderer Contract

CPU asset and decoded pixel data may live outside renderer. GPU resources do not. Renderer creates and owns textures, samplers, bind groups, and buffers, then returns opaque handles for other subsystems to store. Other subsystems never call wgpu or inspect GPU resources.

Renderer uses handles to bind textures and buffers during draw calls. If a handle is invalid (stale reference after level unload), the engine must prevent use — this is a logic error, not a recoverable condition.

---

## 9. Non-Goals

- **Import-time model normalization.** Models render at their authored glTF scale — no fit-to-size, unit conversion, or auto-rescale at load. Author geometry at final world size (§7).
- **WAD file support.** All textures are PNGs. No Quake/Half-Life WAD import or export.
- **Runtime texture generation.** No render-to-texture for portals, security cameras, or mirrors, with one exception: at reflection quality very high and ultra, one mirrored view per frame for the selected water plane. Reflection probes capture at compile time (§5). Fluid screen-space reflections march the frame already drawn and render no second view; the planar exception is `rendering_pipeline.md` §7.3a (Planar layer).
- **GPU asset hot-reload.** Textures and models are loaded once per level. Descriptor tuning may refresh, but visual asset path changes wait for the next level install. One development-only exception: a saved sky image updates the running sky (§4.9).
- **Procedural textures.** No noise-based or shader-generated textures. All surfaces use authored PNGs.
- **Material texture streaming / virtual textures.** All material textures for a level load upfront, with no partial or on-demand loading. Baked lighting (SH clusters, lightmap and shadowmask cell blocks) does stream; see §8.2.
