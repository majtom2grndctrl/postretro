// Cutout depth sweep contract: forward's sampling and clip position, the one
// discard, and the pipeline's bindings within device limits.
// See: context/lib/rendering_pipeline.md §7.2, §8

use super::*;
use crate::render::kinematic_ghost::tests::{validate, wgsl_fn};

const FORWARD: &str = include_str!("../shaders/forward.wgsl");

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
        wgsl_fn(CUTOUT_DEPTH_SHADER_SOURCE, "sample_post_retro"),
        wgsl_fn(FORWARD, "sample_post_retro")
    );
    // Forward's `Equal` needs one expression, invariant in all three.
    for source in [
        CUTOUT_DEPTH_SHADER_SOURCE,
        DEPTH_PREPASS_SHADER_SOURCE,
        FORWARD,
    ] {
        let source = code(source);
        assert!(
            wgsl_fn(&source, "vs_main")
                .contains("out.clip_position = uniforms.view_proj * vec4<f32>(in.position, 1.0);")
        );
        assert!(source.contains("@invariant @builtin(position) clip_position: vec4<f32>,"));
    }
}

#[test]
fn cutout_depth_alone_discards_and_writes_no_colour() {
    let module = validate(CUTOUT_DEPTH_SHADER_SOURCE);
    let fragment = module
        .entry_points
        .iter()
        .find(|entry| entry.stage == naga::ShaderStage::Fragment)
        .expect("the sweep has a fragment stage");
    assert_eq!(fragment.name, "fs_main");
    assert!(fragment.function.result.is_none(), "depth only");
    assert_eq!(
        code(CUTOUT_DEPTH_SHADER_SOURCE).matches("discard;").count(),
        1
    );
    assert_eq!(code(FORWARD).matches("discard").count(), 0);
}

/// Sampled textures, samplers, uniform and storage buffers `stage` is charged
/// for over the groups the pipeline composes.
fn stage_counts(stage: wgpu::ShaderStages) -> [u32; 4] {
    let mut counts = [0; 4];
    let entries = uniform_bind_group_layout_entries()
        .into_iter()
        .chain(material_bind_group_layout_entries());
    for entry in entries.filter(|entry| entry.visibility.contains(stage)) {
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
    counts
}

#[test]
fn cutout_depth_pipeline_bindings_stay_within_device_limits() {
    let fragment = stage_counts(wgpu::ShaderStages::FRAGMENT);
    let vertex = stage_counts(wgpu::ShaderStages::VERTEX);
    // Material diffuse, emissive, specular and normal; its sampler; the
    // camera and material uniforms.
    assert_eq!(fragment, [4, 1, 2, 0]);
    assert_eq!(vertex, [0, 0, 1, 0], "the camera uniform alone");

    let limits = wgpu::Limits::downlevel_defaults();
    let caps = [
        limits
            .max_sampled_textures_per_shader_stage
            .min(FORWARD_SAMPLED_TEXTURE_BUDGET),
        limits.max_samplers_per_shader_stage,
        limits.max_uniform_buffers_per_shader_stage,
        limits.max_storage_buffers_per_shader_stage,
    ];
    for counts in [fragment, vertex] {
        for (count, cap) in counts.into_iter().zip(caps) {
            assert!(count <= cap, "{counts:?} over {caps:?}");
        }
    }

    // Every binding the shader declares is in the layout it is built with.
    let module = validate(CUTOUT_DEPTH_SHADER_SOURCE);
    let mut declared: Vec<_> = module
        .global_variables
        .iter()
        .filter_map(|(_, var)| var.binding.as_ref())
        .map(|binding| (binding.group, binding.binding))
        .collect();
    declared.sort_unstable();
    assert_eq!(declared, [(0, 0), (1, 0), (1, 5)]);
}
