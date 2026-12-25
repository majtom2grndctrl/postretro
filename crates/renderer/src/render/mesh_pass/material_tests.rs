// Source pins for the skinned mesh's material shading: shared snippets are
// composed, slots are read before the light loop, specular follows the mover.
// See: context/lib/rendering_pipeline.md §9

use super::pipeline::SKINNED_MESH_SHADER_SOURCE;

const MESH_WGSL: &str = include_str!("../../shaders/skinned_mesh.wgsl");
const MATERIAL_WGSL: &str = include_str!("../../shaders/skinned_mesh_material.wgsl");
const SHARED_WGSL: &str = include_str!("../../shaders/material_shading.wgsl");

/// `fn name`'s full text in `source`, signature through closing brace.
fn wgsl_fn<'a>(source: &'a str, name: &str) -> &'a str {
    let needle = format!("fn {name}(");
    let start = source
        .find(&needle)
        .unwrap_or_else(|| panic!("declares fn {name}"));
    let body = start + source[start..].find('{').expect("a body");
    let mut depth = 0i32;
    for (offset, ch) in source[body..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return &source[start..body + offset + 1];
                }
            }
            _ => {}
        }
    }
    panic!("fn {name} closes");
}

fn squashed(source: &str) -> String {
    source.split_whitespace().collect()
}

const TEXTURE_READS: [&str; 5] = [
    "textureSample",
    "textureLoad",
    "sample_post_retro(",
    "sample_normal(",
    "textureGather",
];

// The material vocabulary is composed from the shared snippet, once, and
// neither mesh file redeclares any of it.
#[test]
fn the_mesh_composes_the_shared_material_snippets_and_redeclares_none() {
    assert_eq!(SKINNED_MESH_SHADER_SOURCE.matches(SHARED_WGSL).count(), 1);
    assert_eq!(SKINNED_MESH_SHADER_SOURCE.matches(MATERIAL_WGSL).count(), 1);
    for declaration in [
        "fn blinn_phong(",
        "fn post_retro_texel_uv(",
        "struct SpecularPoint",
        "fn specular_texel_point(",
        "struct SpecularTexel",
        "fn specular_texel(",
        "fn specular_texel_exponent(",
        "fn specular_tint(",
        "fn sample_normal(",
        "fn reconstruct_tbn_normal(",
    ] {
        assert!(SHARED_WGSL.contains(declaration), "{declaration} is shared");
        assert!(
            !MESH_WGSL.contains(declaration),
            "skinned_mesh.wgsl redeclares {declaration}"
        );
        assert!(
            !MATERIAL_WGSL.contains(declaration),
            "skinned_mesh_material.wgsl redeclares {declaration}"
        );
        assert_eq!(
            SKINNED_MESH_SHADER_SOURCE.matches(declaration).count(),
            1,
            "{declaration} composed once"
        );
    }
    // The model reads through the shared decode, point and TBN.
    let material = squashed(wgsl_fn(MATERIAL_WGSL, "skinned_material"));
    for call in [
        "sample_normal(normal_texture,in.uv,ddx,ddy)",
        "reconstruct_tbn_normal(mesh_n,in.world_tangent,in.bitangent_sign,n_ts)",
        "specular_texel(sample_post_retro(spec_texture,aniso_sampler,in.uv,ddx,ddy),",
        "specular_texel_point(smooth_style,",
    ] {
        assert!(material.contains(call), "skinned_material calls {call}");
    }
    assert!(squashed(wgsl_fn(MATERIAL_WGSL, "skinned_light_specular")).contains("blinn_phong("));
    // The read hook is the character sampler at the mesh UV: no warp.
    assert_eq!(
        squashed(wgsl_fn(MESH_WGSL, "sample_post_retro")),
        "fnsample_post_retro(tex:texture_2d<f32>,samp:sampler,uv:vec2<f32>,\
         ddx:vec2<f32>,ddy:vec2<f32>)->vec4<f32>{\
         returntextureSampleGrad(tex,samp,uv,ddx,ddy);}"
    );
}

// Every material texture read happens before the light loop: the shade reads
// albedo and every slot ahead of `accumulate_dynamic_direct`, and nothing the
// loop calls or that runs after it samples a texture (DX12 FXC: no
// implicit-derivative sample in a varying-length loop or a helper it calls).
#[test]
fn every_material_read_precedes_the_light_loop() {
    let shade = wgsl_fn(MESH_WGSL, "skinned_shade");
    let loop_call = shade
        .find("accumulate_dynamic_direct(")
        .expect("the shade runs the light loop");
    let (before, after) = shade.split_at(loop_call);
    assert!(before.contains("textureSample(base_texture, aniso_sampler, in.uv)"));
    assert!(before.contains("skinned_material("));
    for read in TEXTURE_READS.iter().chain(&["skinned_material("]) {
        assert!(!after.contains(read), "after the loop: {read}");
    }
    for name in [
        "accumulate_dynamic_direct",
        "skinned_light_specular",
        "skinned_compose",
    ] {
        let source = if name == "accumulate_dynamic_direct" {
            MESH_WGSL
        } else {
            MATERIAL_WGSL
        };
        let body = wgsl_fn(source, name);
        for read in TEXTURE_READS {
            assert!(!body.contains(read), "{name} reads a texture: {read}");
        }
    }
    // Every derivative in the shade's uniform control flow.
    for derivative in [
        "dpdx(in.uv)",
        "dpdy(in.uv)",
        "dpdx(in.world_position)",
        "dpdy(in.world_position)",
    ] {
        assert!(before.contains(derivative), "{derivative}");
    }
    let material = wgsl_fn(MATERIAL_WGSL, "skinned_material");
    assert!(
        !material.contains("dpdx") && !material.contains("dpdy") && !material.contains("fwidth")
    );
}

// Specular is the mover rule: selected-static records only, behind mask bit
// 0x40, never the dynamic prefix or the animated-baked tail; shadows stay on
// the geometric normal; glow sits outside the mask.
#[test]
fn specular_is_gated_to_selected_static_records_and_glow_to_nothing() {
    let shade = squashed(wgsl_fn(MESH_WGSL, "skinned_shade"));
    assert!(shade.contains("letuse_specular=(light_terms&0x40u)!=0u;"));
    let loop_body = squashed(wgsl_fn(MESH_WGSL, "accumulate_dynamic_direct"));
    assert!(loop_body.contains(
        "lettexel_specular=use_specular&&i>=mesh_light_params.scripted_light_count\
         &&m.spec.intensity>0.0;"
    ));
    assert_eq!(loop_body.matches("skinned_light_specular(").count(), 1);
    assert!(loop_body.contains(
        "iftexel_specular{specular=specular+skinned_light_specular(light,light_shadow,m);}"
    ));
    // Diffuse reads the shading normal; every shadow sample the geometric one.
    assert!(loop_body.contains("letNdotL=max(dot(m.n,L),0.0);"));
    assert!(!loop_body.contains("m.n,SKINNED_SCALE"));
    assert_eq!(loop_body.matches("world_pos,n,").count(), 4);
    // Glow: strength × texel, gated only on its strength, added after the mask.
    let material = squashed(wgsl_fn(MATERIAL_WGSL, "skinned_material"));
    let emissive = squashed(wgsl_fn(MATERIAL_WGSL, "skinned_emissive"));
    assert!(emissive.contains("varstrength=material.emissive_strength;"));
    assert!(emissive.contains(
        "if!(strength>0.0){returnvec3<f32>(0.0);}letglow=sample_post_retro(emissive_texture,\
         aniso_sampler,in.uv,ddx,ddy).rgb*strength;"
    ));
    let compose = squashed(wgsl_fn(MATERIAL_WGSL, "skinned_compose"));
    assert!(compose.contains("letunhighlighted=base_color.rgb*lighting+m.emissive;"));
    assert!(compose.contains("vec4<f32>(unhighlighted+specular*spec_color,base_color.a)"));
    // The highlight-free target leaves the highlight out.
    assert!(compose.contains("vec4<f32>(unhighlighted,base_color.a)"));
    assert!(!compose.contains("light_term"));
    // The style rides group 0, read once; no pipeline per style.
    assert!(material.contains("(camera.spec_shadowmask_flags&SKINNED_SPEC_STYLE_SMOOTH)!=0u"));
    // Models never march: no Surface Depth in either file.
    for file in [MESH_WGSL, MATERIAL_WGSL] {
        assert!(!file.contains("surface_depth_resolve"));
    }
}

// Bloom runs after the first-person pass in both recorders, so a weapon's glow
// and highlight bloom; capture records both ahead of its early return, and
// the pass only when its caller asked for it.
#[test]
fn bloom_follows_the_first_person_pass_in_windowed_and_capture_frames() {
    let source = include_str!("../renderer_render_frame.rs");
    let production = &source[..source.find("#[cfg(test)]").expect("a test module")];
    let bloom = "self.record_bloom(encoder, &scene_color);";
    let viewmodel = "self.record_viewmodel_pass(encoder, &scene_color, plan);";
    assert_eq!(production.matches(bloom).count(), 2);
    assert_eq!(production.matches(viewmodel).count(), 2);
    assert_eq!(
        production
            .matches("if let Some(plan) = first_person_plan {")
            .count(),
        2,
        "both recorders draw the plan the caller's choice filters"
    );
    assert!(
        production
            .contains(".filter(|_| render_world && first_person == FirstPersonPass::Record);")
    );
    let find = |from: usize, needle: &str| {
        from + production[from..]
            .find(needle)
            .unwrap_or_else(|| panic!("`{needle}` is recorded"))
    };
    let capture = find(0, "let Some(view) = swapchain_view else {");
    let capture_viewmodel = find(capture, viewmodel);
    let capture_bloom = find(capture, bloom);
    let capture_return = find(capture, "return Ok(compose_succeeded);");
    assert!(
        capture_viewmodel < capture_bloom && capture_bloom < capture_return,
        "capture draws the weapon, blooms, then returns"
    );
    let windowed_viewmodel = find(capture_return, viewmodel);
    let windowed_bloom = find(capture_return, bloom);
    let ui = find(0, "RenderStage::Ui");
    assert!(windowed_viewmodel < windowed_bloom && windowed_bloom < ui);
    assert!(
        !production.contains("full.bloom.record("),
        "bloom records only in record_bloom"
    );
}

/// `struct_name`'s span and each named member's byte offset, from naga.
fn struct_layout(source: &str, struct_name: &str, members: &[&str]) -> (u32, Vec<u32>) {
    let module = naga::front::wgsl::parse_str(source).expect("the shader parses");
    let (span, declared) = module
        .types
        .iter()
        .find_map(|(_, ty)| match (&ty.name, &ty.inner) {
            (Some(name), naga::TypeInner::Struct { members, span }) if name == struct_name => {
                Some((*span, members.clone()))
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("declares struct {struct_name}"));
    let offsets = members
        .iter()
        .map(|member| {
            declared
                .iter()
                .find(|m| m.name.as_deref() == Some(*member))
                .unwrap_or_else(|| panic!("{struct_name} declares {member}"))
                .offset
        })
        .collect();
    (span, offsets)
}

// The mesh reads the eye and the specular style at forward's group-0 offsets,
// and its material uniform's shininess and glow where the CPU packer writes
// them. Matching names alone would not catch a reordered declaration.
#[test]
fn the_mesh_reads_group_0_and_its_material_at_the_offsets_they_are_written() {
    let camera_fields = ["view_proj", "camera_position", "spec_shadowmask_flags"];
    let (forward_span, forward) = struct_layout(
        crate::render::pipeline_layout::SHADER_SOURCE,
        "Uniforms",
        &camera_fields,
    );
    let (mesh_span, mesh) =
        struct_layout(SKINNED_MESH_SHADER_SOURCE, "CameraUniforms", &camera_fields);
    assert_eq!(mesh, forward, "{camera_fields:?}");
    assert_eq!(mesh_span, forward_span);
    assert_eq!(mesh_span as usize, crate::render::UNIFORM_SIZE);

    let (material_span, material) = struct_layout(
        SKINNED_MESH_SHADER_SOURCE,
        "SkinnedMaterialUniform",
        &["shininess", "emissive_strength"],
    );
    let bytes = postretro_render_cpu::material_plan::model_material_uniform_plan(2.5)
        .uniform_bytes(postretro_render_cpu::surface_depth::SurfaceDepthQuality::Off);
    assert_eq!(material_span as usize, bytes.len());
    let word = |offset: u32| {
        let at = offset as usize;
        f32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
    };
    assert_eq!(
        word(material[0]),
        postretro_render_data::material::Material::Default.shininess()
    );
    assert_eq!(word(material[1]), 2.5);
}

// A reflecting instance or skin transform flips the bitangent sign, so a
// mirrored model keeps its relief the right way up.
#[test]
fn a_reflecting_transform_flips_the_bitangent_sign() {
    let vertex = squashed(wgsl_fn(MESH_WGSL, "vs_main"));
    assert!(vertex.contains("letreflects=determinant(model3)*determinant(skin3)<0.0;"));
    assert!(
        vertex.contains(
            "out.bitangent_sign=select(-1.0,1.0,sign_bit!=0u)*select(1.0,-1.0,reflects);"
        )
    );
}

// The viewmodel's group 0 is the main frame's bytes, eye and style included,
// with only the view-projection replaced.
#[test]
fn the_viewmodel_uniform_is_the_main_frame_with_its_own_view_projection() {
    let main: [u8; crate::render::UNIFORM_SIZE] = std::array::from_fn(|i| i as u8 ^ 0x5a);
    let vp = glam::Mat4::from_cols_array(&std::array::from_fn(|i| i as f32 + 0.5));
    let bytes = super::frame_upload::viewmodel_uniform_bytes(&main, vp);
    assert_eq!(&bytes[..64], bytemuck::bytes_of(&vp.to_cols_array()));
    assert_eq!(&bytes[64..], &main[64..]);
}

// The near-camera dissolve is one snippet with one CPU twin: same band, same
// keep share, same comparison. The viewmodel's skip lane feeds a depth past
// the band, and only the glow shares the lane.
#[test]
fn near_dissolve_matches_its_cpu_twin_and_the_viewmodel_skips_it() {
    use postretro_render_cpu::near_dissolve::{
        NEAR_DISSOLVE_GONE, NEAR_DISSOLVE_WHOLE, near_dissolve_keep_share,
    };
    const DISSOLVE_WGSL: &str = include_str!("../../shaders/near_dissolve.wgsl");
    let constant = |source: &str, name: &str| -> f32 {
        source
            .lines()
            .find_map(|line| line.strip_prefix(&format!("const {name}: f32 = ")))
            .and_then(|value| value.trim_end_matches(';').parse().ok())
            .unwrap_or_else(|| panic!("declares {name}"))
    };
    assert_eq!(
        constant(DISSOLVE_WGSL, "NEAR_DISSOLVE_GONE"),
        NEAR_DISSOLVE_GONE
    );
    assert_eq!(
        constant(DISSOLVE_WGSL, "NEAR_DISSOLVE_WHOLE"),
        NEAR_DISSOLVE_WHOLE
    );
    assert_eq!(
        squashed(wgsl_fn(DISSOLVE_WGSL, "near_dissolve_cuts")),
        "fnnear_dissolve_cuts(pixel:vec2<u32>,view_depth:f32)->bool{\
         returnnear_dissolve_keep_share(view_depth)<=screen_door_threshold(pixel);}"
    );

    let skipped = constant(MESH_WGSL, "DISSOLVE_DEPTH_SKIPPED");
    assert_eq!(near_dissolve_keep_share(skipped), 1.0);
    assert!(squashed(wgsl_fn(MESH_WGSL, "vs_main")).contains(
        "out.dissolve_depth=select(out.clip_position.w,DISSOLVE_DEPTH_SKIPPED,\
         (instance.base_and_pad.z&DISSOLVE_SKIPPED_BIT)!=0u,);"
    ));
    // The lane is read here and handed whole to the glow decode, no more.
    assert_eq!(MESH_WGSL.matches("instance.base_and_pad.z").count(), 2);
    assert!(squashed(wgsl_fn(MESH_WGSL, "vs_main")).contains("out.glow=instance.base_and_pad.zw;"));
}

// The glow decode's constants are twins of the CPU packing's: read them back
// from packed lanes, one full channel at a time, and match the shader's text.
#[test]
fn the_glow_decode_declares_the_cpu_packings_constants() {
    let lanes = |color| {
        let level = postretro_entities::GlowLevel {
            strength: 0.0,
            color,
        };
        crate::render::skinned_material_frame_test::presented(level).pack()
    };
    let declares = |line: String| {
        assert!(MATERIAL_WGSL.contains(&line), "declares `{line}`");
    };
    let [black, declared] = lanes([0.0; 3]);
    assert_eq!(black, 0);
    declares(format!("const GLOW_DECLARED: u32 = {declared:#x}u;"));

    let full = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|color| lanes(color)[0]);
    let [r, g, b] = full.map(u32::trailing_zeros);
    declares(format!(
        "const GLOW_CHANNEL_SHIFTS: vec3<u32> = vec3<u32>({r}u, {g}u, {b}u);"
    ));
    for lane in full {
        let most = lane >> lane.trailing_zeros();
        declares(format!("const GLOW_CHANNEL_MAX: u32 = {most:#x}u;"));
    }
    declares(format!(
        "const GLOW_STRENGTH_CEILING: f32 = {:.1};",
        postretro_level_format::emissive::EMISSIVE_VALUE_CEILING
    ));
}
