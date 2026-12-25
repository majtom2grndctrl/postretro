use super::*;
use glam::Vec3;
use postretro_render_data::material::{Material, SurfaceDepth};

// -- Fixtures --

/// An eye far above any band: the eye bound never engages.
const FAR_EYE: f32 = f32::INFINITY;

/// A view-march result at `uv` and signed `height`, marched at `scale` through
/// a band peaking at `peak` — what the self-shadow and AO terms read when a
/// test wants to place a hit directly.
fn hit_at(uv: [f32; 2], height: f32, scale: f32, peak: f32) -> SurfaceDepthHit {
    SurfaceDepthHit {
        height_meters: height,
        depth_scale_meters: scale,
        peak_raise: peak,
        ..SurfaceDepthHit::flat(uv)
    }
}

/// Authored `_h.png` values.
const BLACK: u8 = 0;
const PLANE: u8 = 128;
const WHITE: u8 = 255;

/// What `textureLoad(..).g` returns for each authored value: the bake stores
/// `G = 255 − h`.
fn stored(authored: &[u8]) -> Vec<f32> {
    authored
        .iter()
        .map(|&h| f32::from(255 - h) / 255.0)
        .collect()
}

fn field(width: i32, height: i32, stored_g: &[f32], levels: u32) -> SurfaceDepthField<'_> {
    SurfaceDepthField {
        width,
        height,
        stored_g,
        quantize_levels: levels,
    }
}

/// The quantized band the uniform would carry for these authored values: the
/// load-time extraction over one level, then the material's quantization.
fn band(authored: &[u8], levels: u32) -> SurfaceRelief {
    let rg: Vec<u8> = authored.iter().flat_map(|&h| [0u8, 255 - h]).collect();
    surface_relief_from_surface_map(
        &[(authored.len() as u32, 1, &rg)],
        SURFACE_MAP_RG_BYTES_PER_TEXEL,
    )
    .at(0)
    .quantized(levels as f32)
}

/// Deterministic authored bytes, no libm involved.
fn noise(len: usize, seed: u32) -> Vec<u8> {
    let mut state = seed | 1;
    (0..len)
        .map(|_| {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            (state & 0xFF) as u8
        })
        .collect()
}

/// Unit azimuths from integer vectors (sqrt is correctly rounded everywhere).
fn azimuths() -> Vec<[f32; 2]> {
    [
        (1, 0),
        (3, 1),
        (1, 1),
        (1, 3),
        (0, 1),
        (-1, 2),
        (-1, 1),
        (-2, 1),
        (-1, 0),
        (-3, -1),
        (-1, -1),
        (-1, -3),
        (0, -1),
        (1, -2),
        (1, -1),
        (2, -1),
    ]
    .iter()
    .map(|&(x, y): &(i32, i32)| {
        let len = ((x * x + y * y) as f32).sqrt();
        [x as f32 / len, y as f32 / len]
    })
    .collect()
}

// -- Packing --

fn march_fields(max_steps: u32, base_mip: u32, has_depth: bool, budget: u32) -> SurfaceDepthMarch {
    SurfaceDepthMarch {
        max_steps,
        base_mip,
        has_depth,
        shadow_light_budget: budget,
        cutout: CutoutClosing::NONE,
    }
}

#[test]
fn march_word_round_trips_every_packed_field() {
    for fields in [
        march_fields(24, 0, true, 2),
        march_fields(1, 7, true, 0),
        march_fields(255, 15, false, 15),
    ] {
        assert_eq!(
            unpack_surface_depth_march(pack_surface_depth_march(fields)),
            fields
        );
    }
}

#[test]
fn march_word_clamps_rather_than_wrapping() {
    let fields =
        unpack_surface_depth_march(pack_surface_depth_march(march_fields(9999, 99, true, 9999)));
    assert_eq!(fields.max_steps, SURFACE_DEPTH_MAX_STEPS);
    assert_eq!(fields.base_mip, SURFACE_DEPTH_BASE_MIP_MASK);
    assert_eq!(fields.shadow_light_budget, SURFACE_DEPTH_SHADOW_BUDGET_MASK);
    assert!(fields.has_depth);
    // A clamped field must never bleed into its neighbours.
    assert_eq!(
        pack_surface_depth_march(march_fields(9999, 99, true, 9999)),
        SURFACE_DEPTH_MAX_STEPS
            | (SURFACE_DEPTH_BASE_MIP_MASK << SURFACE_DEPTH_BASE_MIP_SHIFT)
            | SURFACE_DEPTH_HAS_DEPTH_BIT
            | (SURFACE_DEPTH_SHADOW_BUDGET_MASK << SURFACE_DEPTH_SHADOW_BUDGET_SHIFT),
    );
}

#[test]
fn every_material_step_cap_fits_the_packed_byte() {
    for material in [
        Material::Concrete,
        Material::Metal,
        Material::Grate,
        Material::Wood,
        Material::Glass,
        Material::Default,
    ] {
        assert!(
            material.surface_depth().max_steps <= SURFACE_DEPTH_MAX_STEPS,
            "{material:?}: max_steps would be clamped by the packed word",
        );
    }
}

// -- Uniform resolve --

fn resolve_on(carving: SurfaceDepth, mip_count: u32, requested: u32) -> SurfaceDepthUniform {
    SurfaceDepthUniform::resolve(
        carving,
        SurfaceDepthQuality::On,
        true,
        mip_count,
        requested,
        SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
    )
}

#[test]
fn a_material_without_a_surface_map_resolves_flat() {
    let carving = Material::Concrete.surface_depth();
    assert!(carving.is_enabled());
    let resolved = SurfaceDepthUniform::resolve(
        carving,
        SurfaceDepthQuality::On,
        false,
        11,
        SURFACE_DEPTH_RESIDENT_BASE_MIP,
        SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
    );
    assert_eq!(resolved, SurfaceDepthUniform::FLAT);
    assert!(!resolved.has_depth);
    assert_eq!(resolved.march_word() & SURFACE_DEPTH_HAS_DEPTH_BIT, 0);
}

/// The has-depth bit is the ONLY guard against the R8 placeholder, because
/// the placeholder's `g = 0` means maximum raise, not flat.
#[test]
fn the_march_never_runs_without_the_has_depth_bit() {
    // What the placeholder would do if marched: lift the face by its full depth.
    let placeholder = [0.0f32; 4];
    let f = field(2, 2, &placeholder, 0);
    assert_eq!(f.texel_height(0, 0), SURFACE_HEIGHT_MAX_RAISE);

    for quality in SurfaceDepthQuality::ALL {
        for relief in [
            SurfaceRelief::FULL_RANGE,
            SurfaceRelief {
                peak_raise: SURFACE_HEIGHT_MAX_RAISE,
                trough: 0.0,
            },
            SurfaceRelief::FLAT,
        ] {
            let resolved = SurfaceDepthUniform::resolve(
                Material::Concrete.surface_depth(),
                quality,
                false,
                1,
                SURFACE_DEPTH_RESIDENT_BASE_MIP,
                SurfaceReliefLevels::splat(relief),
            );
            assert!(
                !surface_depth_has_map(resolved.march_word(), resolved.depth.depth_meters),
                "{quality:?}/{relief:?}: a non-surface-map slot must never pass the march gate",
            );
            // Belt and braces: even a shader that ignored the bit would find
            // an empty band and march nothing.
            assert!(resolved.relief.is_flat());
        }
    }
    // The gate reads the bit, not the depth: a positive depth alone is not enough.
    assert!(!surface_depth_has_map(0, 6.0));
    assert!(surface_depth_has_map(SURFACE_DEPTH_HAS_DEPTH_BIT, 6.0));
    assert!(!surface_depth_has_map(SURFACE_DEPTH_HAS_DEPTH_BIT, 0.0));
}

#[test]
fn a_flat_prefix_with_a_surface_map_still_resolves_flat() {
    let flat = Material::Glass.surface_depth();
    assert_eq!(
        resolve_on(flat, 11, SURFACE_DEPTH_RESIDENT_BASE_MIP),
        SurfaceDepthUniform::FLAT
    );
}

#[test]
fn an_all_mid_gray_map_uploads_exactly_what_no_map_does() {
    // An empty band marches nothing.
    for levels in 0..=16u32 {
        let depth = SurfaceDepth {
            quantize_levels: levels,
            ..Material::Concrete.surface_depth()
        };
        let resolved = SurfaceDepthUniform::resolve(
            depth,
            SurfaceDepthQuality::On,
            true,
            11,
            SURFACE_DEPTH_RESIDENT_BASE_MIP,
            SurfaceReliefLevels::splat(band(&[PLANE; 16], levels)),
        );
        assert_eq!(resolved, SurfaceDepthUniform::FLAT, "levels {levels}");
    }
}

#[test]
fn the_relief_band_is_quantized_with_the_material_levels() {
    let depth = Material::Concrete.surface_depth();
    let resolved = SurfaceDepthUniform::resolve(
        depth,
        SurfaceDepthQuality::On,
        true,
        11,
        SURFACE_DEPTH_RESIDENT_BASE_MIP,
        SurfaceReliefLevels::splat(SurfaceRelief {
            peak_raise: 0.3,
            trough: -0.25,
        }),
    );
    let levels = depth.quantize_levels as f32;
    assert_eq!(
        resolved.relief.peak_raise,
        surface_height_quantize(0.3, levels)
    );
    assert_eq!(
        resolved.relief.trough,
        surface_height_quantize(-0.25, levels)
    );
}

#[test]
fn a_nonsense_relief_folds_into_the_legal_band() {
    let folded = SurfaceRelief {
        peak_raise: f32::NAN,
        trough: 7.0,
    }
    .quantized(0.0);
    assert_eq!(folded, SurfaceRelief::FLAT);
    let wide = SurfaceRelief {
        peak_raise: 9.0,
        trough: -9.0,
    }
    .quantized(0.0);
    assert_eq!(
        wide,
        SurfaceRelief {
            peak_raise: 1.0,
            trough: -1.0
        }
    );
}

#[test]
fn base_mip_never_exceeds_the_uploaded_chain() {
    let carving = Material::Concrete.surface_depth();
    // A single-level chain (the 1x1 placeholder shape) must still be a legal
    // textureLoad level, whatever residency asks for.
    assert_eq!(resolve_on(carving, 1, 0).base_mip, 0);
    assert_eq!(resolve_on(carving, 0, 0).base_mip, 0);
    assert_eq!(resolve_on(carving, 1, 9).base_mip, 0);
    // A streamed-down chain keeps the level streaming asked for.
    assert_eq!(resolve_on(carving, 11, 3).base_mip, 3);
    assert_eq!(resolve_on(carving, 4, 9).base_mip, 3);
}

#[test]
fn a_requested_base_mip_survives_the_packed_word() {
    let carving = Material::Concrete.surface_depth();
    let fields = unpack_surface_depth_march(resolve_on(carving, 11, 3).march_word());
    assert_eq!(fields.base_mip, 3);
    assert!(fields.has_depth);
}

// -- Off and On --

#[test]
fn the_switch_defaults_to_on_because_the_feature_ships_enabled() {
    assert_eq!(SurfaceDepthQuality::default(), SurfaceDepthQuality::On);
}

#[test]
fn the_switch_has_exactly_two_states() {
    // The player's levels differ in range alone. A third state here would have
    // to change the carve, and the one that existed only cut its steps short.
    assert_eq!(
        SurfaceDepthQuality::ALL,
        [SurfaceDepthQuality::Off, SurfaceDepthQuality::On]
    );
}

const CARVING: [Material; 5] = [
    Material::Concrete,
    Material::Metal,
    Material::Grate,
    Material::Wood,
    Material::Default,
];

#[test]
fn off_forces_every_carving_material_flat() {
    for material in CARVING {
        let carving = material.surface_depth();
        assert!(carving.is_enabled(), "{material:?} must carve at On");
        assert_eq!(
            SurfaceDepthQuality::Off.apply(carving),
            SurfaceDepth::FLAT,
            "{material:?} must be forced flat at Off"
        );
        let resolved = SurfaceDepthUniform::resolve(
            carving,
            SurfaceDepthQuality::Off,
            true,
            11,
            SURFACE_DEPTH_RESIDENT_BASE_MIP,
            SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
        );
        assert_eq!(resolved, SurfaceDepthUniform::FLAT);
        assert_eq!(
            resolved.march_word(),
            0,
            "{material:?}: Off must pack the historical all-zero march word"
        );
    }
}

#[test]
fn on_is_exactly_the_material_prefix_values() {
    for material in CARVING {
        let carving = material.surface_depth();
        assert_eq!(
            SurfaceDepthQuality::On.apply(carving),
            carving,
            "{material:?}: On must pass the per-prefix tuning through unmodified"
        );
        let resolved = resolve_on(carving, 11, SURFACE_DEPTH_RESIDENT_BASE_MIP);
        assert_eq!(resolved.depth, carving);
        assert_eq!(
            resolved.shadow_light_budget, SURFACE_DEPTH_SHADOW_LIGHT_BUDGET,
            "{material:?}: On gets the full self-shadow budget"
        );
        assert!(resolved.has_depth);
    }
}

#[test]
fn only_on_budgets_a_self_shadow_march() {
    assert_eq!(SurfaceDepthQuality::Off.shadow_light_budget(), 0);
    assert_eq!(
        SurfaceDepthQuality::On.shadow_light_budget(),
        SURFACE_DEPTH_SHADOW_LIGHT_BUDGET
    );
    // The budget must survive its packed field without clamping.
    const { assert!(SURFACE_DEPTH_SHADOW_LIGHT_BUDGET <= SURFACE_DEPTH_SHADOW_BUDGET_MASK) };
}

#[test]
fn a_flat_material_is_switch_independent() {
    // Glass is flat by intent; neither state may make it march, and both must
    // produce the identical all-zero row.
    let flat = Material::Glass.surface_depth();
    for quality in SurfaceDepthQuality::ALL {
        assert_eq!(quality.apply(flat), SurfaceDepth::FLAT);
        assert_eq!(
            SurfaceDepthUniform::resolve(
                flat,
                quality,
                true,
                11,
                SURFACE_DEPTH_RESIDENT_BASE_MIP,
                SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
            ),
            SurfaceDepthUniform::FLAT
        );
    }
}

/// A non-finite authored depth must never reach the GPU.
#[test]
fn a_non_finite_authored_depth_resolves_flat() {
    for bad in [f32::INFINITY, f32::NAN] {
        let depth = SurfaceDepth {
            depth_meters: bad,
            quantize_levels: 8,
            max_steps: 16,
            fade_distance_meters: 10.0,
        };
        let resolved = SurfaceDepthUniform::resolve(
            depth,
            SurfaceDepthQuality::On,
            true,
            4,
            0,
            SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
        );
        assert_eq!(
            resolved,
            SurfaceDepthUniform::FLAT,
            "an authored depth of {bad} must resolve flat, not reach the shader",
        );
    }
}

/// The ceiling is a real constraint on the value that reaches the GPU, not
/// an assertion about one hardcoded table.
#[test]
fn an_over_deep_authored_depth_is_clamped_to_the_ceiling() {
    let ceiling = surface_depth_max_authored();
    let depth = SurfaceDepth {
        depth_meters: ceiling * 10.0,
        quantize_levels: 8,
        max_steps: 16,
        fade_distance_meters: 10.0,
    };
    let resolved = SurfaceDepthUniform::resolve(
        depth,
        SurfaceDepthQuality::On,
        true,
        4,
        0,
        SurfaceReliefLevels::splat(SurfaceRelief::FULL_RANGE),
    );
    assert!(resolved.depth.depth_meters <= ceiling);
    // Still marching — the clamp bounds the depth, it does not disable it.
    assert!(resolved.has_depth);
}

// -- Encoding and quantization --

#[test]
fn mid_gray_is_exactly_the_plane_at_every_level_count() {
    let g = stored(&[PLANE])[0];
    assert_eq!(surface_height_fraction(g).to_bits(), 0.0f32.to_bits());
    assert_eq!(surface_height_fraction_from_byte(255 - PLANE), 0.0);
    for levels in 0..=255u32 {
        assert_eq!(
            surface_height_quantize(0.0, levels as f32).to_bits(),
            0.0f32.to_bits(),
            "mid-gray must quantize to +0.0 at {levels} levels",
        );
    }
}

#[test]
fn the_signed_fraction_is_linear_in_the_authored_byte() {
    assert_eq!(surface_height_fraction(stored(&[BLACK])[0]), -1.0);
    assert_eq!(
        surface_height_fraction(stored(&[WHITE])[0]),
        SURFACE_HEIGHT_MAX_RAISE
    );
    for h in 0..=255u8 {
        let expected = (f32::from(h) - 128.0) / 128.0;
        assert_eq!(surface_height_fraction(stored(&[h])[0]), expected, "h {h}");
        assert_eq!(
            surface_height_fraction_from_byte(255 - h),
            expected,
            "h {h}"
        );
    }
}

/// The byte recovery must tolerate a unorm decode that is a hair off `G/255`.
#[test]
fn the_stored_byte_is_recovered_from_a_slightly_inexact_unorm() {
    for byte in 0..=255u8 {
        let exact = f32::from(byte) / 255.0;
        for jitter in [-1.0e-4f32, 0.0, 1.0e-4] {
            assert_eq!(
                surface_height_fraction(exact + jitter),
                surface_height_fraction_from_byte(byte),
                "byte {byte} jitter {jitter}",
            );
        }
    }
}

/// `floor(x + 0.5)` and Rust's `f32::round` disagree at a negative exact half step, and
/// WGSL's half-to-even disagrees with both elsewhere. The rule is floor.
#[test]
fn quantization_at_an_exact_half_step_follows_floor_plus_half() {
    // Authored 96 is s = −32/128 = −0.25 exactly.
    let s = surface_height_fraction(stored(&[96])[0]);
    assert_eq!(s, -0.25);
    // 6 levels: −1.5 → floor(−1.0) = −1 → −1/6. Half-away gives −2; half-even −2.
    assert_eq!(surface_height_quantize(s, 6.0), -1.0 / 6.0);
    // 2 levels: −0.5 → floor(0.0) = 0. Half-away gives −1; half-even gives 0.
    assert_eq!(surface_height_quantize(s, 2.0), 0.0);
    // Positive half step: 0.25 · 6 = 1.5 → 2 → 1/3. Half-even would also give 2.
    assert_eq!(surface_height_quantize(0.25, 6.0), 2.0 / 6.0);
    // 0.25 · 2 = 0.5 → 1 → 0.5. Half-even would give 0.
    assert_eq!(surface_height_quantize(0.25, 2.0), 0.5);
}

#[test]
fn quantization_is_per_direction_and_saturates_at_the_full_depth() {
    for levels in 1..=16u32 {
        let l = levels as f32;
        assert_eq!(surface_height_quantize(-1.0, l), -1.0);
        // White is 127/128, which every level count up to 64 rounds to 1.
        assert_eq!(surface_height_quantize(SURFACE_HEIGHT_MAX_RAISE, l), 1.0);
    }
    assert_eq!(
        surface_height_quantize(SURFACE_HEIGHT_MAX_RAISE, 0.0),
        SURFACE_HEIGHT_MAX_RAISE
    );
}

#[test]
fn sampling_wraps_like_address_mode_repeat() {
    let g = stored(&[PLANE, 160, 96, BLACK]);
    let f = field(2, 2, &g, 0);
    assert_eq!(f.texel_height(0, 0), 0.0);
    assert_eq!(f.texel_height(2, 2), 0.0);
    assert_eq!(f.texel_height(-1, -1), -1.0);
    assert_eq!(f.texel_height(-2, 3), -0.25);
    assert_eq!(f.texel_height(1, 0), 0.25);
}

#[test]
fn quantization_snaps_neighbours_onto_shared_plateaus() {
    // 140 and 144 are both nearest the 1/6 terrace; 60 and 64 nearest −3/6.
    let g = stored(&[140, 144, 60, 64]);
    let f = field(2, 2, &g, 6);
    assert_eq!(f.texel_height(0, 0), f.texel_height(1, 0));
    assert_eq!(f.texel_height(0, 1), f.texel_height(1, 1));
    assert_eq!(f.texel_height(0, 0), 1.0 / 6.0);
    assert_eq!(f.texel_height(0, 1), -3.0 / 6.0);
}

// -- Relief extraction --

fn rg_level(width: u32, height: u32, stored_g: &[u8]) -> Vec<u8> {
    assert_eq!(stored_g.len(), (width * height) as usize);
    stored_g.iter().flat_map(|&g| [0x7Fu8, g]).collect()
}

#[test]
fn relief_extraction_measures_every_mip_separately() {
    // Base level: plane and sinks only. Mip 1: one overshooting raise (a
    // Mitchell-Netravali lobe can do this). Mip 2: the deepest sink.
    let base = rg_level(2, 2, &[127, 127, 200, 150]);
    let mip1 = rg_level(1, 1, &[27]);
    let mip2 = rg_level(1, 1, &[240]);
    let relief = surface_relief_from_surface_map(
        &[(2, 2, &base[..]), (1, 1, &mip1[..]), (1, 1, &mip2[..])],
        SURFACE_MAP_RG_BYTES_PER_TEXEL,
    );
    assert_eq!(relief.at(0).peak_raise, 0.0);
    assert_eq!(relief.at(0).trough, (127.0 - 200.0) / 128.0);
    assert_eq!(relief.at(1).peak_raise, (127.0 - 27.0) / 128.0);
    assert_eq!(relief.at(1).trough, 0.0);
    assert_eq!(relief.at(2).trough, (127.0 - 240.0) / 128.0);
    // A level past the chain reads the last measured one.
    assert_eq!(relief.at(9), relief.at(2));
}

#[test]
fn relief_extraction_of_an_all_sink_map_has_no_peak() {
    let base = rg_level(2, 2, &[127, 255, 200, 150]);
    let mip1 = rg_level(1, 1, &[180]);
    let relief = surface_relief_from_surface_map(
        &[(2, 2, &base[..]), (1, 1, &mip1[..])],
        SURFACE_MAP_RG_BYTES_PER_TEXEL,
    );
    for level in 0..2 {
        assert_eq!(relief.at(level).peak_raise, 0.0);
    }
    assert_eq!(relief.at(0).trough, -1.0);
}

#[test]
fn relief_extraction_of_an_all_raise_map_has_no_trough() {
    let base = rg_level(1, 2, &[0, 100]);
    let relief =
        surface_relief_from_surface_map(&[(1, 2, &base[..])], SURFACE_MAP_RG_BYTES_PER_TEXEL);
    assert_eq!(relief.at(0).peak_raise, SURFACE_HEIGHT_MAX_RAISE);
    assert_eq!(relief.at(0).trough, 0.0);
}

#[test]
fn relief_extraction_of_nothing_is_flat() {
    assert_eq!(
        surface_relief_from_surface_map(&[], SURFACE_MAP_RG_BYTES_PER_TEXEL),
        SurfaceReliefLevels::FLAT
    );
    assert_eq!(SurfaceReliefLevels::FLAT.at(3), SurfaceRelief::FLAT);
    let mid = rg_level(2, 1, &[127, 127]);
    assert!(
        surface_relief_from_surface_map(&[(2, 1, &mid[..])], SURFACE_MAP_RG_BYTES_PER_TEXEL)
            .at(0)
            .is_flat()
    );
}

/// The four-channel surface map reads height from G at offset 1 of 4. B
/// (smoothness) and A (tint) hold bytes that would measure as full raise and
/// full sink if read as height, so a wrong offset or stride moves the band.
#[test]
fn four_channel_relief_reads_g_and_never_smoothness_or_tint() {
    let rgba_level = |stored_g: &[u8]| -> Vec<u8> {
        stored_g
            .iter()
            .enumerate()
            .flat_map(|(i, &g)| [0x7F, g, if i % 2 == 0 { 0 } else { 1 }, 255])
            .collect()
    };
    let base_g = [127, 127, 200, 64];
    let mip1_g = [140];
    let rg = surface_relief_from_surface_map(
        &[
            (2, 2, &rg_level(2, 2, &base_g)[..]),
            (1, 1, &rg_level(1, 1, &mip1_g)[..]),
        ],
        SURFACE_MAP_RG_BYTES_PER_TEXEL,
    );
    let rgba = surface_relief_from_surface_map(
        &[
            (2, 2, &rgba_level(&base_g)[..]),
            (1, 1, &rgba_level(&mip1_g)[..]),
        ],
        SURFACE_MAP_RGBA_BYTES_PER_TEXEL,
    );
    assert_eq!(rgba, rg);
    assert_eq!(rgba.at(0).peak_raise, (127.0 - 64.0) / 128.0);
    assert_eq!(rgba.at(0).trough, (127.0 - 200.0) / 128.0);
    assert_eq!(rgba.at(1).trough, (127.0 - 140.0) / 128.0);

    // Without `_h` the bake stores the plane in G at every mip: an empty band,
    // whatever B and A hold.
    let plane = rgba_level(&[127; 4]);
    assert!(
        surface_relief_from_surface_map(&[(2, 2, &plane[..])], SURFACE_MAP_RGBA_BYTES_PER_TEXEL)
            .at(0)
            .is_flat()
    );
}

#[test]
fn the_resolve_reads_the_band_of_the_clamped_base_mip() {
    // Mip 0 stays under mip 1's overshoot: a coarse lobe must not lift the
    // base level's band.
    let base = rg_level(2, 1, &[100, 200]);
    let mip1 = rg_level(1, 1, &[0]);
    let relief = surface_relief_from_surface_map(
        &[(2, 1, &base[..]), (1, 1, &mip1[..])],
        SURFACE_MAP_RG_BYTES_PER_TEXEL,
    );
    let depth = Material::Concrete.surface_depth();
    let levels = depth.quantize_levels as f32;
    for (requested, mip_count, source) in [(0, 2, 0), (1, 2, 1), (7, 2, 1), (1, 1, 0)] {
        let resolved = SurfaceDepthUniform::resolve(
            depth,
            SurfaceDepthQuality::On,
            true,
            mip_count,
            requested,
            relief,
        );
        assert_eq!(resolved.base_mip, source, "requested {requested}");
        assert_eq!(
            resolved.relief,
            relief.at(source).quantized(levels),
            "requested {requested}"
        );
    }
}

// -- The view march --

#[test]
fn an_all_mid_gray_field_is_an_exact_no_op_at_every_level_count() {
    let authored = [PLANE; 16];
    let g = stored(&authored);
    for levels in 0..=16u32 {
        let f = field(4, 4, &g, levels);
        let relief = band(&authored, levels);
        assert!(relief.is_flat());
        for dir in [[0.0, 0.0], [0.4, -0.2], [400.0, 90.0]] {
            let hit = march_surface_depth(&f, [0.3, 0.7], dir, 0.02, relief, FAR_EYE, 48);
            assert_eq!(hit, SurfaceDepthHit::flat([0.3, 0.7]), "levels {levels}");
        }
    }
}

/// In a map that does rise, a mid-gray texel's top is still exactly the plane.
#[test]
fn a_mid_gray_texel_top_is_exactly_height_zero_in_a_raised_map() {
    let authored = [PLANE, WHITE, BLACK, 200];
    let g = stored(&authored);
    for levels in 0..=16u32 {
        let f = field(2, 2, &g, levels);
        let hit = march_surface_depth(
            &f,
            [0.25, 0.25],
            [0.0, 0.0],
            0.03,
            band(&authored, levels),
            FAR_EYE,
            48,
        );
        assert_eq!(hit.face, SurfaceDepthFace::Top);
        assert_eq!(hit.height_meters, 0.0, "levels {levels}");
    }
}

#[test]
fn an_all_black_field_sinks_exactly_the_full_depth() {
    let authored = [BLACK; 9];
    let g = stored(&authored);
    let scale = 0.06;
    for levels in 0..=16u32 {
        let f = field(3, 3, &g, levels);
        let relief = band(&authored, levels);
        assert_eq!(relief.peak_raise, 0.0);
        assert_eq!(relief.trough, -1.0);
        for dir in [[0.0, 0.0], [3.0, 1.0], [-5.0, 2.0]] {
            let hit = march_surface_depth(&f, [0.4, 0.6], dir, scale, relief, FAR_EYE, 48);
            assert_eq!(hit.height_meters, -scale, "levels {levels} dir {dir:?}");
            assert_eq!(hit.face, SurfaceDepthFace::Top);
        }
    }
}

#[test]
fn an_all_white_field_rises_by_its_quantized_peak() {
    let authored = [WHITE; 9];
    let g = stored(&authored);
    let scale = 0.06;
    for levels in 0..=16u32 {
        let f = field(3, 3, &g, levels);
        let relief = band(&authored, levels);
        // Unquantized white is 127/128 of the depth; any level count rounds it
        // up onto the full-depth terrace.
        let expected_peak = if levels == 0 {
            SURFACE_HEIGHT_MAX_RAISE
        } else {
            1.0
        };
        assert_eq!(relief.peak_raise, expected_peak, "levels {levels}");
        assert_eq!(relief.trough, 0.0);
        for dir in [[0.0, 0.0], [3.0, 1.0], [-5.0, 2.0]] {
            let hit = march_surface_depth(&f, [0.4, 0.6], dir, scale, relief, FAR_EYE, 48);
            assert_eq!(hit.height_meters, expected_peak * scale, "levels {levels}");
            assert_eq!(hit.face, SurfaceDepthFace::Top);
            // A plateau at the peak is met where the view ray enters the band.
            assert_eq!(hit.steps, 0);
        }
    }
}

#[test]
fn a_straight_down_ray_lands_on_its_own_texel_top() {
    // Texel (0,0) sinks half the depth.
    let authored = [64, PLANE, PLANE, PLANE];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let hit = march_surface_depth(
        &f,
        [0.25, 0.25],
        [0.0, 0.0],
        0.02,
        band(&authored, 0),
        FAR_EYE,
        48,
    );
    assert!((hit.height_meters + 0.01).abs() < 1e-6);
    assert_eq!(hit.face, SurfaceDepthFace::Top);
    assert_eq!(hit.uv, [0.25, 0.25]);
}

#[test]
fn a_neighbour_at_the_plane_is_hit_on_its_side_wall() {
    // Texel (0,0) is a full-depth pit, texel (1,0) sits on the plane. Marching
    // +u from inside the pit must hit (1,0)'s -u wall at the exact texel
    // boundary, not the top of the stone.
    let authored = [BLACK, PLANE, BLACK, PLANE];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let scale = 0.02;
    // One texel of +u travel per 0.02 m of descent: the ray reaches the
    // boundary at u = 0.5 having descended the full scale.
    let hit = march_surface_depth(
        &f,
        [0.25, 0.25],
        [0.5 / scale, 0.0],
        scale,
        band(&authored, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(hit.face, SurfaceDepthFace::NegU);
    assert!(
        (hit.march_uv[0] - 0.5).abs() < 1e-6,
        "side hit must land exactly on the texel boundary, got {}",
        hit.march_uv[0]
    );
    assert!(hit.height_meters > -scale && hit.height_meters < 0.0);
    // The sample UV is biased into the texel that was entered, so the
    // stone's own albedo reads on its wall.
    assert!((hit.uv[0] - (0.5 + 0.25)).abs() < 1e-6);
}

#[test]
fn a_raised_stone_is_hit_on_its_side_wall_above_the_plane() {
    // Plane, plane, stone, plane. The ray enters the band at the peak above
    // texel 0 and meets the stone's -u wall before it descends to the plane.
    let authored = [PLANE, PLANE, WHITE, PLANE];
    let g = stored(&authored);
    let f = field(4, 1, &g, 1);
    let scale = 0.02;
    let relief = band(&authored, 1);
    assert_eq!(relief.peak_raise, 1.0);
    // Two texels of travel per full depth, landing on the plane at u = 2.25
    // texels: it entered the band at 0.25 and reaches the stone at 2.0, 7/8 of
    // the way down.
    let hit = march_surface_depth(
        &f,
        [2.25 / 4.0, 0.5],
        [0.5 / scale, 0.0],
        scale,
        relief,
        FAR_EYE,
        48,
    );
    assert_eq!(hit.face, SurfaceDepthFace::NegU);
    assert!((hit.march_uv[0] - 0.5).abs() < 1e-6);
    assert!(
        (hit.height_meters - 0.125 * scale).abs() < 1e-7,
        "{}",
        hit.height_meters
    );

    // Straight down onto the stone: its top, a full depth above the plane.
    let top = march_surface_depth(
        &f,
        [2.25 / 4.0, 0.5],
        [0.0, 0.0],
        scale,
        relief,
        FAR_EYE,
        48,
    );
    assert_eq!(top.face, SurfaceDepthFace::Top);
    assert_eq!(top.height_meters, scale);
}

#[test]
fn a_side_hit_normal_opposes_the_direction_of_travel() {
    let right_stone = [BLACK, PLANE, BLACK, PLANE];
    let g = stored(&right_stone);
    let forward = march_surface_depth(
        &field(2, 2, &g, 0),
        [0.25, 0.25],
        [25.0, 0.0],
        0.02,
        band(&right_stone, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(forward.face, SurfaceDepthFace::NegU);
    assert_eq!(forward.face.normal_texel(), [-1.0, 0.0, 0.0]);

    let left_stone = [PLANE, BLACK, PLANE, BLACK];
    let g = stored(&left_stone);
    let backward = march_surface_depth(
        &field(2, 2, &g, 0),
        [0.75, 0.25],
        [-25.0, 0.0],
        0.02,
        band(&left_stone, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(backward.face, SurfaceDepthFace::PosU);
    assert_eq!(backward.face.normal_texel(), [1.0, 0.0, 0.0]);
}

#[test]
fn v_axis_crossings_produce_v_walls() {
    let authored = [BLACK, BLACK, PLANE, PLANE];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let hit = march_surface_depth(
        &f,
        [0.25, 0.25],
        [0.0, 25.0],
        0.02,
        band(&authored, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(hit.face, SurfaceDepthFace::NegV);
    assert_eq!(hit.face.normal_texel(), [0.0, -1.0, 0.0]);
}

#[test]
fn a_flush_texel_stops_the_ray_at_the_plane() {
    // A plane texel in a carve-only map: the band's top IS the plane, so this
    // resolves as a geometric-normal top hit at height 0.
    let authored = [PLANE, BLACK, BLACK, BLACK];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let hit = march_surface_depth(
        &f,
        [0.25, 0.25],
        [25.0, 0.0],
        0.02,
        band(&authored, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(hit.height_meters, 0.0);
    assert_eq!(hit.face, SurfaceDepthFace::Top);
}

/// `|height| ≤ min(scale, SURFACE_DEPTH_MAX_METERS)` in each direction, for
/// any field, level count, scale and angle — including scales past the
/// ceiling the shader clamps to.
#[test]
fn the_height_never_exceeds_the_bound_in_either_direction() {
    let authored = noise(64, 7);
    let g = stored(&authored);
    let starts = [
        [0.37, 0.61],
        [0.05, 0.9],
        [0.52, 0.13],
        [0.8, 0.44],
        [0.21, 0.29],
    ];
    let mut raised = 0;
    let mut sunk = 0;
    for levels in [0u32, 1, 3, 6] {
        let f = field(8, 8, &g, levels);
        let relief = band(&authored, levels);
        for scale in [0.001f32, 0.05, 0.2, 0.5, 10.0] {
            let bound = scale.min(SURFACE_DEPTH_MAX_METERS);
            for tan in [0.0f32, 0.5, 2.0, 8.0] {
                for (az, uv0) in azimuths().into_iter().zip(starts.iter().cycle()) {
                    let per_m = tan / (bound / 6.0) / 8.0;
                    let dir = [az[0] * per_m, az[1] * per_m];
                    let hit = march_surface_depth(&f, *uv0, dir, scale, relief, FAR_EYE, 48);
                    // One ulp of slack for `peak·s − (peak − s(T))·s`.
                    assert!(
                        hit.height_meters.abs() <= bound * (1.0 + 1.0e-6),
                        "height {} past ±{bound} (scale {scale}, levels {levels})",
                        hit.height_meters,
                    );
                    if hit.height_meters > 0.0 {
                        raised += 1;
                    }
                    if hit.height_meters < 0.0 {
                        sunk += 1;
                    }
                }
            }
        }
    }
    assert!(
        raised > 0 && sunk > 0,
        "the sweep must reach both directions"
    );
}

/// The DDA setup measures each moving axis to its next texel boundary, in
/// meters of descent, and steps toward it.
#[test]
fn the_dda_setup_measures_each_axis_to_its_next_boundary() {
    let dda = surface_depth_dda_setup([2.25, 3.75], [4.0, -2.0]);
    assert_eq!(dda.cell, [2, 3]);
    assert_eq!(dda.step, [1, -1]);
    assert_eq!(dda.t_max, [0.1875, 0.375]);
    assert_eq!(dda.t_delta, [0.25, 0.5]);
    // A zero axis — `|dir| <= EPS`, negative zero included — keeps its
    // sentinel and is never stepped. `floor` rounds a negative origin down.
    let still = surface_depth_dda_setup([-1.5, 0.5], [SURFACE_DEPTH_EPS, -0.0]);
    assert_eq!(still.cell, [-2, 0]);
    assert_eq!(still.step, [0, 0]);
    assert_eq!(still.t_max, [SURFACE_DEPTH_FAR; 2]);
    assert_eq!(still.t_delta, [SURFACE_DEPTH_FAR; 2]);
}

/// A NaN axis is a zero axis, as in the shader's `abs(dir) > EPS` test: it is
/// never stepped, rather than stepping `-1` with a NaN crossing distance.
#[test]
fn a_nan_direction_axis_is_never_stepped() {
    let dda = surface_depth_dda_setup([0.5, 0.5], [f32::NAN, 2.0]);
    assert_eq!(dda.step, [0, 1]);
    assert_eq!(dda.t_max[0], SURFACE_DEPTH_FAR);
    assert_eq!(dda.t_delta[0], SURFACE_DEPTH_FAR);
    assert_eq!(dda.t_max[1], 0.25);
}

/// Tie-break: a ray through a texel corner crosses U first (`t_max.x <=
/// t_max.y`). Pit at (0,0), (0,1) and (1,1); plane at (1,0). U first meets
/// (1,0)'s -u wall at the corner; V first would enter the pit (0,1).
#[test]
fn a_view_ray_through_a_texel_corner_crosses_u_first() {
    let authored = [BLACK, PLANE, BLACK, BLACK];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let hit = march_surface_depth(
        &f,
        [0.25, 0.25],
        [25.0, 25.0],
        0.02,
        band(&authored, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(hit.face, SurfaceDepthFace::NegU);
    assert_eq!(hit.march_uv, [0.5, 0.5]);
}

/// The hit rules' comparisons: `z_exit > solid` is strict and `z_enter >=
/// solid` is not. Both texels sink half the depth, and the ray leaves texel 0
/// exactly at that height. It does not land on texel 0's top; it enters texel
/// 1 at the top's height and hits its -u wall. Flipping either comparison
/// returns a TOP hit instead.
#[test]
fn a_ray_leaving_a_texel_exactly_at_its_top_hits_the_next_wall() {
    let authored = [64u8, 64];
    let g = stored(&authored);
    let f = field(2, 1, &g, 0);
    let scale = 0.125;
    let hit = march_surface_depth(
        &f,
        [0.25, 0.5],
        [4.0, 0.0],
        scale,
        band(&authored, 0),
        FAR_EYE,
        48,
    );
    assert_eq!(hit.face, SurfaceDepthFace::NegU);
    assert_eq!(hit.march_uv, [0.5, 0.5]);
    assert_eq!(hit.height_meters, -0.5 * scale);
    assert_eq!(hit.steps, 1);
}

/// Side-hit signs on every axis: the normal is the crossed axis negated, and
/// the sample UV moves half a texel further along the step, into the texel
/// that was entered.
#[test]
fn a_side_hit_biases_its_sample_uv_into_the_entered_texel() {
    let half = SURFACE_DEPTH_SIDE_UV_BIAS_TEXELS / 2.0;
    let cases = [
        // +u into a plane texel: its -u wall, sampled further +u.
        (
            [BLACK, PLANE, BLACK, PLANE],
            [0.25, 0.25],
            [25.0, 0.0],
            SurfaceDepthFace::NegU,
            [half, 0.0],
        ),
        // -u: its +u wall, sampled further -u.
        (
            [PLANE, BLACK, PLANE, BLACK],
            [0.75, 0.25],
            [-25.0, 0.0],
            SurfaceDepthFace::PosU,
            [-half, 0.0],
        ),
        // +v: its -v wall, sampled further +v.
        (
            [BLACK, BLACK, PLANE, PLANE],
            [0.25, 0.25],
            [0.0, 25.0],
            SurfaceDepthFace::NegV,
            [0.0, half],
        ),
        // -v: its +v wall, sampled further -v.
        (
            [PLANE, PLANE, BLACK, BLACK],
            [0.25, 0.75],
            [0.0, -25.0],
            SurfaceDepthFace::PosV,
            [0.0, -half],
        ),
    ];
    for (authored, uv0, dir, face, bias) in cases {
        let g = stored(&authored);
        let hit = march_surface_depth(
            &field(2, 2, &g, 0),
            uv0,
            dir,
            0.02,
            band(&authored, 0),
            FAR_EYE,
            48,
        );
        assert_eq!(hit.face, face, "{face:?}");
        assert_eq!(
            [hit.uv[0] - hit.march_uv[0], hit.uv[1] - hit.march_uv[1]],
            bias,
            "{face:?}",
        );
        let n = face.normal_texel();
        let crossed = [
            dir[0].signum() * f32::from(dir[0] != 0.0),
            dir[1].signum() * f32::from(dir[1] != 0.0),
        ];
        assert_eq!([n[0], n[1]], [-crossed[0], -crossed[1]], "{face:?}");
    }
}

// -- The eye bound --

/// The march never starts behind the camera. Plane, plane, plane, stone; the
/// ray travels +u, two texels per full depth. From u = 1.5 texels the peak
/// start lies two texels back, at u = −0.5, which wraps into the stone. With
/// the eye a quarter of the depth above the plane, that start is behind the
/// eye: the ray must start at the eye and meet the plane in front of it.
#[test]
fn an_eye_inside_the_band_starts_the_march_at_the_eye() {
    let authored = [PLANE, PLANE, PLANE, WHITE];
    let g = stored(&authored);
    let f = field(4, 1, &g, 1);
    let relief = band(&authored, 1);
    assert_eq!(relief.peak_raise, 1.0);
    let scale = 0.02;
    let uv0 = [1.5 / 4.0, 0.5];
    // 100 texels per meter of descent.
    let dir = [25.0, 0.0];

    // A far eye: the stone the peak start lands in is in front of it.
    let far = march_surface_depth(&f, uv0, dir, scale, relief, FAR_EYE, 48);
    assert_eq!(far.height_meters, scale);
    assert!(far.march_uv[0] < 0.0);

    let eye = 0.25 * scale;
    let near = march_surface_depth(&f, uv0, dir, scale, relief, eye, 48);
    assert_eq!(near.face, SurfaceDepthFace::Top);
    assert_eq!(near.height_meters, 0.0);
    assert_eq!(near.march_uv, uv0);
    assert!(!near.starved);
    // The full loop agrees: the early-out did not decide this alone.
    assert_eq!(
        march_surface_depth_full_loop(&f, uv0, dir, scale, relief, eye, 48),
        near
    );
}

/// The eye's own texel column is see-through. With the eye inside a stone,
/// every fragment's ray starts at the eye's foot. Were the stone's top solid,
/// every ray would hit it there: one texel for the whole face, at one point.
/// Each fragment must instead see its own point.
#[test]
fn an_eye_inside_a_stone_column_does_not_collapse_the_face() {
    let mut authored = noise(8 * 8, 37);
    // The eye's column (3, 3) is a stone at the peak.
    authored[3 * 8 + 3] = WHITE;
    let g = stored(&authored);
    let f = field(8, 8, &g, 6);
    let relief = band(&authored, 6);
    assert_eq!(relief.peak_raise, 1.0);
    assert!(relief.trough < 0.0);
    let scale = 0.06;
    let eye = 0.25 * scale;
    let foot = [3.5f32, 3.5];

    let mut state = 0x9E37_79B9u32;
    let mut next = || {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        (state & 0xFFFF) as f32 / 65536.0
    };
    let mut hits = Vec::new();
    for _ in 0..200 {
        // A view ray from the eye, at 0.1..8 texels per centimetre of descent.
        let per_m = (0.1 + 7.9 * next()) / 0.01;
        let angle = std::f32::consts::TAU * next();
        let dir = [angle.cos() * per_m, angle.sin() * per_m];
        // The fragment where that ray meets the plane.
        let p0 = [foot[0] + dir[0] * eye, foot[1] + dir[1] * eye];
        let uv0 = [p0[0] / 8.0, p0[1] / 8.0];
        let dir_uv = [dir[0] / 8.0, dir[1] / 8.0];
        let hit = march_surface_depth(&f, uv0, dir_uv, scale, relief, eye, 255);
        assert_eq!(
            march_surface_depth_full_loop(&f, uv0, dir_uv, scale, relief, eye, 255),
            hit
        );
        assert!(!hit.starved);
        assert!(hit.height_meters < eye, "a hit at the eye: {hit:?}");
        hits.push(hit.march_uv.map(f32::to_bits));
    }
    hits.sort_unstable();
    hits.dedup();
    assert_eq!(hits.len(), 200, "fragments collapsed onto shared hits");
}

/// Only the eye's own column is see-through. A neighbouring texel taller than
/// the eye still blocks: the ray crosses the eye's stone and meets the next
/// stone's wall. Over a neighbour at the plane, the same ray lands on the
/// plane beyond.
#[test]
fn a_neighbour_taller_than_the_eye_still_blocks() {
    let scale = 0.02;
    let eye = 0.25 * scale;
    // The eye stands over u = 1.5 texels, inside stone 1. The ray travels +u
    // at 200 texels per meter of descent: it leaves the eye's column after
    // 2.5 mm, half the eye's height, and meets the plane at u = 2.5.
    let uv0 = [2.5 / 4.0, 0.5];
    let dir = [50.0, 0.0];
    for (neighbour, face, height) in [
        (WHITE, SurfaceDepthFace::NegU, 0.5 * eye),
        (PLANE, SurfaceDepthFace::Top, 0.0),
    ] {
        let authored = [PLANE, WHITE, neighbour, PLANE];
        let g = stored(&authored);
        let f = field(4, 1, &g, 1);
        let relief = band(&authored, 1);
        let hit = march_surface_depth(&f, uv0, dir, scale, relief, eye, 48);
        assert_eq!(
            march_surface_depth_full_loop(&f, uv0, dir, scale, relief, eye, 48),
            hit
        );
        assert_eq!(hit.face, face, "neighbour {neighbour}");
        assert_eq!(hit.height_meters, height, "neighbour {neighbour}");
        if face == SurfaceDepthFace::NegU {
            assert_eq!(hit.march_uv[0], 2.0 / 4.0);
        }
    }
}

/// The see-through rule never fires for a far eye: the march starts at the
/// peak, above every texel. This fingerprint of 7680 far-eye hits was taken
/// with the rule disabled.
#[test]
fn a_far_eye_marches_bit_identically_to_before_the_see_through_rule() {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut mix = |word: u32| {
        hash ^= u64::from(word);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let mut count = 0u32;
    for (seed, levels) in [(41u32, 0u32), (43, 3), (47, 6)] {
        let authored = noise(16 * 16, seed);
        let g = stored(&authored);
        let f = field(16, 16, &g, levels);
        let relief = band(&authored, levels);
        let mut state = seed;
        for _ in 0..32 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let uv0 = [
                (state & 0xFFFF) as f32 / 65536.0,
                (state >> 16) as f32 / 65536.0,
            ];
            for tan in [0.0f32, 0.05, 0.5, 2.0, 8.0] {
                for az in azimuths() {
                    let per_m = tan / 0.01 / 16.0;
                    let dir = [az[0] * per_m, az[1] * per_m];
                    let hit = march_surface_depth(&f, uv0, dir, 0.06, relief, FAR_EYE, 48);
                    for word in [
                        hit.uv[0].to_bits(),
                        hit.uv[1].to_bits(),
                        hit.march_uv[0].to_bits(),
                        hit.march_uv[1].to_bits(),
                        hit.height_meters.to_bits(),
                        hit.face as u32,
                        hit.steps,
                        u32::from(hit.starved),
                    ] {
                        mix(word);
                    }
                    count += 1;
                }
            }
        }
    }
    assert_eq!((count, hash), (7680, 0xb767_f50e_1410_2500));
}

/// The GPU's eye is always above the plane, so the CPU clamps one that is not:
/// an eye below the plane, even at `-inf`, starts at the plane and keeps the
/// height bound. A NaN eye is a far eye.
#[test]
fn an_eye_below_the_plane_starts_at_the_plane() {
    let authored = noise(64, 23);
    let g = stored(&authored);
    let f = field(8, 8, &g, 6);
    let relief = band(&authored, 6);
    let scale = 0.02;
    for tan in [0.0f32, 0.5, 2.0] {
        for az in azimuths() {
            let per_m = tan / 0.01 / 8.0;
            let dir = [az[0] * per_m, az[1] * per_m];
            let uv0 = [0.43, 0.29];
            let at_plane = march_surface_depth(&f, uv0, dir, scale, relief, 0.0, 48);
            for eye in [-1.0f32, f32::NEG_INFINITY] {
                let hit = march_surface_depth(&f, uv0, dir, scale, relief, eye, 48);
                assert_eq!(hit, at_plane, "eye {eye}");
                assert!(hit.height_meters.abs() <= scale, "eye {eye}: {hit:?}");
            }
            assert_eq!(
                march_surface_depth(&f, uv0, dir, scale, relief, f32::NAN, 48),
                march_surface_depth(&f, uv0, dir, scale, relief, FAR_EYE, 48),
            );
        }
    }
}

/// No hit ever lies past the camera: its signed height never exceeds the
/// eye's, for any eye inside or above the band.
#[test]
fn the_march_never_resolves_behind_the_eye() {
    let authored = noise(64, 29);
    let g = stored(&authored);
    let scale = 0.06;
    let mut bounded = 0;
    for levels in [0u32, 3, 6] {
        let f = field(8, 8, &g, levels);
        let relief = band(&authored, levels);
        let peak_m = relief.peak_raise * scale;
        assert!(peak_m > 0.0);
        for eye in [
            0.0001f32,
            0.1 * peak_m,
            0.5 * peak_m,
            0.99 * peak_m,
            2.0 * peak_m,
        ] {
            for tan in [0.0f32, 0.5, 2.0, 8.0] {
                for az in azimuths() {
                    let per_m = tan / 0.01 / 8.0;
                    let dir = [az[0] * per_m, az[1] * per_m];
                    for uv0 in [[0.37, 0.61], [0.05, 0.9], [0.52, 0.13]] {
                        let hit = march_surface_depth(&f, uv0, dir, scale, relief, eye, 48);
                        assert!(
                            hit.height_meters <= eye * (1.0 + 1.0e-6),
                            "height {} above the eye {eye}",
                            hit.height_meters,
                        );
                        if eye < peak_m {
                            bounded += 1;
                        }
                    }
                }
            }
        }
    }
    assert!(bounded > 0);
}

/// An eye at or above the band marches bit-identically to no bound at all,
/// which is why the step harness's pinned numbers do not move.
#[test]
fn a_far_eye_marches_exactly_as_without_the_bound() {
    let authored = noise(64, 31);
    let g = stored(&authored);
    let scale = 0.06;
    for levels in [0u32, 3, 6] {
        let f = field(8, 8, &g, levels);
        let relief = band(&authored, levels);
        let peak_m = relief.peak_raise * scale;
        for eye in [2.0 * peak_m, 1.0, 100.0] {
            for tan in [0.0f32, 0.5, 2.0, 8.0] {
                for az in azimuths() {
                    let per_m = tan / 0.01 / 8.0;
                    let dir = [az[0] * per_m, az[1] * per_m];
                    let uv0 = [0.41, 0.17];
                    assert_eq!(
                        march_surface_depth(&f, uv0, dir, scale, relief, eye, 48),
                        march_surface_depth(&f, uv0, dir, scale, relief, FAR_EYE, 48),
                        "eye {eye} levels {levels}",
                    );
                }
            }
        }
    }
}

/// A starved march resolves flat at the true plane — original UV, height
/// 0, geometric normal, top — rather than at the last boundary it crossed.
#[test]
fn a_starved_march_resolves_flat_at_the_plane() {
    let authored = noise(9, 3);
    let g = stored(&authored);
    let f = field(3, 3, &g, 0);
    let relief = band(&authored, 0);
    let uv0 = [0.13, 0.77];
    let mut starved = 0;
    for az in azimuths() {
        // Grazing: thousands of texels per meter of descent.
        let hit = march_surface_depth(
            &f,
            uv0,
            [az[0] * 5000.0, az[1] * 5000.0],
            0.02,
            relief,
            FAR_EYE,
            8,
        );
        if hit.starved {
            starved += 1;
            assert_eq!(hit.uv, uv0);
            assert_eq!(hit.march_uv, uv0);
            assert_eq!(hit.height_meters, 0.0);
            assert_eq!(hit.face, SurfaceDepthFace::Top);
            assert_eq!(hit.steps, 7);
        }
    }
    assert!(starved > 0, "no ray starved, so this proves nothing");
}

#[test]
fn the_march_terminates_within_the_step_budget_at_any_angle() {
    let authored = noise(9, 11);
    let g = stored(&authored);
    let f = field(3, 3, &g, 0);
    let relief = band(&authored, 0);
    for az in azimuths() {
        let hit = march_surface_depth(
            &f,
            [0.13, 0.77],
            [az[0] * 5000.0, az[1] * 5000.0],
            0.02,
            relief,
            FAR_EYE,
            12,
        );
        assert!(
            hit.steps < 12,
            "walked {} texels with a budget of 12",
            hit.steps
        );
        assert!(hit.height_meters.is_finite());
    }
}

/// A zero budget is clamped to one iteration, exactly as the shader's
/// `max(max_steps, 1u)` does: it resolves whatever the first texel resolves.
#[test]
fn a_zero_step_budget_marches_like_a_budget_of_one() {
    let authored = [64u8; 4];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let relief = band(&authored, 0);
    // Straight down: the first texel's top, half the depth below the plane.
    let down = march_surface_depth(&f, [0.25, 0.25], [0.0, 0.0], 0.02, relief, FAR_EYE, 0);
    assert!(!down.starved);
    assert_eq!(down.face, SurfaceDepthFace::Top);
    assert!((down.height_meters + 0.01).abs() < 1e-7);
    // Grazing enough to leave the first texel: one iteration starves it flat.
    for dir in [[0.0, 0.0], [25.0, 0.0], [400.0, -90.0]] {
        assert_eq!(
            march_surface_depth(&f, [0.25, 0.25], dir, 0.02, relief, FAR_EYE, 0),
            march_surface_depth(&f, [0.25, 0.25], dir, 0.02, relief, FAR_EYE, 1),
            "dir {dir:?}",
        );
    }
    assert!(
        march_surface_depth(&f, [0.25, 0.25], [400.0, -90.0], 0.02, relief, FAR_EYE, 0).starved
    );
}

/// The single-texel early-out is exact: wherever the single-texel early-out fires it returns what
/// the full loop returns, bit for bit — and nowhere else does it change
/// anything.
#[test]
fn the_single_texel_early_out_is_exact() {
    let mut fired = 0;
    let mut looped = 0;
    for (seed, levels) in [(5u32, 0u32), (9, 3), (13, 6)] {
        let authored = noise(16 * 16, seed);
        let g = stored(&authored);
        let f = field(16, 16, &g, levels);
        let relief = band(&authored, levels);
        let scale = 0.06;
        let mut state = seed;
        for _ in 0..64 {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            let uv0 = [
                (state & 0xFFFF) as f32 / 65536.0,
                (state >> 16) as f32 / 65536.0,
            ];
            for tan in [0.0f32, 0.01, 0.05, 0.1, 0.5, 2.0] {
                for az in azimuths() {
                    let per_m = tan / 0.01 / 16.0;
                    let dir = [az[0] * per_m, az[1] * per_m];
                    let full =
                        march_surface_depth_full_loop(&f, uv0, dir, scale, relief, FAR_EYE, 48);
                    let fast = march_surface_depth(&f, uv0, dir, scale, relief, FAR_EYE, 48);
                    assert_eq!(fast, full, "uv0 {uv0:?} dir {dir:?} levels {levels}");

                    let dims = [16.0f32, 16.0];
                    let d = [dir[0] * dims[0], dir[1] * dims[1]];
                    let peak_m = relief.peak_raise * scale;
                    let start = [
                        uv0[0] * dims[0] - d[0] * peak_m,
                        uv0[1] * dims[1] - d[1] * peak_m,
                    ];
                    let band_m = (relief.peak_raise - relief.trough) * scale;
                    if surface_depth_single_texel_band(&surface_depth_dda_setup(start, d), band_m) {
                        fired += 1;
                    } else {
                        looped += 1;
                    }
                }
            }
        }
    }
    assert!(fired > 0 && looped > 0, "fired {fired}, looped {looped}");
}

/// The single-texel early-out is the loop's first iteration whatever the
/// starting texel holds: a top above the start (the see-through eye column, or
/// a band that does not bound the field), a top below the band's floor, or a
/// NaN. Hits are compared through
/// `Debug` so a NaN on both sides still counts as equal.
#[test]
fn the_single_texel_early_out_matches_the_loop_whatever_the_texel_holds() {
    let authored = noise(16 * 16, 17);
    let mut g = stored(&authored);
    for stored_g in g.iter_mut().step_by(7) {
        *stored_g = f32::NAN;
    }
    let narrow = SurfaceRelief {
        peak_raise: 0.25,
        trough: -0.25,
    };
    let scale = 0.06;
    let (mut fired, mut above_start) = (0, 0);
    for levels in [0u32, 3] {
        let f = field(16, 16, &g, levels);
        for relief in [narrow, band(&authored, levels)] {
            for eye in [FAR_EYE, 0.1 * relief.peak_raise * scale, 0.001] {
                let mut state = 0x2545_F491u32 ^ levels;
                for _ in 0..24 {
                    state ^= state << 13;
                    state ^= state >> 17;
                    state ^= state << 5;
                    let uv0 = [
                        (state & 0xFFFF) as f32 / 65536.0,
                        (state >> 16) as f32 / 65536.0,
                    ];
                    for tan in [0.0f32, 0.01, 0.05, 0.5] {
                        for az in azimuths() {
                            let per_m = tan / 0.01 / 16.0;
                            let dir = [az[0] * per_m, az[1] * per_m];
                            let full =
                                march_surface_depth_full_loop(&f, uv0, dir, scale, relief, eye, 48);
                            let fast = march_surface_depth(&f, uv0, dir, scale, relief, eye, 48);
                            assert_eq!(
                                format!("{fast:?}"),
                                format!("{full:?}"),
                                "uv0 {uv0:?} dir {dir:?} eye {eye} levels {levels}",
                            );

                            let top = relief.peak_raise.min(eye / scale);
                            let d = [dir[0] * 16.0, dir[1] * 16.0];
                            let start = [
                                uv0[0] * 16.0 - d[0] * top * scale,
                                uv0[1] * 16.0 - d[1] * top * scale,
                            ];
                            let dda = surface_depth_dda_setup(start, d);
                            if surface_depth_single_texel_band(&dda, (top - relief.trough) * scale)
                            {
                                fired += 1;
                                if f.texel_height(dda.cell[0], dda.cell[1]) > top {
                                    above_start += 1;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(
        fired > 0 && above_start > 0,
        "fired {fired}, above the start {above_start}"
    );
}

// -- Self-shadowing --

#[test]
fn a_pit_floor_is_shadowed_by_the_wall_beside_it() {
    // Texel (0,0) is a full-depth pit, (1,0) sits on the plane. A light
    // arriving from +u must be blocked by (1,0)'s wall.
    let authored = [BLACK, PLANE, BLACK, PLANE];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let scale = 0.02;
    let visibility = surface_depth_light_visibility(
        &f,
        &hit_at([0.25, 0.25], -scale, scale, 0.0),
        [0.5 / scale, 0.0],
        12,
    );
    assert_eq!(visibility, 0.0);
}

#[test]
fn a_pit_floor_is_lit_when_the_light_clears_the_wall() {
    let authored = [BLACK, PLANE, BLACK, PLANE];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let scale = 0.02;
    let visibility = surface_depth_light_visibility(
        &f,
        &hit_at([0.25, 0.25], -scale, scale, 0.0),
        [0.05 / scale, 0.0],
        12,
    );
    assert_eq!(visibility, 1.0);
}

/// With relief above the plane, a hit ON the plane is not out of the band.
#[test]
fn the_shadow_march_does_not_exit_at_the_plane_when_relief_rises_above_it() {
    let authored = [PLANE, WHITE, PLANE, WHITE];
    let g = stored(&authored);
    let f = field(2, 2, &g, 1);
    let scale = 0.02;
    let peak = band(&authored, 1).peak_raise;
    assert_eq!(peak, 1.0);
    // The light reaches the stone's wall at half the depth above the plane,
    // below the stone's top: occluded.
    let blocked = surface_depth_light_visibility(
        &f,
        &hit_at([0.25, 0.25], 0.0, scale, peak),
        [0.5 / scale, 0.0],
        12,
    );
    assert_eq!(
        blocked, 0.0,
        "the raised stone must shadow the plane beside it"
    );
    // Steep enough to clear the stone's top before reaching it: lit.
    let clear = surface_depth_light_visibility(
        &f,
        &hit_at([0.25, 0.25], 0.0, scale, peak),
        [0.05 / scale, 0.0],
        12,
    );
    assert_eq!(clear, 1.0);
}

#[test]
fn a_top_hit_never_shadows_itself() {
    let authored = [64u8; 4];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let scale = 0.02;
    let height = -0.5 * scale;
    for az in azimuths() {
        let visibility = surface_depth_light_visibility(
            &f,
            &hit_at([0.25, 0.25], height, scale, 0.0),
            [az[0] * 30.0, az[1] * 30.0],
            12,
        );
        assert_eq!(visibility, 1.0, "flat plateau must be fully lit");
    }
}

#[test]
fn a_top_hit_at_the_peak_skips_the_shadow_march() {
    // A uniform plateau at the peak: a hit there has nothing above it.
    let authored = [WHITE; 4];
    let g = stored(&authored);
    let f = field(2, 2, &g, 1);
    let scale = 0.02;
    assert_eq!(
        surface_depth_light_visibility(
            &f,
            &hit_at([0.25, 0.25], scale, scale, 1.0),
            [30.0, 0.0],
            12
        ),
        1.0
    );
    // A carve-only map's plane is its peak, so a plane hit still skips.
    assert_eq!(
        surface_depth_light_visibility(&f, &hit_at([0.25, 0.25], 0.0, scale, 0.0), [30.0, 0.0], 12),
        1.0
    );
}

/// The light march breaks a corner tie the same way: U first. From the pit
/// floor at (0,0) the plane texel (1,0) is the wall the light ray meets, so
/// the floor is shadowed; V first would pass over pits (0,1) and (1,1) and
/// leave the band lit.
#[test]
fn a_light_ray_through_a_texel_corner_crosses_u_first() {
    let authored = [BLACK, PLANE, BLACK, BLACK];
    let g = stored(&authored);
    let f = field(2, 2, &g, 0);
    let scale = 0.02;
    let visibility = surface_depth_light_visibility(
        &f,
        &hit_at([0.25, 0.25], -scale, scale, 0.0),
        [25.0, 25.0],
        12,
    );
    assert_eq!(visibility, 0.0);
}

#[test]
fn the_shadow_budget_is_half_the_view_budget_and_never_zero() {
    assert_eq!(surface_depth_shadow_steps(48), 24);
    assert_eq!(surface_depth_shadow_steps(49), 24);
    assert_eq!(surface_depth_shadow_steps(255), 127);
    assert_eq!(surface_depth_shadow_steps(1), 1);
    assert_eq!(surface_depth_shadow_steps(0), 1);
}

/// A starved march resolves flat through the type: a starved hit is flat, so it neither occludes
/// nor self-shadows, whatever height it carries — the shader's `carved =
/// false` gate.
#[test]
fn a_starved_hit_never_occludes_or_self_shadows() {
    let authored = noise(9, 3);
    let g = stored(&authored);
    let f = field(3, 3, &g, 0);
    let relief = band(&authored, 0);
    assert!(
        relief.peak_raise > 0.0,
        "needs a raise for the gate to matter"
    );
    let scale = 0.02;
    let starved = azimuths()
        .into_iter()
        .map(|az| {
            march_surface_depth(
                &f,
                [0.13, 0.77],
                [az[0] * 5000.0, az[1] * 5000.0],
                scale,
                relief,
                FAR_EYE,
                8,
            )
        })
        .find(|hit| hit.starved)
        .expect("a grazing ray must starve");
    // Flat like the shader's flat result: no relief left to measure.
    assert_eq!(starved.depth_scale_meters, 0.0);
    assert_eq!(starved.peak_raise, 0.0);
    assert_eq!(surface_depth_ambient_occlusion(&starved, 1.0), 1.0);
    // Ungated, the flat result on the plane reads as below the peak.
    let ungated = SurfaceDepthHit {
        starved: false,
        depth_scale_meters: scale,
        peak_raise: relief.peak_raise,
        ..starved
    };
    assert!(surface_depth_ambient_occlusion(&ungated, 1.0) < 1.0);

    let mut ungated_shadowed = 0;
    for az in azimuths() {
        let light = [az[0] * 40.0, az[1] * 40.0];
        assert_eq!(surface_depth_light_visibility(&f, &starved, light, 12), 1.0);
        if surface_depth_light_visibility(&f, &ungated, light, 12) == 0.0 {
            ungated_shadowed += 1;
        }
    }
    assert!(ungated_shadowed > 0, "the gate must be what keeps it lit");
}

// -- Ambient occlusion from the peak --

#[test]
fn ambient_occlusion_is_zero_on_a_texel_at_the_peak() {
    let authored = [WHITE, PLANE, PLANE, BLACK];
    let g = stored(&authored);
    let f = field(2, 2, &g, 1);
    let relief = band(&authored, 1);
    let scale = 0.02;
    let hit = march_surface_depth(&f, [0.25, 0.25], [0.0, 0.0], scale, relief, FAR_EYE, 48);
    assert_eq!(hit.height_meters, relief.peak_raise * scale);
    assert_eq!(hit.peak_raise, relief.peak_raise);
    assert_eq!(surface_depth_ambient_occlusion(&hit, 1.0), 1.0);
}

#[test]
fn ambient_occlusion_is_zero_across_an_all_mid_gray_map() {
    let authored = [PLANE; 4];
    let g = stored(&authored);
    let f = field(2, 2, &g, 6);
    let relief = band(&authored, 6);
    for az in azimuths() {
        let hit = march_surface_depth(
            &f,
            [0.3, 0.6],
            [az[0] * 40.0, az[1] * 40.0],
            0.02,
            relief,
            FAR_EYE,
            48,
        );
        assert_eq!(surface_depth_ambient_occlusion(&hit, 1.0), 1.0);
    }
}

#[test]
fn ambient_occlusion_of_a_carve_only_map_is_its_depth_below_the_plane() {
    let below_plane = |depth_meters: f32, scale: f32, fade: f32| {
        1.0 - SURFACE_DEPTH_AO_STRENGTH * fade * (depth_meters / scale).clamp(0.0, 1.0)
    };
    // Authored values at and below the plane only: peak 0.
    let authored: Vec<u8> = noise(64, 21).iter().map(|&v| v / 2).collect();
    let g = stored(&authored);
    let f = field(8, 8, &g, 6);
    let relief = band(&authored, 6);
    assert_eq!(relief.peak_raise, 0.0);
    let scale = 0.06;
    let mut occluded = 0;
    for az in azimuths() {
        for tan in [0.0f32, 0.5, 1.0, 3.0] {
            let per_m = tan / 0.01 / 8.0;
            let hit = march_surface_depth(
                &f,
                [0.41, 0.17],
                [az[0] * per_m, az[1] * per_m],
                scale,
                relief,
                FAR_EYE,
                48,
            );
            for fade in [1.0f32, 0.5, 0.1] {
                let ao = surface_depth_ambient_occlusion(&hit, fade);
                assert_eq!(ao, below_plane(-hit.height_meters, scale, fade));
                if ao < 1.0 {
                    occluded += 1;
                }
            }
        }
    }
    assert!(occluded > 0);
}

#[test]
fn ambient_occlusion_darkens_mid_gray_between_raised_texels() {
    let peak = 0.5;
    let ao = surface_depth_ambient_occlusion(&hit_at([0.0, 0.0], 0.0, 0.02, peak), 1.0);
    assert!(ao < 1.0);
    assert_eq!(ao, 1.0 - SURFACE_DEPTH_AO_STRENGTH * peak);
}

/// AO divides by the scale the march resolved with, which the hit carries:
/// clamped to `SURFACE_DEPTH_MAX_METERS`, as the shader clamps before both. A
/// full-depth sink past the ceiling is fully occluded; dividing by the raw
/// 0.5 m scale would read the same −0.2 m hit as 40% of the depth (0.70).
#[test]
fn ambient_occlusion_uses_the_clamped_scale_above_the_ceiling() {
    let authored = [BLACK; 4];
    let g = stored(&authored);
    let f = field(2, 2, &g, 6);
    let relief = band(&authored, 6);
    let depth_scale = 0.5;
    assert!(depth_scale > SURFACE_DEPTH_MAX_METERS);
    let hit = march_surface_depth(
        &f,
        [0.25, 0.25],
        [0.0, 0.0],
        depth_scale,
        relief,
        FAR_EYE,
        48,
    );
    assert_eq!(hit.height_meters, -SURFACE_DEPTH_MAX_METERS);
    assert_eq!(hit.depth_scale_meters, SURFACE_DEPTH_MAX_METERS);
    assert_eq!(
        surface_depth_ambient_occlusion(&hit, 1.0),
        1.0 - SURFACE_DEPTH_AO_STRENGTH,
    );
}

#[test]
fn ambient_occlusion_never_darkens_a_flat_material() {
    assert_eq!(
        surface_depth_ambient_occlusion(&SurfaceDepthHit::flat([0.0, 0.0]), 1.0),
        1.0
    );
    assert_eq!(
        surface_depth_ambient_occlusion(&hit_at([0.0, 0.0], 0.0, 0.0, 0.0), 1.0),
        1.0
    );
    assert_eq!(
        surface_depth_ambient_occlusion(&hit_at([0.0, 0.0], 0.0, f32::NAN, 1.0), 1.0),
        1.0
    );
}

/// The occlusion must reach its flat value CONTINUOUSLY as the fade closes.
///
/// Both height arguments are post-fade, so their ratio is fade-invariant. Left
/// unscaled, occlusion stayed at full strength right up to the boundary and
/// then snapped to 1.0 when the resolve returned the flat result.
#[test]
fn ambient_occlusion_fades_out_with_the_relief() {
    let peak = 0.5;
    let full = surface_depth_ambient_occlusion(&hit_at([0.0, 0.0], -0.02, 0.02, peak), 1.0);
    assert!(full < 1.0);
    let mut previous = full;
    for step in 1..=10u8 {
        let fade = 1.0 - f32::from(step) / 10.0_f32;
        let scale = 0.02 * fade;
        let ao = surface_depth_ambient_occlusion(&hit_at([0.0, 0.0], -scale, scale, peak), fade);
        // STRICTLY weaker: `>=` passes on a constant function.
        assert!(ao > previous, "{ao} is not above {previous} at fade {fade}");
        previous = ao;
    }
    assert_eq!(
        surface_depth_ambient_occlusion(&hit_at([0.0, 0.0], 0.0, 0.0, peak), 0.0),
        1.0
    );
}

// -- Fade, basis --

#[test]
fn distance_fade_reaches_zero_at_the_material_fade_distance() {
    assert_eq!(surface_depth_distance_fade(0.0, 10.0), 1.0);
    assert_eq!(surface_depth_distance_fade(7.5, 10.0), 1.0);
    assert!((surface_depth_distance_fade(8.75, 10.0) - 0.5).abs() < 1e-6);
    assert_eq!(surface_depth_distance_fade(10.0, 10.0), 0.0);
    assert_eq!(surface_depth_distance_fade(50.0, 10.0), 0.0);
}

#[test]
fn a_zero_fade_distance_is_always_flat() {
    assert_eq!(surface_depth_distance_fade(0.0, 0.0), 0.0);
}

#[test]
fn lod_fade_flattens_once_texels_go_sub_pixel() {
    assert_eq!(surface_depth_lod_fade(0.0), 1.0);
    assert_eq!(surface_depth_lod_fade(SURFACE_DEPTH_FADE_LOD_START), 1.0);
    assert_eq!(
        surface_depth_lod_fade(SURFACE_DEPTH_FADE_LOD_START + SURFACE_DEPTH_FADE_LOD_RANGE),
        0.0
    );
    // Gone by 2.8 texels a pixel, half gone a little before two.
    assert!((surface_depth_lod_fade(0.875) - 0.5).abs() < 1e-6);
}

#[test]
fn lod_is_measured_in_base_mip_texels() {
    let lod_full = surface_depth_lod([1.0 / 1024.0, 0.0], [0.0, 1.0 / 1024.0], [1024.0, 1024.0]);
    assert!(lod_full.abs() < 1e-5);
    let lod_streamed = surface_depth_lod([1.0 / 1024.0, 0.0], [0.0, 1.0 / 1024.0], [512.0, 512.0]);
    assert!((lod_streamed + 1.0).abs() < 1e-5);
    assert!(surface_depth_lod_fade(lod_streamed) >= surface_depth_lod_fade(lod_full));
}

#[test]
fn the_combined_fade_takes_the_stricter_of_the_two() {
    assert_eq!(surface_depth_fade(0.0, 10.0, 9.0), 0.0);
    assert_eq!(surface_depth_fade(50.0, 10.0, 0.0), 0.0);
    assert_eq!(surface_depth_fade(0.0, 10.0, 0.0), 1.0);
}

#[test]
fn the_basis_recovers_world_units_per_uv_unit() {
    let basis = surface_depth_basis(
        [0.01, 0.0],
        [0.0, 0.005],
        Vec3::new(0.02, 0.0, 0.0),
        Vec3::new(0.0, 0.02, 0.0),
        Vec3::Z,
    )
    .expect("well-formed derivatives must yield a basis");
    assert!((basis.uv_per_meter[0] - 0.5).abs() < 1e-5);
    assert!((basis.uv_per_meter[1] - 0.25).abs() < 1e-5);
    assert!((basis.tangent - Vec3::X).length() < 1e-5);
    assert!((basis.bitangent - Vec3::Y).length() < 1e-5);
}

#[test]
fn a_close_range_fragment_keeps_its_basis() {
    // The determinant is a PRODUCT of two UV derivatives, so at close range on
    // a 1k texture it lands near 1e-9.
    let du = 5.0e-5_f32;
    let basis = surface_depth_basis(
        [du, 0.0],
        [0.0, du],
        Vec3::new(1.0e-4, 0.0, 0.0),
        Vec3::new(0.0, 1.0e-4, 0.0),
        Vec3::Z,
    );
    assert!(basis.is_some());
}

#[test]
fn a_nan_or_collapsed_chart_yields_no_basis() {
    let w = (Vec3::new(0.02, 0.0, 0.0), Vec3::new(0.0, 0.02, 0.0));
    assert!(surface_depth_basis([f32::NAN, 0.0], [0.0, 0.01], w.0, w.1, Vec3::Z).is_none());
    assert!(
        surface_depth_basis(
            [0.01, 0.0],
            [0.0, 0.01],
            Vec3::new(f32::NAN, 0.0, 0.0),
            w.1,
            Vec3::Z
        )
        .is_none()
    );
    assert!(surface_depth_basis([0.0, 0.0], [0.0, 0.0], w.0, w.1, Vec3::Z).is_none());
}

fn unit_basis(uv_per_meter: f32) -> SurfaceDepthBasis {
    SurfaceDepthBasis {
        tangent: Vec3::X,
        bitangent: Vec3::Y,
        normal: Vec3::Z,
        uv_per_meter: [uv_per_meter, uv_per_meter],
    }
}

#[test]
fn an_edge_on_fragment_has_no_view_ray() {
    let basis = unit_basis(1.0);
    assert!(surface_depth_view_ray(&basis, Vec3::X).is_none());
    assert!(surface_depth_view_ray(&basis, -Vec3::Z).is_none());
    assert!(surface_depth_view_ray(&basis, Vec3::Z).is_some());
    let sliver = Vec3::new(1.0, 0.0, SURFACE_DEPTH_MIN_DESCENT * 0.5).normalize();
    assert!(surface_depth_view_ray(&basis, sliver).is_none());
}

#[test]
fn a_head_on_view_ray_does_not_shift_uv() {
    let dir = surface_depth_view_ray(&unit_basis(2.0), Vec3::Z).expect("head-on ray");
    assert_eq!(dir, [0.0, 0.0]);
}

#[test]
fn a_grazing_view_ray_advances_uv_faster_than_a_steep_one() {
    let basis = unit_basis(1.0);
    let steep = surface_depth_view_ray(&basis, Vec3::new(0.2, 0.0, 1.0).normalize()).unwrap();
    let grazing = surface_depth_view_ray(&basis, Vec3::new(4.0, 0.0, 1.0).normalize()).unwrap();
    assert!(grazing[0].abs() > steep[0].abs());
}

#[test]
fn a_light_below_the_plane_has_no_shadow_ray() {
    let basis = unit_basis(1.0);
    assert!(surface_depth_light_ray(&basis, -Vec3::Z).is_none());
    assert!(surface_depth_light_ray(&basis, Vec3::Z).is_some());
}

// -- Texel→meters conversion (GPU-only; mirrored here for one assertion) --

/// Reproduces `surface_depth.wgsl`'s texel→meters conversion and its
/// `SURFACE_DEPTH_MAX_METERS` clamp. Test-local scaffolding, not the CPU
/// mirror the module header explains the owner declined to build.
fn shader_depth_scale_m(carve_request_texels: f32, texels_per_m: [f32; 2], fade: f32) -> f32 {
    let texel_rate = (texels_per_m[0] * texels_per_m[1])
        .max(SURFACE_DEPTH_EPS)
        .sqrt();
    let depth_scale_m = carve_request_texels / texel_rate;
    depth_scale_m.min(SURFACE_DEPTH_MAX_METERS * fade)
}

/// Regression: in texel mode the authored ceiling bounds a TEXEL COUNT, not
/// meters, so the shader must re-impose the meters ceiling after its divide.
#[test]
fn deepest_authored_texel_count_resolves_within_the_meters_ceiling_at_any_texel_rate() {
    assert!(surface_depth_is_texel_relative());
    let deepest_authored = surface_depth_max_authored();
    for texel_rate_axis in [1.0_f32, 4.0, 8.0, 16.0, 32.0, 128.0, 512.0, 4096.0] {
        let depth_scale_m =
            shader_depth_scale_m(deepest_authored, [texel_rate_axis, texel_rate_axis], 1.0);
        assert!(depth_scale_m <= SURFACE_DEPTH_MAX_METERS + 1e-6);
    }
    let depth_scale_m = shader_depth_scale_m(deepest_authored, [2.0, 4096.0], 1.0);
    assert!(depth_scale_m <= SURFACE_DEPTH_MAX_METERS + 1e-6);
}
