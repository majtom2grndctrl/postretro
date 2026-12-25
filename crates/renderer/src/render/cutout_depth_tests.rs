// Cutout depth sweep contract: forward's march, sampling and clip position,
// the one discard, and the pipeline's bindings within device limits.
// See: context/lib/rendering_pipeline.md §7.2, §8

use super::*;
use crate::render::kinematic_ghost::tests::{validate, wgsl_fn};

const FORWARD: &str = include_str!("../shaders/forward.wgsl");

static SWEEP: std::sync::LazyLock<String> = std::sync::LazyLock::new(cutout_depth_shader_source);

/// `source` without its `//` comments.
fn code(source: &str) -> String {
    source
        .lines()
        .map(|line| line.split("//").next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn cutout_depth_samples_and_places_vertices_exactly_as_forward() {
    assert_eq!(
        wgsl_fn(&SWEEP, "sample_post_retro"),
        wgsl_fn(FORWARD, "sample_post_retro")
    );
    // Forward's `Equal` needs one expression, invariant in all three.
    for source in [SWEEP.as_str(), DEPTH_PREPASS_SHADER_SOURCE, FORWARD] {
        let source = code(source);
        assert!(
            wgsl_fn(&source, "vs_main")
                .contains("out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);")
        );
        assert!(source.contains("@invariant @builtin(position) clip_position: vec4<f32>,"));
    }
}

/// `code` with every whitespace character removed.
fn squashed(source: &str) -> String {
    code(source).split_whitespace().collect()
}

/// `function`'s body from its first derivative to the UV it shades at.
fn march_head(source: &str, function: &str) -> String {
    const END: &str = "letshade_uv=depth.uv;";
    let body = squashed(wgsl_fn(&code(source), function));
    let start = body
        .find("letddx=dpdx(in.uv);")
        .expect("derivatives come first");
    let end = body.find(END).expect("the march sets the shaded UV") + END.len();
    body[start..end].to_owned()
}

// The cut must fall on the texel forward shades, or a carved bar loses pixels
// at its edges and a hole keeps some: one march, one set of inputs.
#[test]
fn cutout_depth_marches_to_the_texel_forward_shades() {
    // Forward draws a cutout with relief through its cutout copy, which must
    // hold the sweep's march. A flat one it draws through its own text, where
    // both marches stop at their first test.
    let march = cutout_fill::cutout_march_source(include_str!("../shaders/surface_depth.wgsl"));
    let copy = cutout_fill::cutout_forward_source(true);
    for function in [
        "surface_depth_resolve",
        "surface_depth_lod_fade",
        "surface_depth_distance_fade",
        "cutout_fill",
        "cutout_lod_fade",
    ] {
        let want = wgsl_fn(&march, function);
        assert_eq!(wgsl_fn(&SWEEP, function), want, "the sweep's {function}");
        assert_eq!(wgsl_fn(&copy, function), want, "forward's {function}");
    }
    // The fade, and the fill it is handed, part the sweep's march from the text
    // every other pass shares.
    let shared = include_str!("../shaders/surface_depth.wgsl");
    assert_eq!(SHADER_SOURCE.matches(shared).count(), 1);
    let parted = shared
        .lines()
        .filter(|line| !SWEEP.contains(&format!("{line}\n")))
        .collect::<Vec<_>>();
    assert_eq!(parted, ["        surface_depth_lod_fade(lod),"]);
    assert_eq!(
        squashed(wgsl_fn(&march, "surface_depth_resolve"))
            .replace("cutout_amount:f32,", "")
            .replace(
                "cutout_lod_fade(lod,cutout_amount),",
                "surface_depth_lod_fade(lod),"
            ),
        squashed(wgsl_fn(shared, "surface_depth_resolve"))
    );

    let head = march_head(&SWEEP, "fs_main");
    assert_eq!(head, march_head(&copy, "forward_shade"));
    // Forward's own, but for the fill handed in.
    let own = head
        .replacen(
            "letcutout=cutout_fill(ddx,ddy,ddx_world,ddy_world,mesh_n,V,view_distance);",
            "",
            1,
        )
        .replacen("cutout.amount,", "", 1);
    assert_ne!(own, head);
    assert_eq!(own, march_head(FORWARD, "forward_shade"));
    assert!(own.contains("surface_depth_resolve("));

    // The varyings the march reads, and the uniform it reads them against.
    assert_eq!(
        wgsl_fn(&SWEEP, "oct_decode"),
        wgsl_fn(FORWARD, "oct_decode")
    );
    for source in [SWEEP.as_str(), FORWARD] {
        let source = code(source);
        let vertex = squashed(wgsl_fn(&source, "vs_main"));
        for statement in [
            "out.uv=in.base_uv;",
            "out.world_position=in.position;",
            "out.world_normal=oct_decode(in.normal_oct);",
        ] {
            assert!(vertex.contains(statement), "{statement}");
        }
        let source = squashed(&source);
        // No interpolation qualifier on any of the three.
        for varying in [
            "uv:vec2<f32>,",
            "world_position:vec3<f32>,",
            "world_normal:vec3<f32>,",
        ] {
            assert!(
                (0..5).any(|slot| source.contains(&format!("@location({slot}){varying}"))),
                "{varying}"
            );
        }
        assert!(source.contains(
            "structMaterialUniform{shininess:f32,emissive_strength:f32,\
             surface_depth_peak_raise:f32,surface_depth_trough:f32,surface_depth_meters:f32,\
             surface_depth_fade_distance:f32,surface_depth_quantize_levels:f32,\
             surface_depth_march:u32,};"
        ));
        assert!(source.contains("structUniforms{view_proj:mat4x4<f32>,camera_position:vec3<f32>,"));
    }
}

#[test]
fn cutout_depth_alone_discards_and_writes_no_colour() {
    let module = validate(&SWEEP);
    let fragment = module
        .entry_points
        .iter()
        .find(|entry| entry.stage == naga::ShaderStage::Fragment)
        .expect("the sweep has a fragment stage");
    assert_eq!(fragment.name, "fs_main");
    assert!(fragment.function.result.is_none(), "depth only");
    assert_eq!(code(&SWEEP).matches("discard;").count(), 1);
    assert_eq!(code(FORWARD).matches("discard").count(), 0);
}

/// Sampled textures, samplers, uniform and storage buffers `stage` is charged
/// for over `entries`, checked against the limits the engine requests: wgpu's
/// defaults.
pub(crate) fn stage_counts(
    entries: &[wgpu::BindGroupLayoutEntry],
    stage: wgpu::ShaderStages,
) -> [u32; 4] {
    let mut counts = [0; 4];
    for entry in entries
        .iter()
        .filter(|entry| entry.visibility.contains(stage))
    {
        let slot = match entry.ty {
            wgpu::BindingType::Texture { .. } => 0,
            wgpu::BindingType::Sampler(_) => 1,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                ..
            } => 2,
            wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { .. },
                ..
            } => 3,
            other => panic!("unexpected binding {other:?}"),
        };
        counts[slot] += 1;
    }
    let limits = wgpu::Limits::default();
    let caps = [
        limits
            .max_sampled_textures_per_shader_stage
            .min(FORWARD_SAMPLED_TEXTURE_BUDGET),
        limits.max_samplers_per_shader_stage,
        limits.max_uniform_buffers_per_shader_stage,
        limits.max_storage_buffers_per_shader_stage,
    ];
    for (count, cap) in counts.into_iter().zip(caps) {
        assert!(count <= cap, "{counts:?} over {caps:?}");
    }
    counts
}

#[test]
fn cutout_depth_pipeline_bindings_stay_within_device_limits() {
    let entries: Vec<_> = uniform_bind_group_layout_entries()
        .into_iter()
        .chain(material_bind_group_layout_entries())
        .collect();
    let fragment = stage_counts(&entries, wgpu::ShaderStages::FRAGMENT);
    let vertex = stage_counts(&entries, wgpu::ShaderStages::VERTEX);
    // Material diffuse, emissive, specular and normal; its sampler; the
    // camera and material uniforms.
    assert_eq!(fragment, [4, 1, 2, 0]);
    assert_eq!(vertex, [0, 0, 1, 0], "the camera uniform alone");

    // Every binding the shader declares is in the layout it is built with.
    let module = validate(&SWEEP);
    let mut declared: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, var)| var.binding.as_ref())
        .map(|binding| (binding.group, binding.binding))
        .collect();
    declared.sort_unstable();
    assert_eq!(declared, [(0, 0), (1, 0), (1, 2), (1, 3), (1, 5)]);
}
