// Renderer unit tests (split from the original `mod tests`).
// See: context/lib/testing_guide.md

use super::super::gpu_test_harness::wgsl_function;

use super::super::*;

fn scripted_light_intensity_scalar_reference(
    premultiplied_color: [f32; 3],
    base_color: [f32; 3],
) -> f32 {
    let (premultiplied_channel, color_channel) =
        if base_color[0] >= base_color[1] && base_color[0] >= base_color[2] {
            (premultiplied_color[0], base_color[0])
        } else if base_color[1] >= base_color[2] {
            (premultiplied_color[1], base_color[1])
        } else {
            (premultiplied_color[2], base_color[2])
        };
    if color_channel <= 1.0e-6 {
        return 0.0;
    }
    premultiplied_channel / color_channel
}

fn scripted_color_curve_effective_color(
    premultiplied_color: [f32; 3],
    base_color: [f32; 3],
    color_sample: [f32; 3],
    brightness: f32,
) -> [f32; 3] {
    let intensity = scripted_light_intensity_scalar_reference(premultiplied_color, base_color);
    [
        color_sample[0].max(0.0) * intensity * brightness.max(0.0),
        color_sample[1].max(0.0) * intensity * brightness.max(0.0),
        color_sample[2].max(0.0) * intensity * brightness.max(0.0),
    ]
}

fn assert_vec3_near(actual: [f32; 3], expected: [f32; 3]) {
    for i in 0..3 {
        assert!(
            (actual[i] - expected[i]).abs() < 1.0e-6,
            "channel {i}: expected {}, got {}",
            expected[i],
            actual[i],
        );
    }
}

#[test]
fn forward_shader_color_curve_branch_reapplies_static_intensity() {
    let src = include_str!("../../shaders/forward.wgsl");
    let color_branch_start = src
        .find("if scripted_desc.color_count > 0u")
        .expect("forward shader should have a scripted color-curve branch");
    let brightness_branch_start = src[color_branch_start..]
        .find("} else if scripted_desc.brightness_count > 0u")
        .map(|offset| color_branch_start + offset)
        .expect("forward shader should keep a brightness-only branch");
    let color_branch = &src[color_branch_start..brightness_branch_start];

    assert!(
        color_branch.contains("let unit_sample = max("),
        "color branch should bind the clamped unit-RGB sample before applying intensity",
    );
    assert!(
        color_branch.contains("light_eval_scripted_intensity_scalar("),
        "color branch should recover the static intensity scalar",
    );
    assert!(
        color_branch.contains("effective_color = unit_sample * intensity * brightness;"),
        "color branch should apply unit sample, static intensity, and optional brightness multiplicatively",
    );
    assert!(
        !color_branch.contains("effective_color = max("),
        "color branch must not assign the raw clamped unit-RGB sample as final effective_color",
    );
}

#[test]
fn inactive_forward_descriptors_emit_zero_for_every_runtime_receiver() {
    for source in [
        include_str!("../../shaders/forward.wgsl"),
        include_str!("../../shaders/skinned_mesh.wgsl"),
        include_str!("../../shaders/kinematic_brush.wgsl"),
    ] {
        assert!(
            source.contains("else if light_eval_scripted_descriptor_present(scripted_desc)")
                && source.contains("effective_color = vec3<f32>(0.0);"),
            "a present startActive:false descriptor must stay dark during sticky demotion",
        );
    }
}

#[test]
fn scripted_color_curve_white_sample_keeps_static_intensity() {
    let actual = scripted_color_curve_effective_color(
        [10.0, 10.0, 10.0],
        [1.0, 1.0, 1.0],
        [1.0, 1.0, 1.0],
        1.0,
    );
    assert_vec3_near(actual, [10.0, 10.0, 10.0]);
}

#[test]
fn scripted_color_curve_hue_sample_uses_static_intensity_as_magnitude() {
    let actual = scripted_color_curve_effective_color(
        [10.0, 10.0, 10.0],
        [1.0, 1.0, 1.0],
        [0.5, 0.0, 0.0],
        1.0,
    );
    assert_vec3_near(actual, [5.0, 0.0, 0.0]);
}

#[test]
fn scripted_color_curve_multiplies_optional_brightness_curve() {
    let actual = scripted_color_curve_effective_color(
        [10.0, 10.0, 10.0],
        [1.0, 1.0, 1.0],
        [1.0, 0.0, 0.0],
        0.5,
    );
    assert_vec3_near(actual, [5.0, 0.0, 0.0]);
}

/// Regression: both the CPU-side `build_uniform_data` packer and the
/// CPU-side `pack_light` packer must match the WGSL struct layouts
/// that the fragment shader compiles against. Parsing the live
/// shader source with naga catches drift before it reaches a GPU
/// round-trip (see the similar test in `compute_cull.rs`).
#[test]
fn forward_wgsl_struct_strides_match_cpu_layout() {
    let module =
        naga::front::wgsl::parse_str(SHADER_SOURCE).expect("forward shader should parse as WGSL");

    let mut seen = std::collections::HashMap::new();
    for (_handle, ty) in module.types.iter() {
        if let naga::TypeInner::Struct { span, .. } = &ty.inner
            && let Some(name) = &ty.name
        {
            seen.insert(name.clone(), *span);
        }
    }

    let uniforms_span = seen
        .get("Uniforms")
        .copied()
        .expect("forward shader should declare struct Uniforms");
    assert_eq!(
        uniforms_span as usize, UNIFORM_SIZE,
        "forward.wgsl Uniforms stride ({uniforms_span}) must match UNIFORM_SIZE ({UNIFORM_SIZE})",
    );

    let light_span = seen
        .get("GpuLight")
        .copied()
        .expect("forward shader should declare struct GpuLight");
    assert_eq!(
        light_span as usize,
        postretro_lighting::GPU_LIGHT_SIZE,
        "forward.wgsl GpuLight stride ({light_span}) must match GPU_LIGHT_SIZE ({})",
        postretro_lighting::GPU_LIGHT_SIZE,
    );

    let spec_light_span = seen
        .get("SpecLight")
        .copied()
        .expect("forward shader should declare struct SpecLight");
    assert_eq!(
        spec_light_span as usize, SPEC_LIGHT_SIZE,
        "forward.wgsl SpecLight stride ({spec_light_span}) must match SPEC_LIGHT_SIZE ({SPEC_LIGHT_SIZE})",
    );
}

#[test]
fn forward_light_term_mask_gates_each_world_term_without_overriding_scale() {
    let src = include_str!("../../shaders/forward.wgsl");

    for constant in [
        "const LIGHT_TERM_AMBIENT_FLOOR: u32 = 0x01u;",
        "const LIGHT_TERM_INDIRECT_STATIC: u32 = 0x02u;",
        "const LIGHT_TERM_INDIRECT_ANIMATED: u32 = 0x04u;",
        "const LIGHT_TERM_BAKED_DIRECT_STATIC: u32 = 0x08u;",
        "const LIGHT_TERM_BAKED_DIRECT_ANIMATED: u32 = 0x10u;",
        "const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;",
        "const LIGHT_TERM_SPECULAR: u32 = 0x40u;",
    ] {
        assert!(src.contains(constant), "missing {constant}");
    }
    assert!(
        src.contains("let use_ambient_floor = (light_terms & LIGHT_TERM_AMBIENT_FLOOR) != 0u;")
            && src.contains("let use_baked_direct_static = (light_terms & LIGHT_TERM_BAKED_DIRECT_STATIC) != 0u;")
            && src.contains("let use_baked_direct_animated = (light_terms & LIGHT_TERM_BAKED_DIRECT_ANIMATED) != 0u;")
            && src.contains("let use_dynamic = (light_terms & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;")
            && src.contains("let use_specular = (light_terms & LIGHT_TERM_SPECULAR) != 0u;"),
        "the world shader must independently derive each direct gate from the mask",
    );
    assert!(
        src.contains(
            "if use_baked_direct_static {\n            lm_irr = sample_lightmap_irradiance"
        ) && src.contains("if use_baked_direct_animated && animated.found"),
        "static and animated world lightmap contributions must be independently sampled",
    );
    assert!(
        src.contains("* uniforms.indirect_scale;")
            && !src.contains("select(uniforms.indirect_scale, 1.0"),
        "term isolation must not force indirect_scale to 1.0",
    );
}

#[test]
fn count_split_shader_consumers_use_expected_loop_bounds() {
    let forward_src = include_str!("../../shaders/forward.wgsl");
    assert!(
        forward_src.contains("let light_count = select(0u, uniforms.light_count, use_dynamic);"),
        "forward world lighting must stay bounded by dynamic-only uniforms.light_count",
    );
    assert!(
        !forward_src.contains("uniforms.total_light_count, use_dynamic"),
        "forward world lighting must not evaluate promoted static records",
    );

    // Billboard scatter and fluid's direct atlas are promotion-free, so a
    // promoted record in their runtime loop would count its light twice.
    for (label, src) in [
        ("billboard", include_str!("../../shaders/billboard.wgsl")),
        (
            "fluid_surface",
            include_str!("../../shaders/fluid_surface.wgsl"),
        ),
    ] {
        assert!(
            src.contains("for (var i: u32 = 0u; i < uniforms.light_count; i = i + 1u)")
                && !src.contains("i < uniforms.total_light_count"),
            "{label} must consume only the dynamic prefix and no promoted record",
        );
    }

    let mesh_src = include_str!("../../shaders/skinned_mesh.wgsl");
    assert!(
        mesh_src.contains("select(0u, mesh_light_params.light_count, use_dynamic)"),
        "mesh lighting must use the renderer-provided total light count",
    );
}

#[test]
fn billboard_light_term_mask_gates_every_term_in_the_vertex_stage() {
    let src = include_str!("../../shaders/billboard.wgsl");
    let (vertex, fragment) = src
        .split_once("@fragment\nfn fs_main")
        .expect("billboard shader must define fs_main");

    for constant in [
        "const LIGHT_TERM_AMBIENT_FLOOR: u32 = 0x01u;",
        "const LIGHT_TERM_BAKED_DIRECT_STATIC: u32 = 0x08u;",
        "const LIGHT_TERM_BAKED_DIRECT_ANIMATED: u32 = 0x10u;",
        "const LIGHT_TERM_DYNAMIC_DIRECT: u32 = 0x20u;",
        "const LIGHT_TERM_SPECULAR: u32 = 0x40u;",
    ] {
        assert!(src.contains(constant), "missing {constant}");
    }
    assert!(
        src.contains("let light_terms = uniforms.light_term_mask;")
            && src.contains(
                "let use_ambient_floor = (light_terms & LIGHT_TERM_AMBIENT_FLOOR) != 0u;"
            )
            && src.contains(
                "let use_dynamic_direct = (light_terms & LIGHT_TERM_DYNAMIC_DIRECT) != 0u;"
            )
            && src.contains(
                "let use_baked_direct_static = (light_terms & LIGHT_TERM_BAKED_DIRECT_STATIC) != 0u;"
            )
            && src.contains(
                "let use_baked_direct_animated = (light_terms & LIGHT_TERM_BAKED_DIRECT_ANIMATED) != 0u;"
            )
            && src.contains("let use_specular = (light_terms & LIGHT_TERM_SPECULAR) != 0u;"),
        "billboard vertex lighting must derive every local term gate from group-0's mask",
    );
    assert!(
        vertex.contains("const SCATTER_MODE_COMPOSED_ANIMATED: u32 = 2u;")
            && vertex.contains("let use_baked_direct_scatter = use_baked_direct_static")
            && vertex.contains("|| (uniforms.has_scatter == SCATTER_MODE_COMPOSED_ANIMATED && use_baked_direct_animated);")
            && vertex.contains("if use_baked_direct_scatter {")
            && vertex.contains("let glints = is_cutout && use_specular && draw_params.shimmer != 0.0")
            && !fragment.contains("light_term_mask")
            && vertex.contains("if use_dynamic_direct {")
            && vertex.contains("for (var i: u32 = 0u; i < uniforms.light_count; i = i + 1u)")
            && !vertex.contains("i < uniforms.total_light_count")
            && vertex.contains(
                "let ambient_floor = select(0.0, uniforms.ambient_floor, use_ambient_floor);"
            ),
        "billboard baked scatter, glint, runtime direct and ambient floor must remain independently gated, in the vertex stage",
    );
    assert!(
        !src.contains("uniforms.dynamic_direct_isolation"),
        "billboard SH terms must rely only on the compose atlases",
    );
}

/// A billboard has one lighting path. Its only baked direct is the normal-free
/// scatter volume; a level without a usable one gives its billboards no baked
/// direct, and no second set of rules.
#[test]
fn billboard_baked_direct_is_scatter_only_and_normal_free() {
    let src = include_str!("../../shaders/billboard.wgsl");
    assert!(
        src.contains("@group(3) @binding(17) var billboard_direct_scatter: texture_3d<f32>;")
            && src
                .contains("fn sample_billboard_direct_scatter(world_pos: vec3<f32>) -> vec3<f32>")
            && src.contains("let is_valid = sh_probe_indirection(idx).valid;")
            && src.contains("sh_probe_weight(")
            && src.contains(
                "vec3<f32>(0.0),\n            is_valid,\n            SH_BACKFACE_NONE,\n            true,\n            sh_grid.probe_occlusion != 0u,"
            ),
        "scatter must use the depth-aware SH weighting convention without supplying a sprite normal",
    );
    let code = strip_line_comments(src);
    assert!(
        code.contains("if uniforms.has_scatter != 0u {\n        if use_baked_direct_scatter {")
            && code.contains(
                "direct_scatter = uniforms.direct_scale * sample_billboard_direct_scatter(sprite_pos);"
            )
            && code.contains("let sh_lighting = sh_ambient + direct_scatter;"),
        "scatter is the only baked direct, and the dummy volume of a level without it is never read",
    );
    for gone in [
        "sh_direct_atlas",
        "sample_sh_direct",
        "uniforms.has_direct",
        "NdotL",
    ] {
        assert!(
            !code.contains(gone),
            "the billboard keeps no direct-SH path: found `{gone}`"
        );
    }
    assert!(
        code.contains("for (var i: u32 = 0u; i < uniforms.light_count; i = i + 1u)")
            && !code.contains("i < uniforms.total_light_count"),
        "the runtime loop covers only the dynamic prefix: scatter already carries every promoted light",
    );

    // The light list says only where baked light comes from. An SDF-shadowed
    // light is in no scatter, so it neither lights a billboard nor pulls.
    let pull = code
        .split("fn baked_light_pull(")
        .nth(1)
        .expect("billboard shader must resolve one baked-light direction")
        .split("\n}\n")
        .next()
        .expect("the resolve closes");
    assert!(
        pull.contains("if spec_light_is_sdf(sl) {\n            continue;")
            && src.contains("return sl.color_and_pad.w > 0.5;"),
        "the resolve skips SDF records",
    );
    assert_eq!(
        code.matches("spec_lights[").count(),
        1,
        "nothing but the resolve reads a static light record",
    );

    let runtime_direct = code
        .split("fn billboard_direct_light(")
        .nth(1)
        .expect("billboard shader must retain the runtime direct helper")
        .split("fn falloff(")
        .next()
        .expect("billboard runtime direct helper must precede falloff");
    assert!(
        runtime_direct.contains(
            "return light.color_and_falloff_model.xyz * attenuation * forward_scatter(L, V, forward_g);"
        )
            && !runtime_direct.contains("has_scatter")
            && runtime_direct.contains("let influence = light_influence[light_idx];")
            && runtime_direct.contains("if inf_radius <= 1.0e30 {")
            && runtime_direct.contains("let cone = cone_attenuation("),
        "dynamic lighting keeps influence, range and cone rejection and takes no Lambert cosine",
    );
}

/// A sprite's fragments read what its vertices resolved, never a light: no
/// storage buffer is used in any fragment entry. The vertex entries read all
/// eight their budget holds.
#[test]
fn billboard_reads_lights_in_the_vertex_stage_alone() {
    let module = naga::front::wgsl::parse_str(smoke::BILLBOARD_SHADER_SOURCE)
        .expect("billboard shader must parse");
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("billboard shader must validate");
    for (index, entry) in module.entry_points.iter().enumerate() {
        let uses = info.get_entry_point(index);
        let mut read: Vec<&str> = module
            .global_variables
            .iter()
            .filter(|(handle, global)| {
                matches!(global.space, naga::AddressSpace::Storage { .. })
                    && !uses[*handle].is_empty()
            })
            .filter_map(|(_, global)| global.name.as_deref())
            .collect();
        read.sort_unstable();
        let expected: &[&str] = match entry.stage {
            naga::ShaderStage::Vertex => &[
                "anim_descriptors",
                "anim_samples",
                "chunk_indices",
                "chunk_offsets",
                "light_influence",
                "lights",
                "spec_lights",
                "sprites",
            ],
            _ => &[],
        };
        assert_eq!(read, expected, "{}", entry.name);
    }
}

#[test]
fn billboard_scatter_sampling_accepts_animated_direct_without_static_direct() {
    // Regression: static-off/animated-on compose produced an animated scatter
    // texture, but the billboard discarded it behind the static-only gate.
    let src = include_str!("../../shaders/billboard.wgsl");
    assert!(
        src.contains("const LIGHT_TERM_BAKED_DIRECT_STATIC: u32 = 0x08u;")
            && src.contains("const LIGHT_TERM_BAKED_DIRECT_ANIMATED: u32 = 0x10u;")
            && src.contains(
                "|| (uniforms.has_scatter == SCATTER_MODE_COMPOSED_ANIMATED && use_baked_direct_animated);"
            )
            && src.contains("if use_baked_direct_scatter {")
            && src.contains(
                "direct_scatter = uniforms.direct_scale * sample_billboard_direct_scatter(sprite_pos);"
            ),
        "composed scatter must remain visible under animated-only direct while static-base mode cannot borrow that bit",
    );
}

#[test]
fn fog_dynamic_scatter_uses_group_zero_snapshot_loop_bounds() {
    // Ordering T10: fog reads the shared group-0 snapshot, never the live UI
    // mask, so its dynamic term cannot lead or lag the world path.
    let src = include_str!("../../shaders/fog_volume.wgsl");

    assert!(
        src.contains("@group(0) @binding(0) var<uniform> uniforms: Uniforms;")
            && src.contains("light_term_mask: u32,"),
        "fog must read the group-0 Uniforms prefix through the mask field",
    );
    assert!(
        src.contains("let spot_count = select(0u, fog.spot_count, use_dynamic_direct);")
            && src.contains("let point_count = select(0u, fog.point_count, use_dynamic_direct);")
            && src.contains("for (var li: u32 = 0u; li < spot_count; li = li + 1u)")
            && src.contains("for (var pi: u32 = 0u; pi < point_count; pi = pi + 1u)"),
        "fog must use the group-0 dynamic bit to bound both dynamic scatter loops",
    );
}

#[test]
fn skinned_shader_projects_and_shades_the_same_world_position() {
    // Regression: the viewmodel used to provide a camera-space model transform
    // to this shared shader while binding projection-only at group 0. Clip
    // placement looked correct, but SH, dynamic lights, and shadow receipt all
    // consumed the camera-space value as `world_position`.
    let mesh_src = include_str!("../../shaders/skinned_mesh.wgsl");
    assert!(mesh_src.contains("let world_pos = instance.model * skinned_pos;"));
    assert!(mesh_src.contains("out.clip_position = camera.view_proj * world_pos;"));
    assert!(mesh_src.contains("out.world_position = world_pos.xyz;"));
    assert!(mesh_src.contains("sample_sh_baked(in.world_position"));
    assert!(mesh_src.contains("accumulate_dynamic_direct(\n        in.world_position,"));
}

#[test]
fn forward_shader_shadowmask_union_uses_promoted_count_safe_metadata_tail_and_owner_channels() {
    let src = include_str!("../../shaders/forward.wgsl");
    let start = src
        .find("fn shadowmask_union_subtraction(")
        .expect("forward shader must declare the shadowmask union helper");
    let helper = &src[start
        ..src
            .find("@fragment")
            .expect("fragment entry follows helpers")];

    assert!(
        helper.contains("let promoted_start = min(")
            && helper.contains("uniforms.light_count + animated_baked_light_tail_count()")
            && helper.contains("if uniforms.total_light_count <= promoted_start"),
        "world promotion must skip the raw animated tail before reading static metadata"
    );
    assert!(
        helper.contains("let promoted_count = uniforms.total_light_count - promoted_start;"),
        "shadowmask loop must be bounded by promoted count"
    );
    assert!(
        helper.contains("let influence_index = promoted_start + p;"),
        "influence-volume early-out must read the promoted influence before metadata"
    );
    assert!(
        helper.contains("+ animated_baked_light_tail_count() * SHADOWMASK_META_VEC4S_PER_RECORD")
            && helper.contains("+ p * SHADOWMASK_META_VEC4S_PER_RECORD;"),
        "selected-static metadata must live after the complete influence prefix and raw animated metadata prefix"
    );
    assert!(
        helper.contains("if meta_index + 1u >= influence_len"),
        "metadata reads must be bounds-guarded so stale tails are not read"
    );
    assert!(
        !helper.contains("bitcast<vec4<u32>>(meta"),
        "promoted metadata lives in a float storage tail and must be read as numeric f32 values, not raw u32 bit patterns"
    );
    assert!(
        src.contains("const SHADOWMASK_INVALID_INDEX_VALUE: f32 = -1.0;"),
        "shadowmask metadata sentinels must be normal numeric floats"
    );
    // A promoted light's channel is its position among the face's owners,
    // found by the named helper the GPU harnesses (`shadowmask_sample_test`,
    // `shadowmask_union_test`) run. The metadata's map-wide slot is retired.
    let owner_fn = wgsl_function(src, "shadowmask_owner_channel");
    assert!(
        owner_fn.contains("if owner == SPEC_OWNER_EMPTY {\n            break;")
            && owner_fn.contains("if owner == spec_idx {\n            return s;")
            && owner_fn.contains("return SPEC_OWNER_CHANNELS;"),
        "the owner search must stop at the first empty and report not-found past the channels"
    );
    assert!(
        !helper.contains("meta1.z"),
        "the union must not read a map-wide mask slot from its metadata"
    );
    let mask_gate = helper
        .find("if !static_spec_mask_present() {\n        return out;")
        .expect("the union must subtract nothing without a bound mask");
    let mask_sample = helper
        .find("let mask = sample_shadowmask_atlas(")
        .expect("the union samples the hoisted mask");
    assert!(
        mask_gate < mask_sample,
        "the mask-present gate precedes the sample"
    );
    let channel_resolve = helper
        .find("let channel = shadowmask_owner_channel(owners, spec_idx);")
        .expect("the union must find its channel among the face's owners");
    let channel_skip = helper
        .find("if channel == SPEC_OWNER_CHANNELS {\n            continue;")
        .expect("the union must skip a light that does not own the face");
    let channel_select = helper
        .find("let baked_vis = shadowmask_channel_value(mask, channel);")
        .expect("the union must select the resolved channel from the hoisted mask");
    assert!(
        channel_resolve < channel_skip && channel_skip < channel_select,
        "the union must skip a non-owner before selecting its mask"
    );
    let spec_guard = helper
        .find("spec_idx_value <= SHADOWMASK_INVALID_INDEX_VALUE")
        .expect("invalid spec indices must be rejected as float metadata");
    let spec_cast = helper
        .find("let spec_idx = u32(spec_idx_value);")
        .expect("shader must consume the CPU-uploaded compact spec_lights index");
    assert!(
        spec_guard < spec_cast && spec_cast < channel_resolve,
        "spec index metadata must be bounds-guarded before casting to u32, and cast before the owner search"
    );
    assert!(
        helper.contains("floor(spec_idx_value) != spec_idx_value")
            && helper.contains("floor(slot_value) != slot_value"),
        "metadata values must be integer-valued floats before u32 casts"
    );
    assert!(
        src.contains("if slot >= SHADOWMASK_SPOT_SLOT_COUNT {")
            && src.contains("if slot >= SHADOWMASK_CUBE_SLOT_COUNT {"),
        "shadow pool slots must be range-guarded before indexing or sampling"
    );
    assert!(
        helper.contains("let spec_idx = u32(spec_idx_value);"),
        "shader must consume the CPU-uploaded compact spec_lights index"
    );
    assert!(
        helper.contains("let weight = clamp(meta0.w, 0.0, 1.0);"),
        "shader must use raw promoted-set w from metadata, not GpuLight color"
    );
    assert!(
        helper.contains("out.subtraction = vec3<f32>(0.0);")
            && helper.contains("if uniforms.total_light_count <= promoted_start")
            && helper.contains("return out;"),
        "zero promoted lights must retain a zero union subtraction"
    );
}

#[test]
fn forward_shader_shadowmask_attenuation_uses_entity_only_pool() {
    let src = include_str!("../../shaders/forward.wgsl");

    assert!(
        src.contains("const SHADOWMASK_UNION_RECEIVER_BIAS_SCALE: f32 = 0.0;")
            && src.contains("sample_spot_shadow(")
            && src.contains("sample_point_shadow(")
            && src.matches("SHADOWMASK_UNION_RECEIVER_BIAS_SCALE").count() == 3,
        "the union must use the shared 3x3 samplers with no world-receiver offset"
    );
    assert!(
        src.contains("fn shadowmask_attenuation(baked_vis: f32, entity_vis: f32) -> f32 {")
            && src.contains("return baked_vis * (1.0 - entity_vis);")
            && src.contains(
                "direct.value * shadowmask_attenuation(baked_vis, shadow_map_vis) * weight"
            ),
        "the union must attenuate baked direct by entity-only pool occlusion"
    );
    assert!(
        !src.contains("shadowmask_sample_spot_shadow_wide")
            && !src.contains("SHADOWMASK_SPOT_KERNEL_RADIUS")
            && !src.contains("SHADOWMASK_SPOT_KERNEL_TEXELS")
            && !src.contains("SHADOWMASK_SPOT_VISIBILITY_DEAD_ZONE")
            && !src.contains("SHADOWMASK_POINT_VISIBILITY_DEAD_ZONE")
            && !src.contains("shadowmask_dead_zone")
            && !src.contains("shadowmask_visibility_difference"),
        "the retired wide-kernel and visibility-difference path must not remain"
    );
}

#[test]
fn forward_shader_static_reconstruction_uses_packed_falloff_models() {
    let src = include_str!("../../shaders/forward.wgsl");
    let packed_falloff = "light_eval_falloff(dist, range, u32(round(sl.cone_cos.w)))";

    assert_eq!(
        src.matches(packed_falloff).count(),
        3,
        "shadowmask direct, world static specular and the fs_main SDF diffuse loop must reconstruct falloff from SpecLight.cone_cos.w"
    );
    assert!(
        !src.contains("max(1.0 - dist / max(range, 0.001), 0.0)"),
        "forward static-light reconstruction must not retain a hard-coded linear falloff"
    );
}

#[test]
fn shared_falloff_matches_baked_model_shapes_and_cutoffs() {
    let src = include_str!("../../shaders/light_falloff.wgsl");

    assert!(
        src.contains("case 0u:")
            && src.contains("return max(1.0 - distance / r, 0.0);")
            && src.contains("case 1u:")
            && src.contains("return 1.0 / max(distance, 0.0001);")
            && src.contains("case 2u:")
            && src.contains("let d2 = max(distance * distance, 0.0001);")
            && src.contains("return 1.0 / d2;")
            && src.matches("if distance > r").count() == 2,
        "linear must fade while inverse models remain pure reciprocal curves until their hard range cutoff"
    );
    assert!(
        !src.contains("* max(1.0 - distance / r, 0.0)"),
        "inverse-distance models must not retain the divergent linear fade window"
    );

    let falloff = |distance: f32, range: f32, model: u32| match model {
        0 => (1.0 - distance / range.max(0.001)).max(0.0),
        1 if distance <= range.max(0.0001) => 1.0 / distance.max(0.0001),
        2 if distance <= range.max(0.0001) => 1.0 / (distance * distance).max(0.0001),
        _ => 0.0,
    };
    assert_eq!(falloff(5.0, 10.0, 0), 0.5);
    assert_eq!(falloff(5.0, 10.0, 1), 0.2);
    assert_eq!(falloff(5.0, 10.0, 2), 0.04);
    assert_eq!(falloff(10.0, 10.0, 0), 0.0);
    assert_eq!(falloff(10.0, 10.0, 1), 0.1);
    assert_eq!(falloff(10.0, 10.0, 2), 0.01);
    assert_eq!(falloff(10.001, 10.0, 1), 0.0);
    assert_eq!(falloff(10.001, 10.0, 2), 0.0);
}

#[test]
fn sdf_selection_ranks_with_packed_falloff_model_and_preserves_zero_range() {
    let src = include_str!("../../shaders/sdf_light_select.wgsl");

    assert!(
        src.contains("light_eval_falloff(dist, range, u32(round(sl.cone_cos.w)))"),
        "SDF slice selection must rank with the same packed falloff model forward shading uses"
    );
    assert!(
        src.contains("range > 0.0") && !src.contains("max(1.0 - dist / max(range, 0.001), 0.0)"),
        "range zero must remain unattenuated and the selector must not retain linear-only ranking"
    );
}

#[test]
fn forward_shader_shadowmask_visualization_mode_is_wired() {
    let src = include_str!("../../shaders/forward.wgsl");
    assert!(
        src.contains("@group(4) @binding(6) var shadowmask_atlas: texture_2d_array<f32>;"),
        "shadowmask atlas must be one sampled texture in the lightmap group"
    );
    assert!(
        src.contains("uniforms.sdf_shadow_mode == SHADOWMASK_VISUALIZE_MODE"),
        "mode 5 must visualize the union subtraction magnitude"
    );
    assert!(
        src.contains(
            "return ForwardShaded(vec4<f32>(shadowmask_union, base_color.a), static_diffuse, vec3<f32>(0.0));"
        ),
        "visualization mode should show the union term directly"
    );
    assert!(
        src.contains("const SHADOWMASK_RAW_POOL_VISIBILITY_MODE: u32 = 6u;")
            && src.contains(
                "out.raw_pool_visibility = min(out.raw_pool_visibility, shadow_map_vis);"
            ),
        "mode 6 must show the darkest raw promoted-light pool visibility"
    );
    assert!(
        src.contains("uniforms.sdf_shadow_mode == SHADOWMASK_RAW_POOL_VISIBILITY_MODE")
            && src.contains(
                "return ForwardShaded(vec4<f32>(g, g, g, base_color.a), static_diffuse, vec3<f32>(0.0));"
            )
            && src.contains(
                "if use_baked_direct_static || uniforms.sdf_shadow_mode == SHADOWMASK_VISUALIZE_MODE || uniforms.sdf_shadow_mode == SHADOWMASK_RAW_POOL_VISIBILITY_MODE"
            ),
        "raw pool visibility must be a grayscale early-return diagnostic independent of term isolation"
    );
}

#[test]
fn forward_shader_shadowmask_samples_each_plane_at_its_own_address_hoisted() {
    // The forward consumer plus the lightmap sampling snippet it composes.
    let src = concat!(
        include_str!("../../shaders/forward.wgsl"),
        "\n",
        include_str!("../../shaders/lightmap_sample.wgsl"),
    );
    let helper = wgsl_function(src, "sample_shadowmask_atlas");
    let plane = wgsl_function(src, "sample_shadowmask_plane");

    assert!(
        plane.contains("i32(lightmap_address_layer(address))"),
        "a plane reads its own address's layer",
    );
    // Every read of the atlas binding sits inside the plane sampler's
    // brace-matched body; only the binding declaration names it elsewhere.
    // Whitespace-insensitive by construction.
    let code = strip_line_comments(src);
    let declaration = "@group(4) @binding(6) var shadowmask_atlas: texture_2d_array<f32>;";
    let declaration_at = code
        .find(declaration)
        .expect("shadowmask atlas binding declaration");
    let declaration_range = declaration_at..declaration_at + declaration.len();
    let body = wgsl_function(&code, "sample_shadowmask_plane");
    let body_at = code.find(body).expect("helper body lies in the source");
    let body_range = body_at..body_at + body.len();
    let atlas_uses = identifier_offsets(&code, "shadowmask_atlas");
    assert!(
        atlas_uses.iter().any(|at| declaration_range.contains(at)),
        "the binding declaration must name the atlas",
    );
    let stray: Vec<usize> = atlas_uses
        .iter()
        .copied()
        .filter(|at| !declaration_range.contains(at) && !body_range.contains(at))
        .collect();
    assert!(
        stray.is_empty(),
        "all shadowmask reads must route through the plane sampler; stray uses at {stray:?}",
    );
    let atlas_samples = |text: &str| {
        text.match_indices("textureSampleLevel(")
            .filter(|(at, call)| {
                let args = text[at + call.len()..].trim_start();
                args.starts_with("shadowmask_atlas")
                    && !args["shadowmask_atlas".len()..]
                        .starts_with(|c: char| c.is_alphanumeric() || c == '_')
            })
            .count()
    };
    assert_eq!(
        atlas_samples(body),
        1,
        "the plane sampler issues exactly one sample",
    );
    assert_eq!(
        atlas_samples(&code),
        1,
        "all shadowmask samples must route through the plane sampler",
    );
    // A plane's coordinate derives only from the face's mask texel (its
    // block-local texel plus its mask offset), the plane's own extent and the
    // plane's own offset: the plane's half-texel clamp in U and V, then that
    // offset. Plane A clamps to the mask block, plane B to its sub-rect.
    let pool_uv = wgsl_function(src, "lightmap_pool_uv");
    assert!(
        pool_uv.contains("clamp(texel, vec2<f32>(0.5), extent - vec2<f32>(0.5))")
            && pool_uv.contains("(vec2<f32>(rect.xy) + local) / LIGHTMAP_POOL_LAYER_EDGE"),
        "the pool UV must clamp the texel to the plane's half-texel rect on both axes",
    );
    assert!(
        plane.contains(
            "lightmap_pool_uv(\n            mask_texel,\n            \
             vec4<u32>(lightmap_address_offset(address), lightmap_unpack_extent(extent)),"
        ),
        "a plane's coordinate comes from the pool UV clamped to its own extent at its own offset",
    );
    assert!(
        helper.contains("let mask_texel = texel + shadowmask_texel_offset(mask_offset);"),
        "the mask texel is the lightmap texel plus the face's mask offset",
    );
    // Each plane samples only behind its flag, from its own packed address,
    // clamped to its own extent.
    assert!(
        helper.contains(
            "if (flags & LIGHTMAP_BLOCK_PLANE_A) != 0u {\n        group_a = \
             sample_shadowmask_plane(mask_texel, mask.x, mask.z);"
        ) && helper.contains(
            "if (flags & LIGHTMAP_BLOCK_PLANE_B) != 0u {\n        group_b = \
             sample_shadowmask_plane(mask_texel, mask.y, mask.w);"
        ) && helper.contains("return vec4<f32>(group_a, group_b);"),
        "an absent plane must skip its sample and read zero; plane B clamps to its sub-rect",
    );

    assert_eq!(
        src.matches("sample_shadowmask_atlas(").count(),
        3,
        "the helper definition plus union and specular call sites must be the only shadowmask samples",
    );
    for (function, call) in [
        (
            "fn shadowmask_union_subtraction(",
            "sample_shadowmask_atlas(\n        lightmap_texel,",
        ),
        (
            "fn fs_main(",
            "sample_shadowmask_atlas(\n                in.lightmap_texel,",
        ),
        // The union samples once per call, so its one call must sit outside
        // every fs_main loop too.
        ("fn fs_main(", "shadowmask_union_subtraction("),
    ] {
        // Comment-stripped, so a comment naming the call cannot stand in for it.
        let body = &code[code.find(function).expect("call-site function must exist")..];
        let call_at = body
            .find(call)
            .expect("call site must sample through the helper");
        assert!(
            enclosing_loops(&body[..call_at]).is_empty(),
            "{function} must hoist `{call}` outside every light loop",
        );
    }
    assert_eq!(
        code.matches("shadowmask_union_subtraction(").count(),
        2,
        "the union helper has its definition and exactly one fs_main call",
    );
    // Missing data reads no owner mask: owners read their channels only from
    // a bound mask at a resident block, never from the all-visible placeholder
    // or the no-lightmap entry.
    let readable = wgsl_function(src, "static_spec_owners_readable");
    assert!(
        readable.contains(
            "static_spec_mask_present() && lightmap_block_resident(lightmap_layer_flags)"
        ),
        "owners need the mask-present bit and a resident block",
    );
    assert!(
        src.contains("let owners_readable = static_spec_owners_readable(in.lightmap_layer_flags);"),
        "fs_main must gate world static specular owners on the readable test",
    );
}

// The block table stays VERTEX-only: only the vertex stage's resolve reads it,
// and a block's plane addresses and plane extents reach the fragment stage
// raw, through one flat varying, beside the face's mask offset in another,
// inside the inter-stage budget. No fragment binding pays for them.
#[test]
fn forward_mask_words_ride_one_flat_varying_past_the_vertex_only_table() {
    let src = concat!(
        include_str!("../../shaders/forward.wgsl"),
        "\n",
        include_str!("../../shaders/lightmap_sample.wgsl"),
    );
    let code = strip_line_comments(src);
    let varyings = crate::render::gpu_test_harness::wgsl_item(&code, "struct VertexOutput {");
    assert!(
        varyings.contains("@location(10) @interpolate(flat) lightmap_mask: vec4<u32>,"),
        "the plane addresses and extents ride location 10, flat and packed",
    );
    assert!(
        varyings.contains("@location(11) @interpolate(flat) mask_offset: u32,"),
        "the face's mask offset rides location 11, flat",
    );
    assert!(
        varyings.contains("@location(12) @interpolate(flat) emissive_volume: u32,"),
        "the face's emissive volume id rides location 12, flat",
    );
    let locations = varyings.matches("@location(").count();
    assert_eq!(locations, 13, "locations 0 to 12");
    assert!(
        locations <= wgpu::Limits::default().max_inter_stage_shader_variables as usize,
        "{locations} inter-stage locations pass the device default",
    );
    let resolve = wgsl_function(&code, "resolve_lightmap_block");
    let resolve_at = code.find(resolve).expect("the resolve lies in the source");
    let resolve_range = resolve_at..resolve_at + resolve.len();
    let declaration = "@group(6) @binding(0) var<storage, read> lightmap_block_table";
    let declaration_at = code.find(declaration).expect("the table's declaration");
    let declaration_range = declaration_at..declaration_at + declaration.len();
    let stray: Vec<usize> = identifier_offsets(&code, "lightmap_block_table")
        .into_iter()
        .filter(|at| !declaration_range.contains(at) && !resolve_range.contains(at))
        .collect();
    assert!(
        stray.is_empty(),
        "only the resolve reads the table: {stray:?}"
    );
    let fragment = &code[code.find("fn fs_main(").expect("fs_main")..];
    let fragment = &fragment[..fragment.find("\nfn ").unwrap_or(fragment.len())];
    assert!(
        !fragment.contains("resolve_lightmap_block("),
        "the fragment stage must not resolve a block",
    );
    assert!(
        code.contains("out.lightmap_mask = block.mask;")
            && code.contains("out.mask_offset = in.mask_offset;"),
        "the vertex stage hands the mask words and the offset on as it fetched them",
    );
}

// World static specular is the face's owners plus the SDF selection, never
// the chunk light list (which stays bound for SDF selection and billboards).
// The owners ride a second vertex buffer at location 6 into a flat varying at
// location 9, so every fragment of a face reads that face's whole entry.
#[test]
fn forward_world_specular_reads_face_owners_not_the_chunk_list() {
    let src = include_str!("../../shaders/forward.wgsl");
    let code = strip_line_comments(src);
    assert!(
        code.contains("@location(6) spec_owners: vec4<u32>,")
            && code.contains("@location(9) @interpolate(flat) spec_owners: vec4<u32>,")
            && code.contains("out.spec_owners = in.spec_owners;"),
        "the owner stream must reach the fragment whole, as a flat varying",
    );
    let fs = &code[code.find("fn fs_main(").expect("fs_main")..];
    assert!(
        !fs.contains("chunk_indices") && !fs.contains("chunk_offsets"),
        "fs_main must not walk the chunk light list for world specular",
    );
    assert_eq!(fs.matches("world_static_specular(").count(), 1);
    assert!(
        fs.contains("in.spec_owners,\n            specular_shadowmask,\n            owners_readable,\n            sdf_sel,\n            sdf_factor,"),
        "world static specular takes the face's owners and the shared SDF selection",
    );
    for retired in [
        "fn shadowmask_visibility_for_spec_light(",
        "fn shadowmask_union_channel(",
        "fn sdf_visibility_for_light(",
        "SHADOWMASK_CHANNEL_DROPPED",
        "SHADOWMASK_UNION_CHANNEL_NONE",
        "cone_cos.z",
    ] {
        assert!(!code.contains(retired), "`{retired}` must be retired");
    }
}

#[test]
fn enclosing_loops_sees_for_headers_and_closed_loops() {
    assert_eq!(
        enclosing_loops("fn f() { for (var i = 0u; i < n; i = i + 1u) { if x { let a = 1; "),
        vec!["for"],
    );
    assert!(
        enclosing_loops("fn f() { for (var i = 0u; i < n; i = i + 1u) { } let a = 1; ").is_empty()
    );
    assert!(enclosing_loops("fn f() { if uniforms.x != 0u { ").is_empty());
    // Braces and loop keywords inside `//` comments are not code.
    assert!(enclosing_loops("fn f() {\n    // for each light {\n    let a = 1; ").is_empty());
    assert_eq!(
        enclosing_loops(
            "fn f() { for (var i = 0u; i < n; i = i + 1u) {\n    // } done\n    let a = 1; "
        ),
        vec!["for"],
    );
}

/// `source` with each `//` line comment removed. WGSL has no string
/// literals, so every `//` starts a comment.
fn strip_line_comments(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split_once("//").map_or(line, |(code, _)| code))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Byte offsets of `ident` where it appears as a whole WGSL identifier, not
/// as part of a longer one such as `sample_shadowmask_atlas`.
fn identifier_offsets(source: &str, ident: &str) -> Vec<usize> {
    let is_ident = |c: char| c.is_alphanumeric() || c == '_';
    source
        .match_indices(ident)
        .map(|(at, _)| at)
        .filter(|&at| {
            !source[..at].ends_with(is_ident) && !source[at + ident.len()..].starts_with(is_ident)
        })
        .collect()
}

/// Loop keywords whose `{` is still open at the end of `prefix`, which starts
/// at a WGSL function declaration. `//` line comments are ignored.
fn enclosing_loops(prefix: &str) -> Vec<&'static str> {
    let code = strip_line_comments(prefix);
    let mut open: Vec<Option<&'static str>> = Vec::new();
    let mut statement_start = 0;
    let mut paren_depth = 0usize;
    for (index, ch) in code.char_indices() {
        match ch {
            '(' => paren_depth += 1,
            ')' => paren_depth = paren_depth.saturating_sub(1),
            '{' => {
                let header = &code[statement_start..index];
                let keyword = ["for", "loop", "while"].into_iter().find(|keyword| {
                    header
                        .split(|c: char| !c.is_alphanumeric() && c != '_')
                        .any(|word| word == *keyword)
                });
                open.push(keyword);
                statement_start = index + 1;
            }
            '}' => {
                open.pop();
                statement_start = index + 1;
            }
            // A `for` header's own semicolons sit inside its parentheses.
            ';' if paren_depth == 0 => statement_start = index + 1,
            _ => {}
        }
    }
    open.into_iter().flatten().collect()
}

#[test]
fn direct_sh_compose_debug_override_isolates_single_selection() {
    let src = include_str!("../../shaders/direct_sh_compose.wgsl");
    let selection_weight_start = src
        .find("fn selection_weight(")
        .expect("direct_sh_compose.wgsl should declare selection_weight");
    let selection_weight = &src[selection_weight_start..];
    let live_weights_start = selection_weight
        .find("if (selection_index >= arrayLength(&selection_weights))")
        .expect("selection_weight should keep the live weights bounds check");
    let debug_branch = &selection_weight[..live_weights_start];

    assert!(
        debug_branch.contains("if (debug_override.enabled != 0u)"),
        "debug override should take over selection weighting when enabled",
    );
    assert!(
        debug_branch.contains("selection_index == debug_override.selection_index"),
        "debug override should apply the slider only to the selected light",
    );
    assert!(
        debug_branch.contains("return 0.0;"),
        "debug override must suppress all other selected lights",
    );
}

#[test]
fn animated_direct_sh_compose_debug_override_isolates_one_animated_baked_light() {
    let src = include_str!("../../shaders/animated_direct_sh_compose.wgsl");
    let scale_start = src
        .find("fn animated_light_full_scale(")
        .expect("animated compose shader should declare animated_light_full_scale");
    let scale = &src[scale_start..];

    assert!(
        src.contains(
            "@group(1) @binding(26) var<uniform> animated_light_scale_uniform: AnimatedLightScale;"
        ),
        "Pass B must preserve its existing uniform binding for fixed scale factors",
    );
    assert!(
        scale.contains("light_index != animated_light_scale_uniform.light_index"),
        "Pass B override must suppress every non-selected AnimatedBakedLights entry",
    );
    assert!(
        src.contains("compose_weights: array<vec4<f32>, 64>")
            && src.contains("const MAX_ANIMATED_BAKED_LIGHTS: u32 = 256u;")
            && scale.contains("return color * brightness;")
            && src
                .matches("let scale = full_scale * animated_compose_weight(light_index);")
                .count()
                // The id-45 L0 and coarsened loops, and the mover channel's
                // gated loss.
                == 3,
        "Pass B must scale only the handoff output by the fixed raw-index `(1 - w)` array",
    );
}

#[test]
fn animated_promotion_forward_and_compose_sample_the_same_curve_helpers() {
    let forward = SHADER_SOURCE;
    let compose = include_str!("../../shaders/animated_direct_sh_compose.wgsl");
    for helper in ["sample_curve_catmull_rom(", "sample_color_catmull_rom("] {
        assert!(
            forward.contains(helper),
            "forward runtime lighting must evaluate animated radiance with {helper}",
        );
        assert!(
            compose.contains(helper),
            "Pass B must evaluate the complementary animated delta with {helper}",
        );
    }
    assert!(
        compose.contains("@group(1) @binding(23) var<storage, read> anim_samples"),
        "Pass B must read the shared animation sample storage rather than a CPU brightness scalar",
    );
}

/// Task 5 (sdf-static-occluder-shadows): the forward shader must parse
/// cleanly with the new SDF shadow-factor bindings (`sdf_shadow_factor` and
/// `sdf_shadow_depth` on group 5 bindings 3 and 4) and must declare the
/// inline bilateral upsample helper. Mirrors the parse-and-binding shape of
/// Task 2b's `compose_shader_parses_and_declares_debug_binding`.
#[test]
fn forward_shader_parses_and_declares_sdf_shadow_upsample() {
    let src = SHADER_SOURCE;
    let module = naga::front::wgsl::parse_str(src)
        .expect("forward.wgsl should parse as WGSL after Task 5 plumbing");

    // The upsample function is the public surface of the bilateral filter.
    let has_upsample = module
        .functions
        .iter()
        .any(|(_h, f)| f.name.as_deref() == Some("upsample_shadow_factor"));
    assert!(
        has_upsample,
        "forward.wgsl must declare `upsample_shadow_factor` (Task 5 bilateral upsample)",
    );

    // The bilateral filter is depth-aware — both the factor target and
    // the scene depth texture must be declared.
    assert!(
        src.contains("sdf_shadow_factor"),
        "forward.wgsl must bind the half-res SDF shadow factor target",
    );
    assert!(
        src.contains("sdf_shadow_depth"),
        "forward.wgsl must bind the scene depth texture for the depth-aware bilateral",
    );

    // The fragment entry point must reference the upsample helper — else
    // the wiring is dead and the multiply never lands.
    let fs = src
        .find("fn fs_main(")
        .expect("forward.wgsl must declare fs_main");
    let fs_tail = &src[fs..];
    assert!(
        fs_tail.contains("upsample_shadow_factor("),
        "fs_main must call upsample_shadow_factor (otherwise the multiply is dead)",
    );

    // The gating bitset must be wired into the Uniforms struct.
    assert!(
        src.contains("sdf_shadow_flags"),
        "forward.wgsl Uniforms must include the `sdf_shadow_flags` gate field",
    );
}

/// Guards that the forward shader composes `sdf_light_select.wgsl` and
/// validates end-to-end: `select_sdf_lights` (K-selection parity seam with
/// the visibility pass) and `slice_for_visibility` (per-light diffuse
/// multiply via R/B/A slices) must be declared and called from `fs_main`.
/// Also confirms the bilateral upsample wiring is intact. Full naga
/// validation — not just parse — catches type/binding errors.
#[test]
fn forward_shader_composes_sdf_light_selection_and_reads_slices() {
    let src = SHADER_SOURCE;
    let module = naga::front::wgsl::parse_str(src)
        .expect("forward + sdf_light_select must parse as one composed WGSL module");
    // Full validation catches type/binding errors a bare parse misses.
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("forward + sdf_light_select composed source should validate");

    // The shared selection helper must be present as a function — proving
    // the helper source was concatenated, not reimplemented inline.
    let has_select = module
        .functions
        .iter()
        .any(|(_h, f)| f.name.as_deref() == Some("select_sdf_lights"));
    assert!(
        has_select,
        "forward must compose the shared `select_sdf_lights` helper (K-selection parity seam)",
    );

    // The slice→channel mapper must exist — it is how the forward reads a
    // selection slot's visibility (slot 0→R, 1→B, 2→A).
    let has_slice_map = module
        .functions
        .iter()
        .any(|(_h, f)| f.name.as_deref() == Some("slice_for_visibility"));
    assert!(
        has_slice_map,
        "forward must declare `slice_for_visibility` to read per-light slices from R/B/A",
    );

    // fs_main must actually drive the per-light path: select the lights and
    // read each one's slice — else the diffuse term attaches to nothing.
    let fs = src
        .find("fn fs_main(")
        .expect("forward.wgsl must declare fs_main");
    let fs_tail = &src[fs..];
    assert!(
        fs_tail.contains("select_sdf_lights("),
        "fs_main must call select_sdf_lights (parity with the visibility pass)",
    );
    assert!(
        fs_tail.contains("slice_for_visibility("),
        "fs_main must read per-light visibility via slice_for_visibility (else slices are dead)",
    );

    // The dev force-visibility-1.0 toggle must be wired into the Uniforms
    // struct (drives the no-double-count A/B).
    assert!(
        src.contains("sdf_force_visibility_one"),
        "forward.wgsl Uniforms must include the `sdf_force_visibility_one` dev toggle",
    );
}

/// Pins Task 5's headline contract (invariant 9): an `sdf`-typed light's
/// SPECULAR term reads the SAME per-light visibility slice as its diffuse.
/// World static specular's SDF half walks the fragment's `sdf_sel` selection
/// in slot order and reads slot `s` through `slice_for_visibility`, the same
/// selection and slot→channel mapping the diffuse loop uses, so the two terms
/// read the same slice by construction. An SDF light outside the selection
/// adds no specular. Full naga validation plus structural assertions that the
/// SDF half exists and `fs_main` hands it the shared selection.
#[test]
fn forward_shader_specular_reads_sdf_visibility_slice() {
    let src = SHADER_SOURCE;
    let module = naga::front::wgsl::parse_str(src)
        .expect("forward + sdf_light_select must parse as one composed WGSL module");
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("forward + sdf_light_select composed source should validate");

    let specular = wgsl_function(src, "world_static_specular");
    assert!(
        specular.contains("for (var s: u32 = 0u; s < sdf_sel.count; s = s + 1u) {")
            && specular.contains(
                "let visibility = select(slice_for_visibility(sdf_factor, s), 1.0, sdf_force_lit);"
            )
            && specular.contains("spec_lights[sdf_sel.indices[s]],"),
        "the SDF half must walk the selection and read slot s's slice",
    );

    let fs = src
        .find("fn fs_main(")
        .expect("forward.wgsl must declare fs_main");
    let fs_tail = &src[fs..];
    assert!(
        fs_tail
            .contains("sdf_sel,\n            sdf_factor,\n            sdf_force_lit,\n        );"),
        "fs_main must hand world static specular the shared selection, factor and force-lit toggle",
    );

    // Diffuse and specular must read off the SAME selection: one shared
    // `sdf_sel` (single `select_sdf_lights` call), not two. A second call
    // could drift the slot ordering and break diffuse/specular parity.
    // Count against forward.wgsl ALONE — `SHADER_SOURCE` appends the helper
    // file, whose `fn select_sdf_lights(` definition would otherwise count.
    let forward_only = include_str!("../../shaders/forward.wgsl");
    assert_eq!(
        forward_only.matches("select_sdf_lights(").count(),
        1,
        "forward.wgsl must call select_sdf_lights exactly once (diffuse + specular share one selection)",
    );
}

/// Regression: the SH volume's `ShGridInfo` uniform struct must have
/// matching byte stride on both sides of the bind group — CPU packer
/// (`sh_volume::build_grid_info_bytes`) and the fragment shader's
/// declaration in `forward.wgsl`.
#[test]
fn forward_wgsl_sh_grid_info_matches_cpu_layout() {
    let span = wgsl_struct_span(SHADER_SOURCE, "ShGridInfo", "forward shader");
    assert_eq!(
        span as usize,
        sh_volume::SH_GRID_INFO_SIZE,
        "forward.wgsl ShGridInfo stride ({span}) must match SH_GRID_INFO_SIZE ({})",
        sh_volume::SH_GRID_INFO_SIZE,
    );

    let desc_span = wgsl_struct_span(SHADER_SOURCE, "AnimationDescriptor", "forward shader");
    assert_eq!(
        desc_span as usize,
        sh_volume::ANIMATION_DESCRIPTOR_SIZE,
        "forward.wgsl AnimationDescriptor stride ({desc_span}) must match ANIMATION_DESCRIPTOR_SIZE ({})",
        sh_volume::ANIMATION_DESCRIPTOR_SIZE,
    );
}

#[test]
fn sh_grid_info_consumer_shaders_match_cpu_layout() {
    use super::super::fog_pass::FOG_SHADER_SOURCE;
    use super::super::smoke::BILLBOARD_SHADER_SOURCE;
    const SKINNED_MESH_SHADER_SOURCE: &str = concat!(
        include_str!("../../shaders/skinned_mesh.wgsl"),
        "\n",
        include_str!("../../shaders/material_shading.wgsl"),
        "\n",
        include_str!("../../shaders/skinned_mesh_material.wgsl"),
        "\n",
        include_str!("../../shaders/screen_door.wgsl"),
        "\n",
        include_str!("../../shaders/near_dissolve.wgsl"),
        "\n",
        include_str!("../../shaders/sh_indirection.wgsl"),
        "\n",
        include_str!("../../shaders/sh_sample.wgsl"),
        "\n",
        include_str!("../../shaders/curve_eval.wgsl"),
        "\n",
        include_str!("../../shaders/light_falloff.wgsl"),
        "\n",
        include_str!("../../shaders/light_eval.wgsl"),
        "\n",
        include_str!("../../shaders/shadow_sample.wgsl"),
        "\n",
        include_str!("../../shaders/shadow_sample_static_cache.wgsl"),
        "\n",
    );
    const KINEMATIC_BRUSH_SHADER_SOURCE: &str = concat!(
        include_str!("../../shaders/kinematic_brush.wgsl"),
        "\n",
        include_str!("../../shaders/material_shading.wgsl"),
        "\n",
        include_str!("../../shaders/sh_indirection.wgsl"),
        "\n",
        include_str!("../../shaders/sh_sample.wgsl"),
        "\n",
        include_str!("../../shaders/curve_eval.wgsl"),
        "\n",
        include_str!("../../shaders/light_falloff.wgsl"),
        "\n",
        include_str!("../../shaders/light_eval.wgsl"),
        "\n",
        include_str!("../../shaders/shadow_sample.wgsl"),
        "\n",
        include_str!("../../shaders/shadow_sample_static_cache.wgsl"),
        "\n",
        include_str!("../../shaders/surface_depth.wgsl"),
        "\n",
    );

    for (label, source) in [
        ("forward", SHADER_SOURCE),
        ("billboard", BILLBOARD_SHADER_SOURCE),
        ("fog_volume", FOG_SHADER_SOURCE),
        ("skinned_mesh", SKINNED_MESH_SHADER_SOURCE),
        ("kinematic_brush", KINEMATIC_BRUSH_SHADER_SOURCE),
    ] {
        let span = wgsl_struct_span(source, "ShGridInfo", label);
        assert_eq!(
            span as usize,
            sh_volume::SH_GRID_INFO_SIZE,
            "{label}.wgsl ShGridInfo stride ({span}) must match SH_GRID_INFO_SIZE ({})",
            sh_volume::SH_GRID_INFO_SIZE,
        );
    }
}

#[test]
fn sh_compose_grid_dims_shader_layouts_match_cpu_packer() {
    const SH_COMPOSE_SHADER_SOURCE: &str = concat!(
        include_str!("../../shaders/sh_compose.wgsl"),
        "\n",
        include_str!("../../shaders/curve_eval.wgsl"),
        "\n",
        include_str!("../../shaders/mover_bounce.wgsl"),
        "\n",
        include_str!("../../shaders/sh_indirection.wgsl"),
    );
    const DIRECT_SH_COMPOSE_SHADER_SOURCE: &str = concat!(
        include_str!("../../shaders/direct_sh_compose.wgsl"),
        "\n",
        include_str!("../../shaders/mover_channel.wgsl"),
        "\n",
        include_str!("../../shaders/sh_indirection.wgsl"),
    );
    const ANIMATED_DIRECT_SH_COMPOSE_SHADER_SOURCE: &str = concat!(
        include_str!("../../shaders/animated_direct_sh_compose.wgsl"),
        "\n",
        include_str!("../../shaders/curve_eval.wgsl"),
        "\n",
        include_str!("../../shaders/mover_channel.wgsl"),
        "\n",
        include_str!("../../shaders/sh_indirection.wgsl"),
    );

    for (label, source) in [
        ("sh_compose", SH_COMPOSE_SHADER_SOURCE),
        ("direct_sh_compose", DIRECT_SH_COMPOSE_SHADER_SOURCE),
        (
            "animated_direct_sh_compose",
            ANIMATED_DIRECT_SH_COMPOSE_SHADER_SOURCE,
        ),
    ] {
        let span = wgsl_struct_span(source, "GridDims", label);
        assert_eq!(
            span as usize,
            postretro_render_cpu::sh_compose::DYNAMIC_COMPOSE_GRID_DIMS_SIZE,
            "{label}.wgsl GridDims stride ({span}) must match the dynamic compose grid record",
        );
    }
}

#[test]
fn sh_sampling_and_compose_use_the_physical_tile_stride_without_new_bindings() {
    for (label, source) in [
        ("forward", include_str!("../../shaders/forward.wgsl")),
        ("billboard", include_str!("../../shaders/billboard.wgsl")),
        ("fog_volume", include_str!("../../shaders/fog_volume.wgsl")),
        (
            "skinned_mesh",
            include_str!("../../shaders/skinned_mesh.wgsl"),
        ),
        (
            "kinematic_brush",
            include_str!("../../shaders/kinematic_brush.wgsl"),
        ),
    ] {
        assert!(
            wgsl_struct_has_member(source, "ShGridInfo", "physical_tile_stride", label),
            "{label}.wgsl must consume the shared ShGridInfo physical stride word"
        );
    }

    let sample = include_str!("../../shaders/sh_sample.wgsl");
    assert!(
        sample.matches("* sh_grid.physical_tile_stride").count() == 2,
        "probe slot placement must use the physical tile stride on both axes"
    );

    for (label, source) in [
        ("sh_compose", include_str!("../../shaders/sh_compose.wgsl")),
        (
            "direct_sh_compose",
            include_str!("../../shaders/direct_sh_compose.wgsl"),
        ),
        (
            "animated_direct_sh_compose",
            include_str!("../../shaders/animated_direct_sh_compose.wgsl"),
        ),
    ] {
        let expected_stride_uses = if label == "sh_compose" { 3 } else { 2 };
        assert!(
            source.matches("* grid.physical_tile_stride").count() == expected_stride_uses,
            "{label}.wgsl must use the dynamic-record stride on both tile axes"
        );
        assert!(source.contains("row_count: u32,"));
        assert!(source.contains("row_ids: array<vec4<u32>, 4091>,"));
        assert!(source.contains("let packed_rows = grid.row_ids[workgroup.x / 4u];"));
        assert!(source.contains("let cell_index = packed_rows[workgroup.x % 4u];"));
        assert!(source.contains("let offset_index = cell_index * 2u;"));
        assert!(source.contains("affinity_offsets[offset_index + 1u]"));
    }

    let indirect_compose = include_str!("../../shaders/sh_compose.wgsl");
    let compact_base_sampler = indirect_compose
        .split("fn sample_compact_base_atlas")
        .nth(1)
        .and_then(|rest| rest.split("\n}\n").next())
        .expect("indirect compose must retain its compact-base sampler");
    assert!(
        compact_base_sampler.contains(") * grid.physical_tile_stride;"),
        "streamed id-34 compact tiles must use the physical slot stride on input too"
    );

    let billboard_scatter = include_str!("../../shaders/billboard_direct_scatter_compose.wgsl");
    assert!(
        billboard_scatter.contains("let start = affinity_offsets[cell_index];")
            && billboard_scatter.contains("let end = affinity_offsets[cell_index + 1u];")
            && !billboard_scatter.contains("cell_index * 2u"),
        "whole-resident id-48 billboard scatter must retain its prefix CSR"
    );
}

#[test]
fn sparse_l0_compose_reads_only_probes_kept_by_its_delta_family() {
    // Regression: a valid id-50 CSR entry can have zero tiles while the base probe is stored.
    for (label, source, gate) in [
        (
            "id27",
            include_str!("../../shaders/sh_compose.wgsl"),
            "output_is_stored && use_indirect_animated",
        ),
        (
            "id41",
            include_str!("../../shaders/direct_sh_compose.wgsl"),
            "output_is_stored && use_promotion_subtraction",
        ),
        (
            "id45",
            include_str!("../../shaders/animated_direct_sh_compose.wgsl"),
            "output_is_stored",
        ),
    ] {
        let l0 = source
            .split("if (level == 0u) {")
            .nth(1)
            .and_then(|rest| rest.split("} else").next())
            .unwrap_or_else(|| panic!("{label} needs an L0 compose branch"));
        assert!(
            l0.contains(&format!(
                "if ({gate} && local_probe_is_kept(cell_index, local_probe))"
            )),
            "{label} must skip sparse entries with no tile for this probe"
        );
    }
}

fn wgsl_struct_span(source: &str, name: &str, label: &str) -> u32 {
    let module = naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|err| panic!("{label} should parse as WGSL: {err}"));
    for (_handle, ty) in module.types.iter() {
        if let naga::TypeInner::Struct { span, .. } = &ty.inner
            && ty.name.as_deref() == Some(name)
        {
            return *span;
        }
    }
    panic!("{label} should declare struct {name}");
}

fn wgsl_struct_has_member(source: &str, name: &str, member_name: &str, label: &str) -> bool {
    let struct_marker = format!("struct {name} {{");
    let (_, after_marker) = source
        .split_once(&struct_marker)
        .unwrap_or_else(|| panic!("{label} should declare struct {name}"));
    let (body, _) = after_marker
        .split_once("\n}")
        .unwrap_or_else(|| panic!("{label} should terminate struct {name}"));
    body.lines()
        .map(str::trim_start)
        .any(|line| line.starts_with(&format!("{member_name}:")))
}

/// A reader of baked indirect and baked direct takes both from one probe walk.
/// A second walk repeats the lookup setup, the corner weights and the depth
/// visibility for a byte-identical frame: it cost 12% of the mesh pass and 21%
/// of the mover pass. Each reader has one entry, declared once and called
/// once; inside it the pair helper serves a level with baked direct and the
/// indirect-only helper one without. No direct-only walk exists to pair with
/// an indirect read.
#[test]
fn every_reader_of_baked_indirect_and_direct_walks_the_probes_once() {
    for (name, source, entry) in [
        (
            "mesh",
            include_str!("../../shaders/skinned_mesh.wgsl"),
            "sample_sh_baked(",
        ),
        (
            "mover",
            include_str!("../../shaders/kinematic_brush.wgsl"),
            "sample_sh_baked(",
        ),
        (
            "fluid",
            include_str!("../../shaders/fluid_surface.wgsl"),
            "fluid_sample_sh(",
        ),
    ] {
        let code = strip_line_comments(source);
        assert_eq!(
            code.matches(entry).count(),
            2,
            "{name} declares its baked-light walk once and calls it once"
        );
        assert_eq!(
            code.matches("sample_sh_indirect_direct_corners(").count(),
            1,
            "{name} reads indirect and direct through the shared pair, once"
        );
        assert_eq!(
            code.matches("sample_sh_indirect_corners_depth_aware(")
                .count(),
            1,
            "{name} reads indirect alone only where no direct is baked"
        );
    }
    assert!(
        !include_str!("../../shaders/sh_sample.wgsl").contains("fn sample_sh_direct"),
        "a direct-only walk beside an indirect read is the double walk"
    );
}

// Regression: entities sampled unscaled SH while world and fluid used the slider.
#[test]
fn every_surface_sh_consumer_applies_its_renderer_indirect_scale_and_fog_ignores_it() {
    for (name, source, sample, scale) in [
        (
            "world",
            include_str!("../../shaders/forward.wgsl"),
            "sample_sh_indirect(in.world_position",
            "uniforms.indirect_scale",
        ),
        (
            "fluid",
            include_str!("../../shaders/fluid_surface.wgsl"),
            "sh.a",
            "uniforms.indirect_scale",
        ),
        (
            "mover",
            include_str!("../../shaders/kinematic_brush.wgsl"),
            "baked.a",
            "kinematic_light_params.indirect_scale",
        ),
        (
            "mesh",
            include_str!("../../shaders/skinned_mesh.wgsl"),
            "baked.a",
            "mesh_light_params.indirect_scale",
        ),
        (
            "billboard",
            include_str!("../../shaders/billboard.wgsl"),
            "sample_sh_indirect(sprite_pos, N)",
            "uniforms.indirect_scale",
        ),
    ] {
        let statement = source
            .split(sample)
            .nth(1)
            .expect("consumer must sample indirect")
            .split(';')
            .next()
            .unwrap();
        assert!(
            statement.contains(&format!("* {scale}")),
            "{name} must multiply its SH sample by its renderer indirect scale"
        );
        assert!(
            !statement.contains("select("),
            "{name} must not override the scale"
        );
        assert_eq!(
            source.matches(&format!("* {scale}")).count(),
            1,
            "{name} must apply the scale once"
        );
    }
    let fog = include_str!("../../shaders/fog_volume.wgsl");
    assert!(fog.contains("sample_sh_indirect_corners_two_without_depth("));
    assert!(
        !fog.contains("indirect_scale"),
        "fog has its own authored scatter controls"
    );
    // The planar mirror re-runs the world, mover, mesh and billboard shaders
    // above under a copy of group 0 (`planar_reflection::mirror_camera_uniform`
    // keeps `indirect_scale`), so mirror texels are already scaled once; its
    // own shaders composite them and must neither sample SH nor scale again.
    for (name, source) in [
        (
            "planar resolve",
            include_str!("../../shaders/planar_resolve.wgsl"),
        ),
        (
            "planar mask",
            include_str!("../../shaders/planar_mask.wgsl"),
        ),
    ] {
        assert!(!source.contains("sample_sh"), "{name} must not sample SH");
        assert!(
            !source.contains("* uniforms.indirect_scale"),
            "{name} must not rescale mirror texels"
        );
    }
}
