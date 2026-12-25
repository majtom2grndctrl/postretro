// The glass pipeline: forward's shading over forward's layout, blended over
// what is behind the pane.
// See: context/lib/rendering_pipeline.md §7.3a, §10

use crate::render::forward_pipelines::forward_pipeline_at;
use crate::render::{GpuDevice, SCENE_COLOR_FORMAT, SHADER_SOURCE, strip_point_shadow_cube};

/// Forward's source as a pane shades: the same terms, SDF shadows off and the
/// colour leaving premultiplied. Each edit replaces the one statement it names,
/// so forward's own text, and the binaries drivers build from it, stay as they
/// are.
const GLASS_EDITS: [(&str, &str); 5] = [
    // Its own name, so a register screen or a driver capture tells the two
    // apart.
    (
        "fn fs_main(in: VertexOutput)",
        "fn fs_glass(in: VertexOutput)",
    ),
    // The SDF shadow factor belongs to the opaque surface behind the pane, so
    // a light shadowed that way reaches glass unshadowed.
    (
        "sdf_factor = upsample_shadow_factor(in.clip_position.xy, in.clip_position.z);",
        "sdf_factor = vec4<f32>(1.0);",
    ),
    (
        "let sdf_force_lit = uniforms.sdf_force_visibility_one != 0u || sdf_mode_off;",
        "let sdf_force_lit = true;",
    ),
    // A highlight and a glow sit on the glass at full strength however clear
    // it is, so the highlight leaves the light the alpha scales.
    ("total_light = total_light + specular_sum;", ""),
    (
        "let rgb = base_color.rgb * total_light + emissive + tinted_specular;",
        "let rgb = base_color.rgb * total_light * base_color.a + emissive + highlight;",
    ),
];

/// The glass shader, for an adapter with or without cube-array shadows.
/// Panics at init if forward's text no longer holds an edited statement
/// exactly once.
pub(crate) fn glass_shader_source(cube_array_supported: bool) -> String {
    let mut source = SHADER_SOURCE.to_owned();
    for (statement, replacement) in GLASS_EDITS {
        assert_eq!(
            source.matches(statement).count(),
            1,
            "the glass shader edits one `{statement}` in forward's source"
        );
        source = source.replace(statement, replacement);
    }
    if cube_array_supported {
        source
    } else {
        strip_point_shadow_cube(&source)
    }
}

/// Over what is behind: colour comes premultiplied, and an opaque target's
/// alpha stays 1.
pub(in crate::render) const GLASS_BLEND: wgpu::BlendState = wgpu::BlendState {
    color: OVER,
    alpha: OVER,
};
const OVER: wgpu::BlendComponent = wgpu::BlendComponent {
    src_factor: wgpu::BlendFactor::One,
    dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
    operation: wgpu::BlendOperation::Add,
};

/// Built once, at full init, over forward's `layout`: every group a pane
/// binds is one the forward pass binds.
pub(in crate::render) fn build_glass_pipeline(
    device: &GpuDevice,
    layout: &wgpu::PipelineLayout,
    cube_array_supported: bool,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Glass Shader"),
        source: wgpu::ShaderSource::Wgsl(glass_shader_source(cube_array_supported).into()),
    });
    forward_pipeline_at(
        device,
        layout,
        &shader,
        "Glass Pipeline",
        "fs_glass",
        &[Some(wgpu::ColorTargetState {
            format: SCENE_COLOR_FORMAT,
            blend: Some(GLASS_BLEND),
            write_mask: wgpu::ColorWrites::ALL,
        })],
        wgpu::CompareFunction::Less,
    )
}
